//! A talan (Java `TalanPiece`): a 7x7 treetop platform on a giant birch with a 3x3 trunk at the bridge deck's
//! height, a Living Wood home above it, a ladder up the north face, vines down the others and a leafy canopy.

use super::base::{Eb, TALAN_LOOT};
use crate::world::layout::block::{BlockSpec, lantern, leaves};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::LIVING_WOOD;
use crate::world::layout::{Piece, PieceData};

/// Half the platform's width (7x7).
pub const EDGE: i32 = 3;
pub const REACH: i32 = 6;
/// The ground the trunk and ladder take up, which the ground pieces keep off.
pub const FOOTPRINT: i32 = 3;
const CANOPY_RADIUS: i32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Talan {
    pub origin: Pos,
    /// Local y of the platform (its floor block).
    pub platform: i32,
    pub seed: i64,
}

fn ladder() -> BlockSpec {
    BlockSpec::new("minecraft:ladder").facing(Dir::North)
}

impl Talan {
    pub const KIND: &'static str = "elven_talan";

    pub fn bounds(o: Pos, platform: i32) -> BBox {
        BBox::new(
            [o[0] - REACH, o[1] - 3, o[2] - REACH],
            [o[0] + REACH, o[1] + platform + 11, o[2] + REACH],
        )
    }

    fn platform(&self, b: &mut Eb, p: i32) {
        for x in -EDGE..=EDGE {
            for z in -EDGE..=EDGE {
                let trunk = x.abs() <= 1 && z.abs() <= 1;
                if !trunk {
                    b.air(x, p + 1, z, x, p + 3, z);
                    let floor = if x == 0 && z == -2 {
                        ladder()
                    } else {
                        BlockSpec::new("minecraft:birch_planks")
                    };
                    b.set(x, p, z, floor);
                }
                if x.abs() == EDGE || z.abs() == EDGE {
                    b.id(x, p + 1, z, "minecraft:birch_fence");
                }
            }
        }
        // Beams round the rim under the floor, and braces down to the trunk.
        for s in -EDGE..=EDGE {
            b.id(s, p - 1, -EDGE, "minecraft:stripped_birch_wood");
            b.id(s, p - 1, EDGE, "minecraft:stripped_birch_wood");
            b.id(-EDGE, p - 1, s, "minecraft:stripped_birch_wood");
            b.id(EDGE, p - 1, s, "minecraft:stripped_birch_wood");
        }
        for c in [[1, 1], [1, -1], [-1, 1], [-1, -1]] {
            b.id(c[0] * 2, p - 2, c[1] * 2, "minecraft:birch_fence");
            b.id(c[0] * 2, p - 1, c[1] * 2, "minecraft:stripped_birch_wood");
            b.set(c[0] * EDGE, p + 1, c[1] * EDGE, lantern(false));
        }
        // Keep the ladder's way up clear of the rim beam.
        b.set(0, p - 1, -2, ladder());
    }

    fn canopy(&self, b: &mut Eb, p: i32) {
        let cy = p + 7;
        let r = CANOPY_RADIUS;
        for x in -r..=r {
            for z in -r..=r {
                for y in cy - 3..=cy + 3 {
                    let dy = f64::from(y - cy) / 3.0;
                    let d = f64::from(x * x + z * z) / f64::from(r * r) + dy * dy;
                    let n = b.noise(x, y, z);
                    let trunk = x.abs() <= 1 && z.abs() <= 1 && y <= p + 7;
                    if trunk || d > 1.0 - 0.3 * f64::from(n) {
                        continue;
                    }
                    let name = if n < 0.15 {
                        "minecraft:flowering_azalea_leaves"
                    } else {
                        "minecraft:birch_leaves"
                    };
                    b.set(x, y, z, leaves(name));
                }
            }
        }
    }

