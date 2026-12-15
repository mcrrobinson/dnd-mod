//! Identifying magic items (Java `Identify`, design section 3.3). Random loot is unidentified:
//! it shows "Unidentified <type>" and its magic sleeps. Wizards, Artificers and Lore Bards
//! identify anything they carry, Transmuter Alchemists potions; anyone can with a Scroll of
//! Identify, at the table, after a short rest, or by paying the innkeeper.

use mod_api::{ItemStack, PlayerRef, ServerHost, Text};

use super::curse::Curse;
use super::registry;
use super::tier::{MagicKind, MagicTier};
use super::{attunement, data, inv};
use crate::core::{CHARACTER, DndClass};
use crate::items::colored;

pub const SCROLL_OF_IDENTIFY: &str = "dndclasses:scroll_of_identify";
pub const BARD_LORE: &str = "bard.lore";
pub const ALCHEMIST_TRANSMUTER: &str = "alchemist.transmuter";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lore {
    None,
    Potions,
    All,
}

/// Java `Identify.lore`.
pub fn lore(host: &mut dyn ServerHost, player: u128) -> Lore {
    let class = CHARACTER
        .get(host, mod_api::Holder::Player(player))
        .map(|c| c.class)
        .unwrap_or_default();
    match class {
        DndClass::Wizard | DndClass::Artificer => Lore::All,
        DndClass::Bard if attunement::has_subclass(host, player, BARD_LORE) => Lore::All,
        DndClass::Alchemist if attunement::has_subclass(host, player, ALCHEMIST_TRANSMUTER) => {
            Lore::Potions
        }
        _ => Lore::None,
    }
}

pub fn is_unidentified(host: &dyn mod_api::Host, stack: &ItemStack) -> bool {
    !data::is_identified(stack) && registry::info(host, stack).is_some()
}

/// "<item> (Rare, cursed: Frailty)".
pub fn summary(host: &dyn mod_api::Host, stack: &ItemStack) -> Text {
    let mut text = Text::literal("").append(inv::name(host, stack));
    let Some(info) = registry::info(host, stack) else {
        return text;
    };
    let mut detail = Text::literal(" (").append(info.tier.display_name());
    if let Some(curse) = Curse::by_id(&data::curse(stack)) {
        let cursed = Text::translate("magic.dndclasses.curse.cursed", vec![curse.display_name()]);
        detail = detail
            .append(Text::literal(", "))
            .append(colored(cursed, "red"));
    }
    text = text.append(colored(detail.append(Text::literal(")")), "gray"));
    text
}

/// Java `Identify.reveal`: identifies the stack in `slot` (and reveals its curse), tells the
/// player `how` (`arcane`, `alchemy`, `scroll`, `rest`, `innkeeper`, `dwarf`), and writes it back.
pub fn reveal(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    slot: u32,
    mut stack: ItemStack,
    how: &str,
) {
    reveal_stack(&mut stack);
    let line = Text::translate(
        format!("magic.dndclasses.identify.{how}"),
        vec![summary(host, &stack)],
    );
    inv::write(host, player, slot, stack);
    let _ = player.tell(host, colored(line, "light_purple"));
    attunement::play(
        host,
        player,
        "minecraft:block.amethyst_block.chime",
        0.8,
        1.3,
    );
}

/// The data side of a reveal, for callers holding the stack elsewhere.
pub fn reveal_stack(stack: &mut ItemStack) {
    data::set_identified(stack, true);
    if !data::curse(stack).is_empty() {
        data::set_curse_known(stack, true);
    }
}

/// Once a second: the player's lore identifies what they carry.
pub fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let lore = lore(host, player.uuid());
    if lore == Lore::None {
        return;
    }
    for (slot, stack) in inv::slots(host, player) {
        if !is_unidentified(host, &stack) {
            continue;
        }
        let potion = registry::info(host, &stack).is_some_and(|i| i.kind == MagicKind::Potion);
        if lore == Lore::Potions && !potion {
            continue;
        }
        reveal(
            host,
            player,
            slot,
            stack,
            if lore == Lore::Potions {
                "alchemy"
            } else {
                "arcane"
            },
        );
    }
}

