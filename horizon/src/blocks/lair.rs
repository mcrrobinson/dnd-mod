//! Dragon lair and kobold warren blocks (Java `Blocks/lair/`, `KoboldEggClutchBlock`).
//!
//! - Shed Scales Piles (`ScalePileBlock`): the snow template, but they lie on ice too and only stack on a
//!   full pile.
//! - Fulgurite Spike: stands on anything with a solid top and breaks when that goes.
//! - Kobold Egg Clutch: needs solid ground; breaking one is a crime under the warren law (campaign).
//!
//! TODO(horizon-api): `can_survive` gets a `LevelHost` with no face-sturdiness query
//! (`isSideSolidFullSquare` / `sideCoversSmallSquare`), so "solid ground" here is "a block that isn't air,
//! fluid or a plant-like non-collider" by tag: see [`solid_below`].

use mod_api::{
    BlockState, CanSurviveEvent, Direction, LevelHost, LevelTicksHost, OnDestroyedByPlayerEvent,
    ServerHost, UpdateShapeEvent,
};

use super::{air, is_air, is_block, prop_int};

pub const SCALE_PILES: [&str; 3] = [
    "dndclasses:storm_scale_pile",
    "dndclasses:frost_scale_pile",
    "dndclasses:red_scale_pile",
];
pub const FULGURITE_SPIKE: &str = "dndclasses:fulgurite_spike";
pub const KOBOLD_EGG_CLUTCH: &str = "dndclasses:kobold_egg_clutch";
pub const MAX_LAYERS: i32 = 8;

/// Tags of blocks that don't give a solid top, for the stand-in sturdiness check.
const NOT_SOLID_TAGS: [&str; 6] = [
    "minecraft:replaceable",
    "minecraft:leaves",
    "minecraft:flowers",
    "minecraft:saplings",
    "minecraft:slabs",
    "minecraft:fences",
];

pub fn register(r: &mut dyn mod_api::Registrar) {
    for id in SCALE_PILES {
        super::on_block(r, id, ScalePile(id));
    }
    super::on_block(r, FULGURITE_SPIKE, NeedsGround);
    super::on_block(r, KOBOLD_EGG_CLUTCH, EggClutch);
}

/// Stand-in for a sturdy top face below `pos`.
pub fn solid_below(level: &dyn LevelHost, pos: [i32; 3]) -> bool {
    let below = [pos[0], pos[1] - 1, pos[2]];
    let Some(state) = level.block_state(below) else {
        return false;
    };
    if is_air(level, state)
        || level
            .state_fluid_state(state)
            .is_some_and(|f| f.amount > 0 && f.source)
    {
        return false;
    }
    !NOT_SOLID_TAGS
        .iter()
        .any(|t| level.block_in_tag(state.block(), t).unwrap_or(false))
}

fn at(pos: mod_api::BlockPos) -> [i32; 3] {
    [pos.x, pos.y, pos.z]
}

struct ScalePile(&'static str);

#[mod_api::horizon_part]
impl mod_api::BlockPart for ScalePile {
    /// Java `ScalePileBlock.canPlaceAt`: on a full pile of the same scales, or on solid ground (ice too).
    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let pos = at(event.pos);
        let below = level.block_state([pos[0], pos[1] - 1, pos[2]])?;
        if is_block(level, below, self.0) {
            return Some(prop_int(level, below, "layers") == Some(MAX_LAYERS));
        }
        let ice = level
            .block_in_tag(below.block(), "minecraft:ice")
            .unwrap_or(false);
        Some(ice || solid_below(level, pos))
    }
}

/// Breaks when the block below goes (Java `getStateForNeighborUpdate`).
fn break_unsupported(
    level: &mut dyn LevelTicksHost,
    event: &UpdateShapeEvent,
) -> Option<BlockState> {
    if event.direction != Direction::Down || solid_below(level, at(event.pos)) {
        return None;
    }
    air(level)
}

struct NeedsGround;

#[mod_api::horizon_part]
impl mod_api::BlockPart for NeedsGround {
    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        Some(solid_below(level, at(event.pos)))
    }

    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        break_unsupported(level, event)
    }
}

struct EggClutch;

#[mod_api::horizon_part]
impl mod_api::BlockPart for EggClutch {
    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        Some(solid_below(level, at(event.pos)))
    }

    /// TODO(merge): campaign — Java `KoboldWarrenLaw.eggClutchBroken(player, pos)`: -30 Kobold Tribes
    /// standing, and the warren turns on a player a kobold saw do it.
    fn on_destroyed_by_player(
        &self,
        host: &mut dyn ServerHost,
        event: &mut OnDestroyedByPlayerEvent<'_>,
    ) -> Option<bool> {
        if let Some(player) = host.player(event.player) {
            log::info!(
                "[Warren] {} broke a kobold egg clutch at {:?}",
                player.name(host).unwrap_or_default(),
                event.pos
            );
        }
        None
    }
}
