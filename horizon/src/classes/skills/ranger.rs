//! Ranger skills (Java `RangerSkills`): Volley, Snare, Rain of Arrows, Sharpshooter, Hunter's Mark,
//! Hunter's Colossus Slayer and Horizon Walker's Planar Warrior. Natural Explorer is an attribute
//! bonus; Arrow Storm lives in `classes::ranger`.

use mod_api::{LivingRef, PlayerRef, ServerHost};

use super::{
    Area, AreaKind, Cooldowns, Kill, MobInfo, Post, SkillHit, SkillSnap, effects, give,
    hostiles_near, post,
};
use crate::classes::{common, fx};

pub const SHARPSHOOTER: &str = "ranger.sharpshooter";
pub const HUNTERS_MARK: &str = "ranger.hunters_mark";
pub const HUNTER: &str = "ranger.hunter";
pub const HORIZON_WALKER: &str = "ranger.horizon_walker";
pub const IDS: &[&str] = &[
    SHARPSHOOTER,
    HUNTERS_MARK,
    "ranger.natural_explorer",
    HUNTER,
    HORIZON_WALKER,
];

pub const BOW_KILL_BONUS_XP: i32 = 2;
pub const LONG_SHOT_BONUS_XP: i32 = 2;
pub const LONG_SHOT_DISTANCE: f64 = 20.0;
pub const SHARPSHOOTER_BONUS: f32 = 1.25;
pub const MARKED_BONUS: f32 = 1.2;
pub const MARK_TICKS: i32 = 200;
pub const VOLLEY_ARROWS: i32 = 5;
pub const VOLLEY_SPREAD_DEGREES: f64 = 10.0;
pub const VOLLEY_SPEED: f64 = 3.0;
/// How far a simulated Volley arrow reaches.
pub const VOLLEY_RANGE: f64 = 48.0;
pub const RAIN_RANGE: f64 = 30.0;
pub const RAIN_RADIUS: f64 = 6.0;
pub const RAIN_HEIGHT: f64 = 15.0;
pub const RAIN_TICKS: i32 = 60;
pub const RAIN_ARROWS_PER_TICK: usize = 2;
pub const RAIN_ARROW_DAMAGE: f32 = 4.0;
pub const COLOSSUS_SLAYER_DAMAGE: f32 = 3.0;
pub const COLOSSUS_SLAYER_COOLDOWN_TICKS: i32 = 20;
pub const PLANAR_WARRIOR_MULTIPLIER: f32 = 1.2;
const COLOSSUS: Cooldowns = Cooldowns("ranger.colossus_slayer");

/// A critical arrow's damage at `speed` blocks a tick: `ceil(speed * 2)` plus up to half again.
pub fn crit_arrow_damage(speed: f64, roll: usize) -> f32 {
    let base = (speed * 2.0).ceil() as usize;
    (base + roll % (base / 2 + 2)) as f32
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    match id {
        "ranger.volley" => {
            // TODO(horizon-api): no arrow spawn (only thrown item projectiles); each of the five
            // critical arrows is a ray that hurts the first thing it meets.
            let (Some(eye), Some(look), Some(level)) =
                (me.eye_position(host), me.view_vector(host), p.level(host))
            else {
                return false;
            };
            let middle = f64::from(VOLLEY_ARROWS - 1) / 2.0;
            for i in 0..VOLLEY_ARROWS {
                let a = ((f64::from(i) - middle) * VOLLEY_SPREAD_DEGREES).to_radians();
                let dir = [
                    look[0] * a.cos() - look[2] * a.sin(),
                    look[1],
                    look[0] * a.sin() + look[2] * a.cos(),
                ];
                let mut to = [
                    eye[0] + dir[0] * VOLLEY_RANGE,
                    eye[1] + dir[1] * VOLLEY_RANGE,
                    eye[2] + dir[2] * VOLLEY_RANGE,
                ];
                if let Some(hit) = level.clip(
                    host,
                    eye,
                    to,
                    mod_api::ClipBlock::Collider,
                    mod_api::ClipFluid::None,
                ) && !hit.miss
                {
                    to = hit.location;
                }
                let mut hits = level
                    .ray_trace_entities(host, eye, to, 0.3, Some(me))
                    .unwrap_or_default();
                hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
                let target = hits
                    .into_iter()
                    .find_map(|h| host.living(h.entity).filter(|l| common::is_alive(host, *l)));
                let end = match target {
                    Some(t) => {
                        let damage = crit_arrow_damage(VOLLEY_SPEED, super::pick(64));
                        t.entity()
                            .hurt(host, "minecraft:arrow", damage, Some(me), Some(me));
                        super::center_of(host, t.entity()).unwrap_or(to)
                    }
                    None => to,
                };
                super::beam(host, me, "minecraft:crit", eye, end);
            }
            fx::sound_pitched(host, me, "minecraft:entity.arrow.shoot", 1.0, 0.8);
        }
        "ranger.snare" => {
            for mob in hostiles_near(host, p, 6.0) {
                give(host, mob, "minecraft:slowness", 100, 4);
            }
            effects(
                host,
                p,
                "minecraft:block.grass.break",
                "minecraft:item_slime",
                30,
            );
        }
        "ranger.rain_of_arrows" => {
            let Some((true, at)) = super::view_hit(host, p, RAIN_RANGE) else {
                return false;
            };
            let Some(level) = p.level(host) else {
                return false;
            };
            super::start_area(
                AreaKind::RainOfArrows,
                p.uuid(),
                level,
                at,
                RAIN_TICKS,
                true,
            );
            fx::sound_pitched(host, me, "minecraft:item.crossbow.shoot", 1.0, 0.6);
        }
        _ => return false,
    }
    true
}

