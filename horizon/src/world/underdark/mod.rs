//! The Underdark (Java `world/underdark`): a dimension of huge caverns from y -256 to -65 under the Overworld,
//! its giant fungi, and the settlements and lairs built in it. Pure layout lives in the submodules (built on
//! `world::layout`); the dimension registration is Horizon glue in `dimension`.

pub mod captives;
pub mod dimension;
pub mod drow;
pub mod duergar;
pub mod fungi;
pub mod lair;
pub mod landing;
pub mod maps;
pub mod piece;
pub mod rift;
pub mod site;
pub mod travel;

/// The Underdark level and dimension type id.
pub const LEVEL: &str = "dndclasses:underdark";
/// Lowest block (bedrock floor) and highest block (bedrock roof).
pub const BOTTOM_Y: i32 = -256;
pub const TOP_Y: i32 = -65;

/// The five Underdark biomes.
pub const FUNGAL_FOREST: &str = "dndclasses:fungal_forest";
pub const MYCELIAL_CAVERNS: &str = "dndclasses:mycelial_caverns";
pub const DARKLAKE: &str = "dndclasses:darklake";
pub const FAERZRESS_HOLLOWS: &str = "dndclasses:faerzress_hollows";
pub const GREY_REACHES: &str = "dndclasses:grey_reaches";
pub const BIOMES: [&str; 5] = [
    FUNGAL_FOREST,
    MYCELIAL_CAVERNS,
    DARKLAKE,
    FAERZRESS_HOLLOWS,
    GREY_REACHES,
];

/// Biome tags other packages' spawn rules use (Java `Underdark.IS_UNDERDARK`, `HABITAT_*`).
pub const IS_UNDERDARK: &str = "#dndclasses:is_underdark";
pub const HABITAT_DROW: &str = "#dndclasses:habitat/drow";
pub const HABITAT_DUERGAR: &str = "#dndclasses:habitat/duergar";
pub const HABITAT_TROLL: &str = "#dndclasses:habitat/troll";
pub const HABITAT_BASILISK: &str = "#dndclasses:habitat/basilisk";
pub const HABITAT_MIND_FLAYER: &str = "#dndclasses:habitat/mind_flayer";
pub const HABITAT_RUST_MONSTER: &str = "#dndclasses:habitat/rust_monster";

/// The Underdark's structure types, registered with the overworld ones.
pub fn structures() -> Vec<&'static crate::world::layout::StructureDef> {
    vec![
        &rift::UNDERDARK_RIFT,
        &rift::RIFT_LANDING,
        &lair::BASILISK_DEN,
        &lair::TROLL_BRIDGE,
        &lair::ILLITHID_COLONY,
        &drow::DROW_OUTPOST,
        &drow::DROW_SPIRE,
        &duergar::DUERGAR_HOLD,
    ]
}
