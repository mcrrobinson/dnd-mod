//! Blood Hunter (Java `LivingEntityMixin` sword damage, `ClassEvents` fire swords,
//! `BloodHunterSwords`, `BloodHunterControl`).
//!
//! - Damage dealt while holding a sword is doubled at night and halved by day.
//! - Every sword hit sets the target on fire for 8 s (Fire Aspect II).
//! - Swords can't be thrown away (except in creative).
//! - Blood Control: take over the mob in sight. Needs the Identity mod's morphs, which Horizon
//!   doesn't have, so it refuses and keeps the mana as Java does without Identity.

use mod_api::{EntityRef, LivingRef, ServerHost};

use super::common::{self, per_rank};
use crate::core::DndClass;

pub const NIGHT_MULTIPLIER: f32 = 2.0;
pub const DAY_MULTIPLIER: f32 = 0.5;
pub const SWORD_FIRE_TICKS: i32 = 8 * 20;
pub const BLOOD_CONTROL_SECONDS: [f64; 4] = [8.0, 12.0, 16.0, 20.0];
pub const BLOOD_CONTROL_SUCCESS: [f64; 4] = [60.0, 75.0, 90.0, 100.0];
pub const BLOOD_CONTROL_RANGE: [f64; 4] = [15.0, 20.0, 25.0, 30.0];
pub const PENALTY_FREE_HEALTH: f32 = 20.0;
pub const PENALTY_PER_HEALTH: f64 = 0.25;
pub const MAX_PENALTY: f64 = 30.0;
pub const BLOOD_PRICE: f32 = 2.0;

/// The multiplier on a Blood Hunter's damage while holding a sword.
pub fn sword_multiplier(night: bool) -> f32 {
    if night {
        NIGHT_MULTIPLIER
    } else {
        DAY_MULTIPLIER
    }
}

/// Chance (0 to 1) of taking over a mob: the rank's success chance, less 0.25 points per point
/// of max health above 20 (at most 30).
pub fn success_chance(rank: u8, target_max_health: f32) -> f64 {
    let penalty = MAX_PENALTY
        .min(0f64.max((target_max_health - PENALTY_FREE_HEALTH) as f64 * PENALTY_PER_HEALTH));
    0f64.max(per_rank(&BLOOD_CONTROL_SUCCESS, rank) - penalty) / 100.0
}

/// Blood Control.
pub fn activate(host: &mut dyn ServerHost, player: u128, _rank: u8) -> bool {
    // TODO(horizon-api): no player morphs (the Identity mod), so Blood Control can't take a mob's shape.
    if let Some(p) = host.player(player) {
        let text = common::msg(
            "bloodhunter.needs_identity",
            "Taking control of mobs needs the Identity mod.",
            "white",
        );
        common::action_bar(host, p, text);
    }
    false
}

/// `attack_entity` by a Blood Hunter: a sword sets the target on fire.
pub fn on_attack(host: &mut dyn ServerHost, attacker: LivingRef, target: EntityRef) {
    if common::main_hand(host, attacker).is_some_and(|s| common::is_sword(host, &s))
        && host.living(target).is_some()
    {
        target.set_remaining_fire_ticks(host, SWORD_FIRE_TICKS);
    }
}

/// `item_toss`: true (and the player is told) if a Blood Hunter is throwing a sword away.
pub fn blocks_toss(host: &mut dyn ServerHost, player: u128, stack: &mod_api::ItemStack) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    if common::class_of(host, player) != DndClass::BloodHunter
        || !common::is_sword(host, stack)
        || p.is_creative(host).unwrap_or(false)
    {
        return false;
    }
    let text = common::msg(
        "bloodhunter.cannot_drop_swords",
        "Blood Hunters cannot drop their swords!",
        "red",
    );
    common::action_bar(host, p, text);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_and_night() {
        assert_eq!(sword_multiplier(true), 2.0);
        assert_eq!(sword_multiplier(false), 0.5);
    }

    #[test]
    fn strong_mobs_resist() {
        assert_eq!(success_chance(1, 20.0), 0.6);
        assert_eq!(success_chance(4, 100.0), 0.8);
        assert_eq!(success_chance(1, 1000.0), 0.3);
    }
}
