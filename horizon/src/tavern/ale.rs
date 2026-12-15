//! Ale (Java `AleItem`): 3 hunger, 0.4 saturation, always edible, Regeneration I for 6 s and a 25%
//! chance of Nausea for 8 s, drunk not eaten, stacks to 16. The food, effects, drink animation and
//! stack size are the item's declaration (assets package); this adds the Monk's Tipsy Sway.

use mod_api::{HostSide, LivingEntityUseItemFinishEvent};

pub const HUNGER: i32 = 3;
pub const SATURATION: f32 = 0.4;
pub const REGENERATION_TICKS: i32 = 20 * 6;
pub const NAUSEA_TICKS: i32 = 20 * 8;
pub const NAUSEA_CHANCE: f32 = 0.25;
pub const MAX_STACK: i32 = 16;

/// The Monk's Tipsy Sway (Java `MonkSkills.drankAle`). TODO(merge): classes.
pub fn drank_ale(_host: &mut dyn mod_api::ServerHost, _player: u128) {}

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
