//! Artificer skills (Java `ArtificerSkills`): Repair Field, Iron Defender, Mechanical Titan, Thorned
//! Plating, Overclock, Tinkerer, and the Battle Smith's Battle Ready. Reinforced Plating and
//! Overclock's attack speed are attribute bonuses; Arcane Armor and Power Armor live in
//! `classes::artificer`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{EquipmentSlot, LivingRef, PlayerRef, ServerHost, StatType};

use super::{Post, SkillHit, SkillSnap, effects, give, post};
use crate::classes::common;

pub const THORNED_PLATING: &str = "artificer.thorned_plating";
pub const TINKERER: &str = "artificer.tinkerer";
pub const OVERCLOCK: &str = "artificer.overclock";
pub const ARMORER: &str = "artificer.armorer";
pub const BATTLE_SMITH: &str = "artificer.battle_smith";
pub const IDS: &[&str] = &[
    THORNED_PLATING,
    TINKERER,
    OVERCLOCK,
    "artificer.reinforced_plating",
    ARMORER,
    BATTLE_SMITH,
];

pub const BATTLE_READY_DAMAGE: f32 = 2.0;
pub const REPAIR_FRACTION: f64 = 0.25;
pub const THORNS_DAMAGE: f32 = 2.0;
pub const TINKERER_SKIP_CHANCE: f32 = 0.5;
pub const GOLEM_LIFETIME_TICKS: i32 = 600;
pub const TITAN_TICKS: i32 = 400;

/// Damage after Repair Field takes a quarter of the max off (rounded up).
pub fn repaired(damage: u32, max: u32) -> u32 {
    let amount = (f64::from(max) * REPAIR_FRACTION).ceil() as u32;
    damage.saturating_sub(amount)
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    let Some(living) = host.living(me) else {
        return false;
    };
    match id {
        "artificer.repair_field" => {
            let mut any = false;
            let slots = [
                EquipmentSlot::Head,
                EquipmentSlot::Chest,
                EquipmentSlot::Legs,
                EquipmentSlot::Feet,
                EquipmentSlot::MainHand,
                EquipmentSlot::OffHand,
            ];
            for slot in slots {
                let Some(mut stack) = living.equipment(host, slot).filter(|s| s.count() > 0) else {
                    continue;
                };
                let max = host.max_damage(stack.item()).unwrap_or(0);
                if max == 0 || !stack.is_damaged() {
                    continue;
                }
                stack.set_damage(repaired(stack.damage(), max));
                let _ = living.set_equipment(host, slot, Some(stack));
                any = true;
            }
            if !any {
                return false;
            }
            effects(
                host,
                p,
                "minecraft:block.anvil.use",
                "minecraft:wax_off",
                20,
            );
        }
        "artificer.iron_defender" => {
            let (Some(level), Some(at)) = (p.level(host), me.position(host)) else {
                return false;
            };
            // TODO(horizon-api): no `IronGolem.setPlayerCreated`; the golem keeps its own targeting.
            let spot = [at[0] + 1.5, at[1], at[2]];
            let Some(golem) = level.spawn_mob(
                host,
                "minecraft:iron_golem",
                spot,
                mod_api::SpawnReason::MobSummoned,
            ) else {
                return false;
            };
            super::expire_after(golem, GOLEM_LIFETIME_TICKS);
            effects(
                host,
                p,
                "minecraft:entity.iron_golem.repair",
                "minecraft:cloud",
                20,
            );
        }
        "artificer.mechanical_titan" => {
            give(
                host,
                living,
                crate::classes::artificer::ARMOR_BUFF,
                TITAN_TICKS,
                0,
            );
            give(host, living, "minecraft:strength", TITAN_TICKS, 1);
            give(host, living, "minecraft:resistance", TITAN_TICKS, 1);
            effects(host, p, "minecraft:block.anvil.land", "minecraft:crit", 30);
        }
        _ => return false,
    }
    true
}

/// Battle Ready (Battle Smith): +2 melee damage with an attuned magic weapon.
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    if s.owns(BATTLE_SMITH) && hit.melee_by(s.entity_id()) && awake_magic_weapon(s) {
        amount + BATTLE_READY_DAMAGE
    } else {
        amount
    }
}

