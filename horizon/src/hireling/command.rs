//! `/hireling` (Java `HirelingCommand`): list, hire, pay, follow, wait and dismiss for everyone;
//! `/hireling admin ...` (op 2) for tests and server admins. Hirelings are named by first name, by UUID (the chat
//! cards' buttons) or `all`.

use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, CommandSource, EntityRef, Flow, PlayerRef,
    ServerHost,
};

use super::model::{self, Race, Role};
use super::{entity, roster, state};
use crate::quest::host as qh;
use crate::quest::util::{self, Color, TextExt, lit, tr};

pub fn register(commands: &mut Vec<Command>) {
    for usage in [
        "hireling list",
        "hireling hire <who:word>",
        "hireling pay <name:word> <days:integer>",
        "hireling follow <name:word>",
        "hireling wait <name:word>",
        "hireling dismiss <name:word>",
    ] {
        commands.push(Command::new(usage));
    }
    for usage in [
        "hireling admin spawn <owner:player> <role:word>",
        "hireling admin spawn <owner:player> <role:word> <race:word>",
        "hireling admin spawn <owner:player> <role:word> <race:word> <name:word>",
        "hireling admin loyalty <hireling:entity> <value:integer>",
        "hireling admin purse <hireling:entity> <nuggets:integer>",
        "hireling admin newday <owner:player>",
        "hireling admin roster <innkeeper:entity> reroll",
        "hireling admin knockout <hireling:entity>",
        "hireling admin list",
        "hireling admin list <owner:player>",
    ] {
        commands.push(Command::op(usage, 2));
    }
}

fn arg_entity(command: &CommandInvocation, name: &str) -> Option<EntityRef> {
    match command.argument(name)? {
        CommandArgumentValue::Entity(e) => Some(*e),
        CommandArgumentValue::Entities(list) => list.first().copied(),
        _ => None,
    }
}

fn say(host: &mut dyn ServerHost, s: impl Into<String>) {
    qh::feedback(host, lit(s.into()));
}

fn fail(host: &mut dyn ServerHost, s: impl Into<String>) {
    qh::feedback_error(host, lit(s.into()));
}

pub fn run(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) -> Flow {
    if !qh::literals_are(command, &["hireling"]) {
        return Flow::Continue;
    }
    let words: Vec<&str> = command
        .literals
        .iter()
        .skip(1)
        .map(String::as_str)
        .collect();
    if words.first() == Some(&"admin") {
        admin(host, command, &words[1..]);
        return Flow::Cancel;
    }
    let Some(player) = qh::source_player(source) else {
        fail(host, "Only a player can do that");
        return Flow::Cancel;
    };
    let name = qh::arg_string(command, "name").unwrap_or_default();
    match words.as_slice() {
        ["list"] => list(host, player),
        ["hire"] => hire(
            host,
            player,
            &qh::arg_string(command, "who").unwrap_or_default(),
        ),
        ["pay"] => {
            let days = qh::arg_int(command, "days")
                .unwrap_or(1)
                .clamp(1, model::MAX_PURSE_DAYS);
            for h in resolve(host, player, &name) {
                super::pay_days(host, player, h, days);
            }
        }
        ["follow"] | ["wait"] => {
            let waiting = words[0] == "wait";
            for h in resolve(host, player, &name) {
                entity::set_waiting(host, h, waiting);
                let first = entity::get(h.id())
                    .map(|s| s.first_name().to_owned())
                    .unwrap_or_default();
                let key = if waiting {
                    "hireling.dndclasses.waits"
                } else {
                    "hireling.dndclasses.follows"
                };
                qh::feedback(host, tr(key, vec![lit(first)]).color(Color::Yellow));
            }
        }
        ["dismiss"] => dismiss(host, player, &name),
        _ => return Flow::Continue,
    }
    Flow::Cancel
}

fn matches(name: &str, uuid: u128, full_name: &str) -> bool {
    name.eq_ignore_ascii_case("all")
        || util::uuid_string(uuid).eq_ignore_ascii_case(name)
        || model::first_name(full_name)
            .to_lowercase()
            .starts_with(&name.to_lowercase())
}

/// The player's loaded hirelings matching a first name, a UUID or `all`.
fn resolve(host: &mut dyn ServerHost, player: PlayerRef, name: &str) -> Vec<EntityRef> {
    let mut out = Vec::new();
    for h in super::hirelings_of(host, player.uuid()) {
        let (Some(uuid), Some(s)) = (h.uuid(host), entity::get(h.id())) else {
            continue;
        };
        if matches(name, uuid, &s.name) {
            out.push(h);
        }
    }
    if out.is_empty() {
        qh::tell(
            host,
            player.uuid(),
            tr("hireling.dndclasses.command.none", vec![lit(name)]).color(Color::Red),
        );
    }
    out
}

