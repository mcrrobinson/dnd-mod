//! `/dm` (Java `DmCommand`). Ops (permission level 2) can run all of it; players given `/dm grant` can run
//! everything except `grant` and `revoke`.
//!
//! ```text
//! /dm on | off                                   DM mode for yourself (off also lifts the veil)
//! /dm status                                     who is DM, veiled or granted (online players)
//! /dm grant | revoke <player>                    (op only) let a non-op use /dm
//! /dm veil [on|off]                              hide from non-DM players (turns DM mode on)
//! /dm encounter list                             encounter files and live encounters
//! /dm encounter spawn <id> [<pos>] [frozen]      at the block you look at (64 blocks), or pos
//! /dm encounter clear <n> | all                  remove an encounter's mobs, no drops
//! /dm freeze <targets> | radius [r]              pause mobs and players (default r 24)
//! /dm unfreeze <targets> | radius [r] | all
//! ```
//!
//! Storytelling (`narrate`, `title`, `say`, `mood`) is in [`super::narration`]. `check` and `save` are in
//! `d20::dm_rolls`; roll calls (`roll`, `apply`) in [`super::rollcall`]; `condition` runs d20's
//! `/dndcondition` tree; treasure (`loot`) is in [`super::loot`].

use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, CommandSource, EntityRef, Flow,
    PermissionLevel, ServerHost,
};

use super::encounter::{self, Encounter};
use super::{EncounterRecord, freeze};
use crate::quest::host as qh;
use crate::quest::util::{Color, PlayerId, TextExt, lit};

pub const ENCOUNTER_TAG: &str = "dndclasses.dm_encounter";
pub const ENCOUNTER_TAG_PREFIX: &str = "dndclasses.enc.";
const RAYCAST: f64 = 64.0;
const DEFAULT_RADIUS: i32 = 24;

pub fn register(commands: &mut Vec<Command>) {
    for usage in [
        "dm on",
        "dm off",
        "dm status",
        "dm veil",
        "dm veil on",
        "dm veil off",
        "dm encounter list",
        "dm encounter spawn <id:id>",
        "dm encounter spawn <id:id> frozen",
        "dm encounter spawn <id:id> <pos:block_pos>",
        "dm encounter spawn <id:id> <pos:block_pos> frozen",
        "dm encounter clear all",
        "dm encounter clear <n:integer>",
        "dm freeze radius",
        "dm freeze radius <r:integer>",
        "dm freeze <targets:entities>",
        "dm unfreeze all",
        "dm unfreeze radius",
        "dm unfreeze radius <r:integer>",
        "dm unfreeze <targets:entities>",
    ] {
        // Granted non-ops may use these, so the level is checked when they run.
        commands.push(Command::new(usage));
    }
    super::narration::register(commands);
    super::loot::register(commands);
    crate::d20::dm_rolls::register(commands);
    super::rollcall::register(commands);
    // Conditions on players and mobs: the same tree as /dndcondition.
    commands.extend(crate::d20::conditions::command::usages("dm condition"));
    commands.push(Command::op("dm grant <player:players>", 2));
    commands.push(Command::op("dm revoke <player:players>", 2));
}

/// Java `DungeonMaster.canUse`: op level 2, or granted.
fn can_use(host: &mut dyn ServerHost, source: &CommandSource) -> bool {
    source.permission() >= PermissionLevel::Gamemasters
        || qh::source_player(source).is_some_and(|p| super::is_granted(host, p.uuid()))
}

fn gold(s: impl Into<String>) -> mod_api::Text {
    lit(s.into()).color(Color::Gold)
}

