//! A small command router every package shares, and the class/race admin commands (Java
//! `Commands/DndClassCommand`, `Commands/DndRaceCommand`).
//!
//! A package adds its usages with [`add`] from its `register` function (called from
//! `Hooks::register`); `lib.rs` hands `register_commands` and `run_mod_command` to this router,
//! which calls the handler whose literal path matches. `/dndclass` is shared: the rest, downed,
//! d20 and feat subcommands register their own `dndclass <sub> ...` usages here.

use std::sync::RwLock;

use mod_api::{
    ChoiceArgument, Command, CommandArgumentValue, CommandInvocation, CommandSource, Flow,
    PlayerRef, Registrar, RunModCommandEvent, ServerHost, Text,
};

use crate::core::{DndClass, DndRace, mana};

use super::class_info::{self, DragonAncestry};
use super::{lifecycle, progression, util};

/// Runs one parsed command. Report results with `host.commands().feedback`.
pub type Handler = fn(&mut dyn ServerHost, &CommandSource, &CommandInvocation);

struct Route {
    usage: String,
    level: u8,
    /// Every literal word of the usage, in order (the parser records literals after arguments
    /// too), to match `CommandInvocation::literals`.
    literals: Vec<String>,
    handler: Handler,
}

static ROUTES: RwLock<Vec<Route>> = RwLock::new(Vec::new());

/// Adds a usage (`"dndclass mana <player:player> <pips:integer>"`) for operators of `level`
/// (0: everyone) and its handler. Usages sharing a literal path share a handler: the first added
/// wins, so give each path one handler.
pub fn add(usage: &str, level: u8, handler: Handler) {
    let literals = usage
        .split_whitespace()
        .filter(|w| !w.starts_with('<') && !w.starts_with('['))
        .map(str::to_owned)
        .collect();
    ROUTES
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(Route {
            usage: usage.to_owned(),
            level,
            literals,
            handler,
        });
}

/// `Hooks::register_commands`.
pub fn register_commands(commands: &mut Vec<Command>) {
    for route in ROUTES.read().unwrap_or_else(|e| e.into_inner()).iter() {
        commands.push(if route.level == 0 {
            Command::new(&route.usage)
        } else {
            Command::op(&route.usage, route.level)
        });
    }
}

/// `Hooks::run_mod_command`.
pub fn run(host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
    let handler = ROUTES
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|r| r.literals == event.command.literals)
        .map(|r| r.handler);
    match handler {
        Some(h) => {
            h(host, event.source, event.command);
            Flow::Cancel
        }
        None => Flow::Continue,
    }
}

// ---- Helpers for handlers ----

/// Success feedback to the command's source.
pub fn feedback(host: &mut dyn ServerHost, line: impl Into<String>) {
    let _ = host.commands().feedback(Text::literal(line));
}

/// Failure feedback, in red (Brigadier's `sendError`).
pub fn error(host: &mut dyn ServerHost, line: impl Into<String>) {
    let _ = host.commands().feedback(util::colored(line, "red"));
}

pub fn player_arg(command: &CommandInvocation, name: &str) -> Option<PlayerRef> {
    match command.argument(name) {
        Some(CommandArgumentValue::Player(p)) => Some(*p),
        _ => None,
    }
}

pub fn string_arg(command: &CommandInvocation, name: &str) -> Option<String> {
    match command.argument(name) {
        Some(CommandArgumentValue::String(s)) => Some(s.clone()),
        Some(CommandArgumentValue::Custom { value, .. }) => Some(value.clone()),
        Some(CommandArgumentValue::Id(id)) => Some(id.to_string()),
        _ => None,
    }
}

pub fn int_arg(command: &CommandInvocation, name: &str) -> Option<i32> {
    match command.argument(name) {
        Some(CommandArgumentValue::Integer(n)) => Some(*n),
        _ => None,
    }
}

// ---- Registration ----

