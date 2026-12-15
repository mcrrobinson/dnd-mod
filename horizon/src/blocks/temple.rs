//! Temple blocks (Java `Blocks/Temple/`): the Prayer Wheel spins for 3 s when pushed. Incense
//! braziers, lanterns, reliefs, horns and sparring posts are decorative or orient on placement.

use mod_api::{
    BlockState, Flow, InteractionResult, LevelWriteHost, ServerHost, SoundSource, TickBlockEvent,
    UseWithoutItemEvent,
};

use super::{defer_tick, dim_id, notify_all, prop_bool, with};

pub const PRAYER_WHEEL: &str = "dndclasses:prayer_wheel";
pub const SPIN_TICKS: i32 = 60;

pub fn register(r: &mut dyn mod_api::Registrar) {
    super::on_block(r, PRAYER_WHEEL, PrayerWheel);
}

struct PrayerWheel;

#[mod_api::horizon_part]
impl mod_api::BlockPart for PrayerWheel {
    /// Spin it (Java `onUse`).
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let dimension = dim_id(click.dimension);
        let level = host.level(&dimension)?;
        let spinning: Option<BlockState> = host
            .block_state_string(event.state)
            .filter(|s| s.contains("spinning=false"))
            .map(|s| s.replace("spinning=false", "spinning=true"))
            .and_then(|s| host.block_state_id(&s));
        if let Some(spinning) = spinning {
            let _ = level.set_block(host, click.pos, spinning, notify_all());
        }
        // As in vanilla's tick queue, a push mid-spin keeps the tick already pending.
        defer_tick(host, &dimension, click.pos, PRAYER_WHEEL, SPIN_TICKS);
        let at = super::centre(click.pos);
        level.play_sound(
            host,
            "minecraft:block.grindstone.use",
            at,
            SoundSource::Blocks,
            0.35,
            0.6,
        );
        level.play_sound(
            host,
            "minecraft:block.amethyst_block.chime",
            at,
            SoundSource::Blocks,
            1.0,
            0.8,
        );
        // TODO(merge): campaign — `PrayerWheelBlock.onSpin` (temple blessing hook).
        Some(InteractionResult::Consume)
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        if prop_bool(level, event.state, "spinning")
            && let Some(still) = with(level, event.state, "spinning", "false")
        {
            level.set_block([event.pos.x, event.pos.y, event.pos.z], still, notify_all());
        }
        Flow::Cancel
    }
}
