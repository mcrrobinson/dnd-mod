//! Monk skills (Java `MonkSkills`): Stunning Strike, Step of the Wind, Quivering Palm, Flurry of
//! Blows, Deflect Missiles, Slow Fall, Unarmored Movement, and Drunken Master's Tipsy Sway and Ale.
//! Flurry Rush and Open Hand Technique live in `classes::monk`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{AttributeOperation, PlayerRef, ServerHost};

use super::{Cooldowns, Kill, Post, SkillHit, SkillSnap, effects, give, hostiles_near, post};
use crate::classes::{common, fx};
use crate::core::DndClass;

use crate::core::Ability;
use crate::d20;
use crate::d20::conditions::class_features as cf;

pub const STUNNING_STRIKE_SAVE: &str = "save.dndclasses.stunning_strike";
pub const STUNNING_STRIKE_TAG: &str = "stunning_strike";
pub const FLURRY_OF_BLOWS: &str = "monk.flurry_of_blows";
pub const DEFLECT_MISSILES: &str = "monk.deflect_missiles";
pub const SLOW_FALL: &str = "monk.slow_fall";
pub const UNARMORED_MOVEMENT: &str = "monk.unarmored_movement";
pub const OPEN_HAND: &str = "monk.open_hand";
pub const DRUNKEN_MASTER: &str = "monk.drunken_master";
pub const IDS: &[&str] = &[
    FLURRY_OF_BLOWS,
    DEFLECT_MISSILES,
    SLOW_FALL,
    UNARMORED_MOVEMENT,
    OPEN_HAND,
    DRUNKEN_MASTER,
];

pub const UNARMED_KILL_BONUS_XP: i32 = 3;
pub const FLURRY_HITS: u32 = 3;
pub const FLURRY_MULTIPLIER: f32 = 1.5;
pub const FLURRY_WINDOW_TICKS: u64 = 60;
pub const STUN_RADIUS: f64 = 4.0;
pub const STUN_TICKS: i32 = 80;
pub const DEFLECT_CHANCE: f32 = 0.5;
pub const FALL_DAMAGE_MULTIPLIER: f32 = 0.25;
pub const DASH_SPEED: f64 = 1.4;
pub const DASH_LIFT: f64 = 0.25;
pub const UNARMORED_SPEED_BONUS: f64 = 0.15;
pub const QUIVERING_PALM_DAMAGE: f32 = 20.0;
pub const QUIVERING_PALM_TICKS: i32 = 200;
pub const TIPSY_SWAY_CHANCE: f32 = 0.15;
pub const ALE_MANA: i32 = 2;
const UNARMORED_SPEED_ID: &str = "monk.unarmored_movement";
const QUIVERING_PALM: Cooldowns = Cooldowns("monk.quivering_palm");

/// The last target and hit count of each Monk's Flurry of Blows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Combo {
    target: i32,
    hits: u32,
    last: u64,
}

fn combos() -> &'static Mutex<HashMap<u128, Combo>> {
    static C: OnceLock<Mutex<HashMap<u128, Combo>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// The hit count after this hit, and whether it is the combo's third (×1.5).