/// After a short rest, the first unidentified item is identified. Called by the rest system.
/// From `magic::after_rest`.
pub fn short_rest(host: &mut dyn ServerHost, player: PlayerRef) {
    let found = inv::rest_order(host, player)
        .into_iter()
        .find(|(_, s)| is_unidentified(host, s));
    if let Some((slot, stack)) = found {
        reveal(host, player, slot, stack, "rest");
    }
}

/// At the Attunement Table: identifies the stack in `slot`, spending a Scroll of Identify (Java
/// `Identify.identifyAtTable`). For the Magic Items tab.
pub fn identify_at_table(host: &mut dyn ServerHost, player: PlayerRef, slot: u32) {
    if !attunement::at_attunement_table(host, player) {
        return;
    }
    let Some(stack) = inv::get(host, player, slot) else {
        return;
    };
    if !is_unidentified(host, &stack) {
        return;
    }
    let scroll = inv::slots(host, player)
        .into_iter()
        .find(|(_, s)| crate::items::stack::is(host, s, SCROLL_OF_IDENTIFY));
    let Some((scroll_slot, scroll)) = scroll else {
        let line = Text::translate("magic.dndclasses.identify.need_scroll", vec![]);
        let _ = player.tell(host, colored(line, "red"));
        return;
    };
    if !player.is_creative(host).unwrap_or(false) {
        match scroll.shrink(1) {
            Some(rest) => inv::write(host, player, scroll_slot, rest),
            None => inv::clear(host, player, scroll_slot),
        }
    }
    // Re-read: spending the scroll may have shifted nothing, but the slot is authoritative.
    if let Some(stack) = inv::get(host, player, slot) {
        reveal(host, player, slot, stack, "scroll");
    }
}

/// The innkeeper's price in emeralds.
pub fn price(tier: MagicTier) -> u32 {
    match tier {
        MagicTier::Common => 2,
        MagicTier::Uncommon => 4,
        MagicTier::Rare => 8,
        MagicTier::VeryRare => 16,
        MagicTier::Legendary => 32,
    }
}

/// The innkeeper's service (Java `Identify.innkeeperService`): sneaking, emeralds in the main hand,
/// the item in the offhand. Whether the interaction was handled. For the `campaign` package's
/// innkeeper.
pub fn innkeeper_service(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let sel = inv::selected(host, player);
    let emeralds = inv::get(host, player, sel);
    let sneaking = player.entity().is_shift_key_down(host).unwrap_or(false);
    let Some(emeralds) =
        emeralds.filter(|e| sneaking && crate::items::stack::is(host, e, "minecraft:emerald"))
    else {
        return false;
    };
    let item = inv::get(host, player, inv::OFF_HAND_SLOT).filter(|s| is_unidentified(host, s));
    let Some(item) = item else {
        let line = Text::translate("magic.dndclasses.identify.innkeeper_how", vec![]);
        let _ = player.tell(host, colored(line, "gold"));
        return true;
    };
    let tier = registry::info(host, &item).map_or(MagicTier::Common, |i| i.tier);
    let price = price(tier);
    let creative = player.is_creative(host).unwrap_or(false);
    if emeralds.count() < price && !creative {
        let line = Text::translate(
            "magic.dndclasses.identify.innkeeper_price",
            vec![Text::literal(price.to_string())],
        );
        let _ = player.tell(host, colored(line, "red"));
        return true;
    }
    if !creative {
        match emeralds.shrink(price) {
            Some(rest) => inv::write(host, player, sel, rest),
            None => inv::clear(host, player, sel),
        }
    }
    reveal(host, player, inv::OFF_HAND_SLOT, item, "innkeeper");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn innkeeper_doubles_by_tier() {
        let prices: Vec<u32> = MagicTier::ALL.into_iter().map(price).collect();
        assert_eq!(prices, [2, 4, 8, 16, 32]);
    }
}
