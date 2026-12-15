//! Cogwork blocks (Java `Blocks/ClockfaceBlock`): a clock whose `hour` hand follows the time of
//! day, ticking over on the hour. Pipework, lenses and the other Cogsdeep blocks only orient
//! themselves on placement (declarations).

use std::sync::OnceLock;

use mod_api::{
    BlockKey, BlockState, Flow, ItemPart, LevelHost, LevelWriteHost, OnBlockPlacedByEvent,
    RandomTickEvent, ServerHost, StateForPlacementEvent, TickBlockEvent,
};

use super::{
    day_time, defer_tick, dim_id, dir_name, horizontal_facing, notify_listeners, opposite,
    prop_int, with,
};

pub const CLOCKFACE: &str = "dndclasses:clockface";
pub const HOUR_TICKS: i64 = 1000;

static KEY: OnceLock<BlockKey> = OnceLock::new();

pub fn register(r: &mut dyn mod_api::Registrar) {
    let key = r.block_key(CLOCKFACE);
    let _ = KEY.set(key);
    r.block_part(key, Clockface);
    super::on_item(r, CLOCKFACE, ClockfaceItem);
}

/// Java `ClockfaceBlock.hourOf`: the hand's hour, 0 to 11, with dawn (time 0) at 6.
pub fn hour_of(day_time: i64) -> i32 {
    ((day_time.rem_euclid(24000) / HOUR_TICKS + 6) % 12) as i32
}

/// Ticks to the next hour, plus one (Java `scheduleNext`).
pub fn ticks_to_next_hour(day_time: i64) -> i32 {
    (HOUR_TICKS - day_time.rem_euclid(HOUR_TICKS)) as i32 + 1
}

fn update(level: &mut dyn LevelWriteHost, dimension: &str, pos: [i32; 3], state: BlockState) {
    let Some(time) = day_time(dimension) else {
        return;
    };
    let hour = hour_of(time);
    if prop_int(level, state, "hour") != Some(hour)
        && let Some(next) = with(level, state, "hour", &hour.to_string())
    {
        level.set_block(pos, next, notify_listeners());
    }
}

fn schedule_next(level: &mut dyn LevelWriteHost, dimension: &str, pos: [i32; 3]) {
    // Before the first server tick there is no clock: try again in a second.
    let delay = day_time(dimension).map_or(20, ticks_to_next_hour);
    if let Some(key) = KEY.get() {
        level.schedule_block_tick(pos, *key, delay);
    }
}

struct Clockface;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Clockface {
    /// Faces the player, showing the hour now (Java `getPlacementState`).
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let facing = opposite(horizontal_facing(event.context.yaw));
        let state = with(level, event.state, "facing", dir_name(facing))?;
        let hour = day_time(&dim_id(event.dimension)).map_or(0, hour_of);
        Some(with(level, state, "hour", &hour.to_string()))
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let dimension = dim_id(event.dimension);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        update(level, &dimension, pos, event.state);
        schedule_next(level, &dimension, pos);
        Flow::Cancel
    }

    /// Catches a clock whose scheduled tick was lost. Vanilla's queue keeps the earlier of two
    /// ticks for one block, so rescheduling here is harmless (Java checks `isQueued` first).
    fn random_tick(&self, level: &mut dyn LevelWriteHost, event: &mut RandomTickEvent) -> Flow {
        let dimension = dim_id(event.dimension);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        update(level, &dimension, pos, event.state);
        schedule_next(level, &dimension, pos);
        Flow::Cancel
    }
}

/// Starts the hourly tick when placed (Java `onBlockAdded`).
struct ClockfaceItem;

#[mod_api::horizon_part]
impl ItemPart for ClockfaceItem {
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        let Some(dimension) = event
            .placer
            .and_then(|p| p.dimension(host))
            .map(|d| d.to_string())
        else {
            return;
        };
        defer_tick(host, &dimension, event.pos, CLOCKFACE, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_follow_the_day() {
        assert_eq!(hour_of(0), 6);
        assert_eq!(hour_of(5999), 11);
        assert_eq!(hour_of(6000), 0);
        assert_eq!(hour_of(18000), 0);
        assert_eq!(hour_of(23999), 5);
        assert_eq!(hour_of(24000 * 3 + 1000), 7);
        assert_eq!(hour_of(-1000), 5);
    }

    #[test]
    fn next_hour_delay() {
        assert_eq!(ticks_to_next_hour(0), 1001);
        assert_eq!(ticks_to_next_hour(999), 2);
        assert_eq!(ticks_to_next_hour(12_345), 656);
    }
}