pub fn flurry_step(previous: Option<(i32, u32, u64)>, target: i32, now: u64) -> (u32, bool) {
    let continues = previous
        .is_some_and(|(t, _, last)| t == target && now.saturating_sub(last) <= FLURRY_WINDOW_TICKS);
    let hits = if continues {
        previous.map_or(0, |p| p.1) + 1
    } else {
        1
    };
    if hits >= FLURRY_HITS {
        (0, true)
    } else {
        (hits, false)
    }
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    match id {
        "monk.stunning_strike" => {
            let dc = cf::stunning_strike_dc(host, p);
            for mob in hostiles_near(host, p, STUN_RADIUS) {
                // CON save: a failure is Stunned (bosses shrug it off), a success the old daze.
                let target = d20::Creature::of(host, mob.entity());
                let saved = d20::saves::of(target, Ability::Con, dc)
                    .label(STUNNING_STRIKE_SAVE)
                    .source(Some(me))
                    .tags(&[STUNNING_STRIKE_TAG])
                    .roll(host)
                    .succeeded();
                let stunned = !saved
                    && d20::conditions::of(target, d20::conditions::Condition::Stunned)
                        .source(host, Some(me))
                        .key(STUNNING_STRIKE_TAG)
                        .ticks(cf::STUNNING_STRIKE_STUN_TICKS)
                        .apply(host)
                        .is_some();
                if !stunned {
                    give(host, mob, "minecraft:slowness", STUN_TICKS, 3);
                    give(host, mob, "minecraft:weakness", STUN_TICKS, 1);
                }
                if let Some(eye) = mob.entity().eye_position(host) {
                    fx::particles_at(host, me, "minecraft:crit", eye, 10, [0.3; 3], 0.1);
                }
            }
            effects(
                host,
                p,
                "minecraft:block.bell.use",
                "minecraft:sweep_attack",
                6,
            );
        }
        "monk.step_of_the_wind" => {
            let Some(look) = me.view_vector(host) else {
                return false;
            };
            let dash = [
                look[0] * DASH_SPEED,
                look[1] * DASH_SPEED,
                look[2] * DASH_SPEED,
            ];
            p.set_velocity(host, [dash[0], dash[1].max(0.0) + DASH_LIFT, dash[2]]);
            me.reset_fall_distance(host);
            effects(
                host,
                p,
                "minecraft:entity.phantom.flap",
                "minecraft:cloud",
                20,
            );
        }
        "monk.quivering_palm" => {
            QUIVERING_PALM.start(p.uuid(), QUIVERING_PALM_TICKS);
            effects(
                host,
                p,
                "minecraft:block.sculk_shrieker.shriek",
                "minecraft:sculk_soul",
                20,
            );
        }
        _ => return false,
    }
    true
}

fn is_monk_strike(s: &SkillSnap, hit: &SkillHit<'_>) -> bool {
    hit.damage_type == "minecraft:player_attack" && hit.melee_by(s.entity_id()) && s.monk_weapon
}

/// Unarmed (or staff) kills of monsters.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    let weapon = host
        .living(kill.killer.entity())
        .and_then(|l| common::main_hand(host, l))
        .is_none_or(|s| common::is_item(host, &s, crate::classes::monk::MONK_STAFF));
    let strike = kill.melee && kill.damage_type == "minecraft:player_attack" && weapon;
    i32::from(monster && strike) * UNARMED_KILL_BONUS_XP
}

/// Flurry of Blows (every third hit on one target within 3 s does ×1.5) and a charged Quivering Palm.
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, mut amount: f32) -> f32 {
    if !is_monk_strike(s, hit) {
        return amount;
    }
    let target = hit.victim_id();
    if s.owns(FLURRY_OF_BLOWS) {
        let now = super::now();
        let previous = combos()
            .lock()
            .ok()
            .and_then(|c| c.get(&s.uuid).map(|c| (c.target, c.hits, c.last)));
        let (hits, third) = flurry_step(previous, hit.victim, now);
        if third {
            amount *= FLURRY_MULTIPLIER;
            if let Some(t) = target {
                post(Post::Particles {
                    target: t,
                    id: "minecraft:enchanted_hit",
                    count: 12,
                    spread: 0.3,
                    speed: 0.2,
                });
            }
        }
        if let Ok(mut c) = combos().lock() {
            c.insert(
                s.uuid,
                Combo {
                    target: hit.victim,
                    hits,
                    last: now,
                },
            );
        }
    }
    if QUIVERING_PALM.take(s.uuid) {
        amount += QUIVERING_PALM_DAMAGE;
        if let Some(t) = target {
            post(Post::Particles {
                target: t,
                id: "minecraft:sonic_boom",
                count: 1,
                spread: 0.0,
                speed: 0.0,
            });
            post(Post::Sound {
                target: t,
                sound: "minecraft:entity.warden.sonic_boom",
                volume: 1.0,
                pitch: 1.2,
            });
        }
    }
    amount
}

