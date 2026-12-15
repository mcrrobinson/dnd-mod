//! Rogue (Java `HungerManagerMixin`, `LivingEntityMixin` poison immunity, `RogueSkills.vanish`).
//!
//! - Never gets hungry: food and saturation don't drain. In Java the whole hunger update is cancelled,
//!   which also stops natural regeneration.
//! - Immune to Poison.
//! - Vanish: Invisibility for 6/9/12/15 s by rank.

use mod_api::{EffectApplicable, EffectKey, LivingRef, PlayerRef, ServerHost};

use super::common::{self, per_rank, ticks};
use crate::core::DndClass;

pub const VANISH_SECONDS: [f64; 4] = [6.0, 9.0, 12.0, 15.0];
pub const ASSASSIN: &str = "rogue.assassin";
pub const THIEF: &str = "rogue.thief";

/// Vanish.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(living) = common::player_living(host, player) else {
        return false;
    };
    let duration = ticks(per_rank(&VANISH_SECONDS, rank));
    common::add_effect(host, living, "minecraft:invisibility", duration, 0);
    // Assassinate's auto-crit window; the d20 package's attack rolls ask `skills::rogue::assassinate_crit`.
    super::skills::rogue::on_vanish(host, player, duration);
    true
}

/// `food_level_changed`: a Rogue's food never goes down.
pub fn on_food_level_changed(host: &mut dyn ServerHost, player: u128, from: i32, to: i32) -> bool {
    to < from && common::class_of(host, player) == DndClass::Rogue
}

/// Every tick for Rogues: no exhaustion builds up, so saturation stays too.
pub fn tick(host: &mut dyn ServerHost, p: PlayerRef) {
    // TODO(horizon-api): no exhaustion setter and no way to stop natural regeneration for one
    // player (Java cancels `HungerManager.update`); food loss is cancelled in food_level_changed.
    let _ = (host, p);
}

/// `mob_effect_applicable`: Rogues are immune to Poison.
pub fn effect_applicable(
    host: &mut dyn ServerHost,
    entity: LivingRef,
    effect: EffectKey,
) -> Option<EffectApplicable> {
    let uuid = common::player_uuid_of(host, entity.entity())?;
    if common::class_of(host, uuid) != DndClass::Rogue {
        return None;
    }
    (host.effect_key("minecraft:poison") == Some(effect)).then_some(EffectApplicable::Deny)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanish_lasts_longer_by_rank() {
        assert_eq!(ticks(per_rank(&VANISH_SECONDS, 1)), 120);
        assert_eq!(ticks(per_rank(&VANISH_SECONDS, 4)), 300);
    }
}