pub fn run(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) -> Flow {
    if super::rollcall::run_answer(host, source, command) {
        return Flow::Cancel;
    }
    if !qh::literals_are(command, &["dm"]) {
        return Flow::Continue;
    }
    let words: Vec<&str> = command
        .literals
        .iter()
        .skip(1)
        .map(String::as_str)
        .collect();
    if !matches!(words.first(), Some(&("grant" | "revoke"))) && !can_use(host, source) {
        qh::feedback_error(
            host,
            lit("You need to be an operator or granted /dm to use this"),
        );
        return Flow::Cancel;
    }
    match words.as_slice() {
        ["on"] => set_dm(host, source, true),
        ["off"] => set_dm(host, source, false),
        ["status"] => status(host),
        ["grant"] => grant(host, command, true),
        ["revoke"] => grant(host, command, false),
        ["veil"] => veil(host, source, None),
        ["veil", "on"] => veil(host, source, Some(true)),
        ["veil", "off"] => veil(host, source, Some(false)),
        ["encounter", "list"] => list_encounters(host),
        ["encounter", "spawn", rest @ ..] => spawn(host, source, command, rest.contains(&"frozen")),
        ["encounter", "clear", "all"] => clear(host, None),
        ["encounter", "clear"] => clear(host, qh::arg_int(command, "n")),
        ["freeze", "radius"] => freeze_radius(host, source, command, true),
        ["freeze"] => freeze_targets(host, command, true),
        ["unfreeze", "all"] => unfreeze_all(host),
        ["unfreeze", "radius"] => freeze_radius(host, source, command, false),
        ["unfreeze"] => freeze_targets(host, command, false),
        _ if super::narration::run(host, source, command, &words) => {}
        _ if super::loot::run(host, source, command, &words) => {}
        _ if crate::d20::dm_rolls::run(host, source, command, &words) => {}
        _ if super::rollcall::run(host, source, command, &words) => {}
        ["condition", ..] if crate::d20::conditions::command::run(host, command, 2) => {}
        _ => return Flow::Continue,
    }
    Flow::Cancel
}

fn require_player(host: &mut dyn ServerHost, source: &CommandSource) -> Option<PlayerId> {
    let p = qh::source_player(source).map(|p| p.uuid());
    if p.is_none() {
        qh::feedback_error(host, lit("A player is required to run this command here"));
    }
    p
}

// ------------------------------------------------------------------ mode

fn set_dm(host: &mut dyn ServerHost, source: &CommandSource, on: bool) {
    let Some(player) = require_player(host, source) else {
        return;
    };
    super::set_dm(host, player, on);
    super::apply_veil(host, player);
    if on {
        // A DM isn't frozen by the scene they're running.
        if let Some(p) = host.player(player) {
            freeze::unfreeze(host, p.entity());
        }
    }
    qh::feedback(
        host,
        gold(if on {
            "You are the Dungeon Master. Mobs ignore you; you earn no XP or credit."
        } else {
            "You are no longer the Dungeon Master."
        }),
    );
}

fn veil(host: &mut dyn ServerHost, source: &CommandSource, on: Option<bool>) {
    let Some(player) = require_player(host, source) else {
        return;
    };
    let veiled = on.unwrap_or_else(|| !super::is_veiled(host, player));
    super::set_veiled(host, player, veiled);
    if veiled && let Some(p) = host.player(player) {
        freeze::unfreeze(host, p.entity());
    }
    super::apply_veil(host, player);
    qh::feedback(
        host,
        gold(if veiled {
            "You draw the veil: players can't see you, mobs can't target you."
        } else {
            "You step out from behind the veil."
        }),
    );
}

fn grant(host: &mut dyn ServerHost, command: &CommandInvocation, on: bool) {
    for p in qh::arg_players(command, "player") {
        let uuid = p.uuid();
        super::set_granted(host, uuid, on);
        if !on && p.permission_level(host).unwrap_or(0) < 2 {
            super::set_dm(host, uuid, false);
            super::apply_veil(host, uuid);
        }
        // TODO(horizon-api): no way to resend a player's command tree after their access changes.
        let name = p.name(host).unwrap_or_default();
        qh::feedback(
            host,
            lit(format!(
                "{}{name}",
                if on {
                    "Granted /dm to "
                } else {
                    "Revoked /dm from "
                }
            )),
        );
    }
}

fn status(host: &mut dyn ServerHost) {
    let (mut dms, mut veiled, mut granted) = (Vec::new(), Vec::new(), Vec::new());
    for p in host.players().server_players() {
        let (uuid, name) = (p.uuid(), p.name(host).unwrap_or_default());
        if super::is_dm(host, uuid) {
            dms.push(name.clone());
        }
        if super::is_veiled(host, uuid) {
            veiled.push(name.clone());
        }
        if super::is_granted(host, uuid) {
            granted.push(name);
        }
    }
    let names = |v: &[String]| {
        if v.is_empty() {
            "none".to_owned()
        } else {
            v.join(", ")
        }
    };
    // TODO(horizon-api): DM flags are player attachments, so offline DMs aren't listed (the Java's
    // world SavedData lists them by name from the user cache).
    qh::feedback(
        host,
        lit(format!(
            "DMs: {} | veiled: {} | granted: {}",
            names(&dms),
            names(&veiled),
            names(&granted)
        )),
    );
}

// ------------------------------------------------------------------ encounters

fn short_id(id: &str) -> &str {
    id.strip_prefix("dndclasses:").unwrap_or(id)
}

