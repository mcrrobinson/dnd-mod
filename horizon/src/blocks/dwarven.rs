//! Dwarven fortress blocks (Java `Blocks/dwarven/`).
//!
//! - Clan Crest, Ancestor Statue, Ale Keg Wall (`CarvedFaceBlock`): the glazed-terracotta template already
//!   faces whoever placed them, so they have no part.
//! - Treasury Coin Pile (`CoinPileBlock`): the snow template with no random ticks; declaration only.
//! - Runic Corbel and the vertical slab: placed against the side of a block they take that side's facing,
//!   on top or underneath they face the placer.
//! - Runic Column: `part` follows the columns above and below (single / base / shaft / capital).
//! - Waystone: two blocks tall; using it names the hold and your standing with the Mountain Dwarves.

use mod_api::{
    BlockState, Direction, InteractionResult, LevelHost, LevelTicksHost, OnBlockPlacedByEvent,
    OnDestroyedByPlayerEvent, ServerHost, StateForPlacementEvent, Text, UpdateShapeEvent,
    UseWithoutItemEvent,
};

use super::{
    air, dir_name, horizontal_facing, is_air, is_block, notify_all, opposite, prop, step, with,
};
use crate::items::colored;

pub const RUNIC_CORBEL: &str = "dndclasses:runic_corbel";
pub const VERTICAL_SLAB: &str = "dndclasses:runic_deepslate_brick_vertical_slab";
pub const RUNIC_COLUMN: &str = "dndclasses:runic_column";
pub const WAYSTONE: &str = "dndclasses:waystone";
/// How many clan names there are (`block.dndclasses.waystone.clan.<n>`).
pub const CLANS: u64 = 16;
const MOUNTAIN_DWARVES: &str = "dndclasses:mountain_dwarves";

pub fn register(r: &mut dyn mod_api::Registrar) {
    super::on_block(r, RUNIC_CORBEL, WallFacing);
    super::on_block(r, VERTICAL_SLAB, WallFacing);
    super::on_block(r, RUNIC_COLUMN, Column);
    super::on_block(r, WAYSTONE, Waystone);
    super::on_item(r, WAYSTONE, WaystoneItem);
}

fn horizontal(d: Direction) -> bool {
    !matches!(d, Direction::Up | Direction::Down)
}

/// Java `RunicCorbelBlock` / `VerticalSlabBlock.getPlacementState`.
pub fn wall_facing(face: Direction, yaw: f32) -> Direction {
    if horizontal(face) {
        face
    } else {
        opposite(horizontal_facing(yaw))
    }
}

struct WallFacing;

#[mod_api::horizon_part]
impl mod_api::BlockPart for WallFacing {
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let facing = wall_facing(event.context.face, event.context.yaw);
        with(level, event.state, "facing", dir_name(facing)).map(Some)
    }
}

/// Java `RunicColumnBlock.Part.of`.
pub fn column_part(above: bool, below: bool) -> &'static str {
    match (above, below) {
        (true, true) => "shaft",
        (true, false) => "base",
        (false, true) => "capital",
        (false, false) => "single",
    }
}

fn column_state(level: &dyn LevelHost, state: BlockState, pos: [i32; 3]) -> Option<BlockState> {
    let is_column = |p: [i32; 3]| {
        level
            .block_state(p)
            .is_some_and(|s| is_block(level, s, RUNIC_COLUMN))
    };
    let part = column_part(
        is_column([pos[0], pos[1] + 1, pos[2]]),
        is_column([pos[0], pos[1] - 1, pos[2]]),
    );
    with(level, state, "part", part)
}

struct Column;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Column {
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let p = event.context.pos;
        column_state(level, event.state, [p.x, p.y, p.z]).map(Some)
    }

    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        if horizontal(event.direction) {
            return None;
        }
        let p = event.pos;
        column_state(level, event.state, [p.x, p.y, p.z])
    }
}

struct WaystoneItem;

