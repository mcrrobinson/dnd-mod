//! DM roll calls (Java `DmRollCalls` and `DmRolls.roll/apply`):
//!
//! ```text
//! /dm roll <players> <check> <dc> [adv|dis] [secret] [auto]   each player rolls when ready (20 s, then the server rolls)
//! /dm apply pass|fail|all <command>                           run a command as each player of the last call
//! /dmroll                                                     roll your pending DM call now
//! ```
//!
//! `<check>` is an ability (a saving throw), a skill id or `flat`. The server always rolls, so results can't be
//! forged. Each result goes to the DM as it comes in, then a summary with [Passed] / [Failed] buttons that fill in
//! `/dm apply`.
//!
//! TODO(merge): d20 — the Java prompt sits on the d20 HUD (idle die, "DM calls for ...", timer) and is answered
//! with the roll key (Y). d20's HUD has no prompt yet, so the prompt is a chat card with a [Roll] button that runs
//! `/dmroll`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use mod_api::{Command, CommandInvocation, CommandSource, PlayerRef, ServerHost, Text};

use crate::core::Ability;
use crate::d20::dice::{Advantage, Display, Roll};
use crate::d20::label::Label;
use crate::d20::scores::{self, Skill};
use crate::d20::{Creature, checks, hud, saves};
use crate::quest::host as qh;
use crate::quest::util::{Color, PlayerId, TextExt, lit, tr};

/// 20 s, then the server rolls for the player.
pub const TIMEOUT_TICKS: u64 = 400;
pub const ANSWER_ROOT: &str = "dmroll";

/// What a call rolls: a saving throw, a skill check, or a flat d20.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Save(Ability),
    Skill(Skill),
    Flat,
}

impl Check {
    /// `str..cha` (saves), any skill id, or `flat`.
    pub fn parse(text: &str) -> Option<Check> {
        let id = text.to_ascii_lowercase();
        if id == "flat" {
            return Some(Check::Flat);
        }
        if let Some(a) = scores::ability_by_id(&id) {
            return Some(Check::Save(a));
        }
        Skill::by_id(&id).map(Check::Skill)
    }

    pub fn label(self) -> Label {
        match self {
            Check::Save(a) => Label::tr(scores::save_translation_key(a)),
            Check::Skill(s) => Label::tr(s.translation_key()),
            Check::Flat => Label::tr("skill.dndclasses.flat"),
        }
    }
}

/// The words after the DC: `adv|dis`, `secret`, `auto`.
pub fn options(words: &[&str]) -> (Advantage, bool, bool) {
    let mode = if words.iter().any(|w| matches!(*w, "adv" | "advantage")) {
        Advantage::Advantage
    } else if words.iter().any(|w| matches!(*w, "dis" | "disadvantage")) {
        Advantage::Disadvantage
    } else {
        Advantage::Normal
    };
    (mode, words.contains(&"secret"), words.contains(&"auto"))
}

/// One `/dm roll`: who was asked, and what each of them rolled so far.
#[derive(Clone)]
pub struct Call {
    pub number: i32,
    /// The DM who called it (None: the console, told through the log).
    caller: Option<PlayerId>,
    caller_name: String,
    check: Check,
    dc: i32,
    mode: Advantage,
    secret: bool,
    deadline: u64,
    /// Everyone asked, in order, with their names (for players who leave before rolling).
    targets: Vec<(PlayerId, String)>,
    /// None: left before rolling.
    results: BTreeMap<PlayerId, Option<Roll>>,
}

impl Call {
    fn done(&self) -> bool {
        self.results.len() >= self.targets.len()
    }

    /// "Dexterity Save DC 14".
    fn title(&self, host: &dyn ServerHost) -> String {
        let label = host
            .text_string(&self.check.label().to_text())
            .unwrap_or_else(|_| self.check.label().key_or_text().to_owned());
        format!("{label} DC {}", self.dc)
    }

