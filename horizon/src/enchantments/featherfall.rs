//! Featherfall (Java `Featherfall`): fall damage cut by 50/70/90% at I/II/III, and from level II
//! slow falling once the player has fallen far enough (8 blocks at II, 3 at III) until they land.
//! Sneak to drop normally.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use mod_api::{ActiveEffect, PlayerRef, ServerHost};

const DAMAGE_REDUCTION: [f32; 4] = [0.0, 0.5, 0.7, 0.9];
/// Fall distance (blocks) before slow falling starts, per level. Level I never slow-falls.
const SLOW_FALL_AFTER: [f64; 4] = [f64::MAX, f64::MAX, 8.0, 3.0];
const EFFECT_TICKS: i32 = 6;

/// Java's reduction of vanilla's computed (whole-number) fall damage.
pub fn reduce_fall_damage(level: u32, damage: f32) -> f32 {
    let level = level.min(3) as usize;
    if damage <= 0.0 || level == 0 {
        return damage;
    }
    (damage * (1.0 - DAMAGE_REDUCTION[level])).floor()
}

#[derive(Default)]
struct Fall {
    last_y: Option<f64>,
    /// Downward distance since leaving the ground (vanilla's `fallDistance`, which the API
    /// doesn't expose).
    distance: f64,
    slow_falling: bool,
}

static FALLS: LazyLock<Mutex<HashMap<u128, Fall>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn forget(player: u128) {
    if let Ok(mut map) = FALLS.lock() {
        map.remove(&player);
    }
}

pub fn tick_player(host: &mut dyn ServerHost, player: PlayerRef, level: u32) {
    let entity = player.entity();
    let Some(living) = host.living(entity) else {
        return;
    };
    let y = entity.position(host).map_or(0.0, |p| p[1]);
    let abilities_flying = player.abilities(host).is_some_and(|a| a.flying);
    let airborne = entity.on_ground(host) == Some(false)
        && entity.is_in_water(host) != Some(true)
        && entity.is_in_lava(host) != Some(true)
        && living.is_climbing(host) != Some(true)
        && entity.vehicle(host).is_none()
        && living.is_gliding(host) != Some(true)
        && !abilities_flying
        && entity.spectator(host) != Some(true);
    let sneaking = entity.is_shift_key_down(host) == Some(true);
    let falling_down = entity.velocity(host).is_some_and(|v| v[1] < 0.0);

    let Ok(mut falls) = FALLS.lock() else { return };
    let fall = falls.entry(player.uuid()).or_default();
    if !airborne {
        *fall = Fall {
            last_y: Some(y),
            ..Fall::default()
        };
        return;
    }
    if let Some(last) = fall.last_y
        && y < last
    {
        fall.distance += last - y;
    }
    fall.last_y = Some(y);
    if sneaking || level < 2 {
        fall.slow_falling = false;
        return;
    }
    if !fall.slow_falling {
        if fall.distance < SLOW_FALL_AFTER[level.min(3) as usize] || !falling_down {
            return;
        }
        fall.slow_falling = true;
    }
    drop(falls);
    let Some(key) = host.effect_key("minecraft:slow_falling") else {
        return;
    };
    let current = living.effect(host, key);
    if current.is_none_or(|e| e.duration >= 0 && e.duration < EFFECT_TICKS / 2) {
        living.add_effect(
            host,
            &ActiveEffect::new(key, EFFECT_TICKS, 0, false, false, false),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduction_per_level_floors() {
        assert_eq!(reduce_fall_damage(0, 10.0), 10.0);
        assert_eq!(reduce_fall_damage(1, 11.0), 5.0);
        assert_eq!(reduce_fall_damage(2, 10.0), 3.0);
        assert_eq!(reduce_fall_damage(3, 22.0), 2.0);
    }
}