#[mod_api::horizon_part]
impl mod_api::ItemPart for WaystoneItem {
    /// The top half (Java `onPlaced`).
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

/// Java `MathHelper.hashCode(x, y, z)`.
pub fn mc_hash(x: i32, y: i32, z: i32) -> i64 {
    let mut l = i64::from(x.wrapping_mul(3_129_871))
        ^ i64::from(z).wrapping_mul(116_129_781)
        ^ i64::from(y);
    l = l
        .wrapping_mul(l)
        .wrapping_mul(42_317_861)
        .wrapping_add(l.wrapping_mul(11));
    l >> 16
}

/// The clan named on the stone whose lower block is at `pos` (Java `WaystoneBlock.clanName`).
pub fn clan_index(pos: [i32; 3]) -> u64 {
    ((mc_hash(pos[0], pos[1], pos[2]) as u64) >> 16) % CLANS
}

struct Waystone;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Waystone {
    /// Needs room for the top half (Java `getPlacementState`); faces the placer (the template's facing).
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
        let facing = opposite(horizontal_facing(event.context.yaw));
        let state = with(level, event.state, "facing", dir_name(facing))?;
        with(level, state, "half", "lower").map(Some)
    }

    /// Either half goes when the other does (Java `getStateForNeighborUpdate`).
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
            return None;
        }
        let other_half = if lower { "upper" } else { "lower" };
        let ok = is_block(level, event.neighbour, WAYSTONE)
            && prop(level, event.neighbour, "half").as_deref() == Some(other_half);
        if ok { None } else { air(level) }
    }

    /// In creative, breaking the top takes the bottom without dropping it, as for doors.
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
        if super::prop_in_string(&text, "half").as_deref() != Some("upper") {
            return None;
        }
        let below = step(event.pos, Direction::Down);
        let level = player.level(host)?;
        let is_lower = level
            .block_state(host, below)
            .and_then(|s| host.block_state_string(s))
            .is_some_and(|t| t.starts_with(WAYSTONE) && t.contains("half=lower"));
        if is_lower && let Some(air) = host.block_state_id("minecraft:air") {
            let _ = level.set_block(
                host,
                below,
                air,
                notify_all() | mod_api::BlockUpdateFlags::SUPPRESS_DROPS,
            );
        }
        None
    }

    /// Names the hold and the player's standing with the Mountain Dwarves (Java `onUse`).
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let player = host.player(click.player)?;
        let upper = host
            .block_state_string(event.state)
            .is_some_and(|t| t.contains("half=upper"));
        let lower = if upper {
            step(click.pos, Direction::Down)
        } else {
            click.pos
        };
        let clan = Text::translate(
            format!("block.dndclasses.waystone.clan.{}", clan_index(lower)),
            vec![],
        );
        let _ = player.tell(
            host,
            colored(
                Text::translate("block.dndclasses.waystone.hold", vec![clan]),
                "gold",
            ),
        );
        if let Some(dwarves) = crate::faction::get(MOUNTAIN_DWARVES) {
            let tier = crate::faction::tier_with(host, player.uuid(), &dwarves);
            let line = Text::translate(
                "block.dndclasses.waystone.standing",
                vec![dwarves.display_name(), tier.display_name()],
            );
            let _ = player.tell(host, line);
        }
        Some(InteractionResult::Consume)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_parts() {
        assert_eq!(column_part(false, false), "single");
        assert_eq!(column_part(true, false), "base");
        assert_eq!(column_part(true, true), "shaft");
        assert_eq!(column_part(false, true), "capital");
    }

    #[test]
    fn wall_facing_takes_the_side_or_faces_the_placer() {
        assert_eq!(wall_facing(Direction::East, 0.0), Direction::East);
        // Looking south (yaw 0) and placing on top: faces north, towards the placer.
        assert_eq!(wall_facing(Direction::Up, 0.0), Direction::North);
    }

    #[test]
    fn clan_names_are_stable_and_in_range() {
        assert_eq!(mc_hash(0, 0, 0), 0);
        for pos in [[0, 64, 0], [-1200, 70, 3456], [i32::MAX, -64, i32::MIN]] {
            assert!(clan_index(pos) < CLANS);
            assert_eq!(clan_index(pos), clan_index(pos));
        }
    }
}
