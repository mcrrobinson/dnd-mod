//! Monk (Java `MonkRules`, `DoubleJumpMixin`, `MonkSkills.flurryRush`). Speed and attack speed are
//! the systems package's `ClassStats`.
//!
//! - Staff or fists only: any other main-hand item cancels the attack.
//! - Armor penalty: attack damage times `0.75 / (1 + armor / 10)`, kept every tick.
//! - Triple jump: two air jumps, detected on the client ([`super::client`]) and checked here.
//! - Flurry Rush: blink strikes on the looked-at mob and nearby hostiles, one every 3 ticks.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{AttributeOperation, EntityRef, LivingRef, PlayerRef, ServerHost};

use super::common::{self, per_rank};
use crate::core::DndClass;

pub const UNARMORED_MULTIPLIER: f64 = 0.75;
pub const ARMOR_HALVING_POINTS: f64 = 10.0;
pub const DAMAGE_MODIFIER_ID: &str = "monk_armor_damage_penalty";
pub const MONK_STAFF: &str = "dndclasses:monk_staff";
/// Air jumps allowed before touching the ground again.
pub const AIR_JUMPS: u32 = 2;
/// Vanilla jump speed (`LivingEntity.getJumpPower`).
pub const JUMP_POWER: f64 = 0.42;

pub const FLURRY_HITS: [usize; 4] = [3, 5, 7, 10];
pub const FLURRY_TARGETS: [usize; 4] = [1, 2, 3, 5];
pub const FLURRY_DAMAGE: [f32; 4] = [3.0, 3.0, 4.0, 4.0];
pub const RUSH_RANGE: f64 = 16.0;
pub const RUSH_CHAIN_RADIUS: f64 = 8.0;
pub const RUSH_HIT_INTERVAL_TICKS: i64 = 3;
/// Each blink lands this far round the target from the last one (137.5 degrees).
pub const RUSH_ANGLE_STEP: f64 = 137.5 * std::f64::consts::PI / 180.0;
pub const OPEN_HAND: &str = "monk.open_hand";

/// Total damage multiplier for a Monk wearing `armor` points.
pub fn damage_multiplier(armor: f64) -> f64 {
    UNARMORED_MULTIPLIER / (1.0 + armor.max(0.0) / ARMOR_HALVING_POINTS)
}

/// The hits of a rush in order: each target in a row, the first ones getting any extra hit.
pub fn hit_order<T: Copy>(targets: &[T], hits: usize) -> Vec<T> {
    let n = targets.len();
    let mut order = Vec::with_capacity(hits);
    for (i, t) in targets.iter().enumerate() {
        let count = hits / n + usize::from(i < hits % n);
        order.extend(std::iter::repeat_n(*t, count));
    }
    order
}

pub fn can_attack_with(host: &mut dyn ServerHost, living: LivingRef) -> bool {
    match common::main_hand(host, living) {
        None => true,
        Some(stack) => common::is_item(host, &stack, MONK_STAFF),
    }
}

/// Keeps the armor penalty modifier in step every tick (removed for other classes).
pub fn update_damage_modifier(host: &mut dyn ServerHost, living: LivingRef, is_monk: bool) {
    let armor = living
        .attribute_value(host, "minecraft:armor")
        .unwrap_or(0.0);
    let amount = damage_multiplier(armor.floor()) - 1.0;
    common::keep_modifier(
        host,
        living,
        "minecraft:attack_damage",
        DAMAGE_MODIFIER_ID,
        amount,
        AttributeOperation::AddMultipliedTotal,
        is_monk,
    );
}

// ---- Triple jump ----

fn air_jumps() -> &'static Mutex<HashMap<u128, u32>> {
    static A: OnceLock<Mutex<HashMap<u128, u32>>> = OnceLock::new();
    A.get_or_init(Default::default)
}

