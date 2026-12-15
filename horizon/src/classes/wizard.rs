//! Wizard (Java `WizardSkills`, `LivingEntityMixin` freeze immunity, `PowerUpEffect` WIZARD case).
//!
//! - Immune to the mod's Freeze effect.
//! - Can't wear armor heavier than iron: any piece with more armor than iron in its slot comes off
//!   into the inventory (or drops). The Wizard set is allowed.
//! - Arcane Explosion: an explosion round the Wizard that keeps blocks, reach 12/28/48/72 blocks
//!   (power half that), with Resistance V for 2-5 s first so it doesn't hurt the caster.

use mod_api::{
    EffectApplicable, EffectKey, EquipmentSlot, ExplosionInteraction, ExplosionSettings, LivingRef,
    PlayerRef, ServerHost,
};

use super::common::{self, per_rank, ticks};
use crate::core::DndClass;

pub const FREEZE: &str = "dndclasses:freeze";
pub const ARCANE_EXPLOSION_REACH: [f32; 4] = [12.0, 28.0, 48.0, 72.0];
pub const ARCANE_EXPLOSION_RESISTANCE_SECONDS: [f64; 4] = [2.0, 3.0, 4.0, 5.0];
/// Damage type of the blast (declared by the assets package).
pub const EXPLOSION_DAMAGE_TYPE: &str = "dndclasses:wizard_explosion";
pub const WIZARD_ARMOR_PREFIX: &str = "dndclasses:wizard_";

/// Iron armor points per slot (`ArmorMaterials.IRON`), and the vanilla modifier id each slot's
/// armor item grants on `minecraft:armor`.
pub const IRON_LIMITS: [(EquipmentSlot, &str, f64); 4] = [
    (EquipmentSlot::Head, "minecraft:armor.helmet", 2.0),
    (EquipmentSlot::Chest, "minecraft:armor.chestplate", 6.0),
    (EquipmentSlot::Legs, "minecraft:armor.leggings", 5.0),
    (EquipmentSlot::Feet, "minecraft:armor.boots", 2.0),
];

/// A vanilla explosion reaches twice its power.
pub fn explosion_power(reach: f32) -> f32 {
    reach / 2.0
}

/// Arcane Explosion.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(living) = host.living(p.entity()) else {
        return false;
    };
    let (Some(level), Some(center)) = (p.level(host), p.entity().position(host)) else {
        return false;
    };
    common::add_effect(
        host,
        living,
        "minecraft:resistance",
        ticks(per_rank(&ARCANE_EXPLOSION_RESISTANCE_SECONDS, rank)),
        4,
    );
    let settings = ExplosionSettings {
        damage_type: Some(EXPLOSION_DAMAGE_TYPE.to_owned()),
        ..Default::default()
    };
    let power = explosion_power(per_rank(&ARCANE_EXPLOSION_REACH, rank));
    // TODO(merge): client — Java also sends S2C_WIZARD_EFFECTS so clients draw a sphere the size of the
    // blast; no client effects package yet.
    level
        .explode(
            host,
            Some(p.entity()),
            center,
            power,
            false,
            ExplosionInteraction::None,
            settings,
        )
        .is_ok()
}

/// `mob_effect_applicable`: Wizards can't be frozen.
pub fn effect_applicable(
    host: &mut dyn ServerHost,
    entity: LivingRef,
    effect: EffectKey,
) -> Option<EffectApplicable> {
    let uuid = common::player_uuid_of(host, entity.entity())?;
    if common::class_of(host, uuid) != DndClass::Wizard {
        return None;
    }
    (host.effect_key(FREEZE) == Some(effect)).then_some(EffectApplicable::Deny)
}

/// Whether armor granting `armor` points in the slot whose iron piece grants `iron` is too heavy.
pub fn too_heavy(armor: f64, iron: f64, item_id: &str) -> bool {
    !item_id.starts_with(WIZARD_ARMOR_PREFIX) && armor > iron
}

/// Every tick for Wizards: take off armor heavier than iron.
pub fn remove_heavy_armor(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let modifiers = living
        .attribute_modifiers(host, "minecraft:armor")
        .unwrap_or_default();
    for (slot, modifier_id, iron) in IRON_LIMITS {
        let Some(stack) = living.equipment(host, slot) else {
            continue;
        };
        let armor: f64 = modifiers
            .iter()
            .filter(|m| m.id.to_string() == modifier_id)
            .map(|m| m.amount)
            .sum();
        // TODO(merge): items — mod armor must grant its armor under the vanilla per-slot modifier id for this
        // check to see it.
        if !too_heavy(armor, iron, &common::item_id(host, &stack)) {
            continue;
        }
        if living.set_equipment(host, slot, None).is_ok() {
            let _ = p.give_stack(host, stack);
            let text = common::msg(
                "wizard.armor_too_heavy",
                "Wizards can't wear armor heavier than iron!",
                "red",
            );
            common::action_bar(host, p, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explosion_reach() {
        assert_eq!(explosion_power(per_rank(&ARCANE_EXPLOSION_REACH, 1)), 6.0);
        assert_eq!(explosion_power(per_rank(&ARCANE_EXPLOSION_REACH, 4)), 36.0);
    }

    #[test]
    fn armor_limit() {
        assert!(too_heavy(8.0, 6.0, "minecraft:diamond_chestplate"));
        assert!(!too_heavy(6.0, 6.0, "minecraft:iron_chestplate"));
        assert!(!too_heavy(9.0, 6.0, "dndclasses:wizard_chestplate"));
    }
}