/// Tipsy Sway (15% to dodge a melee blow bare-chested), Slow Fall, Deflect Missiles.
pub fn taken(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    let me = u32::try_from(s.entity).ok();
    if s.owns(DRUNKEN_MASTER)
        && s.chest_empty
        && !hit.projectile()
        && !hit.bypasses()
        && hit.causing > 0
        && hit.causing != s.entity
        && hit.melee_by(hit.causing)
        && super::chance(TIPSY_SWAY_CHANCE)
    {
        if let Some(me) = me {
            post(Post::Sound {
                target: me,
                sound: "minecraft:entity.player.attack.nodamage",
                volume: 1.0,
                pitch: 1.2,
            });
            post(Post::Particles {
                target: me,
                id: "minecraft:cloud",
                count: 6,
                spread: 0.35,
                speed: 0.02,
            });
        }
        post(Post::Message {
            player: s.uuid,
            text: Box::new(common::msg(
                "monk.tipsy_sway",
                "Tipsy Sway: the blow misses",
                "gold",
            )),
        });
        return 0.0;
    }
    if hit.damage_type == "minecraft:fall" && s.owns(SLOW_FALL) {
        return amount * FALL_DAMAGE_MULTIPLIER;
    }
    if hit.projectile() && s.owns(DEFLECT_MISSILES) && super::chance(DEFLECT_CHANCE) {
        if let Some(me) = me {
            post(Post::Sound {
                target: me,
                sound: "minecraft:item.shield.block",
                volume: 1.0,
                pitch: 1.4,
            });
        }
        return 0.0;
    }
    amount
}

/// Unarmored Movement: +15% speed with nothing on the chest, checked every 5 ticks.
pub fn update_unarmored_movement(host: &mut dyn ServerHost, p: PlayerRef) {
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    let uuid = p.uuid();
    let wanted = common::class_of(host, uuid) == DndClass::Monk
        && living
            .equipment(host, mod_api::EquipmentSlot::Chest)
            .is_none_or(|s| s.count() == 0)
        && common::has_passive(host, uuid, UNARMORED_MOVEMENT);
    common::keep_modifier(
        host,
        living,
        "minecraft:movement_speed",
        UNARMORED_SPEED_ID,
        UNARMORED_SPEED_BONUS,
        AttributeOperation::AddMultipliedBase,
        wanted,
    );
}

/// Tipsy Sway's Ale: a Drunken Master drinking Ale gets 2 mana.
// TODO(merge): campaign — `AleItem` calls this when drunk.
pub fn drank_ale(host: &mut dyn ServerHost, player: u128) {
    if common::class_of(host, player) != DndClass::Monk
        || !common::has_subclass(host, player, DRUNKEN_MASTER)
    {
        return;
    }
    let mana = crate::core::mana::get(host, player);
    crate::core::mana::set(host, player, mana + ALE_MANA);
    if let Some(p) = host.player(player) {
        let text = common::msg_args(
            "monk.ale_mana",
            "Tipsy Sway: +%s mana",
            "gold",
            vec![mod_api::Text::literal(ALE_MANA.to_string())],
        );
        common::action_bar(host, p, text);
    }
}

pub fn forget(player: u128) {
    if let Ok(mut c) = combos().lock() {
        c.remove(&player);
    }
    QUIVERING_PALM.remove(player);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn third_hit_on_one_target() {
        let (h, third) = flurry_step(None, 7, 100);
        assert_eq!((h, third), (1, false));
        let (h, third) = flurry_step(Some((7, h, 100)), 7, 120);
        assert_eq!((h, third), (2, false));
        assert_eq!(flurry_step(Some((7, h, 120)), 7, 150), (0, true));
        // Another target or a pause starts over.
        assert_eq!(flurry_step(Some((7, 2, 120)), 8, 130), (1, false));
        assert_eq!(flurry_step(Some((7, 2, 120)), 7, 200), (1, false));
    }
}
