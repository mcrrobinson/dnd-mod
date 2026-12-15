//! Cleric skills (Java `ClericSkills`): Cure Wounds, Radiance, Divine Intervention, Preserve Life,
//! Smite Undead, Prospector and Life Domain's Disciple of Life on them.

use mod_api::{LivingRef, PlayerRef, ServerHost};

use super::{
    Cooldowns, MobInfo, SkillSnap, allies_near, effects, enemies_near, give, remove_harmful,
};
use crate::classes::{common, fx};

pub const PRESERVE_LIFE: &str = "cleric.preserve_life";
pub const SMITE_UNDEAD: &str = "cleric.smite_undead";
pub const PROSPECTOR: &str = "cleric.prospector";
pub const LIFE: &str = "cleric.life";
pub const FORGE: &str = "cleric.forge";
pub const IDS: &[&str] = &[PRESERVE_LIFE, SMITE_UNDEAD, PROSPECTOR, LIFE, FORGE];

pub const UNDEAD_KILL_BONUS_XP: i32 = 3;
pub const ORE_XP: i32 = 1;
pub const RARE_ORE_XP: i32 = 3;
pub const PRESERVE_LIFE_THRESHOLD: f32 = 0.3;
pub const PRESERVE_LIFE_COOLDOWN: i32 = 60 * 20;
pub const CURE_WOUNDS_HEAL: f32 = 8.0;
pub const SMITE_MULTIPLIER: f32 = 1.5;
pub const PROSPECTOR_CHANCE: f32 = 0.2;
pub const RADIANCE_DAMAGE: f32 = 4.0;
pub const DISCIPLE_OF_LIFE: f32 = 1.25;
pub const DISCIPLE_ABSORPTION_TICKS: i32 = 200;
const PRESERVE: Cooldowns = Cooldowns("cleric.preserve_life");

fn is_life(host: &mut dyn ServerHost, player: u128) -> bool {
    common::has_subclass(host, player, LIFE)
}

/// Disciple of Life: a Life cleric's heals are 25% bigger.
pub fn disciple_heal(life: bool, amount: f32) -> f32 {
    if life {
        amount * DISCIPLE_OF_LIFE
    } else {
        amount
    }
}

/// Disciple of Life on a duration.
pub fn disciple_ticks(life: bool, ticks: i32) -> i32 {
    if life {
        (ticks as f32 * DISCIPLE_OF_LIFE).round() as i32
    } else {
        ticks
    }
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    let life = is_life(host, p.uuid());
    match id {
        "cleric.cure_wounds" => {
            for ally in allies_near(host, p, 8.0) {
                let target = crate::d20::Creature::of(host, ally.entity());
                let _ = crate::d20::conditions::class_features::cure_one(host, p, target);
                let heal = disciple_heal(life, CURE_WOUNDS_HEAL);
                let heal = match common::player_uuid_of(host, ally.entity()) {
                    Some(u) => crate::systems::party::synergies::triage(host, p, u, heal),
                    None => heal,
                };
                ally.heal(host, heal);
                if let Some(pos) = ally.entity().position(host) {
                    fx::particles_at(
                        host,
                        me,
                        "minecraft:heart",
                        [pos[0], pos[1] + 1.5, pos[2]],
                        4,
                        [0.4, 0.3, 0.4],
                        0.0,
                    );
                }
            }
            effects(
                host,
                p,
                "minecraft:block.amethyst_block.chime",
                "minecraft:happy_villager",
                20,
            );
        }
        "cleric.radiance" => {
            for mob in enemies_near(host, p, 8.0) {
                give(host, mob, "minecraft:glowing", 200, 0);
                if common::is_undead(host, mob.entity()) {
                    super::set_on_fire(host, mob.entity(), 5 * 20);
                    mob.entity().hurt(
                        host,
                        "minecraft:indirect_magic",
                        RADIANCE_DAMAGE,
                        Some(me),
                        Some(me),
                    );
                }
            }
            effects(
                host,
                p,
                "minecraft:block.beacon.activate",
                "minecraft:end_rod",
                40,
            );
        }
        "cleric.divine_intervention" => {
            for ally in allies_near(host, p, 10.0) {
                if let Some(max) = ally.max_health(host) {
                    ally.set_health(host, max);
                }
                ally.entity().extinguish_fire(host);
                remove_harmful(host, ally);
                give(host, ally, "minecraft:resistance", 200, 2);
                if life {
                    give(
                        host,
                        ally,
                        "minecraft:absorption",
                        DISCIPLE_ABSORPTION_TICKS,
                        0,
                    );
                }
                if let Some(pos) = ally.entity().position(host) {
                    fx::particles_at(
                        host,
                        me,
                        "minecraft:totem_of_undying",
                        [pos[0], pos[1] + 1.0, pos[2]],
                        30,
                        [0.5, 0.8, 0.5],
                        0.2,
                    );
                }
            }
            effects(host, p, "minecraft:item.totem.use", "minecraft:end_rod", 30);
        }
        _ => return false,
    }
    true
}