/// Rain of Arrows: two arrows a tick fall somewhere in the circle.
// TODO(horizon-api): no arrow spawn; each arrow hurts what stands under its point (4 damage, the
// owner spared as Java's rain tag spares them) and draws a falling streak.
pub fn rain(host: &mut dyn ServerHost, area: &Area, _now: u64) {
    let owner = host.player(area.owner).map(|p| p.entity());
    let c = area.center;
    let under = super::living_in_area(
        host,
        area.level,
        [c[0], c[1] + RAIN_HEIGHT / 2.0, c[2]],
        RAIN_RADIUS + 1.0,
        RAIN_HEIGHT / 2.0 + 1.0,
    );
    for _ in 0..RAIN_ARROWS_PER_TICK {
        let angle = super::unit() * std::f64::consts::TAU;
        let r = super::unit().sqrt() * RAIN_RADIUS;
        let (x, z) = (c[0] + angle.cos() * r, c[2] + angle.sin() * r);
        fx::particles_in(
            host,
            area.level,
            "minecraft:crit",
            [x, c[1] + 2.0, z],
            3,
            [0.05, 1.5, 0.05],
            0.0,
        );
        let struck = under.iter().copied().find(|l| {
            Some(l.entity()) != owner
                && l.entity().bounding_box(host).is_some_and(|[min, max]| {
                    x >= min[0] - 0.25
                        && x <= max[0] + 0.25
                        && z >= min[2] - 0.25
                        && z <= max[2] + 0.25
                })
        });
        if let Some(t) = struck {
            t.entity()
                .hurt(host, "minecraft:arrow", RAIN_ARROW_DAMAGE, owner, owner);
        }
    }
}

/// Arrow kills, more from 20 blocks or further.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    if !monster || !kill.arrow {
        return 0;
    }
    let far = kill
        .killer
        .entity()
        .position(host)
        .and_then(|at| kill.victim.distance_to_sqr(host, at))
        .is_some_and(|d| d >= LONG_SHOT_DISTANCE * LONG_SHOT_DISTANCE);
    BOW_KILL_BONUS_XP + if far { LONG_SHOT_BONUS_XP } else { 0 }
}

/// Sharpshooter, Colossus Slayer, Planar Warrior and Hunter's Mark.
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, target: &MobInfo, mut amount: f32) -> f32 {
    let arrow = hit.arrow();
    if arrow && s.owns(SHARPSHOOTER) {
        amount *= SHARPSHOOTER_BONUS;
    }
    if arrow && s.owns(HUNTER) && target.health < target.max_health && COLOSSUS.ready(s.uuid) {
        COLOSSUS.start(s.uuid, COLOSSUS_SLAYER_COOLDOWN_TICKS);
        amount += COLOSSUS_SLAYER_DAMAGE;
    }
    if s.owns(HORIZON_WALKER) && s.planar {
        amount *= PLANAR_WARRIOR_MULTIPLIER;
    }
    if s.owns(HUNTERS_MARK) {
        if target.glowing {
            amount *= MARKED_BONUS;
        }
        if arrow && let Some(t) = hit.victim_id() {
            post(Post::Effect {
                target: t,
                effect: "minecraft:glowing",
                ticks: MARK_TICKS,
                amplifier: 0,
                ambient: false,
                visible: true,
            });
        }
    }
    amount
}

/// Horizon Walker: Speed in the Nether and the End.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let planar = p.dimension(host).is_some_and(|d| {
        matches!(
            d.to_string().as_str(),
            "minecraft:the_nether" | "minecraft:the_end"
        )
    });
    if planar && common::has_subclass(host, p.uuid(), HORIZON_WALKER) {
        common::add_effect_flags(host, living, "minecraft:speed", 60, 0, true, false, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volley_arrow_damage() {
        assert_eq!(crit_arrow_damage(3.0, 0), 6.0);
        assert_eq!(crit_arrow_damage(3.0, 4), 10.0);
        for roll in 0..20 {
            let d = crit_arrow_damage(3.0, roll);
            assert!((6.0..=10.0).contains(&d));
        }
    }

    #[test]
    fn marked_and_sharpshooter() {
        let s = SkillSnap {
            owned: vec![SHARPSHOOTER, HUNTERS_MARK],
            ..Default::default()
        };
        let hit = SkillHit {
            damage_type: "minecraft:arrow",
            causing: 1,
            direct: 2,
            victim: 3,
            victim_kind: "minecraft:zombie",
        };
        let marked = MobInfo {
            glowing: true,
            ..Default::default()
        };
        assert!((dealt(&s, &hit, &marked, 10.0) - 15.0).abs() < 1.0e-4);
    }
}
