//! The class guidebook (Java `Items/ClassGuidebook`, `Client/Hud/ClassGuidebookScreen`): handed out
//! on a player's first join and whenever their class changes, and opened by using it.

use mod_api::{Identifier, ItemStack, PlayerRef, ServerHost, StatType};

use super::util;

/// The item, as the Java registers it (`ModItems.CLASS_GUIDEBOOK`).
pub const ITEM_ID: &str = "dndclasses:class_guidebook";

/// A player who has never left the world before is joining for the first time.
pub fn on_join(host: &mut dyn ServerHost, player: PlayerRef) {
    if player
        .stat(host, StatType::Custom, "minecraft:leave_game")
        .unwrap_or(0)
        == 0
    {
        give_if_missing(host, player);
    }
}

/// Gives the guidebook unless the player already carries one (it always shows their class).
pub fn give_if_missing(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(key) = Identifier::parse(ITEM_ID)
        .ok()
        .and_then(|id| host.item_key(&id))
    else {
        crate::systems::log::warning!("{ITEM_ID} is not registered; no guidebook handed out");
        return;
    };
    let carried = player.inventory(host).unwrap_or_default();
    if carried.iter().any(|stack| stack.item() == key) {
        return;
    }
    // `give_stack` drops what doesn't fit, as `offerOrDrop` does.
    if player.give_stack(host, ItemStack::of(key)).is_ok() {
        util::tell(
            host,
            player,
            util::tr_colored(
                "message.dndclasses.class_guidebook.received",
                vec![],
                "gold",
            ),
        );
    }
}
