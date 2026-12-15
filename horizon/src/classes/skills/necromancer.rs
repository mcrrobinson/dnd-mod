//! Necromancer skills (Java `NecromancerSkills`): Skeletal Archers, Wither Cloud, Army of the Dead,
//! Grave Pact, Life Drain, Death's Embrace and Plaguebringer's Grim Harvest. Bone Armor is an
//! attribute bonus; Raise Dead and the summons' steering live in `classes::necromancer`.

use mod_api::{EntityRef, HurtSource, LivingRef, PlayerRef, ServerHost};

use super::{Area, AreaKind, Kill, SkillHit, SkillSnap, effects, give, heal_later, start_area};
use crate::classes::necromancer as raise;
use crate::classes::{common, fx};
use crate::core::DndClass;

pub const GRAVE_PACT: &str = "necromancer.grave_pact";
pub const LIFE_DRAIN: &str = "necromancer.life_drain";
pub const DEATHS_EMBRACE: &str = "necromancer.deaths_embrace";
pub const IDS: &[&str] = &[
    GRAVE_PACT,
    LIFE_DRAIN,
    DEATHS_EMBRACE,
    "necromancer.bone_armor",
    raise::BONECALLER,
    raise::PLAGUEBRINGER,
];

pub const GRIM_HARVEST_HEAL: f32 = 4.0;
pub const SUMMON_KILL_XP: i32 = 3;
pub const WITHER_KILL_XP: i32 = 1;
pub const SUMMON_LIFETIME_TICKS: i32 = 1200;
pub const ARCHER_COUNT: usize = 2;
pub const ARMY_SIZE: usize = 6;
pub const GRAVE_PACT_RANGE: f64 = 48.0;
pub const LIFE_DRAIN_FRACTION: f32 = 0.1;
pub const CLOUD_TICKS: i32 = 120;
pub const CLOUD_RADIUS: f64 = 4.0;
pub const CLOUD_WITHER_TICKS: i32 = 60;
pub const EMBRACE_WITHER_TICKS: i32 = 60;

fn summon(host: &mut dyn ServerHost, p: PlayerRef, kind: &str, weapon: &str, angle: f64) {
    let uuid = p.uuid();
    let life = raise::lifetime(
        SUMMON_LIFETIME_TICKS,
        common::has_subclass(host, uuid, raise::BONECALLER),
    );
    let Some(e) = raise::spawn_servant(host, uuid, kind, Some(weapon), angle, life, true) else {
        return;
    };
    if super::owns(host, uuid, GRAVE_PACT)
        && let Some(l) = host.living(e)
    {
        grave_pact(host, l);
    }
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    match id {
        "necromancer.skeletal_archers" => {
            for i in 0..ARCHER_COUNT {
                summon(
                    host,
                    p,
                    "minecraft:skeleton",
                    "minecraft:bow",
                    i as f64 * std::f64::consts::PI,
                );
            }
            effects(
                host,
                p,
                "minecraft:entity.skeleton.ambient",
                "minecraft:soul",
                20,
            );
        }
        "necromancer.wither_cloud" => {
            let (Some(level), Some(at)) = (p.level(host), p.entity().position(host)) else {
                return false;
            };
            start_area(
                AreaKind::WitherCloud,
                p.uuid(),
                level,
                at,
                CLOUD_TICKS,
                false,
            );
            effects(
                host,
                p,
                "minecraft:entity.wither.shoot",
                "minecraft:large_smoke",
                30,
            );
        }
        "necromancer.army_of_the_dead" => {
            for i in 0..ARMY_SIZE {
                let angle = i as f64 * std::f64::consts::TAU / ARMY_SIZE as f64;
                if i % 2 == 0 {
                    summon(host, p, "minecraft:zombie", "minecraft:iron_sword", angle);
                } else {
                    summon(host, p, "minecraft:skeleton", "minecraft:bow", angle);
                }
            }
            effects(
                host,
                p,
                "minecraft:entity.wither.spawn",
                "minecraft:soul",
                40,
            );
        }
        _ => return false,
    }
    true
}