pub fn register(r: &mut dyn Registrar) {
    let classes: Vec<&str> = DndClass::ALL.iter().map(|c| c.id()).collect();
    let races: Vec<&str> = DndRace::ALL.iter().map(|c| c.id()).collect();
    let ancestries: Vec<&str> = DragonAncestry::ALL[1..].iter().map(|a| a.id()).collect();
    r.register_command_argument("class", ChoiceArgument::new(classes));
    r.register_command_argument("race", ChoiceArgument::new(races));
    r.register_command_argument("ancestry", ChoiceArgument::new(ancestries));

    add("dndclass get <player:player>", 2, class_get);
    add(
        "dndclass set <player:player> <class:dndclasses:class>",
        2,
        class_set,
    );
    add("dndclass progress <player:player>", 2, |host, _, c| {
        progress_cmd(host, c)
    });
    add(
        "dndclass xp <player:player> add <amount:integer>",
        2,
        |host, _, c| xp(host, c, true),
    );
    add(
        "dndclass xp <player:player> set <amount:integer>",
        2,
        |host, _, c| xp(host, c, false),
    );
    add("dndclass resetprogress <player:player>", 2, reset_progress);
    add("dndclass mana <player:player> <pips:integer>", 2, set_mana);
    add(
        "dndclass unlock <player:player> <skill:word>",
        2,
        |h, _, c| skill_cmd(h, c, true),
    );
    add(
        "dndclass equip <player:player> <skill:word>",
        2,
        |h, _, c| skill_cmd(h, c, false),
    );
    add(
        "dndclass rank <player:player> <skill:word> <rank:integer>",
        2,
        rank_cmd,
    );
    add(
        "dndclass bestiary <player:player> learn <entity:resource:minecraft:entity_type>",
        2,
        |h, _, c| bestiary_cmd(h, c, false),
    );
    add(
        "dndclass bestiary <player:player> unlock <entity:resource:minecraft:entity_type>",
        2,
        |h, _, c| bestiary_cmd(h, c, true),
    );
    add(
        "dndclass subclass <player:player> <subclass:word>",
        2,
        subclass_cmd,
    );
    add("dndclass down <player:player>", 2, down_cmd);
    add("dndclass stabilise <player:player>", 2, stabilise_cmd);

    progression::feat_command::register(r);

    add("dndrace get <player:player>", 2, race_get);
    add(
        "dndrace set <player:player> <race:dndclasses:race> [ancestry:dndclasses:ancestry]",
        2,
        race_set,
    );
    add("dndrace list", 2, race_list);
}

// ---- /dndclass ----

fn class_get(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let class = lifecycle::class_of(host, player.uuid());
    let who = util::name(host, player);
    feedback(host, format!("{who} is {}", progression::name(class)));
}

fn class_set(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let name = string_arg(c, "class").unwrap_or_default();
    let Some(class) = DndClass::by_id(&name).or_else(|| {
        DndClass::ALL
            .iter()
            .copied()
            .find(|k| progression::name(*k).eq_ignore_ascii_case(&name))
    }) else {
        error(host, format!("Unknown class: {name}"));
        return;
    };
    lifecycle::change_class(host, player, class, true);
    let who = util::name(host, player);
    feedback(
        host,
        format!("Set {who}'s class to {}", progression::name(class)),
    );
}

/// Prints a player's progress in their current class (Java `DndClassCommand.progress`).
pub fn progress_cmd(host: &mut dyn ServerHost, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let p = progression::current(host, player.uuid());
    let who = util::name(host, player);
    let active = p.active_node().map_or_else(|| "-".to_owned(), |n| n.id);
    let mut line = format!(
        "{who} {}: level {}, {} xp, {} points, subclass {}, unlocked {:?}, active {active}, passives {:?}, ranks {:?}",
        progression::name(p.class),
        p.level(),
        p.xp,
        p.points(),
        if p.subclass.is_empty() {
            "-"
        } else {
            &p.subclass
        },
        p.unlocked,
        p.passives,
        p.ranks
    );
    if p.uses_bestiary() {
        line.push_str(&format!(
            ", learned {:?}, bestiary {:?}",
            p.learned, p.bestiary
        ));
    }
    feedback(host, line);
}

