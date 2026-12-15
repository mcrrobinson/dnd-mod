//! A stretch of winding dirt lane (Java `PathPiece`), laid on whatever the ground is at each column (bridged
//! with planks over water), with the odd lamp post beside it.

use crate::world::layout::block::{AIR, BlockSpec, lantern};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::random::JavaRandom;
use crate::world::layout::{Adapt, Piece, PieceData};

/// `#minecraft:dirt` (26.3).
const DIRT: &[&str] = &[
    "minecraft:dirt",
    "minecraft:grass_block",
    "minecraft:podzol",
    "minecraft:coarse_dirt",
    "minecraft:mycelium",
    "minecraft:rooted_dirt",
    "minecraft:moss_block",
    "minecraft:pale_moss_block",
    "minecraft:mud",
    "minecraft:muddy_mangrove_roots",
];
/// `#minecraft:flowers` (26.3, the ground ones).
const FLOWERS: &[&str] = &[
    "minecraft:dandelion",
    "minecraft:open_eyeblossom",
    "minecraft:closed_eyeblossom",
    "minecraft:poppy",
    "minecraft:blue_orchid",
    "minecraft:allium",
    "minecraft:azure_bluet",
    "minecraft:red_tulip",
    "minecraft:orange_tulip",
    "minecraft:white_tulip",
    "minecraft:pink_tulip",
    "minecraft:oxeye_daisy",
    "minecraft:cornflower",
    "minecraft:lily_of_the_valley",
    "minecraft:wither_rose",
    "minecraft:torchflower",
    "minecraft:sunflower",
    "minecraft:lilac",
    "minecraft:rose_bush",
    "minecraft:peony",
    "minecraft:pitcher_plant",
    "minecraft:pink_petals",
    "minecraft:wildflowers",
    "minecraft:flowering_azalea_leaves",
    "minecraft:flowering_azalea",
    "minecraft:mangrove_propagule",
    "minecraft:cherry_leaves",
    "minecraft:chorus_flower",
    "minecraft:spore_blossom",
    "minecraft:cactus_flower",
];
/// Two-block plants whose upper half goes with the lower.
const TALL: &[&str] = &[
    "minecraft:tall_grass",
    "minecraft:large_fern",
    "minecraft:sunflower",
    "minecraft:lilac",
    "minecraft:rose_bush",
    "minecraft:peony",
    "minecraft:pitcher_plant",
    "minecraft:tall_dry_grass",
];

pub const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:spruce_planks",
    "minecraft:dirt_path",
    "minecraft:coarse_dirt",
    "minecraft:oak_fence",
    "minecraft:lantern",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPiece {
    /// x, z pairs.
    pub cells: Vec<i32>,
    pub lamps: Vec<i32>,
    pub bbox: BBox,
    pub seed: i64,
}

impl PathPiece {
    pub fn new(cells: Vec<i32>, lamps: Vec<i32>, y: i32, seed: i64) -> Self {
        let bbox = bounds(&cells, &lamps, y);
        Self {
            cells,
            lamps,
            bbox,
            seed,
        }
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        let cells = f.get_ints("Cells")?;
        let lamps = f.get_ints("Lamps")?;
        let y = f.get_int("Y")?;
        Ok(Self::new(cells, lamps, y, f.get_long("Seed")?))
    }
}

/// Lanes follow the lie of the land: the box sits well under the ground, out of reach of terrain adaptation.
/// Only its x/z extent matters, for which chunks the lane is laid in.
fn bounds(cells: &[i32], lamps: &[i32], y: i32) -> BBox {
    let (mut min_x, mut min_z, mut max_x, mut max_z) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for list in [cells, lamps] {
        for pair in list.chunks(2) {
            min_x = min_x.min(pair[0]);
            max_x = max_x.max(pair[0]);
            min_z = min_z.min(pair[1]);
            max_z = max_z.max(pair[1]);
        }
    }
    BBox::new([min_x, y - 40, min_z], [max_x, y - 38, max_z])
}

fn in_column(c: &dyn Canvas, x: i32, z: i32) -> bool {
    let b = c.chunk_box();
    x >= b.min[0] && x <= b.max[0] && z >= b.min[2] && z <= b.max[2]
}

fn ground_at(c: &mut dyn Canvas, x: i32, z: i32) -> Option<Pos> {
    c.surface_no_leaves(x, z).map(|top| [x, top - 1, z])
}

impl Piece for PathPiece {
    fn kind(&self) -> &'static str {
        "hobbit_path"
    }

    fn bbox(&self) -> BBox {
        self.bbox
    }

    fn terrain(&self) -> Option<(BBox, Adapt, i32)> {
        Some((self.bbox, Adapt::None, 0))
    }

    fn save(&self, out: &mut PieceData) {
        out.ints("Cells", &self.cells)
            .ints("Lamps", &self.lamps)
            .int("Y", self.bbox.min[1] + 40)
            .long("Seed", self.seed);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut rand = JavaRandom::new(self.seed);
        for pair in self.cells.chunks(2) {
            let roll = rand.next_float();
            let (x, z) = (pair[0], pair[1]);
            if !in_column(c, x, z) {
                continue;
            }
            let Some(ground) = ground_at(c, x, z) else {
                continue;
            };
            let Some(state) = c.probe(ground) else {
                continue;
            };
            if state.fluid && state.name != "minecraft:lava" {
                c.set(ground, BlockSpec::new("minecraft:spruce_planks"));
            } else if DIRT.contains(&state.name.as_str())
                || state.name == "minecraft:sand"
                || state.name == "minecraft:gravel"
            {
                let path = if roll < 0.85 {
                    "minecraft:dirt_path"
                } else {
                    "minecraft:coarse_dirt"
                };
                c.set(ground, BlockSpec::new(path));
                clear_plant(c, [x, ground[1] + 1, z]);
            }
        }
        for pair in self.lamps.chunks(2) {
            let (x, z) = (pair[0], pair[1]);
            if !in_column(c, x, z) {
                continue;
            }
            let Some(ground) = ground_at(c, x, z) else {
                continue;
            };
            if c.probe(ground)
                .is_some_and(|p| DIRT.contains(&p.name.as_str()))
            {
                let above = [x, ground[1] + 1, z];
                clear_plant(c, above);
                c.set(above, BlockSpec::new("minecraft:oak_fence"));
                c.set([x, ground[1] + 2, z], lantern(false));
            }
        }
    }
}

fn clear_plant(c: &mut dyn Canvas, pos: Pos) {
    let Some(plant) = c.probe(pos) else { return };
    if plant.air || !(plant.replaceable || FLOWERS.contains(&plant.name.as_str())) {
        return;
    }
    c.set(pos, AIR);
    if TALL.contains(&plant.name.as_str()) {
        c.set([pos[0], pos[1] + 1, pos[2]], AIR);
    }
}
