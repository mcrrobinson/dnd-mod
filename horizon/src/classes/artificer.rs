//! Artificer (Java `ArtificerDamage`, `ArtificerCrafting`, `ArtificerSkills.arcaneArmor`).
//!
//! - Deals 25% less damage (attack damage x0.75, transient modifier).
//! - Can't drink potions ([`super::potions`]); splash and lingering potions don't affect them either.
//! - Crafted equipment has a 25% chance to come out enchanted (level 5-15 roll).
//! - Arcane Armor: `dndclasses:armor_buff` (+8 armor, +4 toughness) for 30 s, 45 s for an Armorer,
//!   who also gets 0.5 knockback resistance while it lasts.

use mod_api::{AttributeOperation, LivingRef, ServerHost};

use super::common;
use crate::core::DndClass;

pub const DAMAGE_REDUCTION: f64 = -0.25;
pub const DAMAGE_MODIFIER: &str = "artificer_damage_penalty";
pub const ARMOR_BUFF: &str = "dndclasses:armor_buff";
pub const ARCANE_ARMOR_TICKS: i32 = 30 * 20;
pub const POWER_ARMOR_TICKS: i32 = 45 * 20;
pub const ARMORER: &str = "artificer.armorer";
pub const POWER_ARMOR_MODIFIER: &str = "artificer_power_armor";
pub const POWER_ARMOR_KNOCKBACK_RESISTANCE: f64 = 0.5;
pub const AUTO_ENCHANT_CHANCE: f32 = 0.25;
pub const MIN_ENCHANT_LEVEL: i32 = 5;
pub const MAX_ENCHANT_LEVEL: i32 = 15;

pub fn arcane_armor_ticks(armorer: bool) -> i32 {
    if armorer {
        POWER_ARMOR_TICKS
    } else {
        ARCANE_ARMOR_TICKS
    }
}

/// Arcane Armor.
pub fn activate(host: &mut dyn ServerHost, player: u128, _rank: u8) -> bool {
    let Some(living) = common::player_living(host, player) else {
        return false;
    };
    let armorer = common::has_subclass(host, player, ARMORER);
    common::add_effect(host, living, ARMOR_BUFF, arcane_armor_ticks(armorer), 0);
    update_power_armor(host, living, armorer);
    true
}

/// Every tick: the damage penalty for Artificers, and Power Armor's knockback resistance while an
/// Armorer's Arcane Armor lasts.
pub fn update_modifiers(
    host: &mut dyn ServerHost,
    player: u128,
    living: LivingRef,
    class: DndClass,
) {
    let is_artificer = class == DndClass::Artificer;
    common::keep_modifier(
        host,
        living,
        "minecraft:attack_damage",
        DAMAGE_MODIFIER,
        DAMAGE_REDUCTION,
        AttributeOperation::AddMultipliedTotal,
        is_artificer,
    );
    let armorer = is_artificer && common::has_subclass(host, player, ARMORER);
    update_power_armor(host, living, armorer);
}

fn update_power_armor(host: &mut dyn ServerHost, living: LivingRef, armorer: bool) {
    let wanted = armorer && common::has_effect(host, living, ARMOR_BUFF);
    common::keep_modifier(
        host,
        living,
        "minecraft:knockback_resistance",
        POWER_ARMOR_MODIFIER,
        POWER_ARMOR_KNOCKBACK_RESISTANCE,
        AttributeOperation::AddValue,
        wanted,
    );
}

pub const CRAFT_XP: i32 = 1;
/// Stops XP farming with wooden swords.
pub const CRAFT_XP_PER_MINUTE: i32 = 10;

/// Crafting XP given this minute: player -> (minute, xp).
fn craft_xp_given() -> &'static std::sync::Mutex<std::collections::HashMap<u128, (i64, i32)>> {
    static G: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u128, (i64, i32)>>> =
        std::sync::OnceLock::new();
    G.get_or_init(Default::default)
}

/// `item_crafted` by an Artificer: 1 class XP per piece of equipment, at most 10 a minute
/// (Java `ArtificerSkills.onCraftedEquipment`). Equipment is anything with durability (Java: tools,
/// armour, bows, crossbows, tridents and fishing rods).
// TODO(horizon-api): `item_crafted` is listen-only and there is no random-enchantment roll
// (`EnchantmentHelper.generateEnchantments`), so the 25% auto-enchant can't be done.
pub fn on_item_crafted(host: &mut dyn ServerHost, player: u128, stack: &mod_api::ItemStack) {
    if common::class_of(host, player) != DndClass::Artificer
        || host.max_damage(stack.item()).unwrap_or(0) == 0
    {
        return;
    }
    let Some(p) = host.player(player) else {
        return;
    };
    let minute = p.level(host).and_then(|l| l.game_time(host)).unwrap_or(0) / 1200;
    let give = craft_xp_given().lock().is_ok_and(|mut m| {
        let entry = m.entry(player).or_insert((minute, 0));
        if entry.0 != minute {
            *entry = (minute, 0);
        }
        if entry.1 >= CRAFT_XP_PER_MINUTE {
            return false;
        }
        entry.1 += CRAFT_XP;
        true
    });
    if give {
        super::skills::add_xp(host, player, CRAFT_XP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armorer_lasts_longer() {
        assert_eq!(arcane_armor_ticks(false), 600);
        assert_eq!(arcane_armor_ticks(true), 900);
    }
}
