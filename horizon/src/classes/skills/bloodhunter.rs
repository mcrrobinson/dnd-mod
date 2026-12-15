//! Blood Hunter skills (Java `BloodHunterSkills`): Curse of Binding, Hybrid Transformation, Blood
//! Moon, Crimson Rite, Hemocraft, Sunshield, Predator, Profane Soul's Rite Focus and the Lycan's
//! Stalker's Prowess. Blood Control and the day/night sword rule live in `classes::bloodhunter`.

use mod_api::{AttributeOperation, LivingRef, PlayerRef, ServerHost};

use super::{
    Cooldowns, Kill, MobInfo, Post, SkillHit, SkillSnap, effects, give, heal_later, hostiles_near,
    post,
};
use crate::classes::{common, fx};

pub const CRIMSON_RITE: &str = "bloodhunter.crimson_rite";
pub const HEMOCRAFT: &str = "bloodhunter.hemocraft";
pub const SUNSHIELD: &str = "bloodhunter.sunshield";
pub const PREDATOR: &str = "bloodhunter.predator";
pub const PROFANE_SOUL: &str = "bloodhunter.profane_soul";
pub const LYCAN: &str = "bloodhunter.lycan";
pub const CURSE_OF_BINDING: &str = "bloodhunter.curse_of_binding";
pub const IDS: &[&str] = &[
    CRIMSON_RITE,
    HEMOCRAFT,
    SUNSHIELD,
    PREDATOR,
    PROFANE_SOUL,
    LYCAN,
];

pub const RITE_FOCUS_EXTRA_BLEED_TICKS: i32 = 2 * 20;
pub const RITE_FOCUS_BINDING_MANA: i32 = 2;
pub const STALKERS_PROWESS_SPEED: f64 = 0.10;
pub const STALKER_TRANSFORM_TICKS: i32 = 20 * 20;
pub const NIGHT_SWORD_KILL_BONUS_XP: i32 = 3;
pub const BLEED_TICKS: i32 = 40;
pub const BINDING_RANGE: f64 = 20.0;
pub const BINDING_TICKS: i32 = 80;
pub const HEMOCRAFT_HEAL: f32 = 1.0;
pub const SUNSHIELD_DAY_FACTOR: f32 = 1.5;
pub const TRANSFORM_TICKS: i32 = 300;
pub const PREDATOR_RADIUS: f64 = 16.0;
pub const BLOOD_MOON_TICKS: i32 = 400;
pub const BLOOD_MOON_DAY_FACTOR: f32 = 4.0;
pub const BLOOD_MOON_LIFESTEAL: f32 = 0.2;
const STALKERS_PROWESS_ID: &str = "bloodhunter.lycan";
const BLOOD_MOON: Cooldowns = Cooldowns("bloodhunter.blood_moon");

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    let Some(living) = host.living(me) else {
        return false;
    };
    match id {
        CURSE_OF_BINDING => {
            let Some(target) = common::looked_at(host, p, BINDING_RANGE, &|h, l| {
                h.mob(l.entity()).is_some()
                    && !matches!(
                        common::entity_type(h, l.entity()).as_deref(),
                        Some("minecraft:ender_dragon" | "minecraft:wither")
                    )
            }) else {
                return false;
            };
            give(host, target, super::FREEZE, BINDING_TICKS, 0);
            give(host, target, "minecraft:glowing", BINDING_TICKS, 0);
            fx::particles(
                host,
                target.entity(),
                "minecraft:damage_indicator",
                15,
                0.45,
            );
            effects(
                host,
                p,
                "minecraft:block.chain.place",
                "minecraft:crimson_spore",
                20,
            );
        }
        "bloodhunter.hybrid_transformation" => {
            let ticks = if common::has_subclass(host, p.uuid(), LYCAN) {
                STALKER_TRANSFORM_TICKS
            } else {
                TRANSFORM_TICKS
            };
            give(host, living, "minecraft:strength", ticks, 1);
            give(host, living, "minecraft:speed", ticks, 0);
            give(host, living, "minecraft:jump_boost", ticks, 1);
            effects(
                host,
                p,
                "minecraft:entity.wolf.howl",
                "minecraft:angry_villager",
                20,
            );
        }
        "bloodhunter.blood_moon" => {
            BLOOD_MOON.start(p.uuid(), BLOOD_MOON_TICKS);
            let text = common::msg("bloodhunter.blood_moon", "The Blood Moon rises.", "white");
            common::action_bar(host, p, text);
            effects(
                host,
                p,
                "minecraft:entity.wither.spawn",
                "minecraft:crimson_spore",
                40,
            );
        }
        _ => return false,
    }
    true
}

