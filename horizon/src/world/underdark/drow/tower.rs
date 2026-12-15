//! A hollow stalagmite tower (Java `DrowTowerPiece`), used by the outposts and round the Spire: a Drowstone shell
//! in rough rock, a stair winding up its inside wall through web floors to a parapeted platform with a dripstone
//! spike, slits on every level, a curtained door facing the shrine, a chest, and its guards.

use super::common::{BARREL_UP, Oriented, from_vector};
use super::{
    DROW_MAGE, DROW_WARRIOR, FAERIE_LANTERN, SPIDERSILK_CARPET, SPIDERSILK_CURTAIN, TOWER_LOOT,
    WEB_BRIDGE,
};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::DROWSTONE_BRICKS;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::{UnderdarkBuilder, noise, rock};

/// The 16 cells round the hollow the stair climbs, in order.
pub const RING: [[i32; 2]; 16] = [
    [0, 2],
    [1, 2],
    [2, 2],
    [2, 1],
    [2, 0],
    [2, -1],
    [2, -2],
    [1, -2],
    [0, -2],
    [-1, -2],
    [-2, -2],
    [-2, -1],
    [-2, 0],
    [-2, 1],
    [-2, 2],
    [-1, 2],
];
/// The rough outside's radius at the foot.
pub const BASE_RADIUS: f64 = 5.3;
pub const HALF: i32 = 6;
/// The path to the door ends this far out.
pub const DOOR_OUT: i32 = 7;
pub const MAX_PLATFORM: i32 = 14;
pub const WEB_CHANCE: f32 = 0.2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TowerPiece {
    pub base: Oriented,
    /// The platform's floor, this far up.
    pub platform: i32,
    /// The spike's tip.
    pub tip: i32,
    pub lookout: bool,
    pub mage: bool,
}

impl TowerPiece {
    pub fn new(
        center: Pos,
        door: Dir,
        seed: i64,
        platform: i32,
        tip: i32,
        lookout: bool,
        mage: bool,
    ) -> Self {
        assert!(
            platform <= MAX_PLATFORM,
            "A drow tower's platform can be at most {MAX_PLATFORM} up: {platform}"
        );
        Self {
            base: Oriented::new(center, door, seed),
            platform,
            tip,
            lookout,
            mage,
        }
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        Ok(Self {
            base: Oriented::load(f)?,
            platform: f.get_int("Platform")?,
            tip: f.get_int("Tip")?,
            lookout: f.get_bool("Lookout"),
            mage: f.get_bool("Mage"),
        })
    }

    fn outer(&self, y: i32) -> f64 {
        BASE_RADIUS - f64::from(y.max(0)) / f64::from(self.platform)
    }

    /// The ring cells free of the stair on floor `f`, from the last ring cell back.
    fn free_cells(&self, f: i32) -> Vec<[i32; 2]> {
        let mut free = Vec::new();
        for j in (0..RING.len() as i32).rev() {
            let k = j - 1;
            let has_step = j >= 1 && k <= self.platform;
            if !has_step || k <= f - 3 {
                free.push(RING[j as usize]);
            }
        }
        free
    }
}

/// The floors inside a tower whose platform is `platform` up.
pub fn floors(platform: i32) -> Vec<i32> {
    if platform >= 12 {
        vec![4, 8]
    } else if platform >= 10 {
        vec![5]
    } else {
        Vec::new()
    }
}

/// The cell of step `k` (on block `k`).
pub fn step_cell(k: i32) -> [i32; 2] {
    RING[((k + 1) as usize) % RING.len()]
}

/// The way a step climbs: from ring cell `k` to its own cell.
pub fn climb(k: i32) -> Dir {
    let cell = step_cell(k);
    let from = RING[(k as usize) % RING.len()];
    from_vector(cell[0] - from[0], cell[1] - from[1]).unwrap_or(Dir::East)
}

fn inward(cell: [i32; 2]) -> Dir {
    if cell[0].abs() == 2 {
        return if cell[0] > 0 { Dir::West } else { Dir::East };
    }
    if cell[1] > 0 { Dir::North } else { Dir::South }
}