/// Smite Undead: 50% more damage to undead.
pub fn dealt(s: &SkillSnap, target: &MobInfo, amount: f32) -> f32 {
    if s.owns(SMITE_UNDEAD) && target.undead {
        amount * SMITE_MULTIPLIER
    } else {
        amount
    }
}

/// Preserve Life: below 30% health, Regeneration II for 5 s, once a minute.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    if !super::owns(host, uuid, PRESERVE_LIFE) || !common::is_alive(host, living) {
        return;
    }
    let (Some(h), Some(max)) = (living.health(host), living.max_health(host)) else {
        return;
    };
    if h >= max * PRESERVE_LIFE_THRESHOLD || !PRESERVE.ready(uuid) {
        return;
    }
    PRESERVE.start(uuid, PRESERVE_LIFE_COOLDOWN);
    let life = is_life(host, uuid);
    give(
        host,
        living,
        "minecraft:regeneration",
        disciple_ticks(life, 100),
        1,
    );
    effects(
        host,
        p,
        "minecraft:entity.player.levelup",
        "minecraft:heart",
        8,
    );
}

fn is_ore(host: &dyn mod_api::Host, state: mod_api::BlockState) -> bool {
    super::block_in_tag(host, state, "c:ores")
        || super::block_id(host, state).as_deref() == Some("minecraft:ancient_debris")
}

fn is_rare_ore(host: &dyn mod_api::Host, state: mod_api::BlockState) -> bool {
    super::block_in_tag(host, state, "minecraft:diamond_ores")
        || super::block_in_tag(host, state, "minecraft:emerald_ores")
        || super::block_id(host, state).as_deref() == Some("minecraft:ancient_debris")
}

/// A Cleric mining ore: progression XP, and Prospector's 20% chance of a second set of drops.
pub fn on_block_broken(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    pos: [i32; 3],
    state: mod_api::BlockState,
) {
    if p.is_creative(host).unwrap_or(false) || !is_ore(host, state) {
        return;
    }
    let xp = if is_rare_ore(host, state) {
        RARE_ORE_XP
    } else {
        ORE_XP
    };
    super::add_xp(host, p.uuid(), xp);
    if super::owns(host, p.uuid(), PROSPECTOR) && super::chance(PROSPECTOR_CHANCE) {
        super::extra_drops(host, p, pos, state, "minecraft:happy_villager");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disciple_of_life() {
        assert_eq!(disciple_heal(true, 8.0), 10.0);
        assert_eq!(disciple_heal(false, 8.0), 8.0);
        assert_eq!(disciple_ticks(true, 100), 125);
    }

    #[test]
    fn smite_undead_only() {
        let s = SkillSnap {
            owned: vec![SMITE_UNDEAD],
            ..Default::default()
        };
        let zombie = MobInfo {
            undead: true,
            ..Default::default()
        };
        assert_eq!(dealt(&s, &zombie, 4.0), 6.0);
        assert_eq!(dealt(&s, &MobInfo::default(), 4.0), 4.0);
    }
}