/// The Wither Cloud: smoke every 4 ticks, Wither II on hostiles inside every second.
pub fn wither_cloud(host: &mut dyn ServerHost, area: &Area, now: u64) {
    let c = area.center;
    if now.is_multiple_of(4) {
        let spread = [CLOUD_RADIUS / 2.0, 0.3, CLOUD_RADIUS / 2.0];
        fx::particles_in(
            host,
            area.level,
            "minecraft:large_smoke",
            [c[0], c[1] + 0.5, c[2]],
            12,
            spread,
            0.01,
        );
        fx::particles_in(
            host,
            area.level,
            "minecraft:squid_ink",
            [c[0], c[1] + 0.3, c[2]],
            4,
            [spread[0], 0.2, spread[2]],
            0.01,
        );
    }
    if now.is_multiple_of(20) {
        for mob in super::living_in_area(host, area.level, c, CLOUD_RADIUS, 2.0) {
            let e = mob.entity();
            let owned = raise::owner_of_servant(e) == Some(area.owner);
            let near = e
                .distance_to_sqr(host, c)
                .is_some_and(|d| d <= CLOUD_RADIUS * CLOUD_RADIUS);
            if common::is_monster(host, e) && !owned && near {
                give(host, mob, "minecraft:wither", CLOUD_WITHER_TICKS, 1);
            }
        }
        area.level.play_sound(
            host,
            "minecraft:block.soul_sand.step",
            c,
            mod_api::SoundSource::Players,
            0.6,
            0.6,
        );
    }
}

/// Death's Embrace: a Necromancer's swing withers the target (Wither II, 3 s).
pub fn on_attack(host: &mut dyn ServerHost, p: PlayerRef, target: LivingRef) {
    if common::has_passive(host, p.uuid(), DEATHS_EMBRACE) {
        give(host, target, "minecraft:wither", EMBRACE_WITHER_TICKS, 1);
    }
}

/// Life Drain: melee hits heal a tenth of the damage.
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    if s.owns(LIFE_DRAIN) && hit.melee_by(s.entity_id()) {
        heal_later(s.uuid, amount * LIFE_DRAIN_FRACTION);
    }
    amount
}

/// A kill of a withering target.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>) -> i32 {
    let withered = host
        .living(kill.victim)
        .is_some_and(|l| common::has_effect(host, l, "minecraft:wither"));
    i32::from(withered) * WITHER_KILL_XP
}

/// Grim Harvest on the Necromancer's own kills.
pub fn on_kill(host: &mut dyn ServerHost, kill: &Kill<'_>) {
    grim_harvest(host, kill.killer, kill.victim);
}

/// Grim Harvest (Plaguebringer): a dying target withered beyond the class's own 5-tick touch heals 4.
fn grim_harvest(host: &mut dyn ServerHost, p: PlayerRef, killed: EntityRef) {
    let Some(victim) = host.living(killed) else {
        return;
    };
    let Some(wither) = common::effect(host, victim, "minecraft:wither") else {
        return;
    };
    if (wither.duration <= raise::CLASS_HIT_WITHER_TICKS && wither.amplifier == 0)
        || !common::has_subclass(host, p.uuid(), raise::PLAGUEBRINGER)
    {
        return;
    }
    let Some(me) = host.living(p.entity()) else {
        return;
    };
    if !common::is_alive(host, me) {
        return;
    }
    me.heal(host, GRIM_HARVEST_HEAL);
    fx::particles(host, killed, "minecraft:soul", 8, 0.3);
}

/// Any monster's death: a summon's kill gives its Necromancer XP.
// TODO(horizon-api): no `getPrimeAdversary`, so a wither death by no one's hand doesn't credit the
// Necromancer who withered it (XP and Grim Harvest).
pub fn on_any_death(host: &mut dyn ServerHost, victim: EntityRef, source: &HurtSource<'_>) {
    if !common::is_monster(host, victim) || source.causing <= 0 {
        return;
    }
    let Some(killer) = u32::try_from(source.causing)
        .ok()
        .and_then(|id| host.entity(id))
    else {
        return;
    };
    if let Some(owner) = raise::owner_of_servant(killer)
        && common::class_of(host, owner) == DndClass::Necromancer
    {
        super::add_xp(host, owner, SUMMON_KILL_XP);
    }
}

fn grave_pact(host: &mut dyn ServerHost, mob: LivingRef) {
    give(host, mob, "minecraft:strength", 60, 0);
    give(host, mob, "minecraft:resistance", 60, 0);
}

/// Grave Pact: the Necromancer's summons within 48 blocks keep Strength and Resistance.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, _living: LivingRef) {
    if !super::owns(host, p.uuid(), GRAVE_PACT) {
        return;
    }
    let Some(at) = p.entity().position(host) else {
        return;
    };
    for e in raise::servants_of(p.uuid()) {
        let near = e
            .distance_to_sqr(host, at)
            .is_some_and(|d| d <= GRAVE_PACT_RANGE * GRAVE_PACT_RANGE);
        if near && let Some(l) = host.living(e) {
            grave_pact(host, l);
        }
    }
}
