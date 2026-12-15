//! Elven blocks (Java `Blocks/elven/`): the Moonpetal, a flower that opens at night. Its suspicious
//! stew effect (night vision, 5 s) is the declaration's. Glimmercap, rope planks and the rest are
//! decorative. The Sylvan Glyph Stone is two blocks tall, placed and broken as one like a door (Java
//! `SylvanGlyphStoneBlock`); the Java has no glyph network behind it, and the loot table drops it from the
//! lower half only.

use std::sync::OnceLock;

use mod_api::{
    BlockKey, BlockState, BlockUpdateFlags, CanSurviveEvent, Direction, Flow, ItemPart,
    LevelDimension, LevelHost, LevelTicksHost, LevelWriteHost, OnBlockPlacedByEvent,
    OnDestroyedByPlayerEvent, RandomTickEvent, ServerHost, StateForPlacementEvent, TickBlockEvent,
    UpdateShapeEvent,
};

use super::{
    air, day_time, defer_tick, dim_id, is_air, is_block, notify_all, notify_listeners, prop,
    prop_bool, prop_in_string, step, with,
};

pub const MOONPETAL: &str = "dndclasses:moonpetal";
pub const SYLVAN_GLYPH_STONE: &str = "dndclasses:sylvan_glyph_stone";
pub const CHECK_TICKS: i32 = 200;

static KEY: OnceLock<BlockKey> = OnceLock::new();

pub fn register(r: &mut dyn mod_api::Registrar) {
    let key = r.block_key(MOONPETAL);
    let _ = KEY.set(key);
    r.block_part(key, Moonpetal);
    super::on_item(r, MOONPETAL, MoonpetalItem);
    super::on_block(r, SYLVAN_GLYPH_STONE, GlyphStone);
    super::on_item(r, SYLVAN_GLYPH_STONE, GlyphStoneItem);
}

/// Java `MoonpetalBlock.isNight`: a dimension with a sky and a moving sun, time 13000 to 22999.
/// The Nether and End have fixed time.
/// TODO(horizon-api): read `has_skylight`/`fixed_time` from the dimension type for custom dimensions.
pub fn is_night(dimension: LevelDimension, day_time: Option<i64>) -> bool {
    if matches!(dimension, LevelDimension::Nether | LevelDimension::End) {
        return false;
    }
    day_time.is_some_and(|t| (13000..23000).contains(&(t % 24000)))
}

fn update(
    level: &mut dyn LevelWriteHost,
    dimension: LevelDimension,
    pos: [i32; 3],
    state: BlockState,
) {
    let night = is_night(dimension, day_time(&dim_id(dimension)));
    if prop_bool(level, state, "open") != night
        && let Some(next) = with(level, state, "open", if night { "true" } else { "false" })
    {
        level.set_block(pos, next, notify_listeners());
    }
}

struct Moonpetal;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Moonpetal {
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let night = is_night(event.dimension, day_time(&dim_id(event.dimension)));
        Some(with(
            level,
            event.state,
            "open",
            if night { "true" } else { "false" },
        ))
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        update(level, event.dimension, pos, event.state);
        if let Some(key) = KEY.get() {
            level.schedule_block_tick(pos, *key, CHECK_TICKS);
        }
        Flow::Cancel
    }

    fn random_tick(&self, level: &mut dyn LevelWriteHost, event: &mut RandomTickEvent) -> Flow {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        update(level, event.dimension, pos, event.state);
        if let Some(key) = KEY.get() {
            level.schedule_block_tick(pos, *key, CHECK_TICKS);
        }
        Flow::Cancel
    }
}

/// Starts the check loop when planted (Java `onBlockAdded`).
struct MoonpetalItem;

#[mod_api::horizon_part]
impl ItemPart for MoonpetalItem {
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        let Some(dimension) = event
            .placer
            .and_then(|p| p.dimension(host))
            .map(|d| d.to_string())
        else {
            return;
        };
        defer_tick(host, &dimension, event.pos, MOONPETAL, CHECK_TICKS);
    }
}

/// Java `SylvanGlyphStoneBlock`.
struct GlyphStone;

