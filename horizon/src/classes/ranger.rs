//! Ranger (Java `BowItemMixin`, `RangerBowZoomMixin`, `RangerSwordPickupMixin`, `LavaDamageMixin`,
//! `PlayerEntityMixin` Arrow Storm auto-release, `RangerSkills.ARROW_STORM`). Luck +5 is the systems
//! package's `ClassStats`.
//!
//! - Fast draw: full power after 3 ticks instead of 20.
//! - Bow zoom 2x in first person ([`super::client`]).
//! - Can't pick up swords.
//! - Lava deals 20 extra damage every tick (not with Planar Hardiness).
//! - Arrow Storm: `dndclasses:arrow_storm`; the bow fires itself once drawn at the rank's fire rate,
//!   needs no arrows and shoots faster arrows.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{Hand, ItemStack, LivingRef, PlayerRef, ServerHost, TriState};

use super::common::{self, per_rank, ticks};
use crate::core::DndClass;

pub const ARROW_STORM: &str = "dndclasses:arrow_storm";
pub const ARROW_STORM_FIRE_RATE: [f64; 4] = [2.0, 2.5, 3.3, 5.0];
pub const ARROW_STORM_SPEED_PERCENT: [f64; 4] = [100.0, 115.0, 130.0, 150.0];
pub const ARROW_STORM_SECONDS: [f64; 4] = [8.0, 10.0, 12.0, 15.0];
/// Ticks a Ranger needs to fully draw a bow (vanilla 20).
pub const RANGER_DRAW_TICKS: f32 = 3.0;
pub const ZOOM: f32 = 2.0;
pub const LAVA_DAMAGE: f32 = 20.0;
/// Bows are used for this many ticks at most (`BowItem.getMaxUseTime`).
pub const BOW_USE_DURATION: i32 = 72000;

/// `BowItem.getPullProgress` with `draw_ticks` for a full draw.
pub fn pull_progress(use_ticks: i32, draw_ticks: f32) -> f32 {
    let f = use_ticks as f32 / draw_ticks;
    ((f * f + f * 2.0) / 3.0).min(1.0)
}

/// The charge a vanilla bow would need to shoot as hard as a Ranger's `charge` ticks.
pub fn ranger_charge(charge: i32) -> i32 {
    if charge <= 0 {
        return charge;
    }
    ((charge as f32 * 20.0 / RANGER_DRAW_TICKS).ceil() as i32).min(20)
}

/// Fewest ticks between two Arrow Storm shots at the rank.
pub fn shot_delay(rank: u8) -> i32 {
    (20.0 / per_rank(&ARROW_STORM_FIRE_RATE, rank)).round() as i32
}

/// Arrow Storm.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(living) = common::player_living(host, player) else {
        return false;
    };
    // No particles: they fill the first-person view while aiming.
    common::add_effect_flags(
        host,
        living,
        ARROW_STORM,
        ticks(per_rank(&ARROW_STORM_SECONDS, rank)),
        1,
        false,
        false,
        true,
    );
    true
}

fn last_shots() -> &'static Mutex<HashMap<u128, i32>> {
    static L: OnceLock<Mutex<HashMap<u128, i32>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Every tick for any player with Arrow Storm: release the bow once drawn, no faster than the
/// fire rate allows.
pub fn tick_arrow_storm(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    living: LivingRef,
    class: DndClass,
    age: i32,
) {
    if !common::has_effect(host, living, ARROW_STORM) {
        return;
    }
    let (Some(hand), Some(remaining)) =
        (living.used_item_hand(host), living.item_use_remaining(host))
    else {
        return;
    };
    let Some(stack) = living.hand_item(host, hand) else {
        return;
    };
    if !common::is_item(host, &stack, "minecraft:bow") || remaining <= 0 {
        return;
    }
    let use_ticks = BOW_USE_DURATION - remaining;
    let progress = pull_progress(
        use_ticks,
        if class == DndClass::Ranger {
            RANGER_DRAW_TICKS
        } else {
            20.0
        },
    );
    let uuid = p.uuid();
    let rank = common::rank(host, uuid, DndClass::Ranger);
    let last = last_shots()
        .lock()
        .ok()
        .and_then(|m| m.get(&uuid).copied())
        .unwrap_or(i32::MIN / 2);
    if progress >= 1.0 && age - last >= shot_delay(rank) {
        if let Ok(mut m) = last_shots().lock() {
            m.insert(uuid, age);
        }
        living.release_using_item(host);
    }
}

