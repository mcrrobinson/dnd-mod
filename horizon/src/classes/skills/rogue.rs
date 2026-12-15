//! Rogue skills (Java `RogueSkills`): Shadowstep, Smoke Bomb, Danger Sense (and its sidestep),
//! Death Mark, Backstab, Poisoned Blades, Light Feet, and the Assassin's Assassinate. Fleet is an
//! attribute bonus; Vanish lives in `classes::rogue`.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use mod_api::{EntityRef, PlayerRef, ServerHost};

use super::{
    Cooldowns, Kill, MobInfo, Post, SkillHit, SkillSnap, effects, give, hostiles_near, post,
};
use crate::classes::{common, fx};
use crate::core::DndClass;

pub const BACKSTAB: &str = "rogue.backstab";
pub const POISONED_BLADES: &str = "rogue.poisoned_blades";
pub const LIGHT_FEET: &str = "rogue.light_feet";
pub const ASSASSIN: &str = "rogue.assassin";
pub const THIEF: &str = "rogue.thief";
pub const IDS: &[&str] = &[
    BACKSTAB,
    POISONED_BLADES,
    LIGHT_FEET,
    "rogue.fleet",
    ASSASSIN,
    THIEF,
];

/// The items package's Danger Sense effect.
pub const DANGER_SENSE_EFFECT: &str = "dndclasses:danger_sense";
pub const DANGER_SENSE_SECONDS: [f64; 4] = [5.0, 6.0, 7.0, 8.0];
pub const SIDESTEP_SPEED: f64 = 0.45;
pub const ASSASSINATE_MULTIPLIER: f32 = 2.0;
pub const ASSASSINATE_WINDOW_TICKS: i32 = 5 * 20;
pub const BACKSTAB_MULTIPLIER: f32 = 1.5;
pub const LIGHT_FEET_MULTIPLIER: f32 = 0.5;
pub const STEALTH_KILL_BONUS_XP: i32 = 4;
pub const SHADOWSTEP_RANGE: f64 = 12.0;
const ASSASSINATE: Cooldowns = Cooldowns("rogue.assassinate");

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    let Some(living) = host.living(me) else {
        return false;
    };
    match id {
        "rogue.shadowstep" => {
            let Some(target) = shadowstep_target(host, p) else {
                return false;
            };
            effects(
                host,
                p,
                "minecraft:entity.enderman.teleport",
                "minecraft:large_smoke",
                20,
            );
            me.teleport_to(host, target, None);
            me.reset_fall_distance(host);
            effects(
                host,
                p,
                "minecraft:entity.enderman.teleport",
                "minecraft:portal",
                30,
            );
        }
        "rogue.smoke_bomb" => {
            for mob in hostiles_near(host, p, 6.0) {
                give(host, mob, "minecraft:blindness", 100, 0);
                give(host, mob, "minecraft:slowness", 100, 1);
                if let Some(m) = host.mob(mob.entity())
                    && m.target(host).is_some_and(|t| t.entity() == me)
                {
                    m.set_target(host, None);
                }
            }
            give(host, living, "minecraft:speed", 60, 0);
            if let Some(pos) = me.position(host) {
                fx::particles_at(
                    host,
                    me,
                    "minecraft:campfire_cosy_smoke",
                    [pos[0], pos[1] + 1.0, pos[2]],
                    40,
                    [2.0, 1.0, 2.0],
                    0.01,
                );
            }
            effects(
                host,
                p,
                "minecraft:entity.generic.extinguish_fire",
                "minecraft:large_smoke",
                30,
            );
        }
        "rogue.danger_sense" => {
            let rank = common::rank(host, p.uuid(), DndClass::Rogue);
            let ticks = common::ticks(common::per_rank(&DANGER_SENSE_SECONDS, rank));
            common::add_effect_flags(
                host,
                living,
                DANGER_SENSE_EFFECT,
                ticks,
                0,
                false,
                false,
                true,
            );
            effects(
                host,
                p,
                "minecraft:entity.illusioner.prepare_mirror",
                "minecraft:cloud",
                20,
            );
        }
        "rogue.death_mark" => {
            give(host, living, "minecraft:invisibility", 200, 0);
            give(host, living, "minecraft:strength", 200, 1);
            give(host, living, "minecraft:speed", 200, 1);
            effects(
                host,
                p,
                "minecraft:entity.wither.ambient",
                "minecraft:smoke",
                30,
            );
        }
        _ => return false,
    }
    true
}

/// The furthest clear spot along the view, up to 12 blocks, at least a block away.
fn shadowstep_target(host: &mut dyn ServerHost, p: PlayerRef) -> Option<[f64; 3]> {
    let me = p.entity();
    let eye = me.eye_position(host)?;
    let look = me.view_vector(host)?;
    let feet = me.position(host)?;
    let [min, max] = me.bounding_box(host)?;
    let level = p.level(host)?;
    let end = [
        eye[0] + look[0] * SHADOWSTEP_RANGE,
        eye[1] + look[1] * SHADOWSTEP_RANGE,
        eye[2] + look[2] * SHADOWSTEP_RANGE,
    ];
    let hit = level.clip(
        host,
        eye,
        end,
        mod_api::ClipBlock::Collider,
        mod_api::ClipFluid::None,
    )?;
    let reach = ((0..3)
        .map(|i| (hit.location[i] - eye[i]).powi(2))
        .sum::<f64>())
    .sqrt()
        - 0.5;
    let offset = [feet[0] - eye[0], feet[1] - eye[1], feet[2] - eye[2]];
    let mut d = reach;
    while d > 1.0 {
        let to = [
            eye[0] + look[0] * d + offset[0],
            eye[1] + look[1] * d + offset[1],
            eye[2] + look[2] * d + offset[2],
        ];
        let shift = [to[0] - feet[0], to[1] - feet[1], to[2] - feet[2]];
        let aabb = [
            min[0] + shift[0],
            min[1] + shift[1],
            min[2] + shift[2],
            max[0] + shift[0],
            max[1] + shift[1],
            max[2] + shift[2],
        ];
        if level.has_collisions(host, aabb) == Some(false) {
            return Some(to);
        }
        d -= 0.5;
    }
    None
}

