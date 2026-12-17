//! Underdark Rifts (Java `world/underdark/rift`): the Overworld `dndclasses:underdark_rift` (a chasm deep in the
//! deepslate with a Rift Veil pool, under a sinkhole you can climb) and the Underdark `dndclasses:rift_landing`
//! (a lit dome with a Rift Anchor). The two structure sets share spacing, separation and salt, so every rift has
//! a landing straight below it in the same chunk.
//!
//! The live side (Rift Veil contact, the Rift Anchor's pull, `UnderdarkTravel`, `tearOpen`) is not here.

pub mod chasm;
pub mod landing;
pub mod sinkhole;

use crate::world::layout::beholder::BEHOLDER_LAIR;
use crate::world::layout::burrow::COGSDEEP;
use crate::world::layout::canvas::Pos;
use crate::world::layout::dir::Dir;
use crate::world::layout::enclave::ELVEN_ENCLAVE;
use crate::world::layout::fortress::DWARVEN_FORTRESS;
use crate::world::layout::site::{Cell, Heightmap, Site, near_generating};
pub use crate::world::layout::spread::RIFTS;
use crate::world::layout::spread::{self, RandomSpread};
use crate::world::layout::spread::{
    BEHOLDER_LAIRS, COGSDEEPS, DRAGON_TEMPLES, DWARVEN_FORTRESSES, ORC_STRONGHOLDS,
};
use crate::world::layout::stronghold::ORC_STRONGHOLD;
use crate::world::layout::temple::DRAGON_TEMPLE;
use crate::world::layout::village::HOBBIT_VILLAGE;
use crate::world::layout::{Piece, PieceData, Start, StructureDef};
use std::sync::Arc;

pub use crate::world::underdark::piece::noise;

/// The chasm's floor (the veil pool's level); you stand a block above it.
pub const FLOOR: i32 = -58;
/// The chasm's ceiling, before its jagged rises of up to [`CEILING_JAG`] blocks.
pub const CEILING: i32 = -30;
pub const CEILING_JAG: i32 = 2;
/// How far along the chasm (from its centre, away from the pool) the sinkhole's axis is.
pub const SHAFT_OFFSET: i32 = 7;
/// Chunks kept clear of Beholder lairs and racial homes.
pub const CLEARANCE: i32 = 6;
/// The sinkhole has to come up at least this high, so there's rock between it and the chasm's roof.
const MIN_SURFACE: i32 = CEILING + 12;

/// The structure sets a rift keeps [`CLEARANCE`] chunks from, each with its structure's site check (a set's
/// desolate variant shares it).
const AVOID: [(&RandomSpread, Locate); 7] = [
    (&BEHOLDER_LAIRS, BEHOLDER_LAIR.locate),
    (&spread::HOBBIT_VILLAGES, HOBBIT_VILLAGE.locate),
    (&DWARVEN_FORTRESSES, DWARVEN_FORTRESS.locate),
    (&spread::ELVEN_ENCLAVES, ELVEN_ENCLAVE.locate),
    (&DRAGON_TEMPLES, DRAGON_TEMPLE.locate),
    (&ORC_STRONGHOLDS, ORC_STRONGHOLD.locate),
    (&COGSDEEPS, COGSDEEP.locate),
];

type Locate = fn(&mut dyn Site) -> Option<Start>;

/// `Direction.fromVector(x, 0, z)` for a unit horizontal vector.
pub fn dir_from(x: i32, z: i32) -> Option<Dir> {
    match (x, z) {
        (1, 0) => Some(Dir::East),
        (-1, 0) => Some(Dir::West),
        (0, 1) => Some(Dir::South),
        (0, -1) => Some(Dir::North),
        _ => None,
    }
}

/// A noise column's cell at y, air outside it (Java `VerticalBlockSample.getState`).
pub fn cell(column: &[Cell], min_y: i32, y: i32) -> Cell {
    usize::try_from(y - min_y)
        .ok()
        .and_then(|i| column.get(i).copied())
        .unwrap_or(Cell::Air)
}

pub const UNDERDARK_RIFT: StructureDef = StructureDef {
    name: "underdark_rift",
    blocks: RIFT_BLOCKS,
    locate: locate_rift,
    load,
};

pub const RIFT_LANDING: StructureDef = StructureDef {
    name: "rift_landing",
    blocks: landing::BLOCKS,
    locate: landing::locate,
    load,
};

const RIFT_BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:deepslate",
    "minecraft:cobbled_deepslate",
    "minecraft:tuff",
    "minecraft:stone",
    "minecraft:andesite",
    "minecraft:coarse_dirt",
    "minecraft:glow_lichen",
    "minecraft:pointed_dripstone",
    "minecraft:dripstone_block",
    "minecraft:cobbled_deepslate_wall",
    crate::world::underdark::piece::CHAIN,
    "minecraft:lantern",
    "dndclasses:faerzress_stone",
    "dndclasses:rift_veil",
    "dndclasses:collapsed_rubble",
];

