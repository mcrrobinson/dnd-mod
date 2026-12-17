//! The Drow Spire structure (Java `DrowSpires`, `DrowSpireStructure`, `DrowSpirePlanner`).
//!
//! The site is a cavern floor between y -220 and -125 (the Spire is 48 tall in a 44-high dome), flat as for the
//! outposts, kept [`CLEARANCE`] chunks from the drow outposts and the rift landings. The layout: the cavern, the
//! Spire facing a random way, and three outpost towers (platforms at the cells' floor, the first a lookout) on a
//! ring round it, each bridged to the Spire.

use super::bridge::BridgePiece;
use super::cavern::CavernPiece;
use super::common::{self, DROW_OUTPOSTS, HORIZONTAL_NESW, Oriented};
use super::outpost::{self, toward};
use super::spire_piece::{self, SpirePiece};
use super::tower::TowerPiece;
use crate::world::layout::random::JavaRandom;
use crate::world::layout::site::Site;
use crate::world::layout::{Piece, PieceData, Start, StructureDef};
use crate::world::underdark::site::{Floors, Found, Rules};
use std::sync::Arc;

pub const DROW_SPIRE: StructureDef = StructureDef {
    name: "drow_spire",
    blocks: outpost::BLOCKS,
    locate,
    load,
};

pub const MAX_FLOOR: i32 = -125;
pub const RULES: Rules = Rules {
    min_y: -220,
    max_y: MAX_FLOOR,
    grid: 5,
    spacing: 8,
    min_matches: 16,
    tolerance: 4,
    headroom: 12,
};
/// Chunks kept clear of the outposts and the rift landings.
pub const CLEARANCE: i32 = 8;

pub const TOWER_RING: i32 = 18;
pub const MIN_TIP: i32 = 20;
pub const MAX_TIP: i32 = 28;
/// The towers round the Spire, in its local terms.
pub const TOWERS: [[i32; 2]; 3] = [[16, 9], [-16, 9], [0, -TOWER_RING]];

/// The Spire's own site check, without drawing randoms or asking its biomes.
fn site(s: &mut dyn Site) -> Option<Found> {
    if !common::underdark_generator(s) {
        return None; // not the Underdark's generator
    }
    let found = Floors::new(s).find(RULES)?;
    if common::near_generating(s, &DROW_OUTPOSTS, CLEARANCE, outpost::generates)
        || common::near_rift_landing(s, CLEARANCE)
    {
        return None;
    }
    Some(found)
}

/// Whether a Spire generates at this site's chunk (for the lairs' `StructureProximity.nearGenerating`).
pub fn generates(s: &mut dyn Site) -> bool {
    site(s).is_some()
}

/// The site check (Java `DrowSpireStructure.getStructurePosition`).
fn locate(s: &mut dyn Site) -> Option<Start> {
    let found = site(s)?;
    let [x, y, z] = found.center;
    if !s.biome_ok(x, y, z) {
        return None;
    }
    let seed = s.next_long();
    Some(Start {
        pos: found.center,
        pieces: plan(&mut JavaRandom::new(seed), &found),
    })
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    Ok(match kind {
        "cavern" => Arc::new(CavernPiece {
            base: Oriented::load(f)?,
        }),
        "spire" => Arc::new(SpirePiece {
            base: Oriented::load(f)?,
        }),
        "tower" => Arc::new(TowerPiece::load(f)?),
        "bridge" => Arc::new(BridgePiece::load(f)?),
        other => return Err(format!("unknown drow spire piece {other}")),
    })
}

/// `DrowSpirePlanner.plan`.
pub fn plan(random: &mut JavaRandom, site: &Found) -> Vec<Arc<dyn Piece>> {
    let center = site.center;
    let front = HORIZONTAL_NESW[random.next_int_bound(4) as usize];
    let mut pieces: Vec<Arc<dyn Piece>> = vec![Arc::new(CavernPiece::new(
        center,
        front,
        random.next_long(),
    ))];
    let spire = SpirePiece::new(center, front, random.next_long());
    let spots: Vec<_> = TOWERS.iter().map(|[a, b]| spire.at(*a, 0, *b)).collect();
    pieces.push(Arc::new(spire));
    for (i, &spot) in spots.iter().enumerate() {
        let tip = MIN_TIP + random.next_int_bound(MAX_TIP - MIN_TIP + 1);
        pieces.push(Arc::new(TowerPiece::new(
            spot,
            toward(spot, center),
            random.next_long(),
            spire_piece::CELLS,
            tip,
            i == 0,
            false,
        )));
    }
    for &spot in &spots {
        pieces.push(Arc::new(BridgePiece::new(
            spot,
            center,
            spire_piece::CELLS,
            random.next_long(),
        )));
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::Nbt;
    use crate::world::layout::testing;

    fn spire(seed: i64) -> Start {
        let mut site = crate::world::layout::site::FlatSite::new([0, 0], seed, -150);
        (site.min_y, site.max_y) = (-256, -65);
        for cx in 0..200 {
            site.chunk = [cx, 3];
            if let Some(start) = locate(&mut site) {
                return start;
            }
        }
        panic!("no spire site found");
    }

    #[test]
    fn builds_a_whole_spire() {
        let start = spire(2);
        let rec = testing::build_all(&start);
        testing::assert_declared(&DROW_SPIRE, &rec);
        testing::assert_round_trip(&DROW_SPIRE, &start);
        assert_eq!(
            start.pieces.iter().filter(|p| p.kind() == "tower").count(),
            3
        );
        let lectern = rec
            .block_entities
            .values()
            .find(|n| n.get("id") == Some(&Nbt::str("minecraft:lectern")));
        assert!(lectern.is_some());
        assert!(rec.names().contains(super::common::LESSER_ARCANE_SEAL));
        let marker = rec
            .entities
            .iter()
            .find(|e| e.get("id") == Some(&Nbt::str("minecraft:marker")));
        assert!(marker.is_some(), "the matron's marker");
        assert!(
            rec.block_entities
                .values()
                .any(|n| n.get("id") == Some(&Nbt::str("minecraft:mob_spawner")))
        );
    }

    #[test]
    fn same_seed_same_spire_in_every_chunk() {
        let start = spire(5);
        super::super::outpost::tests::assert_chunks_match(&start);
    }
}
