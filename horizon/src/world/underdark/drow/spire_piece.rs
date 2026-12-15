//! The Drow Spire itself (Java `DrowSpirePiece`): a great hollow stalagmite, swelling from its foot to a wide
//! crown and tapering to a point, with a curtained door, a stair winding up its inside wall through the hall,
//! the cells (three curtained rooms, one per bridge), the library (shelves, the lectern with *Letters to the
//! Mother*), the Sanctum (a webbed floor, the throne under arching spider legs, the Matron Mother) and the loft
//! over it, reached by a side stair through a Lesser Arcane Seal.

use super::common::{BARREL_UP, LESSER_ARCANE_SEAL, Oriented, round};
use super::tower::{climb, step_cell};
use super::{
    CELLS_LOOT, DROW_ELITE, DROW_MAGE, DROW_PRIESTESS, DROW_WARRIOR, FAERIE_LANTERN, LOFT_LOOT,
    SPIDER_SIGIL_STONE, SPIDERSILK_BLOCK, SPIDERSILK_CARPET, SPIDERSILK_CURTAIN,
};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::builder::{Builder, item_stack};
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{DROWSTONE_BRICKS, POLISHED_FAERZRESS};
use crate::world::layout::obstacles::Tier;
use crate::world::layout::place;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::{UnderdarkBuilder, noise, rock};

/// The floors: the cells', the library's, the Sanctum's, the loft's; the loft's ceiling; the tip.
pub const CELLS: i32 = 12;
pub const LIBRARY: i32 = 19;
pub const SANCTUM: i32 = 26;
pub const LOFT: i32 = 34;
pub const LOFT_TOP: i32 = 40;
pub const TOP: i32 = 48;
pub const MAX_RADIUS: f64 = 9.5;
pub const WALL: f64 = 1.6;
/// The path to the door starts this far out.
pub const DOOR_OUT: i32 = 11;
pub const HALF: i32 = 12;
pub const LOFT_STAIR_B: i32 = 6;
pub const LOFT_STAIR_A: i32 = 4;
pub const LOFT_STEPS: i32 = 8;
/// Mixed into the piece's seed for the loft seal's obstacle group.
const SEAL_SALT: i64 = 0x5EA1_5EA1;
/// The lectern's book, and the custom data that marks it.
pub const LETTERS_TAG: &str = "dndclasses_letters_to_the_mother";
/// Scoreboard tags of a boss waiting to be raised (Java `StructureBosses.PENDING`, `MATRON`).
pub const PENDING_BOSS: &str = "dndclasses.pending_boss";
pub const PENDING_MATRON: &str = "dndclasses.pending_boss.matron";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpirePiece {
    pub base: Oriented,
}

/// The rough outside's radius at height `y`.
pub fn outer(y: i32) -> f64 {
    let yf = f64::from(y);
    if y <= 10 {
        return 8.0 - 1.2 * f64::from(y.max(0)) / 10.0;
    }
    if y <= SANCTUM {
        return 6.8 + 2.7 * (yf - 10.0) / 16.0;
    }
    if y <= 35 {
        return MAX_RADIUS;
    }
    2.5_f64.max(MAX_RADIUS - 7.0 * (yf - 35.0) / 9.0)
}

/// The hollow's radius at height `y`.
pub fn inner(y: i32) -> f64 {
    outer(y) - WALL
}

fn room_level(y: i32) -> bool {
    (0..LOFT_TOP).contains(&y) && y != CELLS && y != LIBRARY && y != SANCTUM && y != LOFT
}

fn floor_at(y: i32) -> BlockSpec {
    if y == LIBRARY || y == SANCTUM {
        POLISHED_FAERZRESS.base()
    } else {
        DROWSTONE_BRICKS.base()
    }
}

fn polar(degrees: f64, r: f64) -> [i32; 2] {
    let angle = degrees.to_radians();
    [round(angle.sin() * r), round(angle.cos() * r)]
}

