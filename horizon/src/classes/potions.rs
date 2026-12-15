//! Item-use bans (Java `ClassEvents` `UseItemCallback`): checked on both sides so the client
//! refuses before the drink or draw animation starts.
//!
//! - Fighters can't use bows or crossbows.
//! - Paladins and Fighters can't drink potions; Artificers are told potions have no effect.
//!   Splash and lingering potions can still be thrown.

use crate::core::DndClass;

/// Why `class` can't start using `item`, as a translation key and its English fallback.
pub fn use_ban(class: DndClass, item: &str) -> Option<(&'static str, &'static str)> {
    match (class, item) {
        (DndClass::Fighter, "minecraft:bow" | "minecraft:crossbow") => {
            Some(("fighter.no_bows", "Fighters cannot use bows!"))
        }
        (DndClass::Artificer, "minecraft:potion") => Some((
            "artificer.potions_no_effect",
            "Potions have no effect on you!",
        )),
        (DndClass::Paladin | DndClass::Fighter, "minecraft:potion") => Some((
            "no_drinking_potions",
            "You are not allowed to drink potions!",
        )),
        _ => None,
    }
}

// TODO(horizon-api): Java's `PotionImmunity` also keeps splash, lingering and tipped-arrow effects off
// Fighters (beneficial ones), Paladins and Artificers (all). No hook says an effect came from a potion
// (`mob_effect_added_detail` only knows command/plugin/unknown), so those still apply.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bans() {
        assert!(use_ban(DndClass::Fighter, "minecraft:crossbow").is_some());
        assert!(use_ban(DndClass::Ranger, "minecraft:bow").is_none());
        assert!(use_ban(DndClass::Paladin, "minecraft:potion").is_some());
        assert!(use_ban(DndClass::Paladin, "minecraft:splash_potion").is_none());
        assert_eq!(
            use_ban(DndClass::Artificer, "minecraft:potion").map(|b| b.1),
            Some("Potions have no effect on you!")
        );
    }
}