/// A Monk's client says it air-jumped. Its word is only taken within these limits.
pub fn on_air_jump(host: &mut dyn ServerHost, player: u128) {
    let Some(p) = host.player(player) else {
        return;
    };
    let e = p.entity();
    let Some(living) = host.living(e) else {
        return;
    };
    if common::class_of(host, player) != DndClass::Monk
        || !common::is_alive(host, living)
        || p.is_spectator(host).unwrap_or(true)
        || p.abilities(host).is_some_and(|a| a.may_fly)
        || living.is_gliding(host).unwrap_or(false)
        || e.is_passenger(host).unwrap_or(false)
        || e.is_in_water(host).unwrap_or(false)
        || common::has_effect(host, living, "minecraft:levitation")
    {
        return;
    }
    // TODO(merge): items — Anti-Magic suppresses it (`AntiMagicEffect.isSuppressed`).
    let Ok(mut map) = air_jumps().lock() else {
        return;
    };
    let used = map.entry(player).or_insert(0);
    if *used >= AIR_JUMPS {
        return;
    }
    *used += 1;
    drop(map);
    // `LivingEntity.jump`: the client can't set its own motion through the API, so the server does.
    let boost = common::effect(host, living, "minecraft:jump_boost")
        .map_or(0.0, |j| 0.1 * f64::from(j.amplifier + 1));
    let v = e.velocity(host).unwrap_or([0.0; 3]);
    p.set_velocity(host, [v[0], JUMP_POWER + boost, v[2]]);
    // Fall damage counts from the top of the last jump.
    e.reset_fall_distance(host);
    super::fx::particles(host, e, "minecraft:cloud", 8, 0.3);
}

/// Air jumps come back on the ground or climbing.
pub fn tick_air_jumps(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    let has = air_jumps()
        .lock()
        .map(|m| m.contains_key(&uuid))
        .unwrap_or(false);
    if has
        && (p.entity().on_ground(host).unwrap_or(true) || living.is_climbing(host).unwrap_or(false))
        && let Ok(mut map) = air_jumps().lock()
    {
        map.remove(&uuid);
    }
}

// ---- Flurry Rush ----

struct Rush {
    dimension: String,
    start: [f64; 3],
    rotation: [f32; 2],
    hits: Vec<EntityRef>,
    damage: f32,
    next: usize,
    next_tick: i64,
}

fn rushes() -> &'static Mutex<HashMap<u128, Rush>> {
    static R: OnceLock<Mutex<HashMap<u128, Rush>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

pub fn is_rushing(player: u128) -> bool {
    rushes()
        .lock()
        .map(|m| m.contains_key(&player))
        .unwrap_or(false)
}

/// Flurry Rush. False (keep the mana) with nothing in the crosshair.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    if is_rushing(player) {
        return false;
    }
    let Some(p) = host.player(player) else {
        return false;
    };
    let me = p.entity();
    let Some(first) = common::looked_at(host, p, RUSH_RANGE, &|_, _| true) else {
        let text = common::msg("monk.no_target", "No target in sight", "gray");
        common::action_bar(host, p, text);
        return false;
    };
    let Some(first_pos) = first.entity().position(host) else {
        return false;
    };
    let max_targets = per_rank(&FLURRY_TARGETS, rank);
    let mut chain: Vec<(f64, EntityRef)> =
        common::living_within(host, first.entity(), first_pos, RUSH_CHAIN_RADIUS + 1.0)
            .into_iter()
            .filter(|l| {
                *l != first && common::is_alive(host, *l) && common::is_monster(host, l.entity())
            })
            .filter_map(|l| {
                l.entity()
                    .distance_to_sqr(host, first_pos)
                    .map(|d| (d, l.entity()))
            })
            .collect();
    chain.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut targets = vec![first.entity()];
    targets.extend(chain.into_iter().take(max_targets - 1).map(|(_, e)| e));
    let order = hit_order(&targets, per_rank(&FLURRY_HITS, rank));

    // Armor weakens the rush like any other Monk strike; unarmored is full damage.
    let living = host.living(me);
    let armor = living
        .and_then(|l| l.attribute_value(host, "minecraft:armor"))
        .unwrap_or(0.0)
        .floor();
    let damage =
        per_rank(&FLURRY_DAMAGE, rank) * (damage_multiplier(armor) / damage_multiplier(0.0)) as f32;
    let (Some(start), Some(rotation), Some(dimension)) =
        (me.position(host), me.rotation(host), p.dimension(host))
    else {
        return false;
    };
    let now = p.level(host).and_then(|l| l.game_time(host)).unwrap_or(0);
    super::fx::sound_pitched(
        host,
        me,
        "minecraft:entity.illusioner.prepare_mirror",
        1.0,
        1.4,
    );
    super::fx::particles_at(
        host,
        me,
        "minecraft:cloud",
        [start[0], start[1] + 0.9, start[2]],
        15,
        [0.3, 0.5, 0.3],
        0.05,
    );
    if let Ok(mut map) = rushes().lock() {
        map.insert(
            player,
            Rush {
                dimension: dimension.to_string(),
                start,
                rotation,
                hits: order,
                damage,
                next: 0,
                next_tick: now,
            },
        );
    }
    tick_rush(host, p);
    true
}