/// Whether the main-hand item is an attuned magic weapon.
// TODO(merge): items — `MagicItems.info` and `Attunement.isActive`; no magic items yet.
fn awake_magic_weapon(s: &SkillSnap) -> bool {
    let _ = s;
    false
}

/// Thorned Plating: 2 thorns damage back to a melee attacker.
pub fn taken(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    if s.owns(THORNED_PLATING)
        && hit.causing > 0
        && hit.causing != s.entity
        && hit.melee_by(hit.causing)
        && !hit.projectile()
        && hit.damage_type != "minecraft:thorns"
        && let Some(attacker) = hit.attacker_id()
    {
        post(Post::Hurt {
            target: attacker,
            damage_type: "minecraft:thorns",
            amount: THORNS_DAMAGE,
            by: s.uuid,
        });
    }
    amount
}

/// Overclock keeps Haste on; enchanting and netherite smithing give XP.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    if super::owns(host, p.uuid(), OVERCLOCK) {
        common::add_effect_flags(host, living, "minecraft:haste", 60, 0, true, false, true);
    }
    give_stat_xp(host, p);
}

pub const ENCHANT_XP: i32 = 3;
pub const SMITHING_XP: i32 = 3;
const NETHERITE_GEAR: [&str; 9] = [
    "minecraft:netherite_sword",
    "minecraft:netherite_pickaxe",
    "minecraft:netherite_axe",
    "minecraft:netherite_shovel",
    "minecraft:netherite_hoe",
    "minecraft:netherite_helmet",
    "minecraft:netherite_chestplate",
    "minecraft:netherite_leggings",
    "minecraft:netherite_boots",
];

/// `(enchants, smiths, game time)` when last seen.
type StatSnap = (i32, i32, i64);

/// Last seen stats per player.
fn stat_snapshots() -> &'static Mutex<HashMap<u128, StatSnap>> {
    static S: OnceLock<Mutex<HashMap<u128, StatSnap>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// XP for enchanting and smithing, from the player's statistics (Java `giveStatXp`).
fn give_stat_xp(host: &mut dyn ServerHost, p: PlayerRef) {
    let enchants = p
        .stat(host, StatType::Custom, "minecraft:enchant_item")
        .unwrap_or(0);
    let smiths: i32 = NETHERITE_GEAR
        .iter()
        .map(|item| p.stat(host, StatType::Crafted, item).unwrap_or(0))
        .sum();
    let now = p.level(host).and_then(|l| l.game_time(host)).unwrap_or(0);
    let last = stat_snapshots()
        .lock()
        .ok()
        .and_then(|mut m| m.insert(p.uuid(), (enchants, smiths, now)));
    let xp = stat_xp(last, (enchants, smiths, now));
    if xp > 0 {
        super::add_xp(host, p.uuid(), xp);
    }
}

/// XP from the stat increase since `last`; none without a recent baseline (just joined, or was
/// another class).
pub fn stat_xp(last: Option<StatSnap>, now: StatSnap) -> i32 {
    match last {
        Some((e, s, t)) if now.2 >= t && now.2 - t <= 40 => {
            (now.0 - e).max(0) * ENCHANT_XP + (now.1 - s).max(0) * SMITHING_XP
        }
        _ => 0,
    }
}

/// Tinkerer: each point of wear on a tool or weapon has a 50% chance to be skipped.
// TODO(merge): items — the durability mixin (`ArtificerItemStackMixin`) asks this.
pub fn tinkerer_wear(host: &mut dyn ServerHost, player: u128, is_armor: bool, amount: i32) -> i32 {
    if amount <= 0 || is_armor || !common::has_passive(host, player, TINKERER) {
        return amount;
    }
    (0..amount)
        .filter(|_| !super::chance(TINKERER_SKIP_CHANCE))
        .count() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_xp_needs_a_recent_baseline() {
        assert_eq!(stat_xp(None, (5, 1, 100)), 0);
        assert_eq!(stat_xp(Some((4, 1, 80)), (5, 2, 100)), 6);
        assert_eq!(stat_xp(Some((4, 1, 50)), (5, 2, 100)), 0);
        assert_eq!(stat_xp(Some((6, 1, 80)), (5, 1, 100)), 0);
    }

    #[test]
    fn repair_a_quarter() {
        assert_eq!(repaired(100, 250), 37);
        assert_eq!(repaired(10, 250), 0);
        assert_eq!(repaired(60, 33), 51);
    }
}
