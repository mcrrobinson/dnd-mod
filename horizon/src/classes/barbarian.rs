//! Barbarian (Java `BarbarianSkills`, `PowerUpEffect` case `BARBARIAN`, `BackgroundRendererMixin`).
//! Attributes (40 health, 6 damage, 0.08 speed) are the systems package's `ClassStats`.
//!
//! - Limited vision: fog from 4 to 24 blocks ([`super::client`]).
//! - Rage: Strength by rank. Berserker's Frenzy lengthens it on melee kills; Totem Warrior's Bear
//!   Totem Spirit takes 15% off incoming damage while it lasts.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::ServerHost;

use super::common::{self, per_rank, ticks};

/// Rage's Strength level per rank (the amplifier is one less).
pub const RAGE_STRENGTH: [i32; 4] = [1, 2, 2, 3];
/// Rage's duration per rank, in seconds.
pub const RAGE_SECONDS: [f64; 4] = [8.0, 10.0, 12.0, 12.0];

/// Client fog while a Barbarian: starts and is solid at these distances.
pub const FOG_START: f32 = 4.0;
pub const FOG_END: f32 = 24.0;

pub const BERSERKER: &str = "barbarian.berserker";
pub const TOTEM_WARRIOR: &str = "barbarian.totem_warrior";
/// Frenzy: seconds a melee kill adds to Rage, and the most it can add per Rage.
pub const FRENZY_SECONDS_PER_KILL: f64 = 2.0;
pub const FRENZY_MAX_SECONDS: f64 = 6.0;
/// Bear Totem Spirit: incoming damage is multiplied by this while raging.
pub const BEAR_TOTEM_MULTIPLIER: f32 = 0.85;

/// A running Rage: when it ends (level game time), its amplifier and the Frenzy ticks added.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RageState {
    pub end: i64,
    pub amplifier: i32,
    pub frenzy_ticks: i32,
}

fn rages() -> &'static Mutex<HashMap<u128, RageState>> {
    static R: OnceLock<Mutex<HashMap<u128, RageState>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

fn game_time(host: &mut dyn ServerHost, player: u128) -> i64 {
    host.player(player)
        .and_then(|p| p.level(host))
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

/// Rage: Strength I for 8 s at rank I, up to Strength III for 12 s at rank IV.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(living) = common::player_living(host, player) else {
        return false;
    };
    let duration = ticks(per_rank(&RAGE_SECONDS, rank));
    let amplifier = per_rank(&RAGE_STRENGTH, rank) - 1;
    common::add_effect(host, living, "minecraft:strength", duration, amplifier);
    let end = game_time(host, player) + i64::from(duration);
    if let Ok(mut map) = rages().lock() {
        map.insert(
            player,
            RageState {
                end,
                amplifier,
                frenzy_ticks: 0,
            },
        );
    }
    // Mindless Rage ends Frightened and Charmed for a Berserker; Rage's STR-save advantage needs the
    // sheet rebuilt.
    if let Some(p) = host.player(player) {
        crate::d20::conditions::class_features::on_rage(host, p);
        crate::d20::sheet::invalidate(host, p);
    }
    true
}

/// Whether the player's Rage is on: started, not run out, and its Strength not drunk away with milk.
pub fn is_raging(host: &mut dyn ServerHost, player: u128) -> bool {
    let Some(state) = rages().lock().ok().and_then(|m| m.get(&player).copied()) else {
        return false;
    };
    let strength = common::player_living(host, player)
        .is_some_and(|l| common::has_effect(host, l, "minecraft:strength"));
    if game_time(host, player) >= state.end || !strength {
        if let Ok(mut map) = rages().lock() {
            map.remove(&player);
        }
        return false;
    }
    true
}

/// Frenzy (Berserker): a melee kill while raging adds 2 s to Rage's Strength, up to 6 s per Rage.
pub fn on_melee_kill(host: &mut dyn ServerHost, player: u128) {
    if !common::has_subclass(host, player, BERSERKER) || !is_raging(host, player) {
        return;
    }
    let Some(mut state) = rages().lock().ok().and_then(|m| m.get(&player).copied()) else {
        return;
    };
    let step = ticks(FRENZY_SECONDS_PER_KILL);
    let max = ticks(FRENZY_MAX_SECONDS);
    let add = step.min(max - state.frenzy_ticks);
    if add <= 0 {
        return;
    }
    let Some(living) = common::player_living(host, player) else {
        return;
    };
    let left = common::effect(host, living, "minecraft:strength")
        .map(|e| e.duration)
        .unwrap_or(0);
    common::add_effect(
        host,
        living,
        "minecraft:strength",
        left + add,
        state.amplifier,
    );
    state.end += i64::from(add);
    state.frenzy_ticks += add;
    if let Ok(mut map) = rages().lock() {
        map.insert(player, state);
    }
}

pub fn forget(player: u128) {
    if let Ok(mut map) = rages().lock() {
        map.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rage_by_rank() {
        assert_eq!(ticks(per_rank(&RAGE_SECONDS, 1)), 160);
        assert_eq!(per_rank(&RAGE_STRENGTH, 1) - 1, 0);
        assert_eq!(per_rank(&RAGE_STRENGTH, 4) - 1, 2);
        assert_eq!(ticks(per_rank(&RAGE_SECONDS, 4)), 240);
    }
}
