//! `/goblinraid` (op 2, Java `GoblinRaidCommand`), for testing; ignores the game rule and the cooldowns.
//!
//! - `start`: raid the settlement nearest you (within ~128 blocks), or the spot you're on if there isn't one
//! - `start here`: raid the spot you're standing on
//! - `stop`: call off the raid nearest you
//! - `list`: the raids, and the quiet zones round cleared goblin warrens
//! - `health <value>`: set the settlement health of the raid nearest you (0 makes the settlement fall)

use mod_api::{Command, CommandInvocation, CommandSource, Flow, ServerHost};

use super::health;
use super::settlement;
use crate::quest::host as qh;
use crate::quest::util::{lit, tr};

const SEARCH_CHUNKS: i32 = 8;

pub fn register(commands: &mut Vec<Command>) {
    for usage in [
        "goblinraid start",
        "goblinraid start here",
        "goblinraid stop",
        "goblinraid list",
        "goblinraid health <value:integer>",
    ] {
        commands.push(Command::op(usage, 2));
    }
}

pub fn run(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) -> Flow {
    if !qh::literals_are(command, &["goblinraid"]) {
        return Flow::Continue;
    }
    let words: Vec<&str> = command
        .literals
        .iter()
        .skip(1)
        .map(String::as_str)
        .collect();
    // TODO(horizon-api): command sources carry no position or level, so only players can run it.
    let Some(player) = qh::source_player(source) else {
        qh::feedback_error(host, lit("Only a player can do that"));
        return Flow::Cancel;
    };
    let (Some(level), Some(pos)) = (player.level(host), player.entity().block_position(host))
    else {
        return Flow::Cancel;
    };
    match words.as_slice() {
        ["start", rest @ ..] => {
            let here = rest == ["here"];
            let s = if here {
                settlement::wilds(pos)
            } else {
                settlement::find(host, level, pos, SEARCH_CHUNKS * 16)
                    .unwrap_or_else(|| settlement::wilds(pos))
            };
            match super::start(host, level, &s) {
                Some((id, waves)) => {
                    let r = s.rally;
                    let text = lit(format!("Started goblin raid #{id} on "))
                        .append(tr(s.kind.name_key(), vec![]))
                        .append(lit(format!(
                            " at {}, {}, {} ({waves} waves)",
                            r[0], r[1], r[2]
                        )));
                    qh::feedback(host, text);
                }
                None => qh::feedback_error(host, lit("Goblins are already raiding there")),
            }
        }
        ["stop"] => match super::stop_nearest(host, level, pos) {
            Some(id) => qh::feedback(host, lit(format!("Called off goblin raid #{id}"))),
            None => qh::feedback_error(host, lit("No goblin raid to stop")),
        },
        ["health"] => {
            let value = qh::arg_int(command, "value")
                .unwrap_or(0)
                .clamp(0, health::MAX as i32);
            let dim = crate::dungeon::dim_of(host, level);
            let set = super::with(|m| {
                let raid = m
                    .raids
                    .iter_mut()
                    .filter(|r| !r.is_over() && r.dim == dim)
                    .min_by_key(|r| crate::dungeon::access::dist_sq(r.rally, pos))?;
                raid.health.set(value as f32);
                Some((raid.id, raid.health.shown()))
            });
            match set {
                Some((id, shown)) => qh::feedback(
                    host,
                    lit(format!(
                        "Set the settlement health of goblin raid #{id} to {shown}/{}",
                        health::MAX as i32
                    )),
                ),
                None => qh::feedback_error(host, lit("No goblin raid to stop")),
            }
        }
        ["list"] => list(host, level),
        _ => return Flow::Continue,
    }
    Flow::Cancel
}

fn list(host: &mut dyn ServerHost, level: mod_api::LevelRef) {
    let now = level.game_time(host).unwrap_or(0);
    let (zones, raids) = super::with(|m| {
        let zones: Vec<_> = m.quiet.iter().filter(|z| now < z.until).copied().collect();
        let raids: Vec<_> = m
            .raids
            .iter()
            .map(|r| {
                let h = &r.health;
                (
                    r.kind,
                    format!(
                        "#{} at {}, {}, {} ({}): {}, wave {}/{}, {} raiders left, settlement health {}/{} ({} folk killed, {}/{} building blocks lost)",
                        r.id,
                        r.rally[0],
                        r.rally[1],
                        r.rally[2],
                        r.dim,
                        r.state.name(),
                        r.wave,
                        r.total_waves,
                        r.raiders.len(),
                        h.shown(),
                        health::MAX as i32,
                        h.folk_killed(),
                        h.buildings_lost(),
                        h.sample_size()
                    ),
                )
            })
            .collect();
        (zones, raids)
    });
    if raids.is_empty() {
        qh::feedback(host, lit("No goblin raids"));
    }
    for z in zones {
        let c = z.center;
        qh::feedback(
            host,
            lit(format!(
                "No raids within {} blocks of {}, {}, {} (a cleared goblin warren) for {} more minutes",
                z.radius,
                c[0],
                c[1],
                c[2],
                (z.until - now) / 1200
            )),
        );
    }
    for (kind, line) in raids {
        qh::feedback(
            host,
            lit("Goblin raid on ")
                .append(tr(kind.name_key(), vec![]))
                .append(lit(format!(" {line}"))),
        );
    }
}
