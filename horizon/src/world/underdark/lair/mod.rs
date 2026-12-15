//! The Underdark's monster lairs (Java `world/underdark/lair`): the Basilisk Den, the Troll Bridge and the
//! Illithid Colony. They only generate in the Underdark's generator and keep [`CLEARANCE`] chunks from the
//! settlements and the rift landings (one-sided: the settlements never check the lairs).

pub mod bridge;
pub mod colony;
pub mod den;
pub mod statues;

use crate::world::layout::builder::Frame;
use crate::world::layout::canvas::Pos;
use crate::world::layout::dir::Dir;
use crate::world::layout::site::Site;
use crate::world::layout::spread::{RandomSpread, SpreadType};
use crate::world::layout::{PieceData, Piece, Start, StructureDef};
use crate::world::underdark::BOTTOM_Y;
use std::sync::Arc;

/// Chunks kept clear of the sets in [`KEEP_CLEAR_OF`].
pub const CLEARANCE: i32 = 5;

pub const DEN_LOOT: &str = "dndclasses:chests/basilisk_den";
pub const TOLL_LOOT: &str = "dndclasses:chests/troll_toll";
pub const COLONY_LOOT: &str = "dndclasses:chests/illithid_colony";

const fn linear(spacing: i32, separation: i32, salt: i32) -> RandomSpread {
    RandomSpread {
        spacing,
        separation,
        salt,
        spread: SpreadType::Linear,
        exclusion: None,
    }
}

/// `rift_landings`, `drow_outposts`, `duergar_holds`, `drow_spires`, restated from their JSON.
const KEEP_CLEAR_OF: [RandomSpread; 4] = [
    super::rift::RIFTS,
    linear(20, 8, 731_900_537),
    linear(24, 10, 482_915_003),
    linear(48, 20, 1_482_093_611),
];

/// `Direction.Type.HORIZONTAL` order, for `Direction.Type.HORIZONTAL.random(random)`.
pub const HORIZONTAL: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];

/// The shared part of every lair's site check (Java `UnderdarkLairStructure.getStructurePosition`).
fn lair(site: &mut dyn Site, find: fn(&mut dyn Site) -> Option<Start>) -> Option<Start> {
    if site.min_y() > BOTTOM_Y + 16 {
        return None; // not the Underdark's generator
    }
    let start = find(site)?;
    let [cx, cz] = site.chunk();
    let seed = site.seed();
    // TODO(merge): world — the Java asks whether a drow outpost, duergar hold or drow spire really generates
    // nearby (`StructureProximity.nearGenerating`); until those ports land this counts every grid start. Rift
    // landings always generate in the Underdark, so that check is exact.
    if KEEP_CLEAR_OF.iter().any(|set| set.near(seed, cx, cz, CLEARANCE)) {
        return None;
    }
    Some(start)
}

/// Saved `Center`, `Front`, `Seed` of an Underdark piece.
pub(crate) fn save_oriented(out: &mut PieceData, center: Pos, front: Dir, seed: i64) {
    out.pos("Center", center).int("Front", front.horizontal()).long("Seed", seed);
}

pub(crate) fn frame(center: Pos, front: Dir) -> Frame {
    Frame::oriented(center, front)
}

fn locate_den(site: &mut dyn Site) -> Option<Start> {
    lair(site, den::locate)
}

fn locate_bridge(site: &mut dyn Site) -> Option<Start> {
    lair(site, bridge::locate)
}

fn locate_colony(site: &mut dyn Site) -> Option<Start> {
    lair(site, colony::locate)
}

pub const BASILISK_DEN: StructureDef = StructureDef {
    name: "basilisk_den",
    blocks: den::BLOCKS,
    locate: locate_den,
    load,
};

pub const TROLL_BRIDGE: StructureDef = StructureDef {
    name: "troll_bridge",
    blocks: bridge::BLOCKS,
    locate: locate_bridge,
    load,
};

pub const ILLITHID_COLONY: StructureDef = StructureDef {
    name: "illithid_colony",
    blocks: colony::BLOCKS,
    locate: locate_colony,
    load,
};

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    let center = f.get_pos("Center")?;
    let front = Dir::from_horizontal(f.get_int("Front")?);
    let seed = f.get_long("Seed")?;
    Ok(match kind {
        "basilisk_den" => Arc::new(den::DenPiece { center, front, seed }),
        "illithid_colony" => Arc::new(colony::ColonyPiece { center, front, seed }),
        "troll_bridge" => Arc::new(bridge::BridgePiece {
            center,
            front,
            seed,
            near: f.get_int("Near")?,
            far: f.get_int("Far")?,
            near_bank: f.get_int("NearBank")?,
            far_bank: f.get_int("FarBank")?,
            surface: f.get_int("Surface")?,
            nook_side: f.get_int("Nook")?,
        }),
        other => return Err(format!("unknown lair piece {other}")),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::world::layout::canvas::{BBox, Recorder};
    use crate::world::layout::{Start, testing};

    /// Builds the start chunk by chunk and checks it matches the whole build.
    pub fn assert_chunks_match(start: &Start) {
        let whole = testing::build_all(start);
        let area = start.pieces[0].bbox();
        let mut merged = std::collections::HashMap::new();
        let mut entities = 0;
        for cx in area.min[0].div_euclid(16)..=area.max[0].div_euclid(16) {
            for cz in area.min[2].div_euclid(16)..=area.max[2].div_euclid(16) {
                let chunk = BBox::new(
                    [cx * 16, whole.area.min[1], cz * 16],
                    [cx * 16 + 15, whole.area.max[1], cz * 16 + 15],
                );
                let mut rec = Recorder::new(chunk, start.pos[1]);
                start.pieces[0].build(&mut rec);
                entities += rec.entities.len();
                merged.extend(rec.blocks);
            }
        }
        assert_eq!(merged.len(), whole.blocks.len());
        assert_eq!(merged, whole.blocks);
        assert_eq!(entities, whole.entities.len());
    }
}
