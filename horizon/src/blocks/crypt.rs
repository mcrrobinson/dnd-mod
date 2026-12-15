//! Crypt blocks (Java `Blocks/SarcophagusBlock`): a two-block coffin whose `occupied` sleeper wakes
//! as a zombie when opened, unless the opener walks with the dead. The rest of the crypt set
//! (reliefs, niches, candles) is decorative.

use mod_api::{
    BlockState, Compound, Direction, InteractionResult, IsPathfindableEvent, ItemPart, LevelHost,
    LevelTicksHost, OnBlockPlacedByEvent, OnDestroyedByPlayerEvent, PistonPushReactionEvent,
    PushReaction, ServerHost, SoundSource, StateForPlacementEvent, Tag, Text, UpdateShapeEvent,
    UseWithoutItemEvent,
};

use super::{
    action_bar, air, dir_name, horizontal_facing, is_air, is_block, notify_all, opposite,
    parse_dir, prop, prop_bool, step, with, yaw_of,
};
use crate::core::{CHARACTER, DndClass};

pub const SARCOPHAGUS: &str = "dndclasses:sarcophagus";
pub const WAKE_SOUND: &str = "minecraft:block.grindstone.use";
pub const WAKE_VOLUME: f32 = 1.0;
pub const WAKE_PITCH: f32 = 0.6;
pub const SLEEPER: &str = "minecraft:zombie";

pub fn register(r: &mut dyn mod_api::Registrar) {
    super::on_block(r, SARCOPHAGUS, Sarcophagus);
    super::on_item(r, SARCOPHAGUS, SarcophagusItem);
}

/// `BedBlock.getDirectionTowardsOtherPart`: from the foot, the head is `facing`; from the head,
/// the foot is behind it.
pub fn toward_other_part(head: bool, facing: Direction) -> Direction {
    if head { opposite(facing) } else { facing }
}

/// Java `CryptSleepers.undeadAllied`: a Necromancer (TODO(merge): systems — or one in the
/// player's party within the escort radius).
fn undead_allied(host: &mut dyn ServerHost, player: u128) -> bool {
    CHARACTER
        .get(host, mod_api::Holder::Player(player))
        .is_ok_and(|c| c.class == DndClass::Necromancer)
}

