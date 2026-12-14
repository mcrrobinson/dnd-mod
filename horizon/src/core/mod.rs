//! Shared character state and helpers every system builds on.

pub mod character;
pub mod mana;
pub mod nbt;

pub use character::{Ability, CHARACTER, Character, DndClass, DndRace};

/// The mod's namespace, as in the Java `DnDClasses.MOD_ID`.
pub const MOD_ID: &str = "dndclasses";
