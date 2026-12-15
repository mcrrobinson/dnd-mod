//! Passive Stealth (Java `Stealth`): a sneaking player is noticed from closer the better their passive Stealth.
//! Vanilla already scales a mob's detection range by 0.8 for a sneaking target; `living_visibility` multiplies
//! that by `factor`. Nothing is rolled. A chestplate in `#dndclasses:heavy_armor` gives disadvantage on Stealth
//! (-5 passive). Concealments hide a player from a mob outright (the Piwafwi), through `living_change_target`.

use std::sync::RwLock;

use mod_api::{EntityRef, EquipmentSlot, Host, PlayerRef, ServerHost};

use super::scores::{RollFilter, Skill};
use super::{item_in_tag, sheet};

pub const HEAVY_ARMOR_TAG: &str = "dndclasses:heavy_armor";
pub const HEAVY_ARMOR_CONTRIBUTOR: &str = "dndclasses:heavy_armor";
/// Each point of passive Stealth over 10 shrinks the detection range by this much.
pub const PER_POINT: f64 = 0.04;
/// The factor never goes below this (on top of vanilla's 0.8 for sneaking).
pub const MIN_FACTOR: f64 = 0.35;

/// A rule that hides a player (UUID, entity) from a mob outright. Read-only: it runs inside target selection.
pub type Concealment = fn(&dyn Host, u128, EntityRef, EntityRef) -> bool;
static CONCEALMENTS: RwLock<Vec<Concealment>> = RwLock::new(Vec::new());

pub fn register_concealment(f: Concealment) {
    if let Ok(mut v) = CONCEALMENTS.write() {
        v.push(f);
    }
}

/// Whether a player is hidden from `observer` by a concealment.
pub fn concealed(
    host: &dyn Host,
    observer: EntityRef,
    player: u128,
    player_entity: EntityRef,
) -> bool {
    if observer.id() == player_entity.id() {
        return false;
    }
    let list = CONCEALMENTS.read().map(|v| v.clone()).unwrap_or_default();
    list.iter()
        .any(|f| f(host, player, player_entity, observer))
}

/// The detection-range factor for a passive Stealth score: clamp(1 - 0.04 x (passive - 10), 0.35, 1).
pub fn factor(passive_stealth: i32) -> f64 {
    (1.0 - PER_POINT * f64::from(passive_stealth - 10)).clamp(MIN_FACTOR, 1.0)
}

/// A player's factor (1 when not sneaking), from the cached sheet (the visibility hook has no server host).
pub fn player_factor(host: &dyn Host, player: u128, entity: EntityRef) -> f64 {
    if entity.is_crouching(host) != Some(true) {
        return 1.0;
    }
    sheet::peek(player).map_or(1.0, |s| factor(s.passive(Some(host), Skill::Stealth)))
}

pub fn wears_heavy_armor(host: &dyn Host, player: PlayerRef) -> bool {
    host.living(player.entity())
        .and_then(|l| l.equipment(host, EquipmentSlot::Chest))
        .is_some_and(|s| item_in_tag(host, &s, HEAVY_ARMOR_TAG))
}

pub(crate) fn register() {
    // Dynamic: armour changes without anyone invalidating the sheet.
    sheet::register(
        HEAVY_ARMOR_CONTRIBUTOR,
        true,
        |host: &mut dyn ServerHost, player, c| {
            if wears_heavy_armor(host, player) {
                c.disadvantage(RollFilter::Check(Skill::Stealth), "Stealth", "Heavy armour");
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factor_clamps() {
        assert_eq!(factor(10), 1.0);
        assert_eq!(factor(5), 1.0);
        assert!((factor(15) - 0.8).abs() < 1e-9);
        assert_eq!(factor(40), MIN_FACTOR);
    }
}
