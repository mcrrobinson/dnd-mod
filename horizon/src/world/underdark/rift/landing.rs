//! A Rift Landing in the Underdark (Java `RiftLandingStructure` / `RiftLandingPiece`): where a rift's veil drops
//! you, straight below it. The floor is the first open cavern floor down the centre column from y
//! [`SCAN_TOP`] to [`SCAN_BOTTOM`], or y [`CARVE_Y`] carved out of the rock. A dome of radius [`RADIUS`] and height
//! [`HEIGHT`] is cleared over it, paved with deepslate tiles and Faerzress Stone, a three-block Rift Anchor at its
//! centre, four Nightlight Caps on zurkhwood stems lighting it, and a chest of supplies.

use super::{cell, noise, pos_add};
use crate::world::layout::block::{AIR, BlockSpec, pillar};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::place;
use crate::world::layout::site::{Cell, Site};
use crate::world::layout::{Piece, PieceData, Start};
use std::sync::Arc;

pub const SCAN_TOP: i32 = -80;
pub const SCAN_BOTTOM: i32 = -200;
pub const CARVE_Y: i32 = -150;
/// Air over a floor that makes it a cavern floor and not a crawlway.
const HEADROOM: i32 = 3;
pub const LOOT: &str = "dndclasses:chests/rift_landing";
pub const RADIUS: i32 = 7;
pub const HEIGHT: i32 = 6;

pub(super) const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:deepslate",
    "minecraft:deepslate_tiles",
    "minecraft:cracked_deepslate_tiles",
    "minecraft:polished_deepslate",
    "minecraft:chest",
    "minecraft:lantern",
    "dndclasses:faerzress_stone",
    "dndclasses:rift_anchor",
    "dndclasses:zurkhwood_stem",
    "dndclasses:nightlight_cap",
];

pub(super) fn locate(site: &mut dyn Site) -> Option<Start> {
    let [x, z] = site.center();
    let min_y = site.min_y();
    if min_y > SCAN_BOTTOM {
        return None; // not the Underdark's generator
    }
    let column = site.column(x, z);
    let mut floor = CARVE_Y;
    let mut found = false;
    for y in (SCAN_BOTTOM..=SCAN_TOP).rev() {
        let open = (y + 1..y + 1 + HEADROOM).all(|a| cell(&column, min_y, a) == Cell::Air);
        if cell(&column, min_y, y) == Cell::Solid && open {
            floor = y;
            found = true;
            break;
        }
    }
    let center = [x, floor, z];
    let seed = site.next_long();
    Some(Start {
        pos: [x, floor + 1, z],
        pieces: vec![Arc::new(LandingPiece {
            center,
            carved: !found,
            seed,
        })],
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandingPiece {
    /// The floor's centre (the paving under the anchor).
    pub center: Pos,
    /// No cavern floor was found and the landing was carved out of the rock.
    pub carved: bool,
    pub seed: i64,
}

impl LandingPiece {
    /// The bottom block of the Rift Anchor column.
    pub fn anchor(&self) -> Pos {
        pos_add(self.center, [0, 1, 0])
    }

    /// Where someone falling through the veil arrives: on the anchor's east side.
    pub fn arrival(&self) -> Pos {
        pos_add(self.center, [1, 1, 0])
    }
}

/// Deepslate tiles round the anchor, a ring and four spokes of Faerzress Stone.
fn paving(dx: i32, dz: i32, n: f32) -> BlockSpec {
    let r = f64::from(dx * dx + dz * dz).sqrt();
    if r < 1.5 || (r > 3.5 && r < 4.5) || ((dx == 0 || dz == 0) && r > 5.5) {
        return BlockSpec::new("dndclasses:faerzress_stone");
    }
    BlockSpec::new(if n < 0.6 {
        "minecraft:deepslate_tiles"
    } else if n < 0.85 {
        "minecraft:cracked_deepslate_tiles"
    } else {
        "minecraft:polished_deepslate"
    })
}

impl Piece for LandingPiece {
    fn kind(&self) -> &'static str {
        "rift_landing"
    }

    fn bbox(&self) -> BBox {
        let [x, y, z] = self.center;
        BBox::new(
            [x - RADIUS - 2, y - 3, z - RADIUS - 2],
            [x + RADIUS + 2, y + HEIGHT + 2, z + RADIUS + 2],
        )
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center).long("Seed", self.seed);
        if self.carved {
            out.int("Carved", 1);
        }
    }

    fn build(&self, c: &mut dyn Canvas) {
        let bbox = self.bbox();
        let chunk = c.chunk_box();
        let [cx, y0, cz] = self.center;
        for x in bbox.min[0].max(chunk.min[0])..=bbox.max[0].min(chunk.max[0]) {
            for z in bbox.min[2].max(chunk.min[2])..=bbox.max[2].min(chunk.max[2]) {
                let (dx, dz) = (x - cx, z - cz);
                let flat = f64::from(dx * dx + dz * dz) / f64::from(RADIUS * RADIUS);
                for y in bbox.min[1]..=bbox.max[1] {
                    let dy = y - y0;
                    let pos = [x, y, z];
                    let old = c.probe(pos);
                    let wet = old.as_ref().is_some_and(|p| p.fluid);
                    if dy >= 1 {
                        let e = flat + f64::from(dy * dy) / f64::from(HEIGHT * HEIGHT);
                        if e < 1.0 {
                            c.set(pos, AIR);
                        } else if e < 1.6 && wet {
                            c.set(pos, BlockSpec::new("minecraft:deepslate"));
                        }
                    } else if dy == 0 && flat <= 1.0 {
                        c.set(pos, paving(dx, dz, noise(self.seed, x, y, z)));
                    } else if flat <= 1.4
                        && old
                            .as_ref()
                            .is_some_and(|p| p.fluid || p.air || p.replaceable)
                    {
                        c.set(pos, BlockSpec::new("minecraft:deepslate"));
                    }
                }
            }
        }

        // The anchor.
        for i in 1..=3 {
            c.set(
                pos_add(self.center, [0, i, 0]),
                BlockSpec::new("dndclasses:rift_anchor").flag("top", i == 3),
            );
        }
        // Four Nightlights on zurkhwood stems, on the diagonals.
        for [ox, oz] in [[-3, -3], [3, -3], [3, 3], [-3, 3]] {
            let foot = pos_add(self.center, [ox, 1, oz]);
            for i in 0..3 {
                c.set(
                    pos_add(foot, [0, i, 0]),
                    pillar("dndclasses:zurkhwood_stem", Axis::Y),
                );
            }
            let cap = pos_add(foot, [0, 3, 0]);
            let nightlight = BlockSpec::new("dndclasses:nightlight_cap");
            c.set(cap, nightlight);
            c.set(pos_add(cap, [ox.signum(), 0, 0]), nightlight);
            c.set(pos_add(cap, [0, 0, oz.signum()]), nightlight);
        }
        // Supplies left by those who came before, west of the anchor, facing it.
        let chest = pos_add(self.center, [-3, 1, 0]);
        place::container(
            c,
            chest,
            BlockSpec::new("minecraft:chest").facing(Dir::East),
            LOOT,
            self.seed,
        );
        c.set(
            pos_add(self.center, [-3, 1, 1]),
            BlockSpec::new("minecraft:lantern").flag("hanging", false),
        );
    }
}