    /// Players whose roll passed (`pass`), failed (`fail`) or any (`all`).
    pub fn players_of(&self, which: &str) -> Vec<PlayerId> {
        self.results
            .iter()
            .filter_map(|(u, r)| r.as_ref().map(|r| (*u, r.succeeded())))
            .filter(|(_, passed)| which == "all" || (which == "pass") == *passed)
            .map(|(u, _)| u)
            .collect()
    }
}

#[derive(Default)]
struct Calls {
    /// Pending prompts, by player: a player has at most one (the call's number).
    pending: HashMap<PlayerId, i32>,
    calls: BTreeMap<i32, Call>,
    last: Option<i32>,
    counter: i32,
    now: u64,
}

static CALLS: Mutex<Option<Calls>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Calls) -> R) -> R {
    let mut guard = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Calls::default))
}

pub fn register(commands: &mut Vec<Command>) {
    for mode in ["", " adv", " dis"] {
        for secret in ["", " secret"] {
            for auto in ["", " auto"] {
                // Granted non-ops may use it, so the level is checked when it runs.
                commands.push(Command::new(&format!(
                    "dm roll <targets:players> <check:word> <dc:integer>{mode}{secret}{auto}"
                )));
            }
        }
    }
    for which in ["pass", "fail", "all"] {
        commands.push(Command::op(&format!("dm apply {which} <command:text>"), 2));
    }
    commands.push(Command::new(ANSWER_ROOT));
}

fn tell_caller(host: &mut dyn ServerHost, call: &Call, line: Text) {
    match call.caller {
        Some(dm) if host.player(dm).is_some() => qh::tell(host, dm, line),
        _ => log::info!("[DmRolls] {}", host.text_string(&line).unwrap_or_default()),
    }
}

/// `/dm roll` and `/dm apply`; `words` are the literals after `dm`. True when handled.
pub fn run(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
    words: &[&str],
) -> bool {
    match words.first() {
        Some(&"roll") => start_command(host, source, command, &words[1..]),
        Some(&"apply") => apply(host, command, words.get(1).copied().unwrap_or("all")),
        _ => return false,
    }
    true
}