fn dodged() -> &'static Mutex<HashSet<u32>> {
    static D: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
    D.get_or_init(Default::default)
}

/// True the first time this projectile is dodged (Java's per-projectile `dnd$dodged`).
pub fn dodged_once(projectile: EntityRef) -> bool {
    let Ok(mut d) = dodged().lock() else {
        return false;
    };
    if d.len() > 512 {
        d.clear();
    }
    d.insert(projectile.id())
}

/// A hop sideways out of a projectile's path, with a puff of smoke where it would have hit.
pub fn sidestep(host: &mut dyn ServerHost, p: PlayerRef, projectile: EntityRef) {
    let me = p.entity();
    let flight = projectile.velocity(host).unwrap_or([0.0; 3]);
    let mut side = [-flight[2], 0.0, flight[0]];
    if side[0] * side[0] + side[2] * side[2] < 1.0e-6 {
        let look = me.view_vector(host).unwrap_or([0.0, 0.0, 1.0]);
        side = [-look[2], 0.0, look[0]];
    }
    let len = (side[0] * side[0] + side[2] * side[2]).sqrt().max(1.0e-6);
    let speed = if super::chance(0.5) {
        SIDESTEP_SPEED
    } else {
        -SIDESTEP_SPEED
    };
    let v = me.velocity(host).unwrap_or([0.0; 3]);
    p.set_velocity(
        host,
        [
            v[0] + side[0] / len * speed,
            v[1] + 0.1,
            v[2] + side[2] / len * speed,
        ],
    );
    fx::sound_pitched(host, me, "minecraft:entity.player.attack.sweep", 0.8, 1.6);
    if let Some(at) = projectile.position(host) {
        fx::particles_at(host, me, "minecraft:cloud", at, 8, [0.2; 3], 0.02);
        fx::particles_at(host, me, "minecraft:large_smoke", at, 6, [0.15; 3], 0.01);
    }
}

/// Vanish by an Assassin opens Assassinate's window: invisible and 5 s after.
pub fn on_vanish(host: &mut dyn ServerHost, player: u128, ticks: i32) {
    if common::has_subclass(host, player, ASSASSIN) {
        ASSASSINATE.start(player, ticks + ASSASSINATE_WINDOW_TICKS);
    }
}

/// Assassinate: the first attack roll in the window is an automatic critical.
// Registered with `d20::attacks::register_auto_crit` (`classes::specials`).
pub fn assassinate_crit(host: &mut dyn ServerHost, player: u128) -> bool {
    ASSASSINATE.take(player)
        && common::class_of(host, player) == DndClass::Rogue
        && common::has_subclass(host, player, ASSASSIN)
}

/// A monster killed while sneaking or invisible.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    let e = kill.killer.entity();
    let stealthy = e.is_crouching(host).unwrap_or(false) || e.is_invisible(host).unwrap_or(false);
    i32::from(monster && stealthy) * STEALTH_KILL_BONUS_XP
}

/// Backstab (×1.5 sneaking or invisible), Assassin (×2 on a mob not after the Rogue), Poisoned Blades.
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, target: &MobInfo, mut amount: f32) -> f32 {
    if !hit.melee_by(s.entity_id()) {
        return amount;
    }
    if s.owns(BACKSTAB) && s.stealthy {
        amount *= BACKSTAB_MULTIPLIER;
    }
    if s.owns(ASSASSIN) && target.mob && target.target != Some(s.uuid) {
        amount *= ASSASSINATE_MULTIPLIER;
    }
    if s.owns(POISONED_BLADES)
        && let Some(t) = hit.victim_id()
    {
        post(Post::Effect {
            target: t,
            effect: "minecraft:poison",
            ticks: 60,
            amplifier: 0,
            ambient: false,
            visible: true,
        });
    }
    amount
}

/// Danger Sense stops projectiles; Light Feet halves fall damage.
pub fn taken(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    if hit.projectile() && s.danger_sense {
        return 0.0;
    }
    if hit.damage_type == "minecraft:fall" && s.owns(LIGHT_FEET) {
        amount * LIGHT_FEET_MULTIPLIER
    } else {
        amount
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assassin_on_unaware_mob() {
        let s = SkillSnap {
            uuid: 42,
            entity: 1,
            owned: vec![ASSASSIN, BACKSTAB],
            stealthy: true,
            ..Default::default()
        };
        let hit = SkillHit {
            damage_type: "minecraft:player_attack",
            causing: 1,
            direct: 1,
            victim: 2,
            victim_kind: "minecraft:zombie",
        };
        let unaware = MobInfo {
            mob: true,
            ..Default::default()
        };
        assert_eq!(dealt(&s, &hit, &unaware, 4.0), 12.0);
        let hunting = MobInfo {
            mob: true,
            target: Some(42),
            ..Default::default()
        };
        assert_eq!(dealt(&s, &hit, &hunting, 4.0), 6.0);
    }
}