fn xp(host: &mut dyn ServerHost, c: &CommandInvocation, add: bool) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let amount = int_arg(c, "amount").unwrap_or(0);
    if add {
        if amount < 1 {
            error(host, "Amount must be at least 1");
            return;
        }
        progression::add_xp(host, player, amount);
    } else {
        if amount < 0 {
            error(host, "Amount must be at least 0");
            return;
        }
        let class = lifecycle::class_of(host, player.uuid());
        progression::set_xp(host, player.uuid(), class, amount);
    }
    progress_cmd(host, c);
}

fn reset_progress(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let class = lifecycle::class_of(host, player.uuid());
    progression::reset(host, player.uuid(), class);
    let who = util::name(host, player);
    feedback(
        host,
        format!("Reset {who}'s {} progress", progression::name(class)),
    );
}

/// Refills (or drains) a player's mana pips, for testing actives.
fn skill_cmd(host: &mut dyn ServerHost, c: &CommandInvocation, unlock: bool) {
    let (Some(player), Some(skill)) = (player_arg(c, "player"), string_arg(c, "skill")) else {
        return;
    };
    let done = if unlock {
        progression::actions::unlock(host, player, &skill, true)
    } else {
        progression::actions::equip(host, player, &skill, true)
    };
    if !done {
        error(
            host,
            format!(
                "Couldn't {} {skill}",
                if unlock { "unlock" } else { "equip" }
            ),
        );
        return;
    }
    progress_cmd(host, c);
}

fn rank_cmd(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let (Some(player), Some(skill)) = (player_arg(c, "player"), string_arg(c, "skill")) else {
        return;
    };
    let rank = int_arg(c, "rank").unwrap_or(1);
    if !progression::actions::set_rank(host, player, &skill, rank) {
        let max = progression::tree::node(&skill)
            .map(|n| format!(" (it must be unlocked; max rank {})", n.max_rank()));
        error(
            host,
            format!(
                "Couldn't set {skill} to rank {rank}{}",
                max.unwrap_or_default()
            ),
        );
        return;
    }
    progress_cmd(host, c);
}

fn bestiary_cmd(host: &mut dyn ServerHost, c: &CommandInvocation, unlock: bool) {
    let (Some(player), Some(entity)) = (player_arg(c, "player"), string_arg(c, "entity")) else {
        return;
    };
    let done = if unlock {
        progression::actions::unlock_bestiary(host, player, &entity, true)
    } else {
        progression::actions::learn(host, player, &entity)
    };
    if !done {
        let literal = if unlock { "unlock" } else { "learn" };
        error(
            host,
            format!("Couldn't {literal} {entity} (already done, or the class has no bestiary)"),
        );
        return;
    }
    progress_cmd(host, c);
}

fn subclass_cmd(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let (Some(player), Some(id)) = (player_arg(c, "player"), string_arg(c, "subclass")) else {
        return;
    };
    let who = util::name(host, player);
    if id == "none" {
        match progression::actions::clear_subclass(host, player) {
            None => error(host, format!("{who} has no subclass")),
            Some(refunded) => {
                feedback(
                    host,
                    format!(
                        "Cleared {who}'s subclass, {refunded} point{} refunded",
                        if refunded == 1 { "" } else { "s" }
                    ),
                );
                progress_cmd(host, c);
            }
        }
        return;
    }
    if !progression::actions::choose_subclass(host, player, &id, true) {
        let class = progression::class_of(host, player.uuid());
        let ids: Vec<String> = progression::tree::subclasses(class)
            .into_iter()
            .map(|s| s.id)
            .collect();
        error(
            host,
            format!(
                "Couldn't set subclass {id} (it must be one of {ids:?}, and not the current one)"
            ),
        );
        return;
    }
    progress_cmd(host, c);
}