    fn furnish(&self, b: &mut Eb, p: i32) {
        let y = p + 1;
        match b.b.next_int(3) {
            0 => {
                // Dwelling: a bedroll and a chest.
                let bedroll = BlockSpec::new("dndclasses:green_bedroll").facing(Dir::South);
                b.set(2, y, 1, bedroll.with("part", "foot"));
                b.set(2, y, 2, bedroll.with("part", "head"));
                b.b.container(
                    -2,
                    y,
                    2,
                    BlockSpec::new("minecraft:chest").facing(Dir::North),
                    TALAN_LOOT,
                );
            }
            1 => {
                // Scout post.
                b.id(2, y, 2, "minecraft:cartography_table");
                b.b.container(
                    -2,
                    y,
                    2,
                    BlockSpec::new("minecraft:barrel").facing(Dir::Up),
                    TALAN_LOOT,
                );
            }
            _ => {
                // Herbalist.
                b.id(2, y, 2, "minecraft:brewing_stand");
                b.id(-2, y, 2, "minecraft:potted_fern");
                b.id(2, y, -2, "minecraft:potted_blue_orchid");
                b.b.container(
                    -2,
                    y,
                    -2,
                    BlockSpec::new("minecraft:barrel").facing(Dir::Up),
                    TALAN_LOOT,
                );
            }
        }
    }
}

impl Piece for Talan {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        Self::bounds(self.origin, self.platform)
    }
    fn save(&self, out: &mut PieceData) {
        out.pos("O", self.origin)
            .int("Platform", self.platform)
            .long("Seed", self.seed);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = Eb::new(c, self.origin, self.seed);
        let p = self.platform;
        let top = p + 7;
        // Trunk, with stripped inlays on the faces.
        for y in 0..=top {
            for x in -1..=1 {
                for z in -1_i32..=1 {
                    let corner = x != 0 && z != 0;
                    let state = if y > p {
                        LIVING_WOOD.base()
                    } else if !corner && (x != 0 || z != 0) && y % 4 == 1 {
                        BlockSpec::new("minecraft:stripped_birch_wood")
                    } else {
                        BlockSpec::new("minecraft:birch_wood")
                    };
                    b.set(x, y, z, state);
                }
            }
        }
        for x in -1..=1 {
            for z in -1..=1 {
                b.anchor(x, 0, z, BlockSpec::new("minecraft:rooted_dirt"));
            }
        }
        // Small roots on the east, south and west (the ladder's on the north).
        for d in [Dir::East, Dir::South, Dir::West] {
            let (x, z) = (d.dx() * 2, d.dz() * 2);
            b.id(x, 0, z, "minecraft:birch_wood");
            b.id(x, 1, z, "minecraft:birch_wood");
            b.anchor(x, 0, z, BlockSpec::new("minecraft:rooted_dirt"));
        }
        // Ladder up the north face, through a hole in the floor.
        for y in 1..=p {
            b.set(0, y, -2, ladder());
        }
        b.anchor(0, 1, -2, BlockSpec::new("minecraft:dirt"));
        // Vines down the other faces: the vine block sits outside the trunk, attached back towards it.
        for d in [Dir::East, Dir::South, Dir::West] {
            let length = 3 + b.b.next_int(6);
            let mut y = p - 1;
            while y >= p - length && y > 2 {
                let vine = BlockSpec::new("minecraft:vine").flag(d.opposite().name(), true);
                let vx = d.dx() * 2 + if d.axis() == Axis::Z { 1 } else { 0 };
                let vz = d.dz() * 2 + if d.axis() == Axis::X { 1 } else { 0 };
                b.set(vx, y, vz, vine);
                y -= 1;
            }
        }
        self.platform(&mut b, p);
        self.canopy(&mut b, p);
        self.furnish(&mut b, p);
        let first = if b.b.chance(0.6) {
            "dndclasses:elf_warden"
        } else {
            "dndclasses:wood_elf"
        };
        b.elf(-2, p + 1, 0, first);
        if b.b.chance(0.25) {
            b.elf(0, p + 1, 2, "dndclasses:wood_elf");
        }
    }
}