fn spawn(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
    frozen: bool,
) {
    let id = qh::arg_string(command, "id").unwrap_or_default();
    let Some(enc) = encounter::get(&id) else {
        qh::feedback_error(host, lit(format!("Unknown encounter {id}")));
        return;
    };
    let pos = match command.argument("pos") {
        Some(CommandArgumentValue::BlockPos(p)) => Some(*p),
        _ => looked_at_block(host, source),
    };
    let Some(pos) = pos else {
        qh::feedback_error(
            host,
            lit(format!(
                "Look at a block within {RAYCAST} blocks, or give a position"
            )),
        );
        return;
    };
    let Some(level) = source_level(host, source) else {
        qh::feedback_error(host, lit("No level to spawn in"));
        return;
    };
    let text = spawn_encounter(host, level, &enc, pos, frozen);
    qh::feedback(host, gold(text));
}

/// Same as `/dm encounter spawn <id> <pos>` (also the DM Wand and panel): numbered, tagged and listed for
/// `/dm encounter`. Answers the feedback line.
pub fn spawn_encounter(host: &mut dyn ServerHost, level: mod_api::LevelRef, enc: &Encounter, pos: [i32; 3], frozen: bool) -> String {
    let number = super::with_state(|s| s.next_encounter_number());
    let tags = vec![
        ENCOUNTER_TAG.to_owned(),
        format!("{ENCOUNTER_TAG_PREFIX}{number}"),
    ];
    let result = encounter::spawn(host, level, enc, pos, &tags);
    let mut uuids = Vec::new();
    for e in &result.entities {
        if let Some(u) = e.known_uuid(host) {
            uuids.push(u);
        }
        if frozen {
            freeze::freeze(host, *e);
        }
    }
    let dimension = level.dimension().id(host).unwrap_or_default();
    record(number, enc, dimension, pos, uuids);
    let mobs = result.entities.len();
    let chests = if result.chests.is_empty() {
        String::new()
    } else {
        format!(", {} chests", result.chests.len())
    };
    format!(
            "Encounter #{number} \"{}\": {mobs} {}{chests}{} at {}, {}, {}",
            enc.name,
            if mobs == 1 { "mob" } else { "mobs" },
            if frozen { " (frozen)" } else { "" },
            pos[0],
            pos[1],
            pos[2]
        )
}

fn record(number: i32, enc: &Encounter, dimension: String, pos: [i32; 3], entities: Vec<PlayerId>) {
    super::with_state(|s| {
        s.add(EncounterRecord {
            number,
            encounter: enc.id.clone(),
            name: enc.name.clone(),
            dimension,
            pos,
            entities,
        })
    });
}

fn source_entity(host: &dyn ServerHost, source: &CommandSource) -> Option<EntityRef> {
    let _ = host;
    match source {
        CommandSource::Player { player, .. } => Some(player.entity()),
        _ => None,
    }
}

fn source_level(host: &dyn ServerHost, source: &CommandSource) -> Option<mod_api::LevelRef> {
    match source_entity(host, source) {
        Some(e) => e.level(host),
        None => host.level("minecraft:overworld"),
    }
}

/// The block in front of the face the source is looking at, within 64 blocks.
fn looked_at_block(host: &dyn ServerHost, source: &CommandSource) -> Option<[i32; 3]> {
    let hit = source_entity(host, source)?.pick(host, RAYCAST)?;
    if hit.miss {
        return None;
    }
    let [x, y, z] = hit.block;
    Some(match hit.face {
        mod_api::BlockFace::Down => [x, y - 1, z],
        mod_api::BlockFace::Up => [x, y + 1, z],
        mod_api::BlockFace::North => [x, y, z - 1],
        mod_api::BlockFace::South => [x, y, z + 1],
        mod_api::BlockFace::West => [x - 1, y, z],
        mod_api::BlockFace::East => [x + 1, y, z],
        _ => [x, y, z],
    })
}

fn list_encounters(host: &mut dyn ServerHost) {
    let ids: Vec<String> = encounter::all()
        .iter()
        .map(|e| format!("{} ({})", short_id(&e.id), e.size_label()))
        .collect();
    qh::feedback(
        host,
        gold(format!(
            "Encounters: {}",
            if ids.is_empty() {
                "none".to_owned()
            } else {
                ids.join(", ")
            }
        )),
    );
    let live = super::with_state(|s| s.encounters.clone());
    if live.is_empty() {
        qh::feedback(host, lit("No live encounters"));
    }
    for r in live {
        let alive = tagged(host, &format!("{ENCOUNTER_TAG_PREFIX}{}", r.number)).len();
        qh::feedback(
            host,
            lit(format!(
                "#{} \"{}\" at {}, {}, {} in {}: {} spawned, {alive} still here (loaded, incl. extras like a phylactery)",
                r.number,
                r.name,
                r.pos[0],
                r.pos[1],
                r.pos[2],
                r.dimension,
                r.entities.len()
            )),
        );
    }
}

