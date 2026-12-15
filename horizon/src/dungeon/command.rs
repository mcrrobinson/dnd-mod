//! `/dungeon` (op 2, Java `DungeonCommand`): info, clear, reset, tier, trigger a room's fight, puzzle
//! helpers and the cut-away view, for the dungeon the command runs in (or the nearest within 256 blocks).

use mod_api::{Command, CommandInvocation, CommandSource, Flow, LevelRef, ServerHost};

use super::state::{DungeonState, RoomRole, RoomState};
use super::{access, gates, puzzle, ward};
use crate::quest::host as qh;
use crate::quest::util::{lit, tr};

pub fn register(commands: &mut Vec<Command>) {
    for usage in [
        "dungeon info",
        "dungeon clear",
        "dungeon reset",
        "dungeon tier <tier:integer>",
        "dungeon trigger <room:integer>",
        "dungeon puzzle goto <pillar:integer>",
        "dungeon puzzle prime right",
        "dungeon puzzle prime wrong",
        "dungeon cutaway",
    ] {
        commands.push(Command::op(usage, 2));
    }
}

fn say(host: &mut dyn ServerHost, s: impl Into<String>) {
    qh::feedback(host, lit(s.into()));
}

fn fail(host: &mut dyn ServerHost, s: impl Into<String>) {
    qh::feedback_error(host, lit(s.into()));
}

pub fn run(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) -> Flow {
    if !qh::literals_are(command, &["dungeon"]) {
        return Flow::Continue;
    }
    let Some(dim) = command.dimension.id(host) else { return Flow::Cancel };
    let Some(level) = host.level(&dim) else { return Flow::Cancel };
    let at = access::block_of(command.position);
    let Some(d) = super::find(&dim, at) else {
        fail(host, "No dungeon here: stand in one, or on the surface above it");
        return Flow::Cancel;
    };
    let words: Vec<&str> = command.literals.iter().skip(1).map(String::as_str).collect();
    match words.as_slice() {
        ["info"] => info(host, level, &dim, &d),
        ["clear"] => {
            super::clear(host, level, d.start_key);
            qh::feedback(host, lit("Cleared ").append(d.name()));
        }
        ["reset"] => {
            super::repopulate(host, level, d.start_key);
            qh::feedback(host, lit("Reset ").append(d.name()));
        }
        ["tier"] => {
            let tier = qh::arg_int(command, "tier").unwrap_or(1).clamp(1, 4);
            super::edit(&dim, d.start_key, |s| s.set_tier(tier));
            qh::feedback(host, d.name().append(lit(" is now ")).append(super::state::tier_text(tier)));
        }
        ["trigger"] => trigger(host, level, &dim, &d, source, qh::arg_int(command, "room").unwrap_or(0)),
        ["puzzle", "goto"] => puzzle_goto(host, level, &dim, &d, source, qh::arg_int(command, "pillar").unwrap_or(0)),
        ["puzzle", "prime", which] => puzzle_prime(host, level, &dim, &d, *which == "right"),
        ["cutaway"] => cutaway(host, level, &d),
        _ => return Flow::Continue,
    }
    Flow::Cancel
}

fn info(host: &mut dyn ServerHost, level: LevelRef, dim: &str, d: &DungeonState) {
    qh::feedback(
        host,
        d.name().append(lit(" - ")).append(tr(d.theme.translation_key(), vec![])).append(lit(", ")).append(d.tier_text()),
    );
    let b = d.bounds;
    say(host, format!("Entrance {} {} {}, floor y={}, bounds {}", d.entrance[0], d.entrance[1], d.entrance[2], d.floor_y, b.short()));
    let at = if d.cleared_at() >= 0 { format!(", last at tick {}", d.cleared_at()) } else { String::new() };
    say(host, format!("{}, cleared {} time(s){at}", if d.is_cleared() { "Cleared" } else { "Not cleared" }, d.clears()));
    let repopulates = super::repopulates_in(host, level, d);
    let tail = if repopulates >= 0 {
        format!("; repopulates in {repopulates} ticks, once empty for {}", super::REPOPULATE_EMPTY_TICKS)
    } else {
        String::new()
    };
    say(host, format!("Hoard Coffer: {} player(s) have had a roll{tail}", d.coffer_claims()));
    say(host, format!("{} rooms (as seen so far):", d.rooms.len()));
    for room in &d.rooms {
        let c = room.bbox.center();
        let ward = ward::ward_pos(dim, d.start_key, room.id).and_then(|p| ward::read(host, level, p));
        let fight = match (&room.state, &ward) {
            (RoomState::Active, Some(w)) => format!(" ({} mob(s) left, {} seal block(s))", ward::tracked(w), w.seals.len()),
            (RoomState::Active, None) => " (ward not loaded)".to_owned(),
            _ => String::new(),
        };
        say(host, format!("  #{} {}: {}{fight} at {} {} {}", room.id, room.role.label(), room.state.name(), c[0], d.floor_y, c[2]));
        if let Some(w) = ward {
            if let Some(p) = &w.puzzle {
                let line = describe_puzzle(host, level, p);
                say(host, format!("     puzzle: {line}"));
            }
            if let Some(g) = &w.gate {
                let line = gates::describe(host, level, g);
                say(host, format!("     gate: {line}"));
            }
        }
    }
}

