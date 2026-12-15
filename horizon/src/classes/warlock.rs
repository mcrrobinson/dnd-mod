//! Warlock (Java `WarlockRules`, `WarlockFireballMixin`, `WarlockSkills.FIRE_BREATH`).
//!
//! - Right click with an empty main hand throws a slow small fireball (1 s cooldown, half with
//!   Infernal Fireballs). The client asks with [`FireballRequest`].
//! - Immune to fire, lava and fireball damage (`#minecraft:is_fire`).
//! - Water and rain hurt: 1 damage every 4 s, never below 2 health.
//! - Fire Breath: a beam of flame in front of the Warlock for a few seconds.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{Hand, Identifier, ItemStack, LivingRef, PayloadCodec, PlayerRef, ServerHost};

use super::common::{self, per_rank, ticks};
use super::fx;
use crate::core::DndClass;

pub const FIREBALL_COOLDOWN_TICKS: u64 = 20;
pub const INFERNAL_FIREBALLS: &str = "warlock.infernal_fireballs";
/// Acceleration per tick (vanilla 0.1) and starting speed of the fireball.
pub const FIREBALL_POWER: f64 = 0.05;
pub const FIREBALL_SPEED: f64 = 0.3;
pub const WET_DAMAGE_INTERVAL_TICKS: u64 = 80;
pub const WET_DAMAGE: f32 = 1.0;
pub const WET_MIN_HEALTH: f32 = 2.0;
/// Damage type of the wet damage (declared by the assets package).
pub const WET_DAMAGE_TYPE: &str = "dndclasses:warlock_wet";

pub const FIRE_BREATH_SECONDS: [f64; 4] = [8.0, 12.0, 16.0, 20.0];
pub const FIRE_BREATH_REACH: [i32; 4] = [3, 4, 5, 7];
pub const FIRE_BREATH_DAMAGE: [f32; 4] = [1.0, 2.0, 2.0, 3.0];
pub const FIRE_BREATH_BURN_SECONDS: [f64; 4] = [2.0, 2.0, 4.0, 4.0];

/// Client to server: "throw me a fireball" (right click on air with an empty hand).
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct FireballRequest {}

pub const FIREBALL_PAYLOAD: &str = "dndclasses:warlock_fireball";

/// Wet damage that keeps the Warlock at or above 2 health; None if no damage is due.
pub fn wet_damage(health: f32) -> Option<f32> {
    (health > WET_MIN_HEALTH).then(|| WET_DAMAGE.min(health - WET_MIN_HEALTH))
}

pub fn fireball_cooldown(infernal: bool) -> u64 {
    if infernal {
        FIREBALL_COOLDOWN_TICKS / 2
    } else {
        FIREBALL_COOLDOWN_TICKS
    }
}

fn fireball_ready() -> &'static Mutex<HashMap<u128, u64>> {
    static R: OnceLock<Mutex<HashMap<u128, u64>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Players breathing fire, and the server tick the breath ends on.
fn breathing() -> &'static Mutex<HashMap<u128, u64>> {
    static B: OnceLock<Mutex<HashMap<u128, u64>>> = OnceLock::new();
    B.get_or_init(Default::default)
}

fn server_now() -> &'static Mutex<u64> {
    static N: OnceLock<Mutex<u64>> = OnceLock::new();
    N.get_or_init(Default::default)
}

/// Fire Breath.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    if host.player(player).is_none() {
        return false;
    }
    let now = server_now().lock().map(|n| *n).unwrap_or(0);
    let until = now + ticks(per_rank(&FIRE_BREATH_SECONDS, rank)) as u64;
    if let Ok(mut b) = breathing().lock() {
        b.insert(player, until);
    }
    true
}

/// Every server tick: fire breath beams, and every 4 s the wet damage.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64, warlocks: &[(PlayerRef, LivingRef)]) {
    if let Ok(mut n) = server_now().lock() {
        *n = tick;
    }
    let breaths: Vec<(u128, u64)> = breathing()
        .lock()
        .map(|b| b.iter().map(|(k, v)| (*k, *v)).collect())
        .unwrap_or_default();
    for (uuid, until) in breaths {
        let alive = common::player_living(host, uuid).is_some_and(|l| common::is_alive(host, l));
        if tick > until || !alive {
            if let Ok(mut b) = breathing().lock() {
                b.remove(&uuid);
            }
            continue;
        }
        let rank = common::rank(host, uuid, DndClass::Warlock);
        breathe_fire(host, uuid, rank);
    }

    if !tick.is_multiple_of(WET_DAMAGE_INTERVAL_TICKS) {
        return;
    }
    for &(p, living) in warlocks {
        if !common::is_alive(host, living)
            || common::is_creative_or_spectator(host, p)
            || !touching_water_or_rain(host, p)
        {
            continue;
        }
        if let Some(amount) = living.health(host).and_then(wet_damage) {
            p.entity().hurt(host, WET_DAMAGE_TYPE, amount, None, None);
        }
    }
}