fn clear(host: &mut dyn ServerHost, number: Option<i32>) {
    let tag = match number {
        None => {
            super::with_state(|s| s.clear());
            ENCOUNTER_TAG.to_owned()
        }
        Some(n) => {
            let tag = format!("{ENCOUNTER_TAG_PREFIX}{n}");
            let removed = super::with_state(|s| s.remove(n)).is_some();
            if !removed && tagged(host, &tag).is_empty() {
                qh::feedback_error(host, lit(format!("No encounter #{n}")));
                return;
            }
            tag
        }
    };
    let entities = tagged(host, &tag);
    for e in &entities {
        if let (Some(pos), Some(level)) = (e.position(host), e.level(host))
            && let Some(dim) = level.dimension().id(host)
        {
            // TODO(horizon-api): no particle call on the server host; spawned with /particle.
            host.commands().run_command(&format!(
                "execute in {dim} run particle minecraft:poof {} {} {} 0.3 0.3 0.3 0.02 8",
                pos[0],
                pos[1] + 0.5,
                pos[2]
            ));
        }
        // discard(): gone without dying, so nothing drops.
        e.discard(host);
    }
    let what = number.map_or_else(
        || "all encounters".to_owned(),
        |n| format!("encounter #{n}"),
    );
    qh::feedback(
        host,
        gold(format!("Cleared {what}: {} removed", entities.len())),
    );
}

/// Every loaded entity with `tag`, in all dimensions.
pub(super) fn tagged(host: &dyn ServerHost, tag: &str) -> Vec<EntityRef> {
    let mut out = Vec::new();
    for level in host.levels().list_levels() {
        for e in level.all_entities(host).unwrap_or_default() {
            if e.tags(host).unwrap_or_default().iter().any(|t| t == tag) {
                out.push(e);
            }
        }
    }
    out
}

// ------------------------------------------------------------------ freeze

fn freeze_targets(host: &mut dyn ServerHost, command: &CommandInvocation, on: bool) {
    let targets = match command.argument("targets") {
        Some(CommandArgumentValue::Entities(es)) => es.clone(),
        Some(CommandArgumentValue::Entity(e)) => vec![*e],
        _ => Vec::new(),
    };
    let changed = targets
        .into_iter()
        .filter(|e| {
            if on {
                freeze::freeze(host, *e)
            } else {
                freeze::unfreeze(host, *e)
            }
        })
        .count();
    report(host, on, changed);
}

fn freeze_radius(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
    on: bool,
) {
    let radius = f64::from(
        qh::arg_int(command, "r")
            .unwrap_or(DEFAULT_RADIUS)
            .clamp(1, 256),
    );
    let Some(origin) = source_entity(host, source) else {
        qh::feedback_error(host, lit("A player is required to run this command here"));
        return;
    };
    let (Some(center), Some(level)) = (origin.position(host), origin.level(host)) else {
        return;
    };
    let min = [center[0] - radius, center[1] - radius, center[2] - radius];
    let max = [center[0] + radius, center[1] + radius, center[2] + radius];
    let mut changed = 0;
    for e in level.entities_in(host, min, max).unwrap_or_default() {
        if !freeze::freezable(host, e) {
            continue;
        }
        let Some(p) = e.position(host) else { continue };
        let d =
            (p[0] - center[0]).powi(2) + (p[1] - center[1]).powi(2) + (p[2] - center[2]).powi(2);
        if d <= radius * radius
            && (if on {
                freeze::freeze(host, e)
            } else {
                freeze::unfreeze(host, e)
            })
        {
            changed += 1;
        }
    }
    report(host, on, changed);
}

fn unfreeze_all(host: &mut dyn ServerHost) {
    let changed = tagged(host, freeze::TAG)
        .into_iter()
        .filter(|e| freeze::unfreeze(host, *e))
        .count();
    report(host, false, changed);
}

fn report(host: &mut dyn ServerHost, on: bool, changed: usize) {
    let text = format!(
        "{}{changed} {}",
        if on { "Froze " } else { "Unfroze " },
        if changed == 1 {
            "creature"
        } else {
            "creatures"
        }
    );
    qh::feedback(host, lit(text).color(Color::Aqua));
}
