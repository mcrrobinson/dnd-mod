//! `/dndobstacle` (Java `ObstacleCommand`), op level 2, the DM toolkit's seam for obstacles:
//! - `place <from> <to> <type> <tier> [critical]`: fill a box with one sealed obstacle group
//! - `info <pos>`: type, tier, state and group of an obstacle
//! - `open|reset <pos>`: open or reseal its whole group
//! - `settier <pos> <tier>`: retier its whole group
//! - `reseal <pos> <ticks>`: reseal the group this long after it opens (0 = never)
//! - `link <winch> <target>`: connect a winch to its portcullis, chasm bridge or fire curtain
//! - `list [radius]`: obstacle groups near the source (default 64 blocks)
//! - `sleep|wake [radius]`: lay undead down as crypt sleepers, or wake them (default 8)
//! - `traps [tp]`: the vanilla temple traps within 256 blocks, or a teleport beside the nearest
//! - `template <template> <pos> [<tier>|depth <n>]`: not available yet (no template placement)

use std::collections::HashSet;

use mod_api::{Command, CommandArgumentValue, CommandInvocation, LevelRef, ServerHost, Text};

use crate::d20::label::Label;

use super::groups::{self, MAX_BLOCKS};
use super::{
    At, ObstacleState, Tier, by_id, index, physical, placer, sleepers, state_at, text, traps,
    type_at,
};

const TRAPS_RADIUS: f64 = 256.0;

pub fn commands(out: &mut Vec<Command>) {
    for usage in [
        "dndobstacle place <from:block_pos> <to:block_pos> <type:id> <tier:word> [critical:boolean]",
        "dndobstacle info <pos:block_pos>",
        "dndobstacle open <pos:block_pos>",
        "dndobstacle reset <pos:block_pos>",
        "dndobstacle settier <pos:block_pos> <tier:word>",
        "dndobstacle reseal <pos:block_pos> <ticks:integer>",
        "dndobstacle link <winch:block_pos> <target:block_pos>",
        "dndobstacle sleep [radius:integer]",
        "dndobstacle wake [radius:integer]",
        "dndobstacle traps",
        "dndobstacle traps tp",
        "dndobstacle template <template:id> <pos:block_pos> [tier:word]",
        "dndobstacle template <template:id> <pos:block_pos> depth <depth:integer>",
        "dndobstacle list [radius:integer]",
    ] {
        out.push(Command::op(usage, 2));
    }
}

fn say(host: &mut dyn ServerHost, line: Text) {
    let _ = host.commands().feedback(line);
}

fn literal(s: impl Into<String>) -> Text {
    Text::literal(s.into())
}

fn pos_arg(cmd: &CommandInvocation, name: &str) -> Option<[i32; 3]> {
    match cmd.argument(name) {
        Some(CommandArgumentValue::BlockPos(p)) => Some(*p),
        _ => None,
    }
}

fn int_arg(cmd: &CommandInvocation, name: &str) -> Option<i32> {
    match cmd.argument(name) {
        Some(CommandArgumentValue::Integer(i)) => Some(*i),
        _ => None,
    }
}