fn on_loft_stair(a: i32, c: i32) -> bool {
    c == LOFT_STAIR_B && (LOFT_STAIR_A - LOFT_STEPS..=LOFT_STAIR_A + 1).contains(&a)
}

/// *Letters to the Mother*, the book on the library's lectern (Java `lettersToTheMother`).
pub fn letters_to_the_mother() -> Nbt {
    let pages = (1..=4)
        .map(|i| {
            Nbt::compound().with(
                "raw",
                Nbt::compound().with(
                    "translate",
                    Nbt::str(&format!("book.dndclasses.letters_to_the_mother.page{i}")),
                ),
            )
        })
        .collect();
    item_stack("minecraft:written_book", 1).with(
        "components",
        Nbt::compound()
            .with(
                "minecraft:written_book_content",
                Nbt::compound()
                    .with(
                        "title",
                        Nbt::compound().with("raw", Nbt::str("Letters to the Mother")),
                    )
                    .with("author", Nbt::str("Your Faithful Eyes Above"))
                    .with("resolved", Nbt::Byte(0))
                    .with("pages", Nbt::List(pages)),
            )
            .with(
                "minecraft:custom_data",
                Nbt::compound().with(LETTERS_TAG, Nbt::Byte(1)),
            ),
    )
}

impl SpirePiece {
    pub fn new(center: Pos, front: Dir, seed: i64) -> Self {
        Self {
            base: Oriented::new(center, front, seed),
        }
    }

    pub fn at(&self, a: i32, y: i32, b: i32) -> Pos {
        self.base.at(a, y, b)
    }

    pub fn matron_spot(&self) -> Pos {
        self.at(0, SANCTUM + 1, -3)
    }

    /// The loft seal's blocks.
    pub fn seal(&self) -> Vec<Pos> {
        (4..=6)
            .map(|i| self.at(LOFT_STAIR_A - i, LOFT, LOFT_STAIR_B))
            .collect()
    }

    fn body(&self, b: &mut Builder<'_>, bricks: BlockSpec) {
        let seed = self.base.seed;
        for y in -1..=TOP {
            let out = outer(y);
            let inn = out - WALL;
            let room = room_level(y);
            let floor = y == -1 || y == CELLS || y == LIBRARY || y == SANCTUM || y == LOFT;
            for a in -HALF..=HALF {
                for c in -HALF..=HALF {
                    let d = f64::from(a * a + c * c).sqrt();
                    let rough = out + f64::from(noise(seed, a, y, c)) * 0.9 - 0.2;
                    if d > rough {
                        continue;
                    }
                    if d <= inn && room {
                        b.clear(a, y, c);
                    } else if d <= inn && floor {
                        b.set(a, y, c, floor_at(y));
                    } else if (d <= out - 0.5 && y < LOFT_TOP) || noise(seed ^ 0x2F, a, y, c) < 0.22
                    {
                        b.set(a, y, c, bricks);
                    } else {
                        let r = rock(b);
                        b.set(a, y, c, r);
                    }
                }
            }
        }
        // The stalagmite's foot, propped down to the cavern floor.
        for a in -HALF..=HALF {
            for c in -HALF..=HALF {
                if f64::from(a * a + c * c).sqrt() <= outer(0) + 0.4 {
                    b.prop_up(
                        a,
                        -1,
                        c,
                        BlockSpec::new("minecraft:cobbled_deepslate"),
                        6,
                        false,
                    );
                }
            }
        }
    }

    fn windows(&self, b: &mut Builder<'_>) {
        let rows = [[4, 45], [15, 15], [23, 45], [29, 0]];
        for [y, deg] in rows {
            for k in 0..4 {
                let angle = f64::from(deg + 90 * k).to_radians();
                if deg == 0 && k == 0 {
                    continue; // the loft stair runs along the Sanctum's front wall
                }
                let sin = angle.sin();
                let cos = angle.cos();
                let mut first: Option<[i32; 2]> = None;
                let mut t = inner(y) - 0.5;
                while t <= outer(y) + 1.5 {
                    let a = round(sin * t);
                    let c = round(cos * t);
                    if f64::from(a * a + c * c).sqrt() > inner(y) {
                        if first.is_none() {
                            first = Some([a, c]);
                        }
                        b.clear(a, y, c);
                        b.clear(a, y + 1, c);
                    }
                    t += 0.5;
                }
                if let Some([a, c]) = first {
                    b.standing_lantern(a, y, c, FAERIE_LANTERN);
                }
            }
        }
    }