/// `/dmroll`: the player rolls their pending call now.
pub fn run_answer(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> bool {
    if !qh::literals_are(command, &[ANSWER_ROOT]) {
        return false;
    }
    if let Some(player) = qh::source_player(source) {
        let call = with(|c| c.pending.remove(&player.uuid()));
        match call {
            Some(n) => resolve(host, player, n, false),
            None => qh::feedback_error(host, lit("No roll called for you")),
        }
    }
    true
}

fn start_command(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
    rest: &[&str],
) {
    let selected: Vec<PlayerRef> = qh::arg_players(command, "targets");
    let check_text = qh::arg_string(command, "check").unwrap_or_default();
    let Some(check) = Check::parse(&check_text) else {
        qh::feedback_error(
            host,
            lit(format!(
                "Unknown check {check_text} (an ability, a skill or flat)"
            )),
        );
        return;
    };
    let dc = qh::arg_int(command, "dc").unwrap_or(10).clamp(1, 40);
    let (mode, secret, auto) = options(rest);
    // The DM isn't rolling with the table (unless they're the only one picked, e.g. @s for a test).
    let one = selected.len() == 1;
    let players: Vec<PlayerRef> = selected
        .into_iter()
        .filter(|p| one || !super::is_dm(host, p.uuid()))
        .collect();
    if players.is_empty() {
        qh::feedback_error(
            host,
            lit("No players to roll (players in DM mode are skipped unless named alone)"),
        );
        return;
    }
    let caller = qh::source_player(source);
    let caller_name = caller.map_or_else(|| "Server".to_owned(), |p| qh::name(host, p.uuid()));
    let targets: Vec<(PlayerId, String)> = players
        .iter()
        .map(|p| (p.uuid(), qh::name(host, p.uuid())))
        .collect();
    let number = with(|c| {
        c.counter += 1;
        let call = Call {
            number: c.counter,
            caller: caller.map(|p| p.uuid()),
            caller_name,
            check,
            dc,
            mode,
            secret,
            deadline: c.now + TIMEOUT_TICKS,
            targets: targets.clone(),
            results: BTreeMap::new(),
        };
        c.calls.insert(call.number, call);
        c.last = Some(c.counter);
        c.counter
    });
    let title = with(|c| c.calls.get(&number).cloned())
        .map(|c| c.title(host))
        .unwrap_or_default();
    let names: Vec<&str> = targets.iter().map(|(_, n)| n.as_str()).collect();
    log::info!(
        "[DmRolls] call #{number} {title} for {}{}{}{}",
        names.join(", "),
        match mode {
            Advantage::Normal => "",
            Advantage::Advantage => " ADVANTAGE",
            Advantage::Disadvantage => " DISADVANTAGE",
        },
        if secret { " secret" } else { "" },
        if auto { " auto" } else { "" }
    );
    for player in &players {
        let earlier = with(|c| c.pending.remove(&player.uuid()));
        if let Some(earlier) = earlier {
            resolve(host, *player, earlier, true);
        }
        if auto {
            resolve(host, *player, number, false);
        } else {
            with(|c| c.pending.insert(player.uuid(), number));
            prompt(host, *player, number);
        }
    }
    if !auto {
        let mode_text = match mode {
            Advantage::Normal => "",
            Advantage::Advantage => " with advantage",
            Advantage::Disadvantage => " with disadvantage",
        };
        let count = players.len();
        qh::feedback(
            host,
            lit(format!(
                "Roll call #{number}: {title}{mode_text}{} for {count} {}, {} s to roll",
                if secret { " (secret)" } else { "" },
                if count == 1 { "player" } else { "players" },
                TIMEOUT_TICKS / 20
            ))
            .color(Color::Gold),
        );
    }
}

/// The prompt card: "<DM> calls for: <check> (DC n)", the advantage line and a [Roll] button.
fn prompt(host: &mut dyn ServerHost, player: PlayerRef, number: i32) {
    let Some(call) = with(|c| c.calls.get(&number).cloned()) else {
        return;
    };
    let caller = lit(call.caller_name.clone());
    let label = call.check.label().to_text();
    let line = if call.secret {
        tr("dm.dndclasses.roll.prompt_secret", vec![caller, label])
    } else {
        tr(
            "dm.dndclasses.roll.prompt",
            vec![caller, label, lit(call.dc.to_string())],
        )
    };
    qh::tell(host, player.uuid(), line.color(Color::Gold));
    match call.mode {
        Advantage::Advantage => qh::tell(
            host,
            player.uuid(),
            tr("dm.dndclasses.roll.prompt_advantage", vec![]).color(Color::Green),
        ),
        Advantage::Disadvantage => qh::tell(
            host,
            player.uuid(),
            tr("dm.dndclasses.roll.prompt_disadvantage", vec![]).color(Color::Red),
        ),
        Advantage::Normal => {}
    }
    let button = tr(
        "dm.dndclasses.roll.prompt_key",
        vec![lit("/".to_owned() + ANSWER_ROOT)],
    )
    .color(Color::Aqua)
    .on_click_run(format!("/{ANSWER_ROOT}"))
    .hover(lit(format!(
        "Roll now; after {} s the DM's roll is made for you",
        TIMEOUT_TICKS / 20
    )));
    qh::tell(host, player.uuid(), button);
    qh::sound(host, player.uuid(), "dndclasses:dice.roll", 0.7, 1.0);
}

/// Rolls for one player of a call, shows it to them and reports it to the DM.
fn resolve(host: &mut dyn ServerHost, player: PlayerRef, number: i32, timed_out: bool) {
    let Some(call) = with(|c| c.calls.get(&number).cloned()) else {
        return;
    };
    if call.results.contains_key(&player.uuid()) {
        return;
    }
    let detail = Label::tr_args(
        if timed_out {
            "dm.dndclasses.roll.timed_out"
        } else {
            "dm.dndclasses.roll.called"
        },
        vec![Label::literal(call.caller_name.clone())],
    );
    let roll = match call.check {
        Check::Save(ability) => {
            let source = call.caller.and_then(|u| host.player(u)).map(|p| p.entity());
            let b = saves::of(Creature::player(player), ability, call.dc)
                .source(source)
                .tags(&["dm"])
                .mode(call.mode)
                .main_panel()
                .on_success(detail.clone())
                .on_failure(detail);
            (if call.secret { b.secret() } else { b }).roll(host).roll
        }
        check => {
            let b = match check {
                Check::Skill(s) => checks::skill(host, player, s, call.dc, &["dm"]),
                _ => checks::flat(player, call.dc),
            }
            .mode(call.mode)
            .display(Display::Main);
            let roll = (if call.secret { b.secret() } else { b }).roll(host);
            hud::show(host, player, &roll, detail);
            roll
        }
    };
    let name = qh::name(host, player.uuid());
    let mut line = lit(format!("#{number} "))
        .color(Color::DarkGray)
        .append(lit(format!("{name} ")).color(Color::White))
        .append(entry(&roll));
    if timed_out {
        line = line.append(lit(" (timed out)").color(Color::Gray));
    }
    tell_caller(host, &call, line);
    let finished = with(|c| {
        let call = c.calls.get_mut(&number)?;
        call.results.insert(player.uuid(), Some(roll));
        call.done().then(|| call.clone())
    });
    if let Some(call) = finished {
        summary(host, &call);
    }
}

/// A target left before rolling: counted as no result.
fn absent(host: &mut dyn ServerHost, uuid: PlayerId, number: i32) {
    let finished = with(|c| {
        let call = c.calls.get_mut(&number)?;
        call.results.insert(uuid, None);
        Some((call.clone(), call.done()))
    });
    let Some((call, done)) = finished else { return };
    let name = call
        .targets
        .iter()
        .find(|(u, _)| *u == uuid)
        .map(|(_, n)| n.clone())
        .unwrap_or_default();
    tell_caller(
        host,
        &call,
        lit(format!("#{number} {name} left, no roll")).color(Color::Gray),
    );
    if done {
        summary(host, &call);
    }
}

/// "19 (nat 16 +3) PASS", "21 (nat 18 adv, 7 dropped, +3) PASS", or "... NAT 20" / "... NAT 1".
pub fn entry_text(roll: &Roll) -> (String, &'static str, bool) {
    let mut dice = format!("nat {}", roll.natural);
    if roll.natural2 > 0 {
        dice.push_str(&format!(
            "{}{} dropped,",
            if roll.mode == Advantage::Advantage {
                " adv, "
            } else {
                " dis, "
            },
            roll.natural2
        ));
    }
    dice.push_str(&format!(" {:+}", roll.modifier));
    let word = match roll.outcome {
        crate::d20::dice::Outcome::Critical => "NAT 20",
        crate::d20::dice::Outcome::Fumble => "NAT 1",
        crate::d20::dice::Outcome::Success => "PASS",
        crate::d20::dice::Outcome::Failure => "FAIL",
    };
    (
        format!("{} ({dice}) ", roll.total()),
        word,
        roll.succeeded(),
    )
}

fn entry(roll: &Roll) -> Text {
    let (text, word, passed) = entry_text(roll);
    lit(text)
        .color(Color::Gray)
        .append(lit(word).color(if passed { Color::Green } else { Color::Red }))
}

fn summary(host: &mut dyn ServerHost, call: &Call) {
    let mut line = lit(format!("{}: ", call.title(host))).color(Color::Gold);
    let (mut failed, mut rolled) = (0, 0);
    for (i, (uuid, name)) in call.targets.iter().enumerate() {
        if i > 0 {
            line = line.append(lit(" · ").color(Color::DarkGray));
        }
        line = line.append(lit(format!("{name} ")).color(Color::White));
        match call.results.get(uuid).cloned().flatten() {
            None => line = line.append(lit("absent").color(Color::Gray)),
            Some(roll) => {
                rolled += 1;
                if !roll.succeeded() {
                    failed += 1;
                }
                line = line.append(entry(&roll));
            }
        }
    }
    line = line
        .append(lit(format!(" · {failed} of {rolled} failed ")).color(Color::Gold))
        .append(button("Passed", "pass", Color::Green))
        .append(lit(" "))
        .append(button("Failed", "fail", Color::Red));
    tell_caller(host, call, line);
    log::info!(
        "[DmRolls] call #{} done: {failed} of {rolled} failed",
        call.number
    );
    with(|c| {
        // Only the last call is kept (for /dm apply).
        if c.last != Some(call.number) {
            c.calls.remove(&call.number);
        }
    });
}

fn button(label: &str, which: &str, color: Color) -> Text {
    let command = format!("/dm apply {which} ");
    let who = if which == "pass" { "passed" } else { "failed" };
    lit(format!("[{label}]"))
        .color(color)
        .on_click_suggest(command.clone())
        .hover(lit(format!(
            "{command}<command>: run a command as each player who {who}"
        )))
}

/// `/dm apply pass|fail|all <command>`: runs the command as each player of the last call.
fn apply(host: &mut dyn ServerHost, command: &CommandInvocation, which: &str) {
    let Some(call) = with(|c| c.last.and_then(|n| c.calls.get(&n).cloned())) else {
        qh::feedback_error(host, lit("No roll call yet"));
        return;
    };
    let text = qh::arg_string(command, "command").unwrap_or_default();
    let text = text.trim_start_matches('/');
    let mut names = Vec::new();
    for uuid in call.players_of(which) {
        if host.player(uuid).is_none() {
            continue;
        }
        // Like "execute as <player> at <player> run <command>".
        // TODO(horizon-api): mod commands can't run another command with the caller's permission level; it runs
        // with the server's.
        host.commands().run_command(&format!(
            "execute as {} at @s run {text}",
            crate::quest::util::uuid_string(uuid)
        ));
        names.push(qh::name(host, uuid));
    }
    let list = if names.is_empty() {
        String::new()
    } else {
        format!(": {}", names.join(", "))
    };
    qh::feedback(
        host,
        lit(format!(
            "Applied to {} ({which}, call #{}){list}",
            names.len(),
            call.number
        ))
        .color(Color::Gold),
    );
}

/// Every server tick: rolls for players whose 20 s ran out.
pub fn tick(host: &mut dyn ServerHost, tick: u64) {
    let due: Vec<(PlayerId, i32)> = with(|c| {
        c.now = tick;
        if c.pending.is_empty() {
            return Vec::new();
        }
        let due: Vec<(PlayerId, i32)> = c
            .pending
            .iter()
            .filter(|(_, n)| c.calls.get(n).is_none_or(|call| tick >= call.deadline))
            .map(|(u, n)| (*u, *n))
            .collect();
        for (u, _) in &due {
            c.pending.remove(u);
        }
        due
    });
    for (uuid, number) in due {
        match host.player(uuid) {
            Some(p) => resolve(host, p, number, true),
            None => absent(host, uuid, number),
        }
    }
}

pub fn server_stopped() {
    *CALLS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_parse() {
        assert_eq!(Check::parse("flat"), Some(Check::Flat));
        assert!(matches!(Check::parse("DEX"), Some(Check::Save(_))));
        assert!(matches!(Check::parse("stealth"), Some(Check::Skill(_))));
        assert_eq!(Check::parse("juggling"), None);
    }

    #[test]
    fn options_parse() {
        assert_eq!(options(&[]), (Advantage::Normal, false, false));
        assert_eq!(
            options(&["adv", "secret", "auto"]),
            (Advantage::Advantage, true, true)
        );
        assert_eq!(options(&["dis"]), (Advantage::Disadvantage, false, false));
    }

    #[test]
    fn usages_cover_every_option() {
        let mut out = Vec::new();
        register(&mut out);
        assert_eq!(out.len(), 12 + 3 + 1);
    }
}
