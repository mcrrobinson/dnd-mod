//! Wondrous items with their own use (Java `magic/items/`). Shared: the "is its magic awake for
//! me" check every use goes through (Java `MagicItemUse`), and the dawn and long-rest recharges.

pub mod boss;
pub mod decanter;
pub mod rod;
pub mod scale_mail;
pub mod vorpal;
pub mod wand;

use mod_api::{ItemStack, PlayerRef, ServerHost, Text};

use super::{attunement, data, inv, registry};
use crate::items::colored;

/// Java `MagicItemUse.ready`: whether the item's magic works for the player, telling them why not.
pub fn ready(host: &mut dyn ServerHost, player: PlayerRef, stack: &ItemStack) -> bool {
    if attunement::is_active(host, player.uuid(), stack) {
        return true;
    }
    let line = if data::is_dormant(stack) {
        colored(Text::translate("magic.dndclasses.use.dormant", vec![]), "gray")
    } else if registry::info(host, stack).is_some_and(|i| !attunement::class_allowed(host, player.uuid(), &i)) {
        colored(Text::translate("magic.dndclasses.use.wrong_class", vec![]), "red")
    } else {
        colored(Text::translate("magic.dndclasses.use.attune", vec![]), "red")
    };
    let _ = player.action_bar(host, line);
    false
}

/// A roll in `1..=sides`. TODO(merge): d20 — Java rolls through `D20.d20(player)` / the world random.
pub fn die(sides: u32) -> i32 {
    (super::fresh_uuid() % u128::from(sides)) as i32 + 1
}

/// Once a second: items that recharge at dawn (Java `inventoryTick` + `MagicData.newDawn`).
pub fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let day = player.entity().level(host).and_then(|l| l.day_time(host)).map_or(0, data::day);
    for (slot, mut stack) in inv::slots(host, player) {
        if crate::items::stack::is(host, &stack, wand::WAND) && data::new_dawn(&mut stack, day) {
            wand::recharge(&mut stack);
            inv::write(host, player, slot, stack);
        }
    }
}

/// After a long rest (Java `RestEvents.AFTER_REST` LONG): the wand regains 1d6+1. Called by the
/// rest system. TODO(merge): systems (RestEvents).
pub fn long_rest(host: &mut dyn ServerHost, player: PlayerRef) {
    for (slot, mut stack) in inv::slots(host, player) {
        if crate::items::stack::is(host, &stack, wand::WAND) {
            wand::recharge(&mut stack);
            inv::write(host, player, slot, stack);
        }
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    wand::register(r);
    rod::register(r);
    decanter::register(r);
    vorpal::register(r);
    boss::register(r);
}