fn list(host: &mut dyn ServerHost, player: PlayerRef) {
    let records = super::records_of(player.uuid());
    if records.is_empty() {
        qh::feedback(
            host,
            tr("hireling.dndclasses.command.list_empty", vec![]).color(Color::Gray),
        );
        return;
    }
    qh::feedback(
        host,
        tr(
            "hireling.dndclasses.command.list_header",
            vec![
                lit(records.len().to_string()),
                lit(super::MAX_PER_PLAYER.to_string()),
            ],
        )
        .color(Color::Gold),
    );
    let here = player.entity().position(host);
    let level = player.entity().level(host);
    for record in records {
        let loaded =
            super::by_uuid(host, record.uuid).and_then(|e| entity::get(e.id()).map(|s| (e, s)));
        if let Some((e, s)) = loaded {
            let mode = if s.knocked_out {
                "knocked out"
            } else if s.waiting {
                "waiting"
            } else {
                "following"
            };
            let living = host.living(e);
            let hp = living.and_then(|l| l.health(host)).unwrap_or(0.0);
            let max = living
                .and_then(|l| l.max_health(host))
                .unwrap_or(s.role.health());
            let at = e.block_position(host).unwrap_or_default();
            let distance = match (e.position(host), here) {
                (Some(a), Some(b)) if e.level(host) == level => {
                    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
                }
                _ => -1.0,
            };
            let days = entity::days_paid(host, &s);
            qh::feedback(
                host,
                lit(format!(" - {}, ", s.name)).append(tr(s.role.title_key(), vec![])).append(lit(format!(
                    ": {}/{} HP, loyalty {}, purse {} ({days} days), {mode}, at {} {} {} ({distance:.0} blocks)",
                    hp.ceil() as i32,
                    max as i32,
                    s.loyalty,
                    s.purse,
                    at[0],
                    at[1],
                    at[2]
                ))),
            );
        } else {
            qh::feedback(
                host,
                lit(format!(
                    " - {}: not nearby ({}, last at {} {} {} in {})",
                    record.name,
                    if record.waiting {
                        "waiting"
                    } else {
                        "following"
                    },
                    record.pos[0],
                    record.pos[1],
                    record.pos[2],
                    record.dimension
                ))
                .color(Color::Gray),
            );
        }
    }
}

fn hire(host: &mut dyn ServerHost, player: PlayerRef, who: &str) {
    let candidate = if who.eq_ignore_ascii_case("nearest") {
        super::nearest_candidate(host, player)
    } else {
        util::parse_uuid(who).and_then(|u| super::by_uuid(host, u))
    };
    match candidate {
        Some(c) => {
            super::hire(host, player, c);
        }
        None => qh::feedback_error(host, tr("hireling.dndclasses.command.no_candidate", vec![])),
    }
}

fn dismiss(host: &mut dyn ServerHost, player: PlayerRef, name: &str) {
    let uuid = player.uuid();
    let mut count = 0;
    // Ones that aren't loaded are struck off the list: if they ever load again, they're discarded.
    for record in super::records_of(uuid) {
        if super::by_uuid(host, record.uuid).is_none() && matches(name, record.uuid, &record.name) {
            state::with_registry(|r| r.remove(uuid, record.uuid));
            qh::tell(
                host,
                uuid,
                tr(
                    "hireling.dndclasses.dismissed",
                    vec![lit(model::first_name(&record.name))],
                )
                .color(Color::Yellow),
            );
            count += 1;
        }
    }
    let hirelings = if count > 0 {
        super::hirelings_of(host, uuid)
    } else {
        resolve(host, player, name)
    };
    for h in hirelings {
        let (Some(u), Some(s)) = (h.uuid(host), entity::get(h.id())) else {
            continue;
        };
        if matches(name, u, &s.name) {
            entity::leave(host, h, false);
        }
    }
}

// ---- Admin ----

fn hireling_arg(host: &mut dyn ServerHost, command: &CommandInvocation) -> Option<EntityRef> {
    let e = arg_entity(command, "hireling").filter(|e| entity::get(e.id()).is_some());
    if e.is_none() {
        qh::feedback_error(host, tr("hireling.dndclasses.command.not_hireling", vec![]));
    }
    e
}

