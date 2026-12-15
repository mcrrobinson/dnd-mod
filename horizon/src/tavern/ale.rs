//! Ale (Java `AleItem`): 3 hunger, 0.4 saturation, always edible, Regeneration I for 6 s and a 25%
//! chance of Nausea for 8 s, drunk not eaten, stacks to 16. The food, effects, drink animation and
//! stack size are the item's declaration (assets package); this adds the Monk's Tipsy Sway.

use mod_api::{HostSide, LivingEntityUseItemFinishEvent};

use crate::quest::util::TextExt;

pub const HUNGER: i32 = 3;
pub const SATURATION: f32 = 0.4;
pub const REGENERATION_TICKS: i32 = 20 * 6;
pub const NAUSEA_TICKS: i32 = 20 * 8;
pub const NAUSEA_CHANCE: f32 = 0.25;
pub const MAX_STACK: i32 = 16;

/// Java `MonkSkills.ALE_MANA`.
pub const ALE_MANA: i32 = 2;

/// Tipsy Sway (Java `MonkSkills.drankAle`): a Drunken Master who drinks Ale gets 2 mana pips.
pub fn drank_ale(host: &mut dyn mod_api::ServerHost, player: u128) {
    if crate::systems::lifecycle::class_of(host, player) != crate::core::DndClass::Monk
        || !crate::classes::common::has_subclass(host, player, "monk.drunken_master")
    {
        return;
    }
    let mana = crate::core::mana::get(host, player) + ALE_MANA;
    crate::core::mana::set(host, player, mana);
    log::debug!("[Subclass] Tipsy Sway: {} drank Ale, mana now {}", crate::quest::host::name(host, player), crate::core::mana::get(host, player));
    crate::quest::host::action_bar(host, player, crate::quest::util::lit(format!("Tipsy Sway: +{ALE_MANA} mana")).color(crate::quest::util::Color::Gold));
}

/// The ale was drunk. TODO(horizon-api): `living_entity_use_item_finish` is a global hook, not an item
/// Part hook, so `lib.rs` calls this for every finished use and it filters for ale.
pub fn on_finish(host: HostSide, event: &mut LivingEntityUseItemFinishEvent<'_>) {
    let HostSide::Server(host) = host else { return };
    if !super::is_item(host, event.stack, super::ALE) {
        return;
    }
    let Some(id) = event.entity else { return };
    let Some(entity) = host.entity(id as u32) else {
        return;
    };
    if let Some(uuid) = entity
        .known_uuid(host)
        .filter(|u| host.player(*u).is_some())
    {
        drank_ale(host, uuid);
    }
}