/// Night kills of monsters with a sword in melee.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    let Some(s) = super::snap(kill.killer.entity().id() as i32) else {
        return 0;
    };
    let _ = host;
    i32::from(monster && kill.melee && s.sword && s.night) * NIGHT_SWORD_KILL_BONUS_XP
}

/// The damage factor of Sunshield and the Blood Moon on a sword hit, before the class's own
/// day/night rule.
pub fn day_factor(sword: bool, night: bool, blood_moon: bool, sunshield: bool) -> f32 {
    if !sword || night {
        1.0
    } else if blood_moon {
        BLOOD_MOON_DAY_FACTOR
    } else if sunshield {
        SUNSHIELD_DAY_FACTOR
    } else {
        1.0
    }
}

/// Crimson Rite's bleed, Hemocraft's heal, Sunshield and the Blood Moon's damage and lifesteal.
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, target: &MobInfo, mut amount: f32) -> f32 {
    let melee = s.sword && hit.melee_by(s.entity_id());
    let blood_moon = BLOOD_MOON.active(s.uuid);
    if melee
        && s.owns(CRIMSON_RITE)
        && let Some(t) = hit.victim_id()
    {
        let bleed = BLEED_TICKS
            + if s.owns(PROFANE_SOUL) {
                RITE_FOCUS_EXTRA_BLEED_TICKS
            } else {
                0
            };
        post(Post::Effect {
            target: t,
            effect: "minecraft:wither",
            ticks: bleed,
            amplifier: 0,
            ambient: false,
            visible: true,
        });
    }
    if melee && s.night && s.owns(HEMOCRAFT) {
        heal_later(s.uuid, HEMOCRAFT_HEAL);
    }
    amount *= day_factor(s.sword, s.night, blood_moon, s.owns(SUNSHIELD));
    if blood_moon {
        let dealt = if s.sword {
            amount * if s.night { 2.0 } else { 0.5 }
        } else {
            amount
        };
        heal_later(
            s.uuid,
            dealt.min(target.health.max(0.0)) * BLOOD_MOON_LIFESTEAL,
        );
    }
    amount
}

/// Stalker's Prowess (Lycan): +10% speed at night.
pub fn stalkers_prowess(host: &mut dyn ServerHost, living: LivingRef, wanted: bool) {
    common::keep_modifier(
        host,
        living,
        "minecraft:movement_speed",
        STALKERS_PROWESS_ID,
        STALKERS_PROWESS_SPEED,
        AttributeOperation::AddMultipliedBase,
        wanted,
    );
}

/// Stalker's Prowess, the Blood Moon's spores, and Predator's night vision and glowing prey.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    let night = super::snap(p.entity().id() as i32).is_some_and(|s| s.night);
    let lycan = common::has_subclass(host, uuid, LYCAN);
    stalkers_prowess(host, living, lycan && night);
    if BLOOD_MOON.active(uuid)
        && let Some(pos) = p.entity().position(host)
    {
        fx::particles_at(
            host,
            p.entity(),
            "minecraft:crimson_spore",
            [pos[0], pos[1] + 1.0, pos[2]],
            10,
            [0.5, 0.6, 0.5],
            0.02,
        );
    }
    if night && super::owns(host, uuid, PREDATOR) {
        let vision = common::effect(host, living, "minecraft:night_vision");
        if vision.is_none_or(|v| v.duration < 220) {
            common::add_effect_flags(
                host,
                living,
                "minecraft:night_vision",
                300,
                0,
                true,
                false,
                true,
            );
        }
        for mob in hostiles_near(host, p, PREDATOR_RADIUS) {
            common::add_effect_flags(host, mob, "minecraft:glowing", 40, 0, true, false, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_factors() {
        assert_eq!(day_factor(true, false, false, true), 1.5);
        assert_eq!(day_factor(true, false, true, true), 4.0);
        assert_eq!(day_factor(true, true, true, true), 1.0);
        assert_eq!(day_factor(false, false, true, true), 1.0);
    }
}
