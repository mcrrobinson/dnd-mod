//! The mod's enchantments (Java `Registry/ModEnchantments`, `Enchantments/*`, `Featherfall`,
//! `GridMiner`, `TreeFeller`, `Invulnerability`, `Misc/Returning`, the Lunge handler in
//! `ClassEvents`, `VampiricMixin`, `SmiteDragonsMixin`).
//!
//! The definitions (levels, costs, rarity weight, supported items, conflicts) are data in
//! `data/dndclasses/enchantment/*.json`. Smite Dragons is fully data-driven (a `minecraft:damage`
//! effect against `#dndclasses:dragons`); the rest have code here.

pub mod featherfall;
pub mod mining;
pub mod returning;
pub mod use_actions;

pub const LUNGE: &str = "dndclasses:lunge";
pub const GRID_MINER: &str = "dndclasses:grid_miner";
pub const TREE_FELLER: &str = "dndclasses:tree_feller";
pub const INVULNERABILITY: &str = "dndclasses:invulnerability";
pub const RETURNING: &str = "dndclasses:returning";
pub const VAMPIRIC: &str = "dndclasses:vampiric";
pub const SMITE_DRAGONS: &str = "dndclasses:smite_dragons";
pub const FEATHERFALL: &str = "dndclasses:featherfall";

/// The status effect the Invulnerability enchantment gives (Java `ModEffects.INVULNERABILITY`).
pub const INVULNERABILITY_EFFECT: &str = "dndclasses:invulnerability";

/// Java `VampiricEnchantment.HEAL_FRACTION_PER_LEVEL`.
pub const VAMPIRIC_HEAL_FRACTION_PER_LEVEL: f32 = 0.1;

pub fn vampiric_heal_fraction(level: u32) -> f32 {
    VAMPIRIC_HEAL_FRACTION_PER_LEVEL * level as f32
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    use_actions::register(r);
}