/// `Entity.isTouchingWaterOrRain`: in water, or rained on at the feet or the head.
fn touching_water_or_rain(host: &mut dyn ServerHost, p: PlayerRef) -> bool {
    let e = p.entity();
    if e.is_in_water(host).unwrap_or(false) {
        return true;
    }
    let (Some(level), Some(pos)) = (p.level(host), e.position(host)) else {
        return false;
    };
    let height = e.dimensions(host).map_or(1.8, |d| d[1]);
    let feet = [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ];
    let head = [feet[0], (pos[1] + height).floor() as i32, feet[2]];
    level.is_raining_at(host, feet).unwrap_or(false)
        || level.is_raining_at(host, head).unwrap_or(false)
}

fn breathe_fire(host: &mut dyn ServerHost, uuid: u128, rank: u8) {
    let Some(p) = host.player(uuid) else {
        return;
    };
    let me = p.entity();
    let (Some(eye), Some(look)) = (me.eye_position(host), me.view_vector(host)) else {
        return;
    };
    let reach = per_rank(&FIRE_BREATH_REACH, rank);
    let damage = per_rank(&FIRE_BREATH_DAMAGE, rank);
    let burn = ticks(per_rank(&FIRE_BREATH_BURN_SECONDS, rank));
    for i in 1..=reach {
        let at = [
            eye[0] + look[0] * i as f64,
            eye[1] + look[1] * i as f64,
            eye[2] + look[2] * i as f64,
        ];
        // TODO(horizon-api): Java skips the Warlock's own client (which draws its own flames); particles
        // here go to everyone.
        fx::particles_at(host, me, "minecraft:flame", at, 8, [0.2, 0.2, 0.2], 0.01);
        let targets = common::living_in_box(
            host,
            me,
            [at[0] - 0.5, at[1] - 0.5, at[2] - 0.5],
            [at[0] + 0.5, at[1] + 0.5, at[2] + 0.5],
        );
        for target in targets {
            let e = target.entity();
            if e == me || !common::is_alive(host, target) || is_friendly(host, uuid, target) {
                continue;
            }
            e.set_remaining_fire_ticks(host, burn);
            // Credit the Warlock, so kills count and the party's no-friendly-fire rule applies.
            e.hurt(host, "minecraft:indirect_magic", damage, Some(me), Some(me));
        }
    }
}

fn is_friendly(host: &mut dyn ServerHost, player: u128, target: LivingRef) -> bool {
    common::same_party(host, player, target.entity()) || common::is_pet_of(host, target, player)
}

pub fn is_breathing(player: u128) -> bool {
    breathing().lock().is_ok_and(|b| b.contains_key(&player))
}

/// The fireball request from the client.
pub fn on_fireball_request(host: &mut dyn ServerHost, player: u128) {
    let Some(p) = host.player(player) else {
        return;
    };
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    if common::class_of(host, player) != DndClass::Warlock
        || !common::is_alive(host, living)
        || p.is_spectator(host).unwrap_or(false)
    {
        return;
    }
    // An empty hand, or with War Caster's somatic hands a weapon or shield.
    if !crate::d20::feats::casting_hand_free(host, p) {
        return;
    }
    if crate::entities::beholder::anti_magic_blocks(host, p)
        || !crate::d20::conditions::can_act(crate::d20::Creature::player(p))
    {
        return;
    }
    let now = server_now().lock().map(|n| *n).unwrap_or(0);
    if fireball_ready()
        .lock()
        .is_ok_and(|r| r.get(&player).is_some_and(|t| now < *t))
    {
        return;
    }
    let cooldown = fireball_cooldown(common::has_passive(host, player, INFERNAL_FIREBALLS));
    // TODO(horizon-api): no way to spawn a SmallFireball (only thrown item projectiles); this asks the
    // thrown-projectile route for one and does nothing if the host refuses the type.
    let Ok(id) = Identifier::parse("minecraft:small_fireball") else {
        return;
    };
    let Some(key) = Identifier::parse("minecraft:fire_charge")
        .ok()
        .and_then(|i| host.item_key(&i))
    else {
        return;
    };
    if host
        .spawn_projectile_from_rotation(
            living,
            &id,
            &ItemStack::of(key),
            0.0,
            FIREBALL_SPEED as f32,
            0.0,
        )
        .is_none()
    {
        return;
    }
    if let Ok(mut r) = fireball_ready().lock() {
        r.insert(player, now + cooldown);
    }
    living.swing(host, Hand::Main, true);
    fx::sound(host, p.entity(), "minecraft:entity.blaze.shoot");
}

pub fn forget(player: u128) {
    if let Ok(mut r) = fireball_ready().lock() {
        r.remove(&player);
    }
    if let Ok(mut b) = breathing().lock() {
        b.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wet_damage_never_takes_below_two() {
        assert_eq!(wet_damage(20.0), Some(1.0));
        assert_eq!(wet_damage(2.5), Some(0.5));
        assert_eq!(wet_damage(2.0), None);
    }

    #[test]
    fn infernal_fireballs_halve_the_cooldown() {
        assert_eq!(fireball_cooldown(false), 20);
        assert_eq!(fireball_cooldown(true), 10);
    }
}
