//! The Tiefling home bonuses of a Brimstone Sanctum (Java `SanctumRefuge`):
//!
//! - **The Refuge's anchors**: a Tiefling who uses one of the Refuge's respawn anchors binds their spawn to it for
//!   free: an empty anchor is filled to [`CHARGES`] first. After that the anchor they're bound to refills to
//!   [`CHARGES`] once every in-game day for them: when they use it, when they die, and every [`CHECK_INTERVAL`]
//!   ticks while its chunk is loaded. The day of the last refill is [`ANCHOR_DAY`].
//! - **Hellish Resistance becomes immunity**: inside their own sanctum a Tiefling takes no fire, lava or burning
//!   damage, and is put out.

use std::collections::HashSet;
use std::sync::Mutex;

use mod_api::{
    BlockState, Compound, Holder, HostBlockStates, LevelRef, PlayerRef, ServerHost, SoundSource,
    StateConstraint, Text,
};

use crate::items::colored;
use crate::items::stack::{get_long, put_long};
use crate::world::homes;

/// `RespawnAnchorBlock.MAX_CHARGES`.
pub const CHARGES: i32 = 4;
pub const CHECK_INTERVAL: u64 = 200;
/// How often the fire-immunity cache is refreshed.
const IMMUNITY_INTERVAL: u64 = 10;
const NETHER: &str = "minecraft:the_nether";
const ANCHOR: &str = "minecraft:respawn_anchor";
const SANCTUM: &str = "brimstone_sanctum";
/// The levels whose players are checked for an owed refill.
const LEVELS: [&str; 4] = [
    "minecraft:overworld",
    NETHER,
    "minecraft:the_end",
    crate::world::underdark::LEVEL,
];

/// The overworld day of the player's last Refuge anchor refill (Java `DndSanctumAnchorDay`).
pub static ANCHOR_DAY: mod_api::AttachmentType<Option<i64>> = mod_api::AttachmentType {
    namespace: "dndclasses",
    name: "sanctum_anchor_day",
    default: || None,
    codec: Some(mod_api::AttachmentCodec {
        encode: encode_day,
        decode: decode_day,
    }),
    copy_on_death: true,
    sync: false,
};

fn encode_day(v: &Option<i64>) -> Result<Compound, mod_api::AttachmentError> {
    let mut c = Compound::new();
    if let Some(d) = v {
        put_long(&mut c, "day", *d);
    }
    Ok(c)
}

fn decode_day(c: &Compound) -> Result<Option<i64>, mod_api::AttachmentError> {
    Ok(get_long(c, "day"))
}

/// Entity ids of the Tieflings standing in their own sanctum, refreshed from the server tick: the damage hook only
/// has the victim's entity id and no host to look the player up with.
static IMMUNE: Mutex<Option<HashSet<i32>>> = Mutex::new(None);
/// Immune players hit by fire since the last tick, to put out.
static TO_EXTINGUISH: Mutex<Vec<i32>> = Mutex::new(Vec::new());

fn is_tiefling(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::systems::lifecycle::active_race_of(host, player).id() == "tiefling"
}

/// Java `fireImmuneHere`: a Tiefling standing in their own Brimstone Sanctum.
fn fire_immune_here(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let entity = player.entity();
    let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) else {
        return false;
    };
    let block = [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ];
    is_tiefling(host, player)
        && homes::home_at(host, level, block).is_some_and(|h| h.structure == SANCTUM)
}

/// The `living_incoming_damage` hook: true to cancel fire damage to a Tiefling in their own sanctum.
pub fn fire_immune(entity: i32, damage_type: &str) -> bool {
    if !crate::classes::common::is_fire_damage(damage_type) {
        return false;
    }
    let immune = IMMUNE
        .lock()
        .ok()
        .is_some_and(|s| s.as_ref().is_some_and(|s| s.contains(&entity)));
    if immune && let Ok(mut q) = TO_EXTINGUISH.lock() {
        q.push(entity);
    }
    immune
}

/// The block's state string (`minecraft:respawn_anchor[charges=2]`).
fn state(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    let s = level.block_state(host, pos)?;
    host.block_state_string(s)
}

fn charges(s: &str) -> i32 {
    crate::blocks::prop_in_string(s, "charges")
        .and_then(|c| c.parse().ok())
        .unwrap_or(0)
}

/// Java `isRefugeAnchor`: a respawn anchor in a Brimstone Sanctum. The Java asks the start for the Refuge piece;
/// the Refuge holds the sanctum's only anchors, so any anchor in the sanctum is one of them.
// TODO(horizon-api): `structures_at` reports no pieces, so the Refuge piece itself can't be asked.
fn is_refuge_anchor(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    host.level(NETHER) == Some(level)
        && state(host, level, pos).is_some_and(|s| s.split('[').next() == Some(ANCHOR))
        && homes::home_at(host, level, pos).is_some_and(|h| h.structure == SANCTUM)
}

