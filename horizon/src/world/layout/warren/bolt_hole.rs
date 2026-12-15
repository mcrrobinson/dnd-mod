//! A kobold bolt-hole (Java `BoltHolePiece`): a one-block crawlway through the rock, its cells listed in world
//! positions; the one up to the hillside ends in a bush hiding its opening.

use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::{Piece, PieceData};

pub const KIND: &str = "kobold_warren_bolt_hole";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoltHolePiece {
    pub cells: Vec<Pos>,
    pub exit: Option<Pos>,
}

impl BoltHolePiece {
    /// The Java drew a seed for every bolt-hole but never used it; the planner still draws it.
    pub fn new(_seed: i64, cells: Vec<Pos>, exit: Option<Pos>) -> Self {
        Self { cells, exit }
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        Ok(Self {
            cells: f.get_pos_list("Cells")?,
            exit: if f.has("Exit") {
                Some(f.get_pos("Exit")?)
            } else {
                None
            },
        })
    }
}

/// `#minecraft:dirt` (where a sweet berry bush may grow).
fn dirt(name: &str) -> bool {
    matches!(
        name,
        "minecraft:dirt"
            | "minecraft:grass_block"
            | "minecraft:podzol"
            | "minecraft:coarse_dirt"
            | "minecraft:mycelium"
            | "minecraft:rooted_dirt"
            | "minecraft:moss_block"
            | "minecraft:pale_moss_block"
            | "minecraft:mud"
            | "minecraft:muddy_mangrove_roots"
            | "minecraft:farmland"
    )
}

/// `#minecraft:dead_bush_may_place_on`: sand, terracotta and dirt.
fn dead_bush_ground(name: &str) -> bool {
    dirt(name) || name.ends_with("sand") || name.ends_with("terracotta")
}

impl Piece for BoltHolePiece {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn bbox(&self) -> BBox {
        let mut all = self.cells.clone();
        all.extend(self.exit);
        let mut b = match all.first() {
            Some(&p) => BBox::new(p, p),
            None => BBox::new([0, 0, 0], [0, 0, 0]),
        };
        for p in &all {
            b.encapsulate(&BBox::new(*p, *p));
        }
        BBox::new(
            [b.min[0] - 1, b.min[1] - 1, b.min[2] - 1],
            [b.max[0] + 1, b.max[1] + 1, b.max[2] + 1],
        )
    }

    fn save(&self, out: &mut PieceData) {
        out.pos_list("Cells", &self.cells);
        if let Some(exit) = self.exit {
            out.pos("Exit", exit);
        }
    }

    fn build(&self, c: &mut dyn Canvas) {
        for &cell in &self.cells {
            if !c.contains(cell) {
                continue;
            }
            c.set(cell, AIR);
            let below = [cell[0], cell[1] - 1, cell[2]];
            if c.contains(below)
                && !self.cells.contains(&below)
                && c.probe(below).is_some_and(|p| p.soft())
            {
                c.set(below, BlockSpec::new("minecraft:stone"));
            }
        }
        if let Some(exit) = self.exit
            && c.contains(exit)
        {
            // TODO(horizon-api): `canPlaceAt` is read from the block below's name; a block below in the next
            // chunk can't be read, so no bush goes there.
            let ground = c
                .probe([exit[0], exit[1] - 1, exit[2]])
                .map(|p| p.name)
                .unwrap_or_default();
            let bush = if dirt(&ground) {
                Some("minecraft:sweet_berry_bush")
            } else if dead_bush_ground(&ground) {
                Some("minecraft:dead_bush")
            } else {
                None
            };
            if let Some(bush) = bush
                && c.probe(exit).is_some_and(|p| p.replaceable || p.air)
            {
                c.set(exit, BlockSpec::new(bush));
            }
        }
    }
}