fn down_cmd(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let alive = util::living(host, player)
        .and_then(|l| l.alive(host))
        .unwrap_or(false);
    if super::downed::is_downed_now(player.uuid()) || !alive {
        let who = util::name(host, player);
        error(host, format!("{who} is already Downed or dead"));
        return;
    }
    super::downed::down(host, player, "minecraft:generic", None);
    feedback_downed(host, player);
}

fn stabilise_cmd(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    if !super::downed::is_downed_now(player.uuid()) {
        let who = util::name(host, player);
        error(host, format!("{who} isn't Downed"));
        return;
    }
    super::downed::stabilise(host, player);
    feedback_downed(host, player);
}

fn feedback_downed(host: &mut dyn ServerHost, player: PlayerRef) {
    let who = util::name(host, player);
    let Some(t) = super::downed::tally(player.uuid()) else {
        return;
    };
    let line = if super::downed::is_stable(host, player.uuid()) {
        format!("{who}: Downed, stable, standing up in {} s", t[2])
    } else {
        format!(
            "{who}: Downed, {} passes, {} fails, next save in {} s",
            t[0], t[1], t[2]
        )
    };
    feedback(host, line);
}

fn set_mana(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let pips = int_arg(c, "pips").unwrap_or(0);
    if !(0..=mana::MANA_ICONS).contains(&pips) {
        error(
            host,
            format!("Mana must be between 0 and {}", mana::MANA_ICONS),
        );
        return;
    }
    mana::set(host, player.uuid(), pips);
    let who = util::name(host, player);
    feedback(host, format!("Set {who}'s mana to {pips}"));
}

// ---- /dndrace ----

fn describe_race(host: &mut dyn ServerHost, player: PlayerRef) -> String {
    let race = lifecycle::race_of(host, player.uuid());
    let ancestry = lifecycle::ancestry_of(host, player.uuid());
    if ancestry == DragonAncestry::None {
        race.id().to_owned()
    } else {
        format!("{} {}", race.id(), ancestry.id())
    }
}

fn race_get(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let off = if lifecycle::races_enabled(host, player) {
        ""
    } else {
        " (dnd_races is off, so it has no effect)"
    };
    let who = util::name(host, player);
    let race = describe_race(host, player);
    feedback(host, format!("{who} is {race}{off}"));
}

fn race_set(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let race_name = string_arg(c, "race").unwrap_or_default();
    let Some(race) = DndRace::by_id(&race_name) else {
        error(host, format!("Unknown race: {race_name}"));
        return;
    };
    let mut ancestry = DragonAncestry::None;
    if let Some(name) = string_arg(c, "ancestry") {
        match DragonAncestry::by_id(&name).filter(|a| *a != DragonAncestry::None) {
            Some(a) => ancestry = a,
            None => {
                error(
                    host,
                    format!("Unknown ancestry: {name} (ember, frost or storm)"),
                );
                return;
            }
        }
    }
    if race.has_ancestry() && ancestry == DragonAncestry::None {
        error(host, "Dragonborn need an ancestry: ember, frost or storm");
        return;
    }
    lifecycle::change_race(host, player, race, ancestry, true);
    let who = util::name(host, player);
    let now = describe_race(host, player);
    feedback(host, format!("Set {who}'s race to {now}"));
}

fn race_list(host: &mut dyn ServerHost, _: &CommandSource, _: &CommandInvocation) {
    for player in util::players(host) {
        let race = lifecycle::race_of(host, player.uuid());
        let ancestry = lifecycle::ancestry_of(host, player.uuid());
        let race = class_info::race(race).map_or_else(
            || "none".to_owned(),
            |i| class_info::race_display_name(i, ancestry),
        );
        let class = lifecycle::class_of(host, player.uuid());
        let who = util::name(host, player);
        feedback(host, format!("{who}: {race}, {}", class.id()));
    }
}
