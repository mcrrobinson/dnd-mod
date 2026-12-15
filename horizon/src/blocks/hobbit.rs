//! Hobbit blocks (Java `Blocks/hobbit/`): the Ale Cask, four mugs that refill on random ticks.
//! The Larder Shelf is a nine-slot barrel-style container: declaration-only (see GAPS). Hanging
//! bundles only check their support (declarations).

use mod_api::{
    AnalogOutputEvent, BlockState, Flow, Hand, HasAnalogOutputEvent, InteractionResult, LevelHost,
    LevelWriteHost, RandomTickEvent, ServerHost, SoundSource, StateForPlacementEvent, Text,
    UseItemOnEvent, UseWithoutItemEvent,
};

use super::{action_bar, dir_name, horizontal_facing, notify_all, opposite, prop_int, with};

pub const ALE_CASK: &str = "dndclasses:ale_cask";
/// TODO(merge): campaign — Java `Tavern.ALE`, declared with the tavern.
pub const ALE: &str = "dndclasses:ale";
pub const GLASS_BOTTLE: &str = "minecraft:glass_bottle";
pub const MAX_MUGS: i32 = 4;
pub const REFILL_ODDS: i32 = 4;

pub fn register(r: &mut dyn mod_api::Registrar) {
    super::want_item(r, ALE);
    super::on_block(r, ALE_CASK, AleCask);
}

/// Java `getComparatorOutput`: `mugs * 15 / 4`.
pub fn comparator(mugs: i32) -> i32 {
    mugs * 15 / MAX_MUGS
}

fn mugs_text(mugs: i32) -> Text {
    if mugs > 0 {
        Text::translate(
            "block.dndclasses.ale_cask.mugs",
            vec![Text::literal(mugs.to_string())],
        )
    } else {
        Text::translate("block.dndclasses.ale_cask.dry", vec![])
    }
}

fn mugs_of(host: &mut dyn ServerHost, state: BlockState) -> i32 {
    host.block_state_string(state)
        .and_then(|s| super::prop_in_string(&s, "mugs"))
        .and_then(|m| m.parse().ok())
        .unwrap_or(0)
}

struct AleCask;

#[mod_api::horizon_part]
impl mod_api::BlockPart for AleCask {
    /// Faces the player (Java `getPlacementState`).
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let facing = opposite(horizontal_facing(event.context.yaw));
        with(level, event.state, "facing", dir_name(facing)).map(Some)
    }

    /// Draw a mug of ale into a glass bottle. Anything else in hand falls through to
    /// `use_without_item`, which reads the cask out (main hand only, as the Java).
    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        if !super::stack_is(host, click.stack, GLASS_BOTTLE) {
            return if click.hand == Hand::Main {
                None
            } else {
                Some(InteractionResult::Pass)
            };
        }
        let mugs = mugs_of(host, event.state);
        if mugs == 0 {
            action_bar(
                host,
                click.player,
                Text::translate("block.dndclasses.ale_cask.dry", vec![]),
            );
            return Some(InteractionResult::Success);
        }
        let player = host.player(click.player)?;
        let level = host.level(&super::dim_id(click.dimension))?;
        if let (Some(held), Some(ale)) = (click.stack, super::new_stack(ALE)) {
            super::exchange(host, player, click.hand, held, ale);
        }
        let less = host
            .block_state_string(event.state)
            .map(|s| s.replace(&format!("mugs={mugs}"), &format!("mugs={}", mugs - 1)))
            .and_then(|s| host.block_state_id(&s));
        if let Some(less) = less {
            let _ = level.set_block(host, click.pos, less, notify_all());
        }
        level.play_sound(
            host,
            "minecraft:item.bottle.fill",
            super::centre(click.pos),
            SoundSource::Blocks,
            1.0,
            0.8,
        );
        // TODO(horizon-api): `world.emitGameEvent(player, GameEvent.FLUID_PICKUP, pos)`.
        Some(InteractionResult::Success)
    }

    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let mugs = mugs_of(host, event.state);
        action_bar(host, event.click.player, mugs_text(mugs));
        Some(InteractionResult::Success)
    }

    /// One in four random ticks refills a mug (Java `randomTick`).
    fn random_tick(&self, level: &mut dyn LevelWriteHost, event: &mut RandomTickEvent) -> Flow {
        let mugs = prop_int(level, event.state, "mugs").unwrap_or(MAX_MUGS);
        if mugs < MAX_MUGS
            && super::next_int(level, REFILL_ODDS) == Some(0)
            && let Some(next) = with(level, event.state, "mugs", &(mugs + 1).to_string())
        {
            level.set_block([event.pos.x, event.pos.y, event.pos.z], next, notify_all());
        }
        Flow::Cancel
    }

    fn has_analog_output(&self, _level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        event.output = true;
    }

    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        event.output = comparator(prop_int(level, event.state, "mugs").unwrap_or(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparator_levels() {
        assert_eq!(
            (0..=4).map(comparator).collect::<Vec<_>>(),
            vec![0, 3, 7, 11, 15]
        );
    }
}