#[mod_api::horizon_part]
impl mod_api::BlockPart for GlyphStone {
    /// Needs room for the upper half (Java `getPlacementState`).
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let p = event.context.pos;
        if p.y >= level.min_y() + level.height() - 1 {
            return Some(None);
        }
        let above = level.block_state([p.x, p.y + 1, p.z])?;
        let room = is_air(level, above)
            || level
                .block_in_tag(above.block(), "minecraft:replaceable")
                .unwrap_or(false);
        if !room {
            return Some(None);
        }
        with(level, event.state, "half", "lower").map(Some)
    }

    /// Java `canPlaceAt`: the upper half on the lower, the lower on a sturdy floor.
    /// TODO(horizon-api): no face-sturdiness query in a part's `LevelHost`; `lair::solid_below`
    /// stands in for `isSideSolidFullSquare` (GAPS.md).
    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let p = [event.pos.x, event.pos.y, event.pos.z];
        if prop(level, event.state, "half").as_deref() == Some("upper") {
            let below = level.block_state(step(p, Direction::Down))?;
            return Some(
                is_block(level, below, SYLVAN_GLYPH_STONE)
                    && prop(level, below, "half").as_deref() == Some("lower"),
            );
        }
        Some(super::lair::solid_below(level, p))
    }

    /// Either half goes when the other does, and the lower one when the ground under it goes
    /// (Java `getStateForNeighborUpdate`).
    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        let lower = prop(level, event.state, "half").as_deref() != Some("upper");
        let toward_other = if lower {
            Direction::Up
        } else {
            Direction::Down
        };
        if event.direction != toward_other {
            let p = [event.pos.x, event.pos.y, event.pos.z];
            if lower && event.direction == Direction::Down && !super::lair::solid_below(level, p) {
                return air(level);
            }
            return None;
        }
        let other_half = if lower { "upper" } else { "lower" };
        let ok = is_block(level, event.neighbour, SYLVAN_GLYPH_STONE)
            && prop(level, event.neighbour, "half").as_deref() == Some(other_half);
        if ok { None } else { air(level) }
    }

    /// Breaking the upper half in creative removes the lower without dropping it (Java `onBreak`).
    /// TODO(horizon-api): the Java also plays the lower half's break effect (level event 2001 with the
    /// state's raw id); the API has no raw state id (GAPS.md).
    fn on_destroyed_by_player(
        &self,
        host: &mut dyn ServerHost,
        event: &mut OnDestroyedByPlayerEvent<'_>,
    ) -> Option<bool> {
        let player = host.player(event.player)?;
        if !super::is_creative(host, player) {
            return None;
        }
        let text = host.block_state_string(event.state)?;
        if prop_in_string(&text, "half").as_deref() != Some("upper") {
            return None;
        }
        let below = step(event.pos, Direction::Down);
        let level = player.level(host)?;
        let is_lower = level
            .block_state(host, below)
            .and_then(|s| host.block_state_string(s))
            .is_some_and(|t| t.starts_with(SYLVAN_GLYPH_STONE) && t.contains("half=lower"));
        if is_lower && let Some(air) = host.block_state_id("minecraft:air") {
            let _ = level.set_block(
                host,
                below,
                air,
                notify_all() | BlockUpdateFlags::SUPPRESS_DROPS,
            );
        }
        None
    }
}

/// Sets the upper half (Java `onPlaced`).
struct GlyphStoneItem;

#[mod_api::horizon_part]
impl ItemPart for GlyphStoneItem {
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        let Some(level) = event.placer.and_then(|p| p.level(host)) else {
            return;
        };
        let Some(text) = host.block_state_string(event.state) else {
            return;
        };
        let upper = text.replace("half=lower", "half=upper");
        if let Some(state) = host.block_state_id(&upper) {
            let _ = level.set_block(host, step(event.pos, Direction::Up), state, notify_all());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_window() {
        let o = LevelDimension::Overworld;
        assert!(!is_night(o, Some(12999)));
        assert!(is_night(o, Some(13000)));
        assert!(is_night(o, Some(22999)));
        assert!(!is_night(o, Some(23000)));
        assert!(is_night(o, Some(24000 * 5 + 18000)));
        assert!(!is_night(LevelDimension::Nether, Some(18000)));
        assert!(!is_night(o, None));
    }
}