/// Every server tick for a rushing Monk.
pub fn tick_rush(host: &mut dyn ServerHost, p: PlayerRef) {
    let uuid = p.uuid();
    let Ok(mut map) = rushes().lock() else {
        return;
    };
    let Some(rush) = map.remove(&uuid) else {
        return;
    };
    drop(map);
    let me = p.entity();
    let alive = host.living(me).is_some_and(|l| common::is_alive(host, l));
    let same_level = p
        .dimension(host)
        .is_some_and(|d| d.to_string() == rush.dimension);
    if !alive || !same_level {
        return; // Dropped
    }
    let now = p.level(host).and_then(|l| l.game_time(host)).unwrap_or(0);
    let mut rush = rush;
    if now < rush.next_tick {
        put_back(uuid, rush);
        return;
    }
    rush.next_tick = now + RUSH_HIT_INTERVAL_TICKS;

    // The next target still alive; dead ones lose their remaining hits.
    let reach = RUSH_RANGE + RUSH_CHAIN_RADIUS;
    let mut target = None;
    while rush.next < rush.hits.len() && target.is_none() {
        let e = rush.hits[rush.next];
        let ok = host.living(e).is_some_and(|l| common::is_alive(host, l))
            && e.distance_to_sqr(host, rush.start)
                .is_some_and(|d| d <= reach * reach);
        if ok {
            target = host.living(e);
        } else {
            rush.next += 1;
        }
    }
    let Some(target) = target else {
        end_rush(host, p, &rush);
        return;
    };
    let from = me.position(host).unwrap_or(rush.start);
    blink_to(host, p, target, rush.next);
    let to = me.position(host).unwrap_or(from);
    trail(host, me, from, to);
    if let Some(l) = host.living(me) {
        l.swing(host, mod_api::Hand::Main, true);
    }
    let t = target.entity();
    // A hit every 3 ticks, faster than the usual half-second of invulnerability.
    t.set_invulnerable_time(host, 0);
    t.hurt(
        host,
        "minecraft:player_attack",
        rush.damage,
        Some(me),
        Some(me),
    );
    me.reset_fall_distance(host);
    if common::has_subclass(host, uuid, OPEN_HAND) {
        open_hand_technique(host, me, target);
    }
    rush.next += 1;
    if let Some(pos) = t.position(host) {
        let mid = [
            pos[0],
            pos[1] + t.dimensions(host).map(|d| d[1] / 2.0).unwrap_or(0.9),
            pos[2],
        ];
        super::fx::particles_at(host, t, "minecraft:sweep_attack", mid, 1, [0.0; 3], 0.0);
        super::fx::particles_at(host, t, "minecraft:crit", mid, 10, [0.3, 0.4, 0.3], 0.3);
        let last = rush.next >= rush.hits.len();
        let pitch = 0.8 + 0.8 * rush.next as f32 / rush.hits.len() as f32;
        let sound = if last {
            "minecraft:entity.player.attack.crit"
        } else {
            "minecraft:entity.player.attack.strong"
        };
        super::fx::sound_pitched(host, t, sound, 1.0, pitch);
        if last {
            super::fx::particles_at(host, t, "minecraft:explosion", mid, 1, [0.0; 3], 0.0);
            rush.next_tick = now + RUSH_HIT_INTERVAL_TICKS * 2; // A beat before blinking back
        }
    }
    put_back(uuid, rush);
}

fn put_back(uuid: u128, rush: Rush) {
    if let Ok(mut map) = rushes().lock() {
        map.insert(uuid, rush);
    }
}

/// Open Hand Technique: Slowness II for 2 s and a small push away from the Monk.
fn open_hand_technique(host: &mut dyn ServerHost, me: EntityRef, target: LivingRef) {
    if !common::is_alive(host, target) {
        return;
    }
    common::add_effect(host, target, "minecraft:slowness", 40, 1);
    if let (Some(a), Some(b)) = (me.position(host), target.entity().position(host)) {
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let len = (dx * dx + dz * dz).sqrt();
        if len > 1.0e-2 {
            // TODO(horizon-api): `LivingEntity.takeKnockback` (strength 0.5); a push stands in.
            target
                .entity()
                .push(host, [dx / len * 0.5, 0.1, dz / len * 0.5]);
        }
    }
}

