//! Orc blocks (Java `Blocks/orc/`): the War Drum rallies orcs and half-orcs nearby, and the
//! Sharpened Stake Wall hurts whoever pushes into its outer face. Totems and tusk racks only orient
//! or check support (declarations).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock};

use mod_api::{
    ActiveEffect, BlockState, EntityInsideEvent, EntityWrite, InsideEffect, InteractionResult,
    LevelHost, LevelRandomHost, LevelRef, ParticleKey, ParticleOptions, ServerHost, SoundSource,
    StateForPlacementEvent, UseWithoutItemEvent,
};

use super::{dir_name, horizontal_facing, offset, parse_dir, prop, with};
use crate::core::{CHARACTER, DndRace};
use crate::items::colored;

pub const WAR_DRUM: &str = "dndclasses:war_drum";
pub const STAKE_WALL: &str = "dndclasses:sharpened_stake_wall";

pub const RANGE: f64 = 16.0;
pub const RALLY_TICKS: i32 = 20 * 10;
pub const RALLY_COOLDOWN: i64 = 20 * 30;
pub const STAKE_DAMAGE: f32 = 1.0;

/// Java `OrcEntity` and its kinds (TODO(merge): entities — declared with the orcs).
pub const ORCS: [&str; 5] = [
    "dndclasses:orc_warrior",
    "dndclasses:orc_archer",
    "dndclasses:orc_champion",
    "dndclasses:orc_war_chief",
    "dndclasses:orc_quartermaster",
];
/// Java `OrcHostility.isAlly`: orcs and goblin warriors.
pub const GOBLIN_WARRIOR: &str = "dndclasses:goblin_warrior";

static NOTE: OnceLock<ParticleKey> = OnceLock::new();
/// Last rally per drum, `dimension@x,y,z` -> game time (Java `WarDrumBlock.LAST_RALLY`, not saved).
static LAST_RALLY: LazyLock<Mutex<HashMap<String, i64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = NOTE.set(r.particle_key("minecraft:note"));
    super::on_block(r, WAR_DRUM, WarDrum);
    super::on_block(r, STAKE_WALL, StakeWall);
}

// ---- war drum ----------------------------------------------------------------------------

/// Whether a drum last rallied at `last` may rally again at `now`.
pub fn rally_ready(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|last| now - last >= RALLY_COOLDOWN)
}

/// Java `WarDrumBlock.beat`: the boom and a note always; then, off cooldown, Strength I for 10 s
/// to every orc and half-orc player within 16 blocks. Returns how many were rallied.
pub fn beat(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], drummer: u128) -> usize {
    let centre = super::centre(pos);
    level.play_sound(
        host,
        "minecraft:block.note_block.basedrum",
        centre,
        SoundSource::Blocks,
        3.0,
        0.5,
    );
    if let Some(note) = NOTE.get() {
        let at = [centre[0], pos[1] as f64 + 1.2, centre[2]];
        level.send_particles(
            host,
            &ParticleOptions::simple(*note),
            None,
            at,
            [0.0; 3],
            0.0,
            1,
        );
    }
    let Some(dimension) = level.dimension().id(host) else {
        return 0;
    };
    let now = level.game_time(host).unwrap_or(0);
    let key = format!("{dimension}@{},{},{}", pos[0], pos[1], pos[2]);
    {
        let mut last = LAST_RALLY.lock().unwrap();
        if !rally_ready(last.get(&key).copied(), now) {
            return 0;
        }
        last.insert(key, now);
    }
    let min = [centre[0] - RANGE, centre[1] - RANGE, centre[2] - RANGE];
    let max = [centre[0] + RANGE, centre[1] + RANGE, centre[2] + RANGE];
    let strength = host.effect_key("minecraft:strength");
    let mut rallied = 0;
    for entity in level.entities_in(host, min, max).unwrap_or_default() {
        let Some(at) = entity.position(host) else {
            continue;
        };
        let d2 =
            (at[0] - centre[0]).powi(2) + (at[1] - centre[1]).powi(2) + (at[2] - centre[2]).powi(2);
        if d2 > RANGE * RANGE {
            continue;
        }
        let Some(living) = host.living(entity) else {
            continue;
        };
        if !living.alive(host).unwrap_or(false) {
            continue;
        }
        let kind = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
        let player = if kind == "minecraft:player" {
            entity.uuid(host)
        } else {
            None
        };
        let half_orc = player.is_some_and(|uuid| {
            CHARACTER
                .get(host, mod_api::Holder::Player(uuid))
                .is_ok_and(|c| c.race == DndRace::HalfOrc)
        });
        if !ORCS.contains(&kind.as_str()) && !half_orc {
            continue;
        }
        if let Some(strength) = strength {
            living.add_effect(
                host,
                &ActiveEffect::new(strength, RALLY_TICKS, 0, false, true, true),
            );
        }
        rallied += 1;
        if half_orc && let Some(uuid) = player {
            let line = colored(
                mod_api::Text::translate("message.dndclasses.war_drum.rally", vec![]),
                "dark_red",
            );
            super::action_bar(host, uuid, line);
            // TODO(merge): campaign — `WarDrumBlock.onRally(drummer, rallied)`.
            let _ = drummer;
        }
    }
    rallied
}

