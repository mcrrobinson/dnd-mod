//! The drow's Underdark settlements (Java `world/underdark/drow`; docs/structures/drow-outposts.md and
//! drow-spire.md).
//!
//! - **Drow Outposts** (design 9, 8.1): hollow stalagmite towers joined by web bridges round a spider shrine,
//!   with a captive pen and a barracks, on the floor of a wide cavern in the Fungal Forest or the Faerzress
//!   Hollows ([`outpost`]).
//! - **The Drow Spire**: a great hollow stalagmite in a domed cavern of its own, with three towers bridged to it
//!   ([`spire`]).

#![allow(clippy::too_many_arguments)]

pub mod barracks;
pub mod bridge;
pub mod cavern;
pub mod common;
pub mod grounds;
pub mod outpost;
pub mod pen;
pub mod shrine;
pub mod spire;
pub mod spire_piece;
pub mod tower;

pub use outpost::DROW_OUTPOST;
pub use spire::DROW_SPIRE;

// ---- Blocks the drow pieces place ----
pub const FUNGAL_LOAM: &str = "dndclasses:fungal_loam";
pub const FAERZRESS_STONE: &str = "dndclasses:faerzress_stone";
pub const BLUECAP: &str = "dndclasses:bluecap";
/// A glazed-terracotta-like block: its `facing` turns the sigil.
pub const SPIDER_SIGIL_STONE: &str = "dndclasses:spider_sigil_stone";
pub const FAERIE_LANTERN: &str = "dndclasses:faerie_lantern";
pub const SPIDERSILK_BLOCK: &str = "dndclasses:spidersilk_block";
pub const SPIDERSILK_CARPET: &str = "dndclasses:spidersilk_carpet";
pub const SPIDERSILK_CURTAIN: &str = "dndclasses:spidersilk_curtain";
pub const WEB_BRIDGE: &str = "dndclasses:web_bridge";
/// A cage door (`facing`, `open`, `locked`).
pub const CHAIN_CAGE: &str = "dndclasses:chain_cage";
pub const TRAP_TRIGGER: &str = "dndclasses:trap_trigger";
pub const DART_LAUNCHER: &str = "dndclasses:dart_launcher";

// ---- Folk ----
pub const DROW_WARRIOR: &str = "dndclasses:drow_warrior";
pub const DROW_MAGE: &str = "dndclasses:drow_mage";
pub const DROW_PRIESTESS: &str = "dndclasses:drow_priestess";
pub const DROW_ELITE: &str = "dndclasses:drow_elite";
pub const DROW_MATRON: &str = "dndclasses:drow_matron";
pub const CAVE_SPIDER: &str = "minecraft:cave_spider";

// ---- Loot ----
pub const TOWER_LOOT: &str = "dndclasses:chests/drow_outpost_tower";
pub const SHRINE_LOOT: &str = "dndclasses:chests/drow_shrine";
pub const CELLS_LOOT: &str = "dndclasses:chests/drow_spire_cells";
pub const LOFT_LOOT: &str = "dndclasses:chests/drow_spire_loft";