/// Puts the player next to the target, facing it, on a different side each hit.
fn blink_to(host: &mut dyn ServerHost, p: PlayerRef, target: LivingRef, hit: usize) {
    let me = p.entity();
    let t = target.entity();
    let (Some(tp), Some(mp), Some(level)) = (t.position(host), me.position(host), me.level(host))
    else {
        return;
    };
    let tw = t.dimensions(host).map(|d| d[0]).unwrap_or(0.6);
    let th = t.dimensions(host).map(|d| d[1]).unwrap_or(1.8);
    let [pw, ph] = me.dimensions(host).unwrap_or([0.6, 1.8]);
    let distance = tw / 2.0 + pw / 2.0 + 0.7;
    let mut spot = None;
    for attempt in 0..6 {
        let angle = (hit + attempt) as f64 * RUSH_ANGLE_STEP;
        let c = [
            tp[0] + angle.cos() * distance,
            tp[1],
            tp[2] + angle.sin() * distance,
        ];
        let aabb = [
            c[0] - pw / 2.0,
            c[1],
            c[2] - pw / 2.0,
            c[0] + pw / 2.0,
            c[1] + ph,
            c[2] + pw / 2.0,
        ];
        if level.has_collisions(host, aabb) == Some(false) {
            spot = Some(c);
            break;
        }
    }
    let spot = spot.unwrap_or(mp); // Boxed in: strike from where you are
    let eye = me.eye_height(host).unwrap_or(1.62);
    let look = [
        tp[0] - spot[0],
        tp[1] + th / 2.0 - (spot[1] + eye),
        tp[2] - spot[2],
    ];
    let yaw = (look[2].atan2(look[0]).to_degrees() - 90.0) as f32;
    let pitch =
        (-(look[1].atan2((look[0] * look[0] + look[2] * look[2]).sqrt())).to_degrees()) as f32;
    me.teleport_to(host, spot, Some([yaw, pitch]));
    p.set_velocity(host, [0.0; 3]);
}

fn end_rush(host: &mut dyn ServerHost, p: PlayerRef, rush: &Rush) {
    let me = p.entity();
    let from = me.position(host).unwrap_or(rush.start);
    me.teleport_to(host, rush.start, Some(rush.rotation));
    p.set_velocity(host, [0.0; 3]);
    me.reset_fall_distance(host);
    trail(host, me, from, rush.start);
    super::fx::sound_pitched(
        host,
        me,
        "minecraft:entity.illusioner.mirror_move",
        1.0,
        1.2,
    );
    let s = rush.start;
    super::fx::particles_at(
        host,
        me,
        "minecraft:cloud",
        [s[0], s[1] + 1.0, s[2]],
        15,
        [0.3, 0.5, 0.3],
        0.05,
    );
}

/// A line of end-rod particles where the player blinked.
fn trail(host: &mut dyn ServerHost, me: EntityRef, from: [f64; 3], to: [f64; 3]) {
    let step = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let len = (step[0] * step[0] + step[1] * step[1] + step[2] * step[2]).sqrt();
    let points = (len * 3.0).min(60.0) as usize;
    for i in 0..=points {
        let f = if points == 0 {
            0.0
        } else {
            i as f64 / points as f64
        };
        let at = [
            from[0] + step[0] * f,
            from[1] + 1.0 + step[1] * f,
            from[2] + step[2] * f,
        ];
        super::fx::particles_at(host, me, "minecraft:end_rod", at, 1, [0.0; 3], 0.0);
    }
}

pub fn forget(player: u128) {
    if let Ok(mut m) = rushes().lock() {
        m.remove(&player);
    }
    if let Ok(mut m) = air_jumps().lock() {
        m.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armor_penalty() {
        assert_eq!(damage_multiplier(0.0), 0.75);
        assert_eq!(damage_multiplier(10.0), 0.375);
        assert_eq!(damage_multiplier(20.0), 0.25);
    }

    #[test]
    fn hits_split_first_gets_extra() {
        assert_eq!(hit_order(&[1, 2], 5), vec![1, 1, 1, 2, 2]);
        assert_eq!(hit_order(&[1, 2, 3], 7), vec![1, 1, 1, 2, 2, 3, 3]);
        assert_eq!(hit_order(&[9], 3), vec![9, 9, 9]);
    }
}
