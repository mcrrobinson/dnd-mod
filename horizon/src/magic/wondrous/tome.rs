//! The Tome of Clear Thought (Java `TomeOfClearThoughtItem`): read near an Attunement Table (within
//! 4 blocks) to clear your class's subclass and refund every feat of the class. Used up only when
//! there was something to clear.

use mod_api::{
    HostSide, InteractionResult, ItemPart, PlayerRef, ServerHost, SoundSource, Text, TooltipEvent,
    UseItemEvent,
};

use super::{creative, plain_tooltip, ready, say};
use crate::core::DndClass;
use crate::items::colored;
use crate::magic::attunement;

pub const TOME: &str = "dndclasses:tome_of_clear_thought";
pub const TABLE_RANGE: i32 = 4;

/// Java `Progression.clearSubclass`: the points refunded, or -1 with no subclass to clear.
pub fn clear_subclass(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    crate::systems::progression::actions::clear_subclass(host, player).unwrap_or(-1)
}

/// Java `Progression.removeFeats(player, null, null)`: how many feats of the class were refunded.
pub fn remove_feats(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    let mut progress = crate::systems::progression::current(host, player.uuid());
    let removed = progress.feats.len() as i32;
    if removed > 0 {
        progress.feats.clear();
        crate::systems::progression::save(host, player.uuid(), progress);
        crate::d20::sheet::invalidate(host, player);
        log::info!(
            "[Feats] {} lost {removed} feat(s) (all)",
            player.name(host).unwrap_or_default()
        );
    }
    removed
}

/// At the table they last opened, or any Attunement Table within 4 blocks (Java `nearTable`).
fn near_table(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    if attunement::at_attunement_table(host, player) {
        return true;
    }
    let entity = player.entity();
    let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) else {
        return false;
    };
    let base = pos.map(|c| c.floor() as i32);
    let r = TABLE_RANGE;
    (-r..=r).any(|dx| {
        (-r..=r).any(|dy| {
            (-r..=r).any(|dz| {
                let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                level
                    .block(host, p)
                    .is_some_and(|b| b.id(host) == crate::blocks::adventuring::ATTUNEMENT_TABLE)
            })
        })
    })
}

pub struct Tome;

#[mod_api::horizon_part]
impl ItemPart for Tome {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        if !near_table(host, player) {
            say(
                host,
                player,
                "item.dndclasses.tome_of_clear_thought.table",
                vec![],
                "red",
            );
            return Some(InteractionResult::Fail);
        }
        if crate::classes::common::class_of(host, player.uuid()) == DndClass::None {
            say(
                host,
                player,
                "item.dndclasses.tome_of_clear_thought.none",
                vec![],
                "gray",
            );
            return Some(InteractionResult::Fail);
        }
        let refunded = clear_subclass(host, player);
        let feats = remove_feats(host, player);
        if feats > 0 {
            let plural = if feats == 1 { "" } else { "s" };
            let line =
                format!("{feats} feat{plural} refunded: choose again at an Attunement Table.");
            let _ = player.tell(host, colored(Text::literal(line), "gold"));
        }
        if refunded < 0 && feats == 0 {
            say(
                host,
                player,
                "item.dndclasses.tome_of_clear_thought.none",
                vec![],
                "gray",
            );
            return Some(InteractionResult::Fail);
        }
        let entity = player.entity();
        if let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) {
            if let Some(enchant) = crate::magic::ENCHANT.get().copied() {
                let at = [pos[0], pos[1] + 1.2, pos[2]];
                level.send_particles(
                    host,
                    &mod_api::ParticleOptions::simple(enchant),
                    None,
                    at,
                    [0.6, 0.8, 0.6],
                    0.6,
                    60,
                );
            }
            level.play_sound(
                host,
                "minecraft:item.book.page_turn",
                pos,
                SoundSource::Players,
                1.0,
                0.8,
            );
            level.play_sound(
                host,
                "minecraft:block.enchantment_table.use",
                pos,
                SoundSource::Players,
                1.0,
                0.7,
            );
        }
        log::info!(
            "[Magic] {} read a Tome of Clear Thought: subclass cleared, {} points refunded, {feats} feats refunded",
            player.name(host).unwrap_or_default(),
            refunded.max(0)
        );
        if !creative(host, player) {
            let rest = event.stack.clone().shrink(1);
            if let Some(living) = host.living(entity) {
                let _ = living.set_hand_item(host, event.hand, rest);
            }
        }
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        plain_tooltip(event, TOME);
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let key = r.item_key(TOME);
    r.item_part(key, Tome);
}