    fn door(&self, b: &mut Builder<'_>) {
        for c in 3..=HALF {
            for a in -1..=1 {
                for y in 0..=2 {
                    if f64::from(a * a + c * c).sqrt() > inner(y) {
                        b.clear(a, y, c);
                    }
                }
            }
        }
        let wall = inner(0).ceil() as i32;
        for a in -1..=1 {
            for y in 0..=2 {
                b.set(a, y, wall, BlockSpec::new(SPIDERSILK_CURTAIN));
            }
        }
        let mut t = 0;
        for c in 4..=5 {
            for a in -1..=1 {
                b.set(
                    a,
                    -1,
                    c,
                    BlockSpec::new(SPIDER_SIGIL_STONE).facing(super::shrine::TURNS[t % 4]),
                );
                t += 1;
            }
        }
    }

    fn stair(&self, b: &mut Builder<'_>, bricks: BlockSpec) {
        for k in 0..=SANCTUM {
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
        // Gaps in each floor over the two steps below it.
        for f in [CELLS, LIBRARY, SANCTUM] {
            for k in f - 2..=f - 1 {
                let cell = step_cell(k);
                b.clear(cell[0], f, cell[1]);
            }
        }
    }

    fn hall(&self, b: &mut Builder<'_>) {
        for [a, c] in [[3, 3], [-3, 3], [3, -3], [-3, -3]] {
            b.hanging_lantern(a, CELLS - 1, c, 2, FAERIE_LANTERN);
        }
        b.set(5, 0, -1, BARREL_UP);
        b.set(-5, 0, -1, BARREL_UP);
        b.set(4, 0, -3, BARREL_UP);
        b.resident(4, 0, 1, DROW_WARRIOR, 5, &mut |_| {});
        b.resident(-4, 0, 1, DROW_WARRIOR, 5, &mut |_| {});
        b.resident(2, 0, 4, DROW_ELITE, 5, &mut |_| {});
        b.resident(-2, 0, 4, DROW_ELITE, 5, &mut |_| {});
    }

    fn cells(&self, b: &mut Builder<'_>) {
        let y = CELLS + 1;
        // Curtains part the floor into three cells, each with a bridge door (the bridges come in at 60, 180 and 300).
        for deg in [0.0, 120.0, 240.0] {
            let mut r = 3.2;
            while r <= inner(y) + 0.2 {
                let [a, c] = polar(deg, r);
                for h in 0..=2 {
                    b.set(a, y + h, c, BlockSpec::new(SPIDERSILK_CURTAIN));
                }
                r += 0.5;
            }
        }
        for deg in [30.0, 150.0, 210.0, 330.0] {
            let [a, c] = polar(deg, 4.5);
            b.set(a, y, c, BlockSpec::new(SPIDERSILK_CARPET));
            let [a, c] = polar(deg + 12.0, 4.5);
            b.set(a, y, c, BlockSpec::new(SPIDERSILK_CARPET));
        }
        let [a, c] = polar(270.0, 4.6);
        b.chest(a, y, c, Dir::East, CELLS_LOOT);
        b.hanging_lantern(0, LIBRARY - 1, 0, 1, FAERIE_LANTERN);
        let p1 = polar(30.0, 3.6);
        let p2 = polar(330.0, 3.6);
        b.resident(p1[0], y, p1[1], DROW_PRIESTESS, 4, &mut |_| {});
        b.resident(p2[0], y, p2[1], DROW_PRIESTESS, 4, &mut |_| {});
        b.resident(4, y, 0, DROW_ELITE, 4, &mut |_| {});
        b.resident(-4, y, 0, DROW_ELITE, 4, &mut |_| {});
    }

    fn library(&self, b: &mut Builder<'_>) {
        let y = LIBRARY + 1;
        // Shelves round the wall, three high.
        for a in -HALF..=HALF {
            for c in -HALF..=HALF {
                let d = f64::from(a * a + c * c).sqrt();
                for h in 0..=2 {
                    let inn = inner(y + h);
                    if d <= inn && d > inn - 1.0 && a.abs().max(c.abs()) > 2 {
                        b.set(a, y + h, c, BlockSpec::new("minecraft:bookshelf"));
                    }
                }
            }
        }
        b.set(
            0,
            y,
            4,
            BlockSpec::new("minecraft:lectern")
                .facing(Dir::North)
                .flag("has_book", true),
        );
        let lectern = b.pos(0, y, 4);
        if b.canvas.contains(lectern) {
            b.canvas.block_entity(
                lectern,
                Nbt::compound()
                    .with("id", Nbt::str("minecraft:lectern"))
                    .with("Book", letters_to_the_mother())
                    .with("Page", Nbt::Int(0)),
            );
        }
        b.hanging_lantern(0, SANCTUM - 1, 0, 2, FAERIE_LANTERN);
        b.resident(4, y, -2, DROW_MAGE, 4, &mut |_| {});
        b.resident(-4, y, -2, DROW_MAGE, 4, &mut |_| {});
        b.resident(0, y, -4, DROW_MAGE, 4, &mut |_| {});
    }

    fn sanctum(&self, b: &mut Builder<'_>, bricks: BlockSpec) {
        let seed = self.base.seed;
        let y = SANCTUM + 1;
        let inn = inner(y);
        let polished = POLISHED_FAERZRESS.base();
        // The webbed floor: spidersilk over half of it, cobwebs round the edge.
        for a in -HALF..=HALF {
            for c in -HALF..=HALF {
                let d = f64::from(a * a + c * c).sqrt();
                if d > inn || a.abs().max(c.abs()) <= 2 || on_loft_stair(a, c) {
                    continue;
                }
                let n = noise(seed ^ 0x51, a, y, c);
                if d > inn - 1.4 && n < 0.3 && c < 4 {
                    b.set(a, y, c, BlockSpec::new("minecraft:cobweb"));
                } else if n < 0.45 {
                    b.set(a, y, c, BlockSpec::new(SPIDERSILK_CARPET));
                }
            }
        }
        // The throne at the back, a spider sigil over it, legs arching over from the wall.
        for a in -2..=2 {
            for c in -7..=-5 {
                b.set(a, y, c, AIR);
            }
        }
        b.set(0, y, -6, POLISHED_FAERZRESS.stairs(Dir::North, false));
        b.set(1, y, -6, DROWSTONE_BRICKS.wall());
        b.set(-1, y, -6, DROWSTONE_BRICKS.wall());
        b.set(0, y, -7, polished);
        b.set(0, y + 1, -7, polished);
        b.set(
            0,
            y + 2,
            -7,
            BlockSpec::new(SPIDER_SIGIL_STONE).facing(Dir::South),
        );
        b.set(-1, y + 2, -7, BlockSpec::new("minecraft:crying_obsidian"));
        b.set(1, y + 2, -7, BlockSpec::new("minecraft:crying_obsidian"));
        b.set(0, y + 3, -7, bricks);
        let wall = DROWSTONE_BRICKS.wall();
        let yf = f64::from(y);
        for side in [-1, 1] {
            let s = f64::from(side);
            for foot in [-6, -4, -2, 0] {
                let knee = f64::from(foot - 7) / 2.0;
                limb(b, wall, s, yf + 3.0, -7.0, s * 3.5, yf + 6.0, knee);
                limb(
                    b,
                    wall,
                    s * 3.5,
                    yf + 6.0,
                    knee,
                    s * 6.0,
                    yf,
                    f64::from(foot),
                );
            }
        }
        for [a, c] in [[4, 4], [-4, 4], [4, -4], [-4, -4]] {
            b.hanging_lantern(a, LOFT - 1, c, 1, FAERIE_LANTERN);
        }
        // The side stair to the loft, along the front wall; the Arcane Seal shuts its way through the ceiling.
        for i in 0..LOFT_STEPS {
            let a = LOFT_STAIR_A - i;
            b.set(
                a,
                y + i,
                LOFT_STAIR_B,
                DROWSTONE_BRICKS.stairs(Dir::West, false),
            );
            for below in y..y + i {
                b.set(a, below, LOFT_STAIR_B, bricks);
            }
            let mut h = y + i + 1;
            while h <= y + i + 2 && h < LOFT {
                b.clear(a, h, LOFT_STAIR_B);
                h += 1;
            }
        }
        let group = seed ^ SEAL_SALT;
        for i in 4..=6 {
            super::common::obstacle(
                b,
                LOFT_STAIR_A - i,
                LOFT,
                LOFT_STAIR_B,
                LESSER_ARCANE_SEAL,
                Tier::Hard,
                false,
                group,
            );
        }
        // The Matron Mother, before her throne, facing the stair.
        let matron = b.pos(0, y, -3);
        if b.canvas.contains(matron) {
            // The Java spawned her outright unless the world was on Peaceful, when it left this marker. Worldgen
            // here can't see the difficulty, so it always leaves the marker for StructureBosses to raise.
            // TODO(merge): entities — StructureBosses raises a drow_matron (home here, persistent) from the marker
            // when the difficulty isn't Peaceful.
            let mut nbt =
                place::mob_nbt("minecraft:marker", matron, b.dir(Dir::South).yaw(), false);
            if let Nbt::Compound(entries) = &mut nbt {
                entries.retain(|(k, _)| k != "horizon:finalize");
            }
            place::tag(&mut nbt, PENDING_BOSS);
            place::tag(&mut nbt, PENDING_MATRON);
            b.canvas.entity(nbt);
        }
    }

    fn loft(&self, b: &mut Builder<'_>) {
        let y = LOFT + 1;
        b.chest(0, y, -3, Dir::South, LOFT_LOOT);
        b.set(2, y, -3, BlockSpec::new("minecraft:gold_block"));
        b.set(-2, y, -3, BARREL_UP);
        b.set(-2, y + 1, -3, BARREL_UP);
        b.set(3, y, -1, BlockSpec::new(SPIDERSILK_BLOCK));
        b.hanging_lantern(0, LOFT_TOP - 1, 0, 1, FAERIE_LANTERN);
        b.set(-3, y, 1, DROWSTONE_BRICKS.pillar(Axis::Y));
        b.standing_lantern(-3, y + 1, 1, FAERIE_LANTERN);
    }
}

fn limb(
    b: &mut Builder<'_>,
    wall: BlockSpec,
    a0: f64,
    y0: f64,
    c0: f64,
    a1: f64,
    y1: f64,
    c1: f64,
) {
    let steps = 12;
    for i in 0..=steps {
        let f = f64::from(i) / f64::from(steps);
        let a = round(a0 + (a1 - a0) * f);
        let y = round(y0 + (y1 - y0) * f);
        let c = round(c0 + (c1 - c0) * f);
        if a.abs() >= 2 && f64::from(a * a + c * c).sqrt() <= inner(y) + 0.5 && y < LOFT {
            b.set(a, y, c, wall);
        }
    }
}

impl Piece for SpirePiece {
    fn kind(&self) -> &'static str {
        "spire"
    }

    fn bbox(&self) -> BBox {
        self.base.bbox(-HALF, -2, -HALF, HALF, TOP, HALF)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let bricks = DROWSTONE_BRICKS.base();
        self.body(&mut b, bricks);
        self.windows(&mut b);
        self.door(&mut b);
        self.stair(&mut b, bricks);
        self.hall(&mut b);
        self.cells(&mut b);
        self.library(&mut b);
        self.sanctum(&mut b, bricks);
        self.loft(&mut b);
    }
}