/// `arrow_loose`: a Ranger's draw counts as if held six and a bit times longer.
pub fn on_arrow_loose(host: &mut dyn ServerHost, event: &mut mod_api::ArrowLooseEvent<'_>) {
    let Some(p) = host.players().acting_player() else {
        return;
    };
    if common::class_of(host, p.uuid()) == DndClass::Ranger {
        event.charge = ranger_charge(event.charge);
    }
}

/// `entity_shoot_bow`: Arrow Storm arrows fly faster with its rank.
pub fn on_shoot_bow(host: &mut dyn ServerHost, player: u128, projectile: u32) {
    let Some(living) = common::player_living(host, player) else {
        return;
    };
    if !common::has_effect(host, living, ARROW_STORM) {
        return;
    }
    let rank = common::rank(host, player, DndClass::Ranger);
    let factor = per_rank(&ARROW_STORM_SPEED_PERCENT, rank) / 100.0;
    if let Some(arrow) = host.entity(projectile)
        && let Some(v) = arrow.velocity(host)
    {
        arrow.set_velocity(host, [v[0] * factor, v[1] * factor, v[2] * factor]);
    }
}

/// `living_get_projectile`: Arrow Storm needs no arrows (a replaced stack isn't taken).
pub fn projectile(
    has_arrow_storm: bool,
    current: &Option<ItemStack>,
    arrow: impl FnOnce() -> Option<ItemStack>,
) -> Option<ItemStack> {
    if !has_arrow_storm {
        return None;
    }
    match current {
        Some(stack) if stack.count() > 0 => None,
        _ => arrow(),
    }
}

/// `item_picked_up`: Rangers can't pick up swords.
pub fn on_item_picked_up(host: &mut dyn ServerHost, event: &mut mod_api::ItemPickedUpEvent<'_>) {
    if common::class_of(host, event.player) != DndClass::Ranger {
        return;
    }
    if let Some(stack) = event.item.stack(host)
        && common::is_sword(host, &stack)
    {
        *event.can_pickup = TriState::False;
    }
}

/// Every tick for Rangers: lava is lethal.
pub fn tick(host: &mut dyn ServerHost, p: PlayerRef) {
    let e = p.entity();
    if e.is_in_lava(host).unwrap_or(false)
        && !common::has_passive(host, p.uuid(), "ranger.fireproof")
    {
        e.hurt(host, "minecraft:generic", LAVA_DAMAGE, None, None);
    }
}

/// Whether the main or off hand holds a bow being drawn (client zoom reads this too).
pub fn drawing_bow(host: &mut dyn ServerHost, living: LivingRef) -> bool {
    living
        .used_item_hand(host)
        .and_then(|h: Hand| living.hand_item(host, h))
        .is_some_and(|s| common::is_item(host, &s, "minecraft:bow"))
}

pub fn forget(player: u128) {
    if let Ok(mut m) = last_shots().lock() {
        m.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw() {
        assert_eq!(pull_progress(3, RANGER_DRAW_TICKS), 1.0);
        assert!(pull_progress(1, RANGER_DRAW_TICKS) < 1.0);
        assert_eq!(pull_progress(20, 20.0), 1.0);
        assert_eq!(ranger_charge(3), 20);
        assert_eq!(ranger_charge(1), 7);
        assert_eq!(ranger_charge(0), 0);
    }

    #[test]
    fn fire_rate() {
        assert_eq!(shot_delay(1), 10);
        assert_eq!(shot_delay(2), 8);
        assert_eq!(shot_delay(3), 6);
        assert_eq!(shot_delay(4), 4);
    }
}
