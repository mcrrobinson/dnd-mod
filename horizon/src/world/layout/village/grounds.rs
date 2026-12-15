//! Covers the whole village and makes the grounds safe before anything else is built (Java
//! `VillageGroundsPiece`): surface lava lakes, which generate before structures, become ponds.

use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{BBox, Canvas};
use crate::world::layout::{Adapt, Piece, PieceData};

pub const BLOCKS: &[&str] = &["minecraft:water"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroundsPiece {
    pub bbox: BBox,
}

impl GroundsPiece {
    pub fn new(min_x: i32, min_z: i32, max_x: i32, max_z: i32, y: i32) -> Self {
        // Sits well under the ground, out of reach of terrain adaptation.
        Self {
            bbox: BBox::new([min_x, y - 40, min_z], [max_x, y - 38, max_z]),
        }
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        Ok(Self {
            bbox: BBox::new(f.get_pos("Min")?, f.get_pos("Max")?),
        })
    }
}

impl Piece for GroundsPiece {
    fn kind(&self) -> &'static str {
        "hobbit_village_grounds"
    }

    fn bbox(&self) -> BBox {
        self.bbox
    }

    fn terrain(&self) -> Option<(BBox, Adapt, i32)> {
        Some((self.bbox, Adapt::None, 0))
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Min", self.bbox.min).pos("Max", self.bbox.max);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let chunk = c.chunk_box();
        let bottom = c.min_y();
        for x in self.bbox.min[0].max(chunk.min[0])..=self.bbox.max[0].min(chunk.max[0]) {
            for z in self.bbox.min[2].max(chunk.min[2])..=self.bbox.max[2].min(chunk.max[2]) {
                let Some(top) = c.surface_no_leaves(x, z) else {
                    continue;
                };
                let mut pos = [x, top - 1, z];
                while pos[1] > bottom && c.probe(pos).is_some_and(|p| p.name == "minecraft:lava") {
                    c.set(pos, BlockSpec::new("minecraft:water"));
                    pos[1] -= 1;
                }
            }
        }
    }
}
