//! Barbarian skills (Java `BarbarianSkills`): War Cry, Ground Slam, Titan, Bloodlust, Rage-Fuelled,
//! Unstoppable. Thick Skin and Unstoppable's knockback resistance are attribute bonuses; Frenzy and
//! Bear Totem Spirit live in `classes::barbarian`.

use mod_api::{LivingRef, PlayerRef, ServerHost};

use super::{Kill, SkillSnap, effects, enemies_near, give, heal_later, hostiles_near, knock_away};
use crate::classes::{common, fx};

pub const BLOODLUST: &str = "barbarian.bloodlust";
pub const RAGE_FUELLED: &str = "barbarian.rage_fuelled";
pub const UNSTOPPABLE: &str = "barbarian.unstoppable";
pub const IDS: &[&str] = &[
    BLOODLUST,
    RAGE_FUELLED,
    UNSTOPPABLE,
    "barbarian.thick_skin",
    "barbarian.berserker",
    "barbarian.totem_warrior",
];

pub const MELEE_KILL_BONUS_XP: i32 = 3;
pub const BLOODLUST_HEAL: f32 = 2.0;
pub const RAGE_FUELLED_MULTIPLIER: f32 = 1.3;
pub const GROUND_SLAM_DAMAGE: f32 = 6.0;

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    match id {
        "barbarian.war_cry" => {
            for mob in hostiles_near(host, p, 8.0) {
                give(host, mob, "minecraft:weakness", 120, 0);
                give(host, mob, "minecraft:slowness", 120, 1);
            }
            effects(
                host,
                p,
                "minecraft:entity.ravager.roar",
                "minecraft:angry_villager",
                20,
            );
        }
        "barbarian.ground_slam" => {
            let Some(at) = me.position(host) else {
                return false;
            };
            for mob in enemies_near(host, p, 5.0) {
                mob.entity().hurt(
                    host,
                    "minecraft:player_attack",
                    GROUND_SLAM_DAMAGE,
                    Some(me),
                    Some(me),
                );
                knock_away(host, at, mob.entity(), 1.5, 0.4);
            }
            fx::particles_at(host, me, "minecraft:explosion", at, 6, [2.0, 0.2, 2.0], 0.0);
            effects(
                host,
                p,
                "minecraft:entity.generic.explode",
                "minecraft:cloud",
                30,
            );
        }
        "barbarian.titan" => {
            let Some(living) = host.living(me) else {
                return false;
            };
            give(host, living, "minecraft:strength", 400, 2);
            give(host, living, "minecraft:resistance", 400, 0);
            give(host, living, "minecraft:regeneration", 400, 0);
            effects(
                host,
                p,
                "minecraft:entity.iron_golem.repair",
                "minecraft:crit",
                30,
            );
        }
        _ => return false,
    }
    true
}

/// Bloodlust: every kill heals 2.
pub fn on_kill(host: &mut dyn ServerHost, kill: &Kill<'_>) {
    if super::owns(host, kill.killer.uuid(), BLOODLUST) {
        heal_later(kill.killer.uuid(), BLOODLUST_HEAL);
    }
}

/// Rage-Fuelled: 30% more damage below half health.
pub fn dealt(s: &SkillSnap, amount: f32) -> f32 {
    if s.owns(RAGE_FUELLED) && s.health < s.max_health / 2.0 {
        amount * RAGE_FUELLED_MULTIPLIER
    } else {
        amount
    }
}

/// Unstoppable: Slowness doesn't stay.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    if super::owns(host, p.uuid(), UNSTOPPABLE) {
        common::remove_effect(host, living, "minecraft:slowness");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rage_fuelled_below_half() {
        let s = SkillSnap {
            owned: vec![RAGE_FUELLED],
            health: 9.0,
            max_health: 20.0,
            ..Default::default()
        };
        assert_eq!(dealt(&s, 10.0), 13.0);
        let full = SkillSnap { health: 10.0, ..s };
        assert_eq!(dealt(&full, 10.0), 10.0);
    }
}
