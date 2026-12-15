//! Player inventory helpers shared by attunement, identification and curses. Slot numbers are the
//! Java `PlayerInventory` ones, which `PlayerRef::inventory_slots` also uses: 0-35 the main
//! inventory (0-8 the hotbar), 36-39 feet to head, 40 the offhand.

use mod_api::{ItemStack, PlayerRef, ServerHost, Text};

use crate::items::stack;

pub const MAIN_SIZE: u32 = 36;
pub const HOTBAR_SIZE: u32 = 9;
pub const OFF_HAND_SLOT: u32 = 40;

/// Every non-empty slot.
pub fn slots(host: &dyn mod_api::Host, player: PlayerRef) -> Vec<(u32, ItemStack)> {
    player.inventory_slots(host).unwrap_or_default()
}

pub fn get(host: &dyn mod_api::Host, player: PlayerRef, slot: u32) -> Option<ItemStack> {
    slots(host, player)
        .into_iter()
        .find(|(s, _)| *s == slot)
        .map(|(_, st)| st)
}

pub fn selected(host: &dyn mod_api::Host, player: PlayerRef) -> u32 {
    player.selected_slot(host).map_or(0, |s| s as u32)
}

/// Puts an edited stack back.
pub fn write(host: &mut dyn ServerHost, player: PlayerRef, slot: u32, stack: ItemStack) {
    let _ = player.update_inventory_slot(host, slot, stack);
}

pub fn clear(host: &mut dyn ServerHost, player: PlayerRef, slot: u32) {
    let _ = player.set_inventory_slot(host, slot, None);
}

/// The main hand, the offhand, then every slot (Java's short-rest search order). Slots may repeat.
pub fn rest_order(host: &dyn mod_api::Host, player: PlayerRef) -> Vec<(u32, ItemStack)> {
    let all = slots(host, player);
    let sel = selected(host, player);
    let mut order: Vec<(u32, ItemStack)> = Vec::new();
    for first in [sel, OFF_HAND_SLOT] {
        if let Some(found) = all.iter().find(|(s, _)| *s == first) {
            order.push(found.clone());
        }
    }
    order.extend(all);
    order
}

/// The stack's name for chat: its custom name, else the item's translation key.
pub fn name(host: &dyn mod_api::Host, stack: &ItemStack) -> Text {
    if let Some(custom) = stack.display_name(host) {
        return custom;
    }
    let id = stack::item_id(host, stack);
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", &id));
    Text::translate(format!("item.{ns}.{path}"), vec![])
}
