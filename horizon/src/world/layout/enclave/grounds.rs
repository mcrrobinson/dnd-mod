//! The grounds (Java `EnclaveGroundsPiece`): cover the whole enclave, turn surface lava into water before
//! anything else is built, and stand a Sylvan Glyph Stone in the middle of each side where Sylvan Law begins.
//! The box sits deep underground so it doesn't count as "in a building" for spawning.

use super::base::is_log;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{BBox, Canvas, Probe};
use crate::world::layout::{Piece, PieceData};

/// How far in from the grounds' edge the glyph stones stand.
pub const GLYPH_INSET: i32 = 2;
/// How far along the side a glyph stone may move to find firm ground.
const GLYPH_SEARCH: i32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grounds {
    pub bbox: BBox,
}

impl Grounds {
    pub const KIND: &'static str = "elven_enclave_grounds";

    pub fn new(min_x: i32, min_z: i32, max_x: i32, max_z: i32, y: i32) -> Self {
        Self {
            bbox: BBox::new([min_x, y - 40, min_z], [max_x, y - 38, max_z]),
        }
    }

    /// Where the glyph stones go, before looking for ground: the middle of each side, inset.
    pub fn glyph_spots(&self) -> [[i32; 4]; 4] {
        let b = self.bbox;
        let mid_x = (b.min[0] + b.max[0]) / 2;
        let mid_z = (b.min[2] + b.max[2]) / 2;
        [
            [mid_x, b.min[2] + GLYPH_INSET, 1, 0],
            [mid_x, b.max[2] - GLYPH_INSET, 1, 0],
            [b.min[0] + GLYPH_INSET, mid_z, 0, 1],
            [b.max[0] - GLYPH_INSET, mid_z, 0, 1],
        ]
    }

    /// Each glyph stone stands on the first firm, open spot along its side, middle first then up to
    /// [`GLYPH_SEARCH`] either way. The search runs only in the chunk the middle is in, so every chunk agrees.
    fn glyph_stones(&self, c: &mut dyn Canvas) {
        let lower = BlockSpec::new("dndclasses:sylvan_glyph_stone").with("half", "lower");
        let upper = lower.with("half", "upper");
        let cb = c.chunk_box();
        for spot in self.glyph_spots() {
            if !cb.contains([spot[0], cb.min[1] + 1, spot[1]]) {
                continue;
            }
            for k in 0..=2 * GLYPH_SEARCH {
                let off = (if k % 2 == 0 { 1 } else { -1 }) * ((k + 1) / 2);
                let x = spot[0] + spot[2] * off;
                let z = spot[1] + spot[3] * off;
                let Some(y) = c.surface_no_leaves(x, z) else {
                    continue;
                };
                let foot = [x, y, z];
                if !c.contains(foot) || !c.probe([x, y - 1, z]).is_some_and(|p| is_firm(&p)) {
                    continue;
                }
                let open = |p: Option<Probe>| p.is_some_and(|p| p.soft());
                if !open(c.probe(foot)) || !open(c.probe([x, y + 1, z])) {
                    continue;
                }
                c.set(foot, lower);
                c.set([x, y + 1, z], upper);
                break;
            }
        }
    }
}

/// Solid ground that isn't a tree or water: dirt, grass, moss, stone...
fn is_firm(p: &Probe) -> bool {
    !p.fluid && !is_log(&p.name) && !p.leaves && p.solid
}

impl Piece for Grounds {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        self.bbox
    }
    fn save(&self, out: &mut PieceData) {
        out.pos("Min", self.bbox.min).pos("Max", self.bbox.max);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let cb = c.chunk_box();
        let bottom = c.min_y();
        for x in self.bbox.min[0].max(cb.min[0])..=self.bbox.max[0].min(cb.max[0]) {
            for z in self.bbox.min[2].max(cb.min[2])..=self.bbox.max[2].min(cb.max[2]) {
                let Some(top) = c.surface_no_leaves(x, z) else {
                    continue;
                };
                let mut y = top - 1;
                while y > bottom
                    && c.probe([x, y, z])
                        .is_some_and(|p| p.name == "minecraft:lava")
                {
                    c.set([x, y, z], BlockSpec::new("minecraft:water"));
                    y -= 1;
                }
            }
        }
        self.glyph_stones(c);
    }
}