/// The site check (Java `UnderdarkRiftStructure.getStructurePosition`).
fn locate_rift(site: &mut dyn Site) -> Option<Start> {
    let [x, z] = site.center();
    if FLOOR - 3 <= site.min_y() {
        return None;
    }
    let along_x = site.next_boolean();
    let sign = if site.next_boolean() { 1 } else { -1 };
    let ux = if along_x { sign } else { 0 };
    let uz = if along_x { 0 } else { sign };
    let shaft_x = x + ux * SHAFT_OFFSET;
    let shaft_z = z + uz * SHAFT_OFFSET;
    // Dry land at the sinkhole (the Beholder lair's rule).
    let surface = site.height(shaft_x, shaft_z, Heightmap::WorldSurfaceWg) - 1;
    let seabed = site.height(shaft_x, shaft_z, Heightmap::OceanFloorWg) - 1;
    if surface != seabed || surface < site.sea_level() || surface < MIN_SURFACE {
        return None;
    }
    // Not through an ancient city.
    // TODO(horizon-api): `GenerationContext::noise_biome` gives opaque ids with no name, so the Java's
    // "the chasm isn't in minecraft:deep_dark" test can't be made.
    if !site.biome_ok(shaft_x, surface, shaft_z) {
        return None;
    }
    // Each set's own site check (`StructureProximity.nearGenerating`); none of them checks the rifts back.
    if AVOID
        .iter()
        .any(|&(set, locate)| near_generating(site, set, CLEARANCE, locate).is_some())
    {
        return None;
    }
    let center = [x, FLOOR, z];
    let shaft = [shaft_x, FLOOR, shaft_z];
    let piece_seed = site.next_long();
    Some(Start {
        pos: [shaft_x, surface, shaft_z],
        pieces: vec![
            Arc::new(chasm::ChasmPiece {
                center,
                ux,
                uz,
                seed: piece_seed,
            }),
            Arc::new(sinkhole::SinkholePiece {
                bottom: shaft,
                top: surface,
                ux,
                uz,
                seed: piece_seed,
            }),
        ],
    })
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    Ok(match kind {
        "rift_chasm" => Arc::new(chasm::ChasmPiece {
            center: f.get_pos("Center")?,
            ux: f.get_int("UX")?,
            uz: f.get_int("UZ")?,
            seed: f.get_long("Seed")?,
        }),
        "rift_sinkhole" => Arc::new(sinkhole::SinkholePiece {
            bottom: f.get_pos("Bottom")?,
            top: f.get_int("Top")?,
            ux: f.get_int("UX")?,
            uz: f.get_int("UZ")?,
            seed: f.get_long("Seed")?,
        }),
        "rift_landing" => Arc::new(landing::LandingPiece {
            center: f.get_pos("Center")?,
            carved: f.get_bool("Carved"),
            seed: f.get_long("Seed")?,
        }),
        other => return Err(format!("unknown rift piece {other}")),
    })
}

/// Writes a world position only if it's in this chunk (the Java pieces' `set`).
pub(crate) fn pos_add(p: Pos, d: [i32; 3]) -> Pos {
    [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::{BBox, Recorder};
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;

    pub(crate) fn rift() -> Start {
        let mut site = FlatSite::new([0, 0], 5, 70);
        for cx in 0..200 {
            site.chunk = [cx * 3, -cx];
            if let Some(start) = locate_rift(&mut site) {
                return start;
            }
        }
        panic!("no rift site found");
    }

    #[test]
    fn builds_a_whole_rift() {
        let start = rift();
        let rec = testing::build_all(&start);
        testing::assert_declared(&UNDERDARK_RIFT, &rec);
        testing::assert_round_trip(&UNDERDARK_RIFT, &start);
        assert!(rec.names().contains("dndclasses:rift_veil"));
        // The sinkhole's mouth is open at the top.
        let [x, y, z] = start.pos;
        assert_eq!(
            rec.blocks.get(&[x, y, z]).map(|b| b.name),
            Some("minecraft:air")
        );
    }

    #[test]
    fn rift_same_in_every_chunk() {
        let start = rift();
        let whole = testing::build_all(&start);
        let mut area = start.pieces[0].bbox();
        area.encapsulate(&start.pieces[1].bbox());
        let mut merged = std::collections::HashMap::new();
        for cx in area.min[0].div_euclid(16)..=area.max[0].div_euclid(16) {
            for cz in area.min[2].div_euclid(16)..=area.max[2].div_euclid(16) {
                let chunk = BBox::new(
                    [cx * 16, whole.area.min[1], cz * 16],
                    [cx * 16 + 15, whole.area.max[1], cz * 16 + 15],
                );
                let mut rec = Recorder::new(chunk, start.pos[1]);
                for p in &start.pieces {
                    p.build(&mut rec);
                }
                merged.extend(rec.blocks);
            }
        }
        assert_eq!(merged, whole.blocks);
    }

    #[test]
    fn landing_is_found_or_carved() {
        let mut site = FlatSite::new([3, 4], 9, -150);
        (site.min_y, site.max_y) = (-256, -65);
        let start = landing::locate(&mut site).expect("landing");
        assert_eq!(start.pos, [3 * 16 + 8, -149, 4 * 16 + 8]);
        let rec = testing::build_all(&start);
        testing::assert_declared(&RIFT_LANDING, &rec);
        testing::assert_round_trip(&RIFT_LANDING, &start);
        let [x, y, z] = start.pos;
        assert_eq!(
            rec.blocks.get(&[x, y, z]).map(|b| b.name),
            Some("dndclasses:rift_anchor")
        );
        assert!(
            rec.block_entities
                .values()
                .any(|n| n.get("LootTable").is_some())
        );
        // A solid column: no floor found, carved at y -150.
        let mut solid = FlatSite::new([3, 4], 9, -66);
        (solid.min_y, solid.max_y) = (-256, -65);
        assert_eq!(
            landing::locate(&mut solid).expect("landing").pos[1],
            landing::CARVE_Y + 1
        );
    }
}