fn str_arg(cmd: &CommandInvocation, name: &str) -> Option<String> {
    match cmd.argument(name) {
        Some(CommandArgumentValue::String(s)) => Some(s.clone()),
        _ => None,
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// `Tier.byName` with no fallback.
pub fn parse_tier(name: &str) -> Option<Tier> {
    let squash = |s: &str| s.replace('_', "").to_ascii_lowercase();
    Tier::ALL
        .into_iter()
        .find(|t| squash(t.id()) == squash(name))
}

/// True when `/dndobstacle` handled it.
pub fn run(host: &mut dyn ServerHost, cmd: &CommandInvocation) -> bool {
    if cmd.literals.len() < 2 || cmd.literals[0].trim_start_matches('/') != "dndobstacle" {
        return false;
    }
    let Some(dimension) = cmd.dimension.id(host) else {
        return true;
    };
    let Some(level) = host.level(&dimension) else {
        return true;
    };
    match cmd.literals[1].as_str() {
        "place" => place(host, cmd, level),
        "info" => info(host, cmd, level),
        "open" | "reset" => set_state(host, cmd, level, cmd.literals[1] == "open"),
        "settier" => set_tier(host, cmd, level),
        "reseal" => reseal(host, cmd, level),
        "link" => link(host, cmd, level),
        "sleep" | "wake" => sleep_or_wake(host, cmd, level, cmd.literals[1] == "sleep"),
        "traps" => list_traps(
            host,
            cmd,
            &dimension,
            cmd.literals.get(2).is_some_and(|l| l == "tp"),
        ),
        "template" => {
            // TODO(horizon-api): no structure template placement with a processor; the tier rewrite is in
            // `placer::rewrite` for when there is.
            say(
                host,
                literal("Template placement isn't available in this port yet"),
            );
        }
        "list" => list(host, cmd, level),
        _ => return false,
    }
    true
}

fn obstacle_at(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<At> {
    let at = At { level, pos };
    if type_at(host, at).is_some() && groups::fields(host, at).is_some() {
        Some(at)
    } else {
        say(host, literal("That isn't an obstacle block"));
        None
    }
}

fn tier_or_say(host: &mut dyn ServerHost, cmd: &CommandInvocation) -> Option<Tier> {
    let name = str_arg(cmd, "tier").unwrap_or_default();
    let tier = parse_tier(&name);
    if tier.is_none() {
        say(
            host,
            literal(format!(
                "Unknown tier: {name} (easy, medium, hard, very_hard)"
            )),
        );
    }
    tier
}

fn place(host: &mut dyn ServerHost, cmd: &CommandInvocation, level: LevelRef) {
    let (Some(from), Some(to)) = (pos_arg(cmd, "from"), pos_arg(cmd, "to")) else {
        return;
    };
    let id = str_arg(cmd, "type").unwrap_or_default();
    let Some(t) = by_id(&id) else {
        say(host, literal(format!("Unknown obstacle type: {id}")));
        return;
    };
    let Some(tier) = tier_or_say(host, cmd) else {
        return;
    };
    let critical = matches!(
        cmd.argument("critical"),
        Some(CommandArgumentValue::Boolean(true))
    );
    let count: i64 = (0..3)
        .map(|i| i64::from((from[i] - to[i]).abs() + 1))
        .product();
    if count > MAX_BLOCKS as i64 {
        say(
            host,
            literal(format!(
                "An obstacle group can have at most {MAX_BLOCKS} blocks"
            )),
        );
        return;
    }
    let seed = crate::world::layout::random::JavaRandom::new(
        super::fx::now(host, level) ^ placer::seed_at(from),
    )
    .next_long();
    let Some(state) = super::fx::block_state(host, t.id()) else {
        return;
    };
    let mut placed = 0;
    for x in from[0].min(to[0])..=from[0].max(to[0]) {
        for y in from[1].min(to[1])..=from[1].max(to[1]) {
            for z in from[2].min(to[2])..=from[2].max(to[2]) {
                let at = At {
                    level,
                    pos: [x, y, z],
                };
                if level
                    .set_block(host, at.pos, state, crate::blocks::notify_all())
                    .unwrap_or(false)
                {
                    groups::configure(host, at, tier, critical, seed);
                    index::add(host, at);
                    placed += 1;
                }
            }
        }
    }
    let name = text::name(&*t, tier).to_text();
    say(
        host,
        Text::literal(format!("Placed {placed} block{} of ", plural(placed)))
            .append(name)
            .append(Text::literal(if critical { ", critical" } else { "" })),
    );
}

fn info(host: &mut dyn ServerHost, cmd: &CommandInvocation, level: LevelRef) {
    let Some(pos) = pos_arg(cmd, "pos") else {
        return;
    };
    let Some(at) = obstacle_at(host, level, pos) else {
        return;
    };
    let (Some(t), Some(f)) = (type_at(host, at), groups::fields(host, at)) else {
        return;
    };
    let size = groups::group(host, at).len();
    let state = state_at(host, at).map_or("?", ObstacleState::id);
    let tier = f.tier();
    let line = format!(
        ": {}, {state}, DC {}, group of {size}{}{}. {} can attempt it",
        t.id(),
        tier.dc(),
        if f.critical { ", critical" } else { "" },
        if f.reseal_ticks > 0 {
            format!(", reseals after {} ticks", f.reseal_ticks)
        } else {
            String::new()
        },
        text::solver_list(&*t)
    );
    say(
        host,
        text::name(&*t, tier).to_text().append(Text::literal(line)),
    );
}

fn set_state(host: &mut dyn ServerHost, cmd: &CommandInvocation, level: LevelRef, open: bool) {
    let Some(pos) = pos_arg(cmd, "pos") else {
        return;
    };
    let Some(at) = obstacle_at(host, level, pos) else {
        return;
    };
    let changed = if open {
        groups::open(host, at)
    } else {
        groups::reset(host, at)
    };
    say(
        host,
        literal(format!(
            "{} {changed} obstacle block{}",
            if open { "Opened" } else { "Resealed" },
            plural(changed)
        )),
    );
}

fn set_tier(host: &mut dyn ServerHost, cmd: &CommandInvocation, level: LevelRef) {
    let Some(pos) = pos_arg(cmd, "pos") else {
        return;
    };
    let Some(at) = obstacle_at(host, level, pos) else {
        return;
    };
    let Some(tier) = tier_or_say(host, cmd) else {
        return;
    };
    let size = groups::set_tier(host, at, tier);
    say(
        host,
        Text::literal(format!("Set {size} obstacle block{} to ", plural(size)))
            .append(Label::tr(tier.translation_key()).to_text())
            .append(Text::literal(format!(" (DC {})", tier.dc()))),
    );
}

fn reseal(host: &mut dyn ServerHost, cmd: &CommandInvocation, level: LevelRef) {
    let Some(pos) = pos_arg(cmd, "pos") else {
        return;
    };
    let Some(at) = obstacle_at(host, level, pos) else {
        return;
    };
    let ticks = int_arg(cmd, "ticks").unwrap_or(0).max(0);
    groups::set_reseal_ticks(host, at, ticks);
    say(
        host,
        literal(if ticks == 0 {
            "The obstacle no longer reseals".to_string()
        } else {
            format!("The obstacle reseals {ticks} ticks after opening")
        }),
    );
}

fn link(host: &mut dyn ServerHost, cmd: &CommandInvocation, level: LevelRef) {
    let (Some(winch), Some(target)) = (pos_arg(cmd, "winch"), pos_arg(cmd, "target")) else {
        return;
    };
    let Some(at) = obstacle_at(host, level, winch) else {
        return;
    };
    let Some(t) = type_at(host, at) else { return };
    let Some(w) = physical::winch_of(t.id()) else {
        say(host, literal("That isn't a winch"));
        return;
    };
    if !w.link(host, at, target) {
        let name = by_id(w.target_id)
            .map(|t| Label::tr(super::translation_key(&*t)).to_text())
            .unwrap_or_else(|| Text::literal(w.target_id));
        say(
            host,
            Text::literal("This winch works a ")
                .append(name)
                .append(Text::literal(", and that isn't one")),
        );
        return;
    }
    say(
        host,
        Text::literal("Linked the ")
            .append(Label::tr(super::translation_key(&*t)).to_text())
            .append(Text::literal(format!(" to {target:?}"))),
    );
}

fn list(host: &mut dyn ServerHost, cmd: &CommandInvocation, level: LevelRef) {
    let radius = int_arg(cmd, "radius").unwrap_or(64).clamp(1, 512);
    let centre = super::fx::block_of(cmd.position);
    let mut seen = HashSet::new();
    let mut count = 0;
    for pos in index::within(host, level, centre, radius) {
        let at = At { level, pos };
        if seen.contains(&pos) {
            continue;
        }
        let (Some(t), Some(f)) = (type_at(host, at), groups::fields(host, at)) else {
            continue;
        };
        let group = groups::group(host, at);
        seen.extend(group.iter().copied());
        count += 1;
        let state = state_at(host, at).map_or("?", ObstacleState::id);
        say(
            host,
            text::name(&*t, f.tier())
                .to_text()
                .append(Text::literal(format!(
                    " at {pos:?}: {state}, {} block{}",
                    group.len(),
                    plural(group.len())
                ))),
        );
    }
    if count == 0 {
        say(
            host,
            literal(format!("No obstacles within {radius} blocks")),
        );
    }
}

fn sleep_or_wake(host: &mut dyn ServerHost, cmd: &CommandInvocation, level: LevelRef, sleep: bool) {
    let radius = f64::from(int_arg(cmd, "radius").unwrap_or(8).clamp(1, 64));
    let p = cmd.position;
    let entities = level
        .entities_in(
            host,
            [p[0] - radius, p[1] - radius, p[2] - radius],
            [p[0] + radius, p[1] + radius, p[2] + radius],
        )
        .unwrap_or_default();
    let mut count = 0;
    for e in entities {
        let Some(mob) = host.mob(e) else { continue };
        if !crate::d20::Creature::of(host, e).alive(host) {
            continue;
        }
        let sleeper = sleepers::is_sleeper(host, e);
        if sleep {
            let undead = e
                .kind(host)
                .is_some_and(|k| host.entity_type_in_tag(&k.id(host), "minecraft:undead"));
            if !undead || sleeper {
                continue;
            }
            sleepers::sleep(host, mob);
        } else {
            if !sleeper {
                continue;
            }
            sleepers::wake(host, level, mob, None);
        }
        count += 1;
    }
    say(
        host,
        literal(format!(
            "{} {count} crypt sleeper{} within {radius} blocks",
            if sleep { "Laid down" } else { "Woke" },
            plural(count)
        )),
    );
}

fn list_traps(host: &mut dyn ServerHost, cmd: &CommandInvocation, dimension: &str, teleport: bool) {
    let at = cmd.position;
    let mut nearest: Option<([i32; 3], f64)> = None;
    let mut count = 0;
    for trap in traps::all(host)
        .into_iter()
        .filter(|t| t.dimension == dimension)
    {
        let Some((closest, d)) = trap
            .triggers
            .iter()
            .map(|p| (*p, super::fx::dist_sq(super::fx::centre(*p), at)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        else {
            continue;
        };
        if d > TRAPS_RADIUS * TRAPS_RADIUS {
            continue;
        }
        count += 1;
        if !teleport {
            let line = format!(
                " at {closest:?}: {} trigger blocks, {}",
                trap.triggers.len(),
                if trap.disarmed { "disarmed" } else { "armed" }
            );
            say(
                host,
                Label::tr(trap.kind.translation_key())
                    .to_text()
                    .append(Text::literal(line)),
            );
        }
        if nearest.is_none_or(|(_, best)| d < best) {
            nearest = Some((closest, d));
        }
    }
    let Some((trigger, _)) = nearest else {
        say(
            host,
            literal(format!("No temple traps within {TRAPS_RADIUS} blocks")),
        );
        return;
    };
    if teleport {
        let Some(player) = host.players().acting_player() else {
            return;
        };
        let Some(level) = host.level(dimension) else {
            return;
        };
        let spot = standing_spot(host, level, trigger);
        player.entity().teleport_to(
            host,
            [
                f64::from(spot[0]) + 0.5,
                f64::from(spot[1]),
                f64::from(spot[2]) + 0.5,
            ],
            None,
        );
        say(
            host,
            literal(format!(
                "Teleported beside the trap trigger at {trigger:?} (standing at {spot:?})"
            )),
        );
    }
    let _ = count;
}

/// An air spot with solid ground, beside but not on `trigger` (diagonals first).
fn standing_spot(host: &mut dyn ServerHost, level: LevelRef, trigger: [i32; 3]) -> [i32; 3] {
    const OFFSETS: [[i32; 2]; 10] = [
        [1, 1],
        [-1, 1],
        [1, -1],
        [-1, -1],
        [2, 0],
        [-2, 0],
        [0, 2],
        [0, -2],
        [2, 2],
        [-2, -2],
    ];
    let air = |host: &mut dyn ServerHost, p: [i32; 3]| {
        level
            .block(host, p)
            .is_some_and(|b| matches!(b.id(host).as_str(), "minecraft:air" | "minecraft:cave_air"))
    };
    for dy in 0..=1 {
        for [dx, dz] in OFFSETS {
            let p = [trigger[0] + dx, trigger[1] + dy, trigger[2] + dz];
            let below = [p[0], p[1] - 1, p[2]];
            if air(host, p)
                && air(host, [p[0], p[1] + 1, p[2]])
                && level
                    .block_face_sturdy(
                        host,
                        below,
                        mod_api::BlockFace::Up,
                        mod_api::SupportType::Full,
                    )
                    .unwrap_or(false)
            {
                return p;
            }
        }
    }
    [trigger[0], trigger[1] + 1, trigger[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_parse_strictly() {
        assert_eq!(parse_tier("hard"), Some(Tier::Hard));
        assert_eq!(parse_tier("VERY_HARD"), Some(Tier::VeryHard));
        assert_eq!(parse_tier("nope"), None);
    }
}
