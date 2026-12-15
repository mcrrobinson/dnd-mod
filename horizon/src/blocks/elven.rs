//! Elven blocks (Java `Blocks/elven/`): the Moonpetal, a flower that opens at night. Its suspicious
//! stew effect (night vision, 5 s) is the declaration's. Glimmercap, rope planks and the rest are
//! decorative.
//! TODO(port): `SylvanGlyphStoneBlock` as a two-high block (placing the upper half, breaking both; GAPS.md). The
//! Java has no glyph network behind it.

use std::sync::OnceLock;

use mod_api::{
    BlockKey, BlockState, Flow, ItemPart, LevelDimension, LevelHost, LevelWriteHost,
    OnBlockPlacedByEvent, RandomTickEvent, ServerHost, StateForPlacementEvent, TickBlockEvent,
};

use super::{day_time, defer_tick, dim_id, notify_listeners, prop_bool, with};

pub const MOONPETAL: &str = "dndclasses:moonpetal";
pub const CHECK_TICKS: i32 = 200;

static KEY: OnceLock<BlockKey> = OnceLock::new();

pub fn register(r: &mut dyn mod_api::Registrar) {
    let key = r.block_key(MOONPETAL);
    let _ = KEY.set(key);
    r.block_part(key, Moonpetal);
    super::on_item(r, MOONPETAL, MoonpetalItem);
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
