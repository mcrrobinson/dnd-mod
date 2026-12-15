//! Druid skills (Java `DruidSkills`): Thorn Burst, Regrowth, Call of the Wild, Hardy Form, Circle of
//! the Moon's Primal Strike and Circle of the Land's Natural Recovery.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{LivingRef, PlayerRef, ServerHost};

use super::{Kill, SkillHit, SkillSnap, allies_near, effects, give, hostiles_near};
use crate::classes::{common, fx};

pub const HARDY_FORM: &str = "druid.hardy_form";
pub const MOON: &str = "druid.moon";
pub const LAND: &str = "druid.land";
pub const IDS: &[&str] = &[HARDY_FORM, MOON, LAND];

pub const ANIMAL_KILL_XP: i32 = 3;
pub const FORM_KILL_BONUS_XP: i32 = 4;
pub const WOLF_LIFETIME_TICKS: i32 = 60 * 20;
pub const PRIMAL_STRIKE_DAMAGE: f32 = 2.0;
pub const NATURAL_RECOVERY_SECONDS: u32 = 30;

fn recovery() -> &'static Mutex<HashMap<u128, u32>> {
    static R: OnceLock<Mutex<HashMap<u128, u32>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Whether the Druid is in an animal form (`DruidRules.isTransformed`).
// TODO(horizon-api): no player morphs (Wild Shape refuses), so a Druid is never transformed.
pub fn is_transformed(host: &mut dyn ServerHost, player: u128) -> bool {
    let _ = (host, player);
    false
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    match id {
        "druid.thorn_burst" => {
            for mob in hostiles_near(host, p, 6.0) {
                mob.entity()
                    .hurt(host, "minecraft:thorns", 3.0, Some(me), Some(me));
                give(host, mob, "minecraft:slowness", 80, 3);
            }
            effects(
                host,
                p,
                "minecraft:block.sweet_berry_bush.place",
                "minecraft:composter",
                40,
            );
        }
        "druid.regrowth" => {
            for ally in allies_near(host, p, 8.0) {
                let ticks = match common::player_uuid_of(host, ally.entity()) {
                    Some(u) => crate::systems::party::synergies::triage_ticks(host, p, u, 160),
                    None => 160,
                };
                give(host, ally, "minecraft:regeneration", ticks, 1);
                fx::particles(host, ally.entity(), "minecraft:heart", 3, 0.4);
            }
            effects(
                host,
                p,
                "minecraft:block.amethyst_block.chime",
                "minecraft:happy_villager",
                20,
            );
        }
        "druid.call_of_the_wild" => {
            for i in 0..3 {
                let angle = f64::from(i) * std::f64::consts::TAU / 3.0;
                // TODO(horizon-api): no tameable `setOwner`; the wolves are tamed, tagged with the
                // owner and steered like the Necromancer's summons.
                if let Some(wolf) = crate::classes::necromancer::spawn_servant(
                    host,
                    p.uuid(),
                    "minecraft:wolf",
                    None,
                    angle,
                    WOLF_LIFETIME_TICKS,
                    false,
                ) && let Some(l) = host.living(wolf)
                {
                    l.set_tamed(host, true);
                }
            }
            effects(host, p, "minecraft:entity.wolf.howl", "minecraft:poof", 20);
        }
        _ => return false,
    }
    true
}

/// Primal Strike (Moon): +2 melee damage in an animal form.
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    let me = s.entity_id();
    if s.owns(MOON) && hit.melee_by(me) && s.transformed {
        amount + PRIMAL_STRIKE_DAMAGE
    } else {
        amount
    }
}

/// Animals give XP, monsters more while transformed.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    let animal = is_animal(kill.victim_kind);
    let mut xp = if animal { ANIMAL_KILL_XP } else { 0 };
    if monster && is_transformed(host, kill.killer.uuid()) {
        xp += FORM_KILL_BONUS_XP;
    }
    xp
}

/// Java `instanceof AnimalEntity`: vanilla's breedable animals.
pub fn is_animal(kind: &str) -> bool {
    matches!(
        kind.strip_prefix("minecraft:"),
        Some(
            "cow"
                | "pig"
                | "sheep"
                | "chicken"
                | "rabbit"
                | "mooshroom"
                | "horse"
                | "donkey"
                | "mule"
                | "skeleton_horse"
                | "zombie_horse"
                | "llama"
                | "trader_llama"
                | "camel"
                | "wolf"
                | "cat"
                | "ocelot"
                | "fox"
                | "parrot"
                | "bee"
                | "goat"
                | "panda"
                | "polar_bear"
                | "turtle"
                | "axolotl"
                | "frog"
                | "strider"
                | "hoglin"
                | "sniffer"
                | "armadillo"
                | "happy_ghast"
        )
    )
}

/// Grass, moss or leaves underfoot (`onNaturalGround`).
fn on_natural_ground(host: &mut dyn ServerHost, p: PlayerRef) -> bool {
    let e = p.entity();
    if !e.on_ground(host).unwrap_or(false) {
        return false;
    }
    let (Some(level), Some(pos)) = (p.level(host), e.position(host)) else {
        return false;
    };
    let feet = [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ];
    let below = [feet[0], feet[1] - 1, feet[2]];
    let natural = |host: &mut dyn ServerHost, at: [i32; 3]| {
        level.block_state(host, at).is_some_and(|state| {
            matches!(
                super::block_id(host, state).as_deref(),
                Some("minecraft:grass_block" | "minecraft:moss_block" | "minecraft:moss_carpet")
            ) || super::block_in_tag(host, state, "minecraft:leaves")
        })
    };
    natural(host, below) || natural(host, feet)
}

/// Hardy Form's Resistance in an animal form; Natural Recovery's mana every 30 s on natural ground.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    if super::owns(host, uuid, HARDY_FORM) && is_transformed(host, uuid) {
        common::add_effect_flags(
            host,
            living,
            "minecraft:resistance",
            40,
            0,
            true,
            false,
            true,
        );
    }
    if common::has_subclass(host, uuid, LAND)
        && common::is_alive(host, living)
        && on_natural_ground(host, p)
    {
        let mut seconds = recovery()
            .lock()
            .ok()
            .and_then(|r| r.get(&uuid).copied())
            .unwrap_or(0)
            + 1;
        if seconds >= NATURAL_RECOVERY_SECONDS && !crate::core::mana::has_full(host, uuid) {
            crate::core::mana::regenerate(host, uuid);
            if let Some(pos) = p.entity().position(host) {
                fx::particles_at(
                    host,
                    p.entity(),
                    "minecraft:happy_villager",
                    [pos[0], pos[1] + 0.2, pos[2]],
                    6,
                    [0.4, 0.1, 0.4],
                    0.0,
                );
            }
            seconds = 0;
        }
        if let Ok(mut r) = recovery().lock() {
            r.insert(uuid, seconds.min(NATURAL_RECOVERY_SECONDS));
        }
    }
}

pub fn forget(player: u128) {
    if let Ok(mut r) = recovery().lock() {
        r.remove(&player);
    }
}
