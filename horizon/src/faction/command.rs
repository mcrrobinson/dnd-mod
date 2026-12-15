//! `/rep` (Java `RepCommand`):
//! `/rep` your standing with every faction; `/rep <player>` someone else's (op);
//! `/rep <player> <faction> set|add <n>` and `/rep <player> <faction> reset` (op).

use mod_api::{Command, CommandInvocation, CommandSource, Flow, PlayerRef, ServerHost, Text};

use super::model::{MAX, MIN, ReputationTier, ids};
use crate::quest::host as qh;
use crate::quest::util::{Color, TextExt, lit};

pub fn register(commands: &mut Vec<Command>) {
    commands.push(Command::new("rep"));
    commands.push(Command::op("rep <player:player>", 2));
    commands.push(Command::op(
        "rep <player:player> <faction:id> set <value:integer>",
        2,
    ));
    commands.push(Command::op(
        "rep <player:player> <faction:id> add <value:integer>",
        2,
    ));
    commands.push(Command::op("rep <player:player> <faction:id> reset", 2));
}

fn display_name(host: &dyn ServerHost, player: PlayerRef) -> Text {
    lit(player.name(host).unwrap_or_default())
}

fn line(host: &mut dyn ServerHost, player: PlayerRef, faction: &super::Faction) -> Text {
    let value = super::value(host, player.uuid(), faction);
    let tier = ReputationTier::of(value);
    let mut line = lit("  ")
        .append(faction.display_name())
        .append(lit(format!(" [{}]: {value} ", faction.id)))
        .append(lit("(").append(tier.display_name()).append(lit(")")));
    if super::ignored(host, player.uuid()) && tier != ReputationTier::Neutral {
        // A DM's standing is kept, but NPCs treat them as Neutral until /dm off.
        line = line.append(
            lit(" - DM mode: NPCs treat ")
                .append(display_name(host, player))
                .append(lit(" as Neutral"))
                .color(Color::Gold),
        );
    }
    line
}

pub fn run(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) -> Flow {
    if !qh::literals_are(command, &["rep"]) {
        return Flow::Continue;
    }
    let player = qh::arg_player(command, "player").or_else(|| qh::source_player(source));
    let Some(player) = player else {
        qh::feedback_error(host, lit("A player is required"));
        return Flow::Cancel;
    };
    let Some(faction_id) = qh::arg_string(command, "faction") else {
        show(host, player);
        return Flow::Cancel;
    };
    let Some(faction) = super::get(&faction_id) else {
        qh::feedback_error(host, lit(format!("Unknown faction {faction_id}")));
        return Flow::Cancel;
    };
    let uuid = player.uuid();
    match command.literals.get(1).map(String::as_str) {
        Some("reset") => {
            super::reset(host, uuid, &faction);
            if faction.id == ids::KOBOLDS {
                // KoboldTribute.forgetDragonSlayer: the tribes' "wyrm-killer" dread goes too.
                crate::entities::kobolds::forget_dragon_slayer(host, uuid);
            }
            let l = line(host, player, &faction);
            let msg = lit("Reset ")
                .append(display_name(host, player))
                .append(lit("'s "))
                .append(l);
            qh::feedback(host, msg);
        }
        Some(op @ ("set" | "add")) => {
            let value = qh::arg_int(command, "value").unwrap_or(0);
            let (lo, hi) = if op == "set" {
                (MIN, MAX)
            } else {
                (2 * MIN, 2 * MAX)
            };
            if !(lo..=hi).contains(&value) {
                qh::feedback_error(
                    host,
                    lit(format!(
                        "Value must be between {lo} and {hi}, found {value}"
                    )),
                );
                return Flow::Cancel;
            }
            let new = if op == "set" {
                value
            } else {
                super::value(host, uuid, &faction) + value
            };
            super::set(host, uuid, &faction, new);
            let l = line(host, player, &faction);
            let msg = lit("Set ")
                .append(display_name(host, player))
                .append(lit("'s "))
                .append(l);
            qh::feedback(host, msg);
        }
        _ => show(host, player),
    }
    Flow::Cancel
}

fn show(host: &mut dyn ServerHost, player: PlayerRef) {
    let factions = super::all();
    if factions.is_empty() {
        qh::feedback(host, lit("No factions loaded"));
        return;
    }
    let header = lit("Reputation of ")
        .append(display_name(host, player))
        .append(lit(":"));
    qh::feedback(host, header);
    for f in factions {
        let l = line(host, player, &f);
        qh::feedback(host, l);
    }
}
