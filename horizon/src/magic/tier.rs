//! D&D magic item rarity and category (Java `MagicTier`, `MagicKind`).

use mod_api::Text;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MagicTier {
    Common,
    Uncommon,
    Rare,
    VeryRare,
    Legendary,
}

impl MagicTier {
    pub const ALL: [MagicTier; 5] = [
        MagicTier::Common,
        MagicTier::Uncommon,
        MagicTier::Rare,
        MagicTier::VeryRare,
        MagicTier::Legendary,
    ];

    /// Lower-case id used in NBT, loot tables and commands.
    pub fn id(self) -> &'static str {
        match self {
            MagicTier::Common => "common",
            MagicTier::Uncommon => "uncommon",
            MagicTier::Rare => "rare",
            MagicTier::VeryRare => "very_rare",
            MagicTier::Legendary => "legendary",
        }
    }

    /// Name colour, 0xRRGGBB.
    pub fn color(self) -> u32 {
        match self {
            MagicTier::Common => 0xFFFFFF,
            MagicTier::Uncommon => 0x1EFF00,
            MagicTier::Rare => 0x0070DD,
            MagicTier::VeryRare => 0xA335EE,
            MagicTier::Legendary => 0xFF8000,
        }
    }

    /// `#RRGGBB`, as a text style colour.
    pub fn color_hex(self) -> String {
        format!("#{:06X}", self.color())
    }

    /// The +N a generic weapon or armor piece of this tier gets from loot.
    pub fn default_plus(self) -> i32 {
        match self {
            MagicTier::Common => 0,
            MagicTier::Uncommon => 1,
            MagicTier::Rare => 2,
            MagicTier::VeryRare | MagicTier::Legendary => 3,
        }
    }

    pub fn display_name(self) -> Text {
        Text::translate(format!("magic.dndclasses.tier.{}", self.id()), vec![])
    }

    /// Parses "rare", "very_rare", also "veryrare" / "VERY-RARE".
    pub fn by_id(id: &str) -> Option<Self> {
        let key = id.to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .into_iter()
            .find(|t| t.id() == key || t.id().replace('_', "") == key)
    }
}

/// The category shown in the tooltip: "Rare *weapon*".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MagicKind {
    Weapon,
    Armor,
    Potion,
    Ring,
    Rod,
    Scroll,
    Staff,
    Wand,
    Wondrous,
    Consumable,
}

impl MagicKind {
    pub fn id(self) -> &'static str {
        match self {
            MagicKind::Weapon => "weapon",
            MagicKind::Armor => "armor",
            MagicKind::Potion => "potion",
            MagicKind::Ring => "ring",
            MagicKind::Rod => "rod",
            MagicKind::Scroll => "scroll",
            MagicKind::Staff => "staff",
            MagicKind::Wand => "wand",
            MagicKind::Wondrous => "wondrous_item",
            MagicKind::Consumable => "consumable",
        }
    }

    pub fn display_name(self) -> Text {
        Text::translate(format!("magic.dndclasses.kind.{}", self.id()), vec![])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_ids_parse_loosely() {
        assert_eq!(MagicTier::by_id("VERY-RARE"), Some(MagicTier::VeryRare));
        assert_eq!(MagicTier::by_id("veryrare"), Some(MagicTier::VeryRare));
        assert_eq!(MagicTier::by_id("mythic"), None);
        assert_eq!(MagicTier::Rare.color_hex(), "#0070DD");
    }
}
