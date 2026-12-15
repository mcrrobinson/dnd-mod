//! The enclave's forest-floor pieces: the Moonwell (Java `MoonwellPiece`), the archery glade (Java
//! `ArcheryGladePiece`) and the flower gardens (Java `EnclaveGardenPiece`).

use super::base::{Eb, TALAN_LOOT};
use crate::world::layout::block::{BlockSpec, lantern};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{MOONSTONE_BRICKS, POLISHED_MOONSTONE};
use crate::world::layout::place::{self, Layer};
use crate::world::layout::{Piece, PieceData};

fn bounds(o: Pos, min: [i32; 3], max: [i32; 3]) -> BBox {
    BBox::new(
        [o[0] + min[0], o[1] + min[1], o[2] + min[2]],
        [o[0] + max[0], o[1] + max[1], o[2] + max[2]],
    )
}

/// The Moonwell: a 5x5 pool two deep over a glass floor lit by sea lanterns, rimmed with moonstone and
/// amethyst, ringed with Moonpetals, with a white Sylvan Leaf banner on a post at each corner.
// TODO(port): the Moonwell's Moonwater gift (Java `enclave/Moonwell`, a glass-bottle use at night) is gameplay,
// not layout; it belongs with racial homes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moonwell {
    pub origin: Pos,
    pub seed: i64,
}

impl Moonwell {
    pub const KIND: &'static str = "elven_moonwell";
    /// Half the pool's width (5x5).
    pub const POOL: i32 = 2;
    pub const REACH: i32 = 4;
    /// Local x of the rim, east of the pool.
    pub const RIM: i32 = Self::POOL + 1;

    pub fn bounds(o: Pos) -> BBox {
        bounds(
            o,
            [-Self::REACH, -4, -Self::REACH],
            [Self::REACH, 5, Self::REACH],
        )
    }
}

impl Piece for Moonwell {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        Self::bounds(self.origin)
    }
    fn save(&self, out: &mut PieceData) {
        out.pos("O", self.origin).long("Seed", self.seed);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = Eb::new(c, self.origin, self.seed);
        let reach = Self::REACH;
        b.clear_forest(-reach, 1, -reach, reach, 12, reach);
        for x in -reach..=reach {
            for z in -reach..=reach {
                let c = x.abs().max(z.abs());
                b.air(x, 1, z, x, 5, z);
                if c <= Self::POOL {
                    // TODO(horizon-api): the Java scheduled a fluid tick for placed water; PieceContext can't.
                    b.id(x, 0, z, "minecraft:water");
                    b.id(x, -1, z, "minecraft:water");
                    b.id(x, -2, z, "minecraft:glass");
                    b.id(x, -3, z, "minecraft:sea_lantern");
                    b.anchor(x, -3, z, BlockSpec::new("minecraft:calcite"));
                } else if c == Self::POOL + 1 {
                    b.fill(x, -3, z, x, -1, z, MOONSTONE_BRICKS.base());
                    b.set(x, 0, z, POLISHED_MOONSTONE.base());
                    b.anchor(x, -3, z, BlockSpec::new("minecraft:dirt"));
                    if (x + z) % 2 == 0 {
                        b.set(
                            x,
                            1,
                            z,
                            BlockSpec::new("minecraft:amethyst_cluster").facing(Dir::Up),
                        );
                    }
                } else {
                    let top = if b.noise(x, 0, z) < 0.4 {
                        "minecraft:moss_block"
                    } else {
                        "minecraft:grass_block"
                    };
                    b.ground(x, z, BlockSpec::new(top));
                    // Moonpetals round the well (not by the corner posts or where the warden stands).
                    let post = x.abs() == reach && z.abs() == reach;
                    let warden = x == 0 && z == -reach;
                    if !post && !warden && b.noise(x, 1, z) < 0.45 {
                        b.id(x, 1, z, "dndclasses:moonpetal");
                    }
                }
            }
        }
        for c in [[1, 1], [1, -1], [-1, 1], [-1, -1]] {
            let (x, z) = (c[0] * reach, c[1] * reach);
            b.fill(x, 1, z, x, 3, z, BlockSpec::new("minecraft:birch_fence"));
            b.id(x, 4, z, "minecraft:white_banner");
            b.b.patterns(x, 4, z, &[Layer(place::racial("sylvan_leaf"), "cyan")]);
        }
        if b.b.chance(0.5) {
            b.elf(0, 1, -reach, "dndclasses:elf_warden");
        }
    }
}

