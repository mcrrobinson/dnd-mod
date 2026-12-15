//! What each online player is wearing and holding, as the player tick last saw it, keyed by
//! entity id.
//!
//! The damage hooks (`living_incoming_damage`, `living_damage_post`) get a `LevelRandomHost`, which
//! can't read a player's equipment, effects or class. The player tick (a `ServerHost`) refreshes
//! this cache so those hooks can still answer "does this victim wear the full Draconic Scale?".
//! It is one tick behind at most, like the Java's 18-tick effect refresh.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use super::armor::ArmorSet;

/// A Dragonborn's draconic ancestry (Java `DragonAncestry`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ancestry {
    #[default]
    None,
    Ember,
    Frost,
    Storm,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GearState {
    pub uuid: u128,
    /// The set of which all four pieces are worn.
    pub full_set: Option<&'static ArmorSet>,
    /// `full_set` is made for the wearer's (active) race.
    pub kin: bool,
    pub ancestry: Ancestry,
    /// Featherfall level on the boots, 0..=3.
    pub featherfall: u32,
    /// The wearer has the `dndclasses:invulnerability` effect.
    pub invulnerable: bool,
}

static GEAR: LazyLock<Mutex<HashMap<i32, GearState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn update(entity: i32, state: GearState) {
    if let Ok(mut map) = GEAR.lock() {
        map.insert(entity, state);
    }
}

pub fn forget_uuid(uuid: u128) {
    if let Ok(mut map) = GEAR.lock() {
        map.retain(|_, s| s.uuid != uuid);
    }
}

pub fn get(entity: i32) -> Option<GearState> {
    GEAR.lock().ok()?.get(&entity).copied()
}

/// Whether `entity` wears all four pieces of the set with prefix `set_id` and is of a race it is
/// made for (Java `FAArmorEffectHandler.wearsKinSet`).
pub fn wears_kin_set(entity: i32, set_id: &str) -> bool {
    get(entity).is_some_and(|s| s.kin && s.full_set.is_some_and(|set| set.id == set_id))
}

/// A Tiefling in the full Infernal Regalia has Hellish Rebuke's cooldown halved (Java
/// `RacialGear.rebukeCooldown`). For the races package's Hellish Rebuke.
pub fn rebuke_cooldown(entity: i32, base_ticks: i32) -> i32 {
    if wears_kin_set(entity, "infernal_regalia") {
        (base_ticks as f32 * super::armor::REBUKE_COOLDOWN_MULTIPLIER).round() as i32
    } else {
        base_ticks
    }
}