fn admin(host: &mut dyn ServerHost, command: &CommandInvocation, words: &[&str]) {
    match words {
        ["spawn"] => {
            let Some(owner) = qh::arg_player(command, "owner") else {
                return;
            };
            let Some(role) = qh::arg_string(command, "role").and_then(|r| Role::by_id(&r)) else {
                fail(
                    host,
                    "Unknown role. Use tank, healer, damage, support or utility.",
                );
                return;
            };
            let race = match qh::arg_string(command, "race") {
                None => Race::pick(util::random_int(Race::total_weight())),
                Some(r) => match Race::by_id(&r) {
                    Some(race) => race,
                    None => {
                        fail(
                            host,
                            "Unknown race. Use human, elf, half_orc, tiefling, dragonborn or gnome.",
                        );
                        return;
                    }
                },
            };
            let name = qh::arg_string(command, "name");
            match super::spawn_hired(host, owner, role, race, name.as_deref()) {
                Some(h) => {
                    let s = entity::get(h.id()).unwrap_or_default();
                    let who = qh::name(host, owner.uuid());
                    qh::feedback(
                        host,
                        lit("Spawned ").append(s.display_name()).append(lit(format!(
                            " for {who} ({}, purse {})",
                            race.id(),
                            s.purse
                        ))),
                    );
                }
                None => fail(host, "Couldn't spawn a hireling there"),
            }
        }
        ["loyalty"] => {
            let Some(h) = hireling_arg(host, command) else {
                return;
            };
            let value = qh::arg_int(command, "value").unwrap_or(50).clamp(0, 100);
            let now = entity::get(h.id()).map_or(0, |s| s.loyalty);
            entity::change_loyalty(host, h, value - now, "admin");
            let s = entity::get(h.id()).unwrap_or_default();
            say(host, format!("{} loyalty: {}", s.first_name(), s.loyalty));
        }
        ["purse"] => {
            let Some(h) = hireling_arg(host, command) else {
                return;
            };
            let nuggets = qh::arg_int(command, "nuggets")
                .unwrap_or(0)
                .clamp(0, 10_000);
            entity::edit(h.id(), |s| s.purse = nuggets);
            entity::refresh_record(host, h);
            let s = entity::get(h.id()).unwrap_or_default();
            say(host, format!("{} purse: {}", s.first_name(), s.purse));
        }
        ["newday"] => {
            let Some(owner) = qh::arg_player(command, "owner") else {
                return;
            };
            for h in super::hirelings_of(host, owner.uuid()) {
                entity::pay_day(host, h, owner.uuid());
                let s = entity::get(h.id()).unwrap_or_default();
                say(
                    host,
                    format!(
                        "{}: loyalty {}, purse {}, unpaid days {}{}",
                        s.first_name(),
                        s.loyalty,
                        s.purse,
                        s.unpaid_streak,
                        if s.is_hired() { "" } else { ", left" }
                    ),
                );
            }
        }
        ["roster", "reroll"] => {
            let Some(innkeeper) = arg_entity(command, "innkeeper")
                .filter(|e| e.kind(host).map(|k| k.id(host)).as_deref() == Some(roster::INNKEEPER))
            else {
                fail(host, "That isn't an innkeeper.");
                return;
            };
            let day = qh::day(host);
            for h in roster::reroll(host, innkeeper, day) {
                let s = entity::get(h.id()).unwrap_or_default();
                let at = h.block_position(host).unwrap_or_default();
                qh::feedback(
                    host,
                    lit("For hire: ")
                        .append(s.display_name())
                        .append(lit(format!(
                            " ({}) at {} {} {}",
                            s.race.id(),
                            at[0],
                            at[1],
                            at[2]
                        ))),
                );
            }
        }
        ["knockout"] => {
            let Some(h) = hireling_arg(host, command) else {
                return;
            };
            let s = entity::get(h.id()).unwrap_or_default();
            if !s.is_hired() {
                fail(host, format!("{} isn't hired.", s.first_name()));
                return;
            }
            entity::knock_out(host, h);
            say(host, format!("{} is knocked out.", s.first_name()));
        }
        ["list"] => {
            let only = qh::arg_player(command, "owner").map(|p| p.uuid());
            let all = state::with_registry(|r| r.by_owner.clone());
            let mut total = 0;
            for (owner, records) in all {
                if only.is_some_and(|o| o != owner) {
                    continue;
                }
                let who = host
                    .player(owner)
                    .map(|_| qh::name(host, owner))
                    .unwrap_or_else(|| util::uuid_string(owner));
                qh::feedback(host, lit(format!("{who}:")).color(Color::Gold));
                for r in records {
                    let loaded = super::by_uuid(host, r.uuid).is_some();
                    say(
                        host,
                        format!(
                            " - {} {} gen {}{}{} at {} {} {} {}",
                            r.name,
                            util::uuid_string(r.uuid),
                            r.generation,
                            if r.waiting { " waiting" } else { "" },
                            if loaded { " loaded" } else { " unloaded" },
                            r.pos[0],
                            r.pos[1],
                            r.pos[2],
                            r.dimension
                        ),
                    );
                    total += 1;
                }
            }
            if total == 0 {
                say(host, "No hirelings.");
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_by_first_name_uuid_or_all() {
        assert!(matches("all", 1, "Brannoc Ashdown"));
        assert!(matches("bran", 1, "Brannoc Ashdown"));
        assert!(!matches("ash", 1, "Brannoc Ashdown"));
        assert!(matches(&util::uuid_string(77), 77, "X"));
    }
}