/// The archery glade: three targets on hay bales, a fletching table and a barrel of arrows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcheryGlade {
    pub origin: Pos,
    pub seed: i64,
}

impl ArcheryGlade {
    pub const KIND: &'static str = "elven_archery_glade";
    pub const REACH: i32 = 4;

    pub fn bounds(o: Pos) -> BBox {
        bounds(
            o,
            [-Self::REACH, -1, -Self::REACH],
            [Self::REACH, 6, Self::REACH],
        )
    }
}

impl Piece for ArcheryGlade {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        Self::bounds(self.origin)
    }
    fn save(&self, out: &mut PieceData) {
        out.pos("O", self.origin).long("Seed", self.seed);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = Eb::new(c, self.origin, self.seed);
        let reach = Self::REACH;
        b.clear_forest(-reach, 1, -reach, reach, 12, reach);
        b.lawn(-reach, -reach, reach, reach, 5);
        for x in -reach..=reach {
            for z in -reach..=reach {
                if (x.abs() == reach || z.abs() == reach) && b.noise(x, 1, z) < 0.35 {
                    b.flower(x, 1, z);
                }
            }
        }
        // Targets on hay bales.
        for x in [-3, 0, 3] {
            b.id(x, 1, 3, "minecraft:hay_block");
            b.id(x, 2, 3, "minecraft:target");
        }
        // The shooting line.
        for x in -3..=3 {
            b.id(x, 0, -2, "minecraft:coarse_dirt");
        }
        b.id(-3, 1, -3, "minecraft:fletching_table");
        b.b.container(
            3,
            1,
            -3,
            BlockSpec::new("minecraft:barrel").facing(Dir::Up),
            TALAN_LOOT,
        );
        b.id(0, 1, -4, "minecraft:birch_fence");
        b.set(0, 2, -4, lantern(false));
        b.elf(0, 1, -1, "dndclasses:elf_fletcher");
        b.elf(2, 1, 0, "dndclasses:elf_warden");
    }
}

/// A flower garden: woodland flowers, Moonpetals, Glimmercaps, berry bushes and sometimes a beehive on a post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Garden {
    pub origin: Pos,
    pub seed: i64,
}

impl Garden {
    pub const KIND: &'static str = "elven_garden";
    pub const REACH: i32 = 3;

    pub fn bounds(o: Pos) -> BBox {
        bounds(
            o,
            [-Self::REACH, -1, -Self::REACH],
            [Self::REACH, 5, Self::REACH],
        )
    }
}

impl Piece for Garden {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        Self::bounds(self.origin)
    }
    fn save(&self, out: &mut PieceData) {
        out.pos("O", self.origin).long("Seed", self.seed);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = Eb::new(c, self.origin, self.seed);
        let reach = Self::REACH;
        b.clear_forest(-reach, 1, -reach, reach, 12, reach);
        b.lawn(-reach, -reach, reach, reach, 4);
        for x in -reach..=reach {
            for z in -reach..=reach {
                // A cross of moss paths through the beds.
                if x == 0 || z == 0 {
                    b.id(x, 0, z, "minecraft:moss_block");
                    continue;
                }
                let n = b.noise(x, 1, z);
                if n < 0.25 {
                    b.set(
                        x,
                        1,
                        z,
                        BlockSpec::new("minecraft:sweet_berry_bush").int("age", 3),
                    );
                } else if n < 0.37 {
                    b.id(x, 1, z, "dndclasses:moonpetal");
                } else if n < 0.47 {
                    b.id(x, 1, z, "dndclasses:glimmercap");
                } else if n < 0.85 {
                    b.flower(x, 1, z);
                }
            }
        }
        if b.b.chance(0.4) {
            b.id(0, 1, 0, "minecraft:birch_fence");
            b.b.beehive(0, 2, 0, Dir::South, 2);
        } else {
            b.id(0, 1, 0, "minecraft:potted_flowering_azalea_bush");
        }
        b.elf(1, 1, 0, "dndclasses:wood_elf");
    }
}