fn describe_puzzle(host: &mut dyn ServerHost, level: LevelRef, p: &puzzle::PuzzleState) -> String {
    let mut glyphs = [puzzle::FREE; puzzle::PILLARS];
    for (i, g) in glyphs.iter_mut().enumerate() {
        if let Some(pos) = p.pillars.get(i)
            && access::is_block(host, level, *pos, puzzle::RUNE_BLOCK)
        {
            *g = access::prop(host, level, *pos, "glyph").and_then(|v| v.parse().ok()).unwrap_or(puzzle::FREE);
        }
    }
    format!(
        "{}, runes [{}], answer [{}] (clockwise from north-west), defaced #{} ({}), {} wrong answer(s)",
        if p.solved { "SOLVED" } else { "unsolved" },
        puzzle::describe(&glyphs),
        puzzle::describe(&p.solution),
        p.defaced,
        puzzle::glyph_id(p.defaced_glyph()),
        p.wrong_answers
    )
}

fn trigger(host: &mut dyn ServerHost, level: LevelRef, dim: &str, d: &DungeonState, source: &CommandSource, id: i32) {
    let Some(room) = d.room(id).cloned() else { return fail(host, format!("No room #{id}")) };
    if !room.role.combat() {
        return fail(host, format!("Room #{id} ({}) has no fight", room.role.label()));
    }
    let Some(pos) = ward::ward_pos(dim, d.start_key, id) else {
        return fail(host, format!("Room #{id}'s ward isn't loaded: go closer"));
    };
    let Some(mut w) = ward::read(host, level, pos) else { return fail(host, format!("Room #{id}'s ward isn't loaded: go closer")) };
    if level.difficulty(host) == Some("peaceful") {
        return fail(host, "Nothing spawns on Peaceful");
    }
    let Some(player) = qh::source_player(source) else { return fail(host, "Run this as a player") };
    let now = level.game_time(host).unwrap_or(0);
    let count = ward::start(host, level, dim, pos, &mut w, d, &room, player, now);
    ward::store(host, level, pos, &w);
    say(host, format!("Room #{id} {}: spawned {count} mob(s), seals {} block(s)", room.role.label(), w.seals.len()));
}

fn puzzle_ward(host: &mut dyn ServerHost, level: LevelRef, dim: &str, d: &DungeonState) -> Option<([i32; 3], ward::Ward)> {
    let room = d.rooms_of(RoomRole::Puzzle).next()?;
    let pos = ward::ward_pos(dim, d.start_key, room.id)?;
    let w = ward::read(host, level, pos)?;
    w.puzzle.is_some().then_some((pos, w))
}

fn puzzle_goto(host: &mut dyn ServerHost, level: LevelRef, dim: &str, d: &DungeonState, source: &CommandSource, pillar: i32) {
    let Some(room) = d.rooms_of(RoomRole::Puzzle).next().cloned() else { return fail(host, "This dungeon has no puzzle room") };
    // Where pillar i's rune is (clockwise from the north-west), from the room's box alone.
    let corners = [[-1, -1], [1, -1], [1, 1], [-1, 1]];
    let i = pillar.clamp(0, 3) as usize;
    let c = room.bbox.center();
    let rune = puzzle_ward(host, level, dim, d)
        .and_then(|(_, w)| w.puzzle.and_then(|p| p.pillars.get(i).copied()))
        .unwrap_or([c[0] + corners[i][0] * 3, d.floor_y + 2, c[2] + corners[i][1] * 3]);
    let Some(player) = qh::source_player(source) else { return fail(host, "Run this as a player") };
    // Stand two blocks out from the rune, towards the room's middle, facing it.
    let dx = (c[0] - rune[0]).signum() * 2;
    let dz = (c[2] - rune[2]).signum() * 2;
    let stand = [f64::from(rune[0] + dx) + 0.5, f64::from(d.floor_y + 1), f64::from(rune[2] + dz) + 0.5];
    let yaw = crate::dm::encounter::yaw_towards(stand, access::centre(rune));
    player.entity().teleport_to(host, stand, Some([yaw, 20.0]));
    say(host, format!("At pillar {pillar}, rune {} {} {}", rune[0], rune[1], rune[2]));
}

fn puzzle_prime(host: &mut dyn ServerHost, level: LevelRef, dim: &str, d: &DungeonState, right: bool) {
    let Some((_, w)) = puzzle_ward(host, level, dim, d) else {
        return fail(host, "The puzzle room's ward isn't loaded (or has no puzzle)");
    };
    let Some(p) = w.puzzle else { return };
    let targets = puzzle::prime(host, level, &p, right);
    say(host, format!("Runes primed: one use on each pillar makes them [{}]", puzzle::describe(&targets)));
}

fn cutaway(host: &mut dyn ServerHost, level: LevelRef, d: &DungeonState) {
    let b = d.bounds;
    let mut removed = 0;
    // TODO(horizon-api): no heightmap read here; the cut goes to the top of the dungeon's bounds.
    for x in b.min[0]..=b.max[0] {
        for z in b.min[2]..=b.max[2] {
            for y in d.floor_y + 3..=b.max[1] {
                let p = [x, y, z];
                if !access::is_air(host, level, p) {
                    if let Some(air) = host.block_state_id("minecraft:air") {
                        let _ = level.set_block(host, p, air, crate::blocks::notify_listeners());
                    }
                    removed += 1;
                }
            }
        }
    }
    say(host, format!("Cut away {removed} blocks above {}", d.floor_y + 2));
}