impl Piece for TowerPiece {
    fn kind(&self) -> &'static str {
        "tower"
    }

    fn bbox(&self) -> BBox {
        self.base.bbox(
            -HALF,
            -8,
            -HALF,
            HALF,
            self.tip.max(self.platform + 4),
            HALF,
        )
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
        out.int("Platform", self.platform)
            .int("Tip", self.tip)
            .int("Lookout", i32::from(self.lookout))
            .int("Mage", i32::from(self.mage));
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let seed = self.base.seed;
        let top = self.platform;
        let bricks = DROWSTONE_BRICKS.base();
        // The shell: Drowstone inside, rough rock outside, the hollow cleared.
        for y in -1..=top {
            let rr = self.outer(y);
            for a in -HALF..=HALF {
                for c in -HALF..=HALF {
                    let cheb = a.abs().max(c.abs());
                    let d = f64::from(a * a + c * c).sqrt();
                    if cheb <= 2 {
                        b.set(a, y, c, if y == -1 || y == top { bricks } else { AIR });
                    } else if cheb == 3 {
                        b.set(a, y, c, bricks);
                    } else if d <= rr + f64::from(noise(seed, a, y, c)) * 0.9 - 0.2 {
                        let r = rock(&mut b);
                        b.set(a, y, c, r);
                    }
                }
            }
        }
        // Foundations: rock under the shell down to the cave floor.
        for a in -HALF..=HALF {
            for c in -HALF..=HALF {
                if f64::from(a * a + c * c).sqrt() <= BASE_RADIUS + 0.4 {
                    b.prop_up(
                        a,
                        -1,
                        c,
                        BlockSpec::new("minecraft:cobbled_deepslate"),
                        7,
                        false,
                    );
                }
            }
        }
        // The door: through the wall and the rock, a curtain hung in it.
        for c in 3..=HALF {
            b.clear(0, 0, c);
            b.clear(0, 1, c);
        }
        b.set(0, 0, 3, BlockSpec::new(SPIDERSILK_CURTAIN));
        b.set(0, 1, 3, BlockSpec::new(SPIDERSILK_CURTAIN));
        let floors = floors(top);
        // The floors and the platform, whole for now.
        for &f in &floors {
            for a in -2..=2 {
                for c in -2..=2 {
                    b.set(a, f, c, BlockSpec::new(WEB_BRIDGE));
                }
            }
        }
        // The stair, each step on a block of its own.
        for k in 0..=top {
            let cell = step_cell(k);
            b.set(
                cell[0],
                k,
                cell[1],
                DROWSTONE_BRICKS.stairs(climb(k), false),
            );
            if k >= 1 {
                b.set(cell[0], k - 1, cell[1], bricks);
            }
        }
        // Holes over the stair where it climbs through each floor and the platform.
        let mut levels = floors.clone();
        levels.push(top);
        for &f in &levels {
            for k in f - 2..=f - 1 {
                if k >= 0 {
                    let cell = step_cell(k);
                    b.clear(cell[0], f, cell[1]);
                }
            }
        }
        // Slits on every level, out of the back and both sides.
        let mut bases = vec![-1];
        bases.extend_from_slice(&levels[..levels.len() - 1]);
        for &base in &bases {
            for [oa, oc] in [[0, -1], [1, 0], [-1, 0]] {
                for k in 3..=HALF {
                    b.clear(oa * k, base + 2, oc * k);
                    b.clear(oa * k, base + 3, oc * k);
                }
            }
        }
        // A lantern under every floor and under the platform.
        for &f in &levels {
            b.hanging_lantern(0, f - 1, 0, 1, FAERIE_LANTERN);
        }
        // Cobwebs across a flight now and then.
        for &base in &bases {
            if b.chance(WEB_CHANCE) {
                let mut k = base + 3;
                while k <= base + 4 && k <= top {
                    let cell = step_cell(k);
                    b.set(cell[0], k + 1, cell[1], BlockSpec::new("minecraft:cobweb"));
                    k += 1;
                }
            }
        }
        // Furnishings on the floors' free ring cells: mats and barrels, and the chest on the top floor.
        for (i, &f) in floors.iter().enumerate() {
            let free = self.free_cells(f);
            let top_floor = i == floors.len() - 1;
            for (n, &cell) in free.iter().enumerate() {
                let into = inward(cell);
                if n == 0 && top_floor {
                    b.chest(cell[0], f + 1, cell[1], into, TOWER_LOOT);
                } else if n < 3 {
                    b.set(cell[0], f + 1, cell[1], BlockSpec::new(SPIDERSILK_CARPET));
                } else if n == 3 {
                    b.set(cell[0], f + 1, cell[1], BARREL_UP);
                }
            }
        }
        if floors.is_empty() {
            b.chest(-1, 0, 2, Dir::North, TOWER_LOOT);
        }
        // The platform: the parapet, the spike and air over it.
        for a in -3i32..=3 {
            for c in -3i32..=3 {
                let cheb = a.abs().max(c.abs());
                if cheb == 3 {
                    b.set(a, top + 1, c, DROWSTONE_BRICKS.wall());
                    b.clear_column(a, c, top + 2, top + 3);
                } else if a != 0 || c != 0 {
                    b.clear_column(a, c, top + 1, top + 3);
                }
            }
        }
        for y in top + 1..self.tip {
            b.set(0, y, 0, BlockSpec::new("minecraft:dripstone_block"));
        }
        b.set(
            0,
            self.tip,
            0,
            BlockSpec::new("minecraft:pointed_dripstone")
                .with("vertical_direction", "up")
                .with("thickness", "tip"),
        );
        b.standing_lantern(0, top + 1, -1, FAERIE_LANTERN);
        // Folk.
        b.resident(0, 0, 0, DROW_WARRIOR, 6, &mut |_| {});
        if self.mage {
            let y = floors.first().map_or(0, |f| f + 1);
            b.resident(1, y, 0, DROW_MAGE, 4, &mut |_| {});
        }
        if self.lookout {
            b.standing_lantern(3, top + 2, 3, FAERIE_LANTERN);
            b.resident(1, top + 1, -1, DROW_WARRIOR, 2, &mut |_| {});
        }
    }
}