struct Sarcophagus;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Sarcophagus {
    /// Foot where clicked, facing the way the player looks; the head goes one block on and must be
    /// free (Java `getPlacementState`).
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let facing = horizontal_facing(event.context.yaw);
        let p = event.context.pos;
        let head = step([p.x, p.y, p.z], facing);
        if !level.block_state(head).is_some_and(|s| is_air(level, s)) {
            return Some(None);
        }
        let state = with(level, event.state, "facing", dir_name(facing))?;
        Some(with(level, state, "part", "foot"))
    }

    /// Each half needs the other (Java `getStateForNeighborUpdate`, as the bed's), and the two
    /// keep the same `occupied`.
    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        let head = prop(level, event.state, "part").as_deref() == Some("head");
        let facing = parse_dir(&prop(level, event.state, "facing")?)?;
        if event.direction != toward_other_part(head, facing) {
            return None;
        }
        let other_ok = is_block(level, event.neighbour, SARCOPHAGUS)
            && prop(level, event.neighbour, "part").as_deref()
                == Some(if head { "foot" } else { "head" });
        if !other_ok {
            return air(level);
        }
        let occupied = prop_bool(level, event.neighbour, "occupied");
        if occupied == prop_bool(level, event.state, "occupied") {
            return None;
        }
        with(
            level,
            event.state,
            "occupied",
            if occupied { "true" } else { "false" },
        )
    }

    /// Open it: an occupied sarcophagus wakes its sleeper (Java `onUse`).
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let level = host.level(&super::dim_id(click.dimension))?;
        let state = event.state;
        let text = host.block_state_string(state)?;
        if super::prop_in_string(&text, "occupied").as_deref() != Some("true") {
            return Some(InteractionResult::Pass);
        }
        let player = host.player(click.player)?;
        let creative = super::is_creative(host, player);
        if !creative && undead_allied(host, click.player) {
            action_bar(
                host,
                click.player,
                Text::translate("block.dndclasses.sarcophagus.sleeps", vec![]),
            );
            return Some(InteractionResult::Consume);
        }
        let facing = super::prop_in_string(&text, "facing")
            .and_then(|f| parse_dir(&f))
            .unwrap_or(Direction::North);
        let is_head = super::prop_in_string(&text, "part").as_deref() == Some("head");
        let head = if is_head {
            click.pos
        } else {
            step(click.pos, facing)
        };
        let foot = step(head, opposite(facing));
        for at in [foot, head] {
            let Some(s) = level.block_state(host, at) else {
                continue;
            };
            let still = host
                .block_state_string(s)
                .is_some_and(|t| t.starts_with(SARCOPHAGUS));
            if still
                && let Some(empty) = host
                    .block_state_string(s)
                    .map(|t| t.replace("occupied=true", "occupied=false"))
                && let Some(empty) = host.block_state_id(&empty)
            {
                let _ = level.set_block(host, at, empty, notify_all());
            }
        }
        let at = [
            head[0] as f64 + 0.5,
            head[1] as f64 + 1.0,
            head[2] as f64 + 0.5,
        ];
        level.play_sound(
            host,
            WAKE_SOUND,
            super::centre(head),
            SoundSource::Blocks,
            WAKE_VOLUME,
            WAKE_PITCH,
        );
        let mut nbt = Compound::new();
        nbt.insert(
            "Rotation".into(),
            Tag::List(vec![
                Tag::Float(yaw_of(opposite(facing)).to_bits()),
                Tag::Float(0.0f32.to_bits()),
            ]),
        );
        nbt.insert("PersistenceRequired".into(), Tag::Byte(1));
        let dimension = super::dim_id(click.dimension);
        let spectator = player.is_spectator(host).unwrap_or(false);
        if let Some(id) = host.summon(&dimension, SLEEPER, at, nbt)
            && !creative
            && !spectator
            && let Some(entity) = host.entity(id)
            && let Some(mob) = host.mob(entity)
            && let Some(target) = host.living(player.entity())
        {
            mob.set_target(host, Some(target));
        }
        Some(InteractionResult::Consume)
    }

    /// Breaking the foot in creative takes the head without drops (Java `onBreak`, as the bed's).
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
        if super::prop_in_string(&text, "part").as_deref() != Some("foot") {
            return None;
        }
        let facing = super::prop_in_string(&text, "facing").and_then(|f| parse_dir(&f))?;
        let head = step(event.pos, facing);
        let level = player.level(host)?;
        let is_head = level
            .block_state(host, head)
            .and_then(|s| host.block_state_string(s))
            .is_some_and(|t| t.starts_with(SARCOPHAGUS) && t.contains("part=head"));
        if is_head && let Some(air) = host.block_state_id("minecraft:air") {
            let _ = level.set_block(
                host,
                head,
                air,
                notify_all() | mod_api::BlockUpdateFlags::SUPPRESS_DROPS,
            );
        }
        None
    }

    /// Java `getPistonBehavior`: DESTROY.
    fn piston_push_reaction(&self, _event: &mut PistonPushReactionEvent) -> Option<PushReaction> {
        Some(PushReaction::Popped)
    }

    fn is_pathfindable(&self, _host: &dyn mod_api::Host, event: &mut IsPathfindableEvent) {
        event.pathfindable = false;
    }
}

/// Places the head half (Java `onPlaced`).
struct SarcophagusItem;

#[mod_api::horizon_part]
impl ItemPart for SarcophagusItem {
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        let Some(placer) = event.placer else { return };
        let Some(level) = placer.level(host) else {
            return;
        };
        let Some(text) = host.block_state_string(event.state) else {
            return;
        };
        let Some(facing) = super::prop_in_string(&text, "facing").and_then(|f| parse_dir(&f))
        else {
            return;
        };
        let head = text.replace("part=foot", "part=head");
        if let Some(head_state) = host.block_state_id(&head) {
            let _ = level.set_block(host, step(event.pos, facing), head_state, notify_all());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_part_direction() {
        assert_eq!(toward_other_part(false, Direction::North), Direction::North);
        assert_eq!(toward_other_part(true, Direction::North), Direction::South);
        assert_eq!(toward_other_part(true, Direction::East), Direction::West);
    }
}