struct WarDrum;

#[mod_api::horizon_part]
impl mod_api::BlockPart for WarDrum {
    /// Right click beats it. Java also beats on left click (`onBlockBreakStart`).
    /// TODO(horizon-api): a block attack-start hook for the left-click beat.
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let level = host.level(&super::dim_id(event.click.dimension))?;
        beat(host, level, event.click.pos, event.click.player);
        Some(InteractionResult::Success)
    }
}

// ---- stake wall --------------------------------------------------------------------------

/// Java `StakeWallBlock.outside`: whether `entity_at` is on the `facing` (outer) side of the
/// block's centre.
pub fn outside(facing: mod_api::Direction, pos: [i32; 3], entity_at: [f64; 3]) -> bool {
    let o = offset(facing);
    let dx = entity_at[0] - (pos[0] as f64 + 0.5);
    let dz = entity_at[2] - (pos[2] as f64 + 0.5);
    dx * o[0] as f64 + dz * o[2] as f64 > 0.0
}

struct StakeWall;

#[mod_api::horizon_part]
impl mod_api::BlockPart for StakeWall {
    /// The stakes point the way the player looks (Java `getPlacementState`).
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let facing = horizontal_facing(event.context.yaw);
        with(level, event.state, "facing", dir_name(facing)).map(Some)
    }

    /// 1 damage (`dndclasses:stake`) to a living thing pushing in from outside, unless it is an orc
    /// or goblin warrior. Creative players aren't hurt by the write; spectators don't collide.
    /// TODO(horizon-api): `EntityWrite::Hurt` takes no damage type, so the `dndclasses:stake` death
    /// message can't be used.
    fn entity_inside(&self, level: &mut dyn LevelRandomHost, event: &mut EntityInsideEvent<'_>) {
        if level.is_client_side() || ORCS.contains(&event.kind) || event.kind == GOBLIN_WARRIOR {
            return;
        }
        let Some(entity) = level.swept_entity() else {
            return;
        };
        if !entity.living {
            return;
        }
        let Some(facing) = prop(level, event.state, "facing").and_then(|f| parse_dir(&f)) else {
            return;
        };
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        if outside(facing, pos, entity.position) {
            event.effects.run_after(
                InsideEffect::Extinguish,
                EntityWrite::Hurt {
                    source: None,
                    amount: STAKE_DAMAGE,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::Direction;

    #[test]
    fn rally_cooldown() {
        assert!(rally_ready(None, 0));
        assert!(!rally_ready(Some(100), 100 + RALLY_COOLDOWN - 1));
        assert!(rally_ready(Some(100), 100 + RALLY_COOLDOWN));
    }

    #[test]
    fn stake_outside_face() {
        let pos = [10, 64, 10];
        assert!(outside(Direction::North, pos, [10.5, 64.0, 10.2]));
        assert!(!outside(Direction::North, pos, [10.5, 64.0, 10.8]));
        assert!(outside(Direction::East, pos, [10.9, 64.0, 10.5]));
        assert!(!outside(Direction::East, pos, [10.5, 64.0, 10.5]));
    }
}
