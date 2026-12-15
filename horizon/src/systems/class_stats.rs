//! The attribute base values each class sets (Java `ClassStats`). Applying them only sets base
//! values, so it is safe to repeat on every join and respawn: it never touches effects or health
//! (beyond capping it at the new max).

use mod_api::{PlayerRef, ServerHost};

use crate::core::DndClass;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub attack_damage: f64,
    pub movement_speed: f64,
    pub max_health: f64,
    pub attack_speed: f64,
    pub luck: f64,
    /// Health set when the class is picked (or switched to); `None` keeps the current health.
    pub pick_health: Option<f32>,
}

/// Vanilla player defaults.
pub const DEFAULT: Stats = Stats {
    attack_damage: 1.0,
    movement_speed: 0.10000000149011612,
    max_health: 20.0,
    attack_speed: 4.0,
    luck: 0.0,
    pick_health: None,
};

pub const ATTACK_DAMAGE: &str = "minecraft:attack_damage";
pub const MOVEMENT_SPEED: &str = "minecraft:movement_speed";
pub const MAX_HEALTH: &str = "minecraft:max_health";
pub const ATTACK_SPEED: &str = "minecraft:attack_speed";
pub const LUCK: &str = "minecraft:luck";

pub fn stats(class: DndClass) -> Stats {
    let d = DEFAULT;
    match class {
        DndClass::Barbarian => Stats {
            attack_damage: 6.0,
            movement_speed: 0.08,
            max_health: 40.0,
            pick_health: Some(25.0),
            ..d
        },
        DndClass::Bard => Stats {
            movement_speed: 0.12,
            max_health: 15.0,
            pick_health: Some(15.0),
            ..d
        },
        // -33%
        DndClass::Cleric => Stats {
            attack_damage: 0.67,
            ..d
        },
        DndClass::Fighter => Stats {
            attack_damage: 6.0,
            max_health: 26.0,
            pick_health: Some(25.0),
            ..d
        },
        DndClass::Monk => Stats {
            movement_speed: 0.12,
            attack_speed: 6.0,
            ..d
        },
        DndClass::Paladin => Stats {
            max_health: 26.0,
            pick_health: Some(25.0),
            ..d
        },
        DndClass::Ranger => Stats { luck: 5.0, ..d },
        DndClass::Rogue => Stats {
            max_health: 14.0,
            ..d
        },
        // Necromancers start fragile: 5 HP, only when the class is picked.
        DndClass::Necromancer => Stats {
            attack_damage: 0.5,
            pick_health: Some(5.0),
            ..d
        },
        DndClass::Warlock => Stats {
            attack_damage: 0.5,
            ..d
        },
        DndClass::Wizard => Stats {
            max_health: 10.0,
            pick_health: Some(10.0),
            ..d
        },
        DndClass::Artificer => Stats {
            movement_speed: 0.12,
            ..d
        },
        _ => d,
    }
}

/// The health a player is set to when they pick this class, or `None` to keep theirs.
pub fn pick_health(class: DndClass) -> Option<f32> {
    stats(class).pick_health
}

/// Base max health in health points (20 for vanilla), e.g. for the character-creation summary.
pub fn max_health(class: DndClass) -> f64 {
    stats(class).max_health
}

/// Base movement speed (vanilla 0.1).
pub fn movement_speed(class: DndClass) -> f64 {
    stats(class).movement_speed
}

/// Sets the class's attribute base values (vanilla defaults for anything it doesn't change).
pub fn apply(host: &mut dyn ServerHost, player: PlayerRef, class: DndClass) {
    let s = stats(class);
    for (attribute, value) in [
        (ATTACK_DAMAGE, s.attack_damage),
        (MOVEMENT_SPEED, s.movement_speed),
        (MAX_HEALTH, s.max_health),
        (ATTACK_SPEED, s.attack_speed),
        (LUCK, s.luck),
    ] {
        set_base(host, player, attribute, value);
    }
    // The Druid's extra hearts from tamed animals (Java `DruidRules.updateAnimalHearts`).
    if let Some(skills) = super::specials::get(class) {
        skills.after_stats_applied(host, player);
    }
    cap_health(host, player);
}

/// A lower max health doesn't lower current health on its own.
pub fn cap_health(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(living) = super::util::living(host, player) else {
        return;
    };
    if let (Some(health), Some(max)) = (living.health(host), living.max_health(host))
        && health > max
    {
        living.set_health(host, max);
    }
}

fn set_base(host: &mut dyn ServerHost, player: PlayerRef, attribute: &str, value: f64) {
    let Some(living) = super::util::living(host, player) else {
        return;
    };
    if living.attribute_base(host, attribute) != Some(value) {
        living.set_attribute_base(host, attribute, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_java() {
        assert_eq!(stats(DndClass::None), DEFAULT);
        assert_eq!(stats(DndClass::Druid), DEFAULT);
        assert_eq!(max_health(DndClass::Barbarian), 40.0);
        assert_eq!(pick_health(DndClass::Barbarian), Some(25.0));
        assert_eq!(pick_health(DndClass::Rogue), None);
        assert_eq!(stats(DndClass::Monk).attack_speed, 6.0);
        assert_eq!(movement_speed(DndClass::Bard), 0.12);
        assert_eq!(pick_health(DndClass::Necromancer), Some(5.0));
    }
}
