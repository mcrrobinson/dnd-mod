//! Generic magic gear, +1 / +2 / +3 (Java `MagicGear`, design section 3.4):
//!
//! - swords, axes, tridents: +N attack damage in the main hand
//! - bows, crossbows: +10% arrow damage per +1
//! - armor: +N armor in its slot, and +1 toughness at +3
//!
//! The bonus is off while the item is dormant (unidentified).

use mod_api::{
    AttributeModifier, AttributeOperation, EquipmentSlotGroup, Hand, Identifier,
    ItemAttributeModifiers, ItemStack, ServerHost,
};

use super::data;
use super::registry::{self, Gear};
use crate::items::stack;

pub const ARROW_DAMAGE_PER_PLUS: f64 = 0.10;

fn id(path: &str) -> Identifier {
    Identifier::from_parts("dndclasses", path).expect("valid modifier id")
}

/// The slot an armor piece's own `minecraft:armor` modifier applies in, if it has one.
pub(crate) fn armor_slot(modifiers: &ItemAttributeModifiers) -> Option<EquipmentSlotGroup> {
    modifiers.iter().find_map(|m| {
        let slot = matches!(
            m.slot,
            EquipmentSlotGroup::Head
                | EquipmentSlotGroup::Chest
                | EquipmentSlotGroup::Legs
                | EquipmentSlotGroup::Feet
        );
        (slot && m.attribute.to_string() == "minecraft:armor").then_some(m.slot)
    })
}

pub(crate) fn is_melee(modifiers: &ItemAttributeModifiers) -> bool {
    modifiers.iter().any(|m| {
        m.slot == EquipmentSlotGroup::MainHand
            && m.attribute.to_string() == "minecraft:attack_damage"
    })
}

pub(crate) fn slot_name(slot: EquipmentSlotGroup) -> &'static str {
    match slot {
        EquipmentSlotGroup::Feet => "feet",
        EquipmentSlotGroup::Legs => "legs",
        EquipmentSlotGroup::Chest => "chest",
        _ => "head",
    }
}

/// `item_attribute_modifier`: adds the +N. The hook has no host to read the item id, so the gear
/// kind comes from the stack's own modifiers: a main-hand attack damage modifier makes it melee,
/// an armor modifier in a body slot makes it armor in that slot (one id per slot, so a full +N set
/// stacks).
pub fn item_attribute_modifier(stack: &ItemStack, modifiers: &mut ItemAttributeModifiers) {
    let plus = data::active_plus(stack);
    if plus <= 0 {
        return;
    }
    if let Some(slot) = armor_slot(modifiers) {
        let name = slot_name(slot);
        let armor = AttributeModifier::new(
            id(&format!("magic_armor_{name}")),
            f64::from(plus),
            AttributeOperation::AddValue,
        );
        modifiers.replace(id_attr("minecraft:armor"), armor, slot);
        if plus >= 3 {
            let toughness = AttributeModifier::new(
                id(&format!("magic_toughness_{name}")),
                1.0,
                AttributeOperation::AddValue,
            );
            modifiers.replace(id_attr("minecraft:armor_toughness"), toughness, slot);
        }
    } else if is_melee(modifiers) {
        let damage = AttributeModifier::new(
            id("magic_weapon"),
            f64::from(plus),
            AttributeOperation::AddValue,
        );
        modifiers.replace(
            id_attr("minecraft:attack_damage"),
            damage,
            EquipmentSlotGroup::MainHand,
        );
    }
}

fn id_attr(text: &str) -> Identifier {
    Identifier::parse(text).expect("valid attribute id")
}

/// The bonus a melee weapon in hand adds to the attack roll (Java `MagicGear.attackBonus`), for
/// the `d20` package's attack rolls.
pub fn attack_bonus(host: &dyn mod_api::Host, weapon: &ItemStack) -> i32 {
    if registry::gear_of(&stack::item_id(host, weapon)) == Gear::Melee {
        data::active_plus(weapon)
    } else {
        0
    }
}

/// `entity_shoot_bow`: scales an arrow just shot from a +N bow or crossbow (Java
/// `MagicGear.applyArrowBonus`).
pub fn entity_shoot_bow(host: &mut dyn ServerHost, player: u128, projectile: u32) {
    let Some(p) = host.player(player) else { return };
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    let hand = living.used_item_hand(host).unwrap_or(Hand::Main);
    let Some(launcher) = living.hand_item(host, hand) else {
        return;
    };
    if registry::gear_of(&stack::item_id(host, &launcher)) != Gear::Ranged {
        return;
    }
    let plus = data::active_plus(&launcher);
    if plus <= 0 {
        return;
    }
    let Some(entity) = host.entity(projectile) else {
        return;
    };
    let Some(arrow) = host.projectile(entity) else {
        return;
    };
    if let Some(damage) = arrow.base_damage(host) {
        arrow.set_base_damage(
            host,
            damage * (1.0 + ARROW_DAMAGE_PER_PLUS * f64::from(plus)),
        );
    }
}