/// Java `GameTime.day(server)`: the overworld's day number.
fn today(host: &mut dyn ServerHost) -> i64 {
    host.level("minecraft:overworld")
        .and_then(|l| l.day_time(host))
        .unwrap_or(0)
        .div_euclid(24000)
}

fn owed(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let last = ANCHOR_DAY
        .get(host, Holder::Player(player.uuid()))
        .ok()
        .flatten();
    last != Some(today(host))
}

/// Fills the anchor at `pos` to [`CHARGES`] for `player` if today's refill is owed (a full anchor doesn't use it
/// up). A use (`used`) that finds it already spent today and the anchor empty says so.
fn refill(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    used: bool,
) {
    let Some(s) = state(host, level, pos) else {
        return;
    };
    let have = charges(&s);
    if !owed(host, player) {
        if used && have == 0 {
            let line = Text::translate("message.dndclasses.sanctum.anchor_spent", vec![]);
            let _ = player.action_bar(host, colored(line, "gray"));
        }
        return;
    }
    if have >= CHARGES {
        return;
    }
    let Some(full) = host.block_key(ANCHOR).and_then(|key| {
        let n = CHARGES.to_string();
        BlockState::of(
            &host.block_states(),
            key,
            &[StateConstraint::new("charges", n.as_str())],
        )
        .ok()
    }) else {
        return;
    };
    let day = today(host);
    let _ = ANCHOR_DAY.set(host, Holder::Player(player.uuid()), Some(day));
    let _ = level.set_block(host, pos, full, crate::blocks::notify_all());
    let at = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ];
    level.play_sound(
        host,
        "minecraft:block.respawn_anchor.charge",
        at,
        SoundSource::Blocks,
        1.0,
        1.0,
    );
    if used {
        let line = Text::translate(
            "message.dndclasses.sanctum.anchor_kindled",
            vec![Text::literal(CHARGES.to_string())],
        );
        let _ = player.action_bar(host, colored(line, "gold"));
    }
    log::info!(
        "[BrimstoneSanctum] Refilled Refuge anchor {pos:?} to {CHARGES} for {} (day {day})",
        player.uuid()
    );
}

/// The Refuge anchor in the Nether the player's spawn is bound to, if today's refill is owed and its chunk is
/// loaded. Java's death refill loads the chunk; the API has no synchronous chunk load, so it waits for the next
/// check while the chunk is unloaded.
// TODO(horizon-api): no synchronous chunk load (Java `refillBound(player, true)` on death).
fn refill_bound(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(Some(spawn)) = player.respawn_config(host) else {
        return;
    };
    if spawn.position.dimension().to_string() != NETHER || !owed(host, player) {
        return;
    }
    let Some(nether) = host.level(NETHER) else {
        return;
    };
    let p = spawn.position.pos();
    let pos = [p.x, p.y, p.z];
    if !nether.is_loaded(host, pos) {
        return;
    }
    if is_refuge_anchor(host, nether, pos) {
        refill(host, player, nether, pos, false);
    }
}

/// The `right_click_block` hook: a Tiefling using one of the Refuge's anchors.
pub fn use_block(host: &mut dyn ServerHost, player: u128, pos: [i32; 3]) {
    let Some(player) = host.player(player) else {
        return;
    };
    let Some(level) = player.entity().level(host) else {
        return;
    };
    if is_tiefling(host, player) && is_refuge_anchor(host, level, pos) {
        refill(host, player, level, pos, true);
    }
}

/// The `player_died` hook: a dead Tiefling's anchor refills before the respawn spends a charge.
pub fn player_died(host: &mut dyn ServerHost, player: u128) {
    if let Some(player) = host.player(player)
        && is_tiefling(host, player)
    {
        refill_bound(host, player);
    }
}

/// The server tick (end phase): puts out immune players, refreshes the immunity cache and checks the anchors.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let burning: Vec<i32> = TO_EXTINGUISH
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default();
    for id in burning {
        if let Some(e) = host.entity(id.max(0) as u32) {
            e.extinguish_fire(host);
        }
    }
    if tick.is_multiple_of(IMMUNITY_INTERVAL) {
        let mut immune = HashSet::new();
        if let Some(nether) = host.level(NETHER) {
            for p in nether.online_players(host).unwrap_or_default() {
                if fire_immune_here(host, p) {
                    immune.insert(p.entity().id() as i32);
                }
            }
        }
        if let Ok(mut s) = IMMUNE.lock() {
            *s = Some(immune);
        }
    }
    if tick.is_multiple_of(CHECK_INTERVAL) {
        for name in LEVELS {
            let Some(level) = host.level(name) else {
                continue;
            };
            for p in level.online_players(host).unwrap_or_default() {
                if is_tiefling(host, p) {
                    refill_bound(host, p);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_charges_and_fire() {
        assert_eq!(charges("minecraft:respawn_anchor[charges=3]"), 3);
        assert_eq!(charges("minecraft:respawn_anchor"), 0);
        assert!(!fire_immune(12345, "minecraft:generic"));
    }
}
