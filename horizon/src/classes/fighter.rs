//! Fighter (Java `ClassEvents` item bans, `PotionImmunity`, `Goals/PriorityPlayerTargetGoal`,
//! `FighterSkills.SUPER_REGEN`). Attributes are the systems package's `ClassStats`.
//!
//! - Attracts mobs: hostile mobs hunting a player switch to the nearest Fighter in range.
//! - No bows or crossbows; no drinking potions ([`super::potions`]); potion buffs don't apply.
//! - Super Regeneration: Regeneration V, longer per rank.

use mod_api::{LivingRef, PlayerRef, ServerHost};

use super::common::{self, per_rank, ticks};
use crate::core::DndClass;

pub const SUPER_REGEN_LEVEL: [i32; 4] = [5, 5, 5, 5];
pub const SUPER_REGEN_SECONDS: [f64; 4] = [4.0, 6.0, 8.0, 10.0];
/// How often the attraction is re-checked (an `ActiveTargetGoal` searches every 10 ticks).
pub const ATTRACT_INTERVAL: u64 = 10;
/// Follow range when a mob has none (vanilla zombie default).
pub const DEFAULT_FOLLOW_RANGE: f64 = 35.0;

/// Mobs whose player goal only fires when angry: they keep their own target rather than switch to a
/// Fighter they aren't angry at (the Java reuses each mob's own predicate).
fn only_when_angry(kind: &str) -> bool {
    matches!(
        kind,
        "minecraft:enderman"
            | "minecraft:zombified_piglin"
            | "minecraft:piglin"
            | "minecraft:polar_bear"
            | "minecraft:wolf"
            | "minecraft:bee"
            | "minecraft:llama"
            | "minecraft:iron_golem"
            | "minecraft:panda"
            | "minecraft:goat"
            | "minecraft:dolphin"
    )
}

/// Super Regeneration.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(living) = common::player_living(host, player) else {
        return false;
    };
    // Not potion-sourced, so the Fighter's potion block doesn't stop it.
    common::add_effect(
        host,
        living,
        "minecraft:regeneration",
        ticks(per_rank(&SUPER_REGEN_SECONDS, rank)),
        per_rank(&SUPER_REGEN_LEVEL, rank) - 1,
    );
    true
}

/// Every [`ATTRACT_INTERVAL`] ticks: hostile mobs chasing a player switch to the nearest Fighter.
pub fn attract(host: &mut dyn ServerHost, fighters: &[(PlayerRef, LivingRef)]) {
    for (fighter, living) in fighters {
        let me = fighter.entity();
        let (Some(level), Some(pos)) = (me.level(host), me.position(host)) else {
            continue;
        };
        if crate::systems::downed::is_downed(host, fighter.uuid()) {
            continue;
        }
        let r = DEFAULT_FOLLOW_RANGE * 2.0;
        for e in level
            .entities_in(
                host,
                [pos[0] - r, pos[1] - r, pos[2] - r],
                [pos[0] + r, pos[1] + r, pos[2] + r],
            )
            .unwrap_or_default()
        {
            let Some(mob) = host.mob(e) else {
                continue;
            };
            let Some(kind) = common::entity_type(host, e) else {
                continue;
            };
            if !host.entity_type_is_enemy(&kind) || only_when_angry(&kind) {
                continue;
            }
            let Some(target) = mob.target(host) else {
                continue;
            };
            if target == *living {
                continue;
            }
            let Some(current) = common::player_uuid_of(host, target.entity()) else {
                continue; // Only mobs already hunting players
            };
            let follow = mob
                .living()
                .attribute_value(host, "minecraft:follow_range")
                .unwrap_or(DEFAULT_FOLLOW_RANGE);
            let Some(mob_pos) = e.position(host) else {
                continue;
            };
            let Some(d_fighter) = me.distance_to_sqr(host, mob_pos) else {
                continue;
            };
            if d_fighter > follow * follow {
                continue;
            }
            // Already on a closer Fighter.
            if common::class_of(host, current) == DndClass::Fighter
                && target
                    .entity()
                    .distance_to_sqr(host, mob_pos)
                    .is_some_and(|d| d <= d_fighter)
            {
                continue;
            }
            if mob.living().has_line_of_sight(host, me) == Some(true) {
                mob.set_target(host, Some(*living));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn super_regen() {
        assert_eq!(per_rank(&SUPER_REGEN_LEVEL, 1) - 1, 4);
        assert_eq!(ticks(per_rank(&SUPER_REGEN_SECONDS, 4)), 200);
        assert!(only_when_angry("minecraft:zombified_piglin"));
    }
}
