//! DM-called checks and saves (Java `DmRolls`), run from `/dm`:
//! - `/dm check <players> <skill> <dc> [adv|dis] [silent]`: a skill check on the main d20 panel
//! - `/dm save <targets> <ability> <dc> [adv|dis] [silent]`: a saving throw on the save lane (mobs roll silently)
//!
//! Each roll is reported to the caller and logged as a `[D20]` line; `silent` shows the targets nothing.

use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, CommandSource, EntityRef, PlayerRef,
    ServerHost, Text,
};

use super::dice::{Advantage, Display, Roll};
use super::label::Label;
use super::scores::{self, Skill};
use super::{Creature, checks, hud, saves};

/// The usages, for `dm::command::register` (granted non-ops may use them: the level is checked when they run).
pub fn usages() -> Vec<String> {
    let mut out = Vec::new();
    for (root, targets, what) in [
        ("check", "players", "skill"),
        ("save", "entities", "ability"),
    ] {
        for tail in ["", " silent", " adv", " adv silent", " dis", " dis silent"] {
            out.push(format!(
                "dm {root} <targets:{targets}> <{what}:word> <dc:integer>{tail}"
            ));
        }
    }
    out
}

pub fn register(commands: &mut Vec<Command>) {
    for usage in usages() {
        commands.push(Command::new(&usage));
    }
}

/// The advantage and silence named by the words after the DC.
pub fn options(words: &[&str]) -> (Advantage, bool) {
    let mode = if words.contains(&"adv") {
        Advantage::Advantage
    } else if words.contains(&"dis") {
        Advantage::Disadvantage
    } else {
        Advantage::Normal
    };
    (mode, words.contains(&"silent"))
}

fn say(host: &mut dyn ServerHost, line: Text) {
    let _ = host.commands().feedback(line);
}

fn source_name(host: &mut dyn ServerHost, source: &CommandSource) -> String {
    match source {
        CommandSource::Player { player, .. } => Creature::player(*player).name(host),
        _ => "Server".into(),
    }
}

fn arg_word(cmd: &CommandInvocation, name: &str) -> String {
    match cmd.argument(name) {
        Some(CommandArgumentValue::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn arg_dc(cmd: &CommandInvocation) -> i32 {
    match cmd.argument("dc") {
        Some(CommandArgumentValue::Integer(n)) => (*n).clamp(1, 40),
        _ => 10,
    }
}

/// `/dm check` and `/dm save`. `words` are the literals after `dm`. True when handled.
pub fn run(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    words: &[&str],
) -> bool {
    match words.first() {
        Some(&"check") => check(host, source, cmd, &words[1..]),
        Some(&"save") => save(host, source, cmd, &words[1..]),
        _ => return false,
    }
    true
}

fn check(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    rest: &[&str],
) {
    let players: Vec<PlayerRef> = match cmd.argument("targets") {
        Some(CommandArgumentValue::Players(p)) => p.clone(),
        Some(CommandArgumentValue::Player(p)) => vec![*p],
        _ => Vec::new(),
    };
    let skill_text = arg_word(cmd, "skill");
    let Some(skill) = Skill::by_id(&skill_text) else {
        say(host, Text::literal(format!("Unknown skill {skill_text}")));
        return;
    };
    let dc = arg_dc(cmd);
    let (mode, silent) = options(rest);
    let caller = source_name(host, source);
    let mut rolls = Vec::new();
    for player in players {
        let roll = checks::skill(host, player, skill, dc, &["dm"])
            .mode(mode)
            .display(if silent {
                Display::Silent
            } else {
                Display::Main
            })
            .roll(host);
        hud::show(
            host,
            player,
            &roll,
            Label::tr_args(
                "dm.dndclasses.roll.called",
                vec![Label::literal(caller.clone())],
            ),
        );
        report(host, player.entity(), &roll);
        rolls.push(roll);
    }
    result(host, &rolls, Label::tr(skill.translation_key()), dc);
}

fn save(host: &mut dyn ServerHost, source: &CommandSource, cmd: &CommandInvocation, rest: &[&str]) {
    let targets: Vec<EntityRef> = match cmd.argument("targets") {
        Some(CommandArgumentValue::Entities(e)) => e.clone(),
        Some(CommandArgumentValue::Entity(e)) => vec![*e],
        _ => Vec::new(),
    };
    let ability_text = arg_word(cmd, "ability");
    let Some(ability) = scores::ability_by_id(&ability_text) else {
        say(
            host,
            Text::literal(format!(
                "Unknown ability {ability_text} (STR, DEX, CON, INT, WIS or CHA)"
            )),
        );
        return;
    };
    let dc = arg_dc(cmd);
    let (mode, silent) = options(rest);
    let source_entity = match source {
        CommandSource::Player { player, .. } => Some(player.entity()),
        CommandSource::CommandBlockMinecart { entity, .. } => Some(*entity),
        _ => None,
    };
    let mut rolls = Vec::new();
    for entity in targets {
        if host.living(entity).is_none() {
            continue;
        }
        let creature = Creature::of(host, entity);
        let b = saves::of(creature, ability, dc)
            .source(source_entity)
            .tags(&["dm"])
            .mode(mode);
        let result = if silent { b.silent() } else { b }.roll(host);
        report(host, entity, &result.roll);
        rolls.push(result.roll);
    }
    result(
        host,
        &rolls,
        Label::tr(scores::save_translation_key(ability)),
        dc,
    );
}

fn report(host: &mut dyn ServerHost, who: EntityRef, roll: &Roll) {
    let name = Creature::of(host, who).name(host);
    let label = host
        .text_string(&roll.label.to_text())
        .unwrap_or_else(|_| roll.label.key_or_text().to_string());
    say(
        host,
        Text::literal(format!("{name}: {label} {}", report_tail(roll))),
    );
}

/// "17 (4 adv) +3 = 20 vs DC 15 -> SUCCESS".
pub fn report_tail(roll: &Roll) -> String {
    let mut line = roll.natural.to_string();
    if roll.natural2 > 0 {
        line.push_str(&format!(
            " ({}{})",
            roll.natural2,
            if roll.mode == Advantage::Advantage {
                " adv"
            } else {
                " dis"
            }
        ));
    }
    line.push_str(&format!(
        " {:+} = {} vs DC {} -> {}",
        roll.modifier,
        roll.total(),
        roll.dc,
        roll.outcome.id().to_ascii_uppercase()
    ));
    line
}

/// Reports a roll nobody succeeded at as a failure.
// TODO(horizon-api): mod commands have no result value or failure, so `execute store` can't read the total or
// the number of successes as the Java's could.
fn result(host: &mut dyn ServerHost, rolls: &[Roll], what: Label, dc: i32) {
    if !rolls.is_empty() && !rolls.iter().any(Roll::succeeded) {
        say(
            host,
            Text::literal("Failed: ")
                .append(what.to_text())
                .append(Text::literal(format!(" vs DC {dc}"))),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_parse() {
        assert_eq!(options(&[]), (Advantage::Normal, false));
        assert_eq!(options(&["adv", "silent"]), (Advantage::Advantage, true));
        assert_eq!(options(&["dis"]), (Advantage::Disadvantage, false));
    }

    #[test]
    fn usages_cover_every_option() {
        assert_eq!(usages().len(), 12);
        assert!(usages().contains(
            &"dm save <targets:entities> <ability:word> <dc:integer> dis silent".to_string()
        ));
    }
}
