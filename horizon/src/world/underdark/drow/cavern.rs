//! The Spire's cavern (Java `DrowSpireCavernPiece`): a dome 28 blocks in radius and 44 high hollowed round the
//! Spire, its shell of rough rock sealing off whatever was there, faerzress veins in the floor, a lit path to the
//! door, lanterns hanging from the roof, and a webbed spider pit with a cave spider spawner.

use super::common::{Oriented, round};
use super::spire_piece::DOOR_OUT;
use super::{FAERIE_LANTERN, FAERZRESS_STONE};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{DROWSTONE_BRICKS, POLISHED_FAERZRESS};
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::{UnderdarkBuilder, noise, rock};

pub const RADIUS: i32 = 28;
pub const HEIGHT: i32 = 44;
pub const SHELL: i32 = 2;
pub const FILL: i32 = 4;
pub const PIT_A: i32 = 13;
pub const PIT_B: i32 = -8;
pub const PIT_SIZE: i32 = 7;
pub const PIT_DEPTH: i32 = 4;
const R: i32 = RADIUS + SHELL + 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CavernPiece {
    pub base: Oriented,
}

impl CavernPiece {
    pub fn new(center: Pos, front: Dir, seed: i64) -> Self {
        Self {
            base: Oriented::new(center, front, seed),
        }
    }

    pub fn spawner(&self) -> Pos {
        self.base.at(PIT_A, -PIT_DEPTH - 1, PIT_B)
    }
}

/// The dome's height `r` blocks out.
pub fn height(r: f64) -> i32 {
    if r >= f64::from(RADIUS) {
        return 0;
    }
    let f = r / f64::from(RADIUS);
    (f64::from(HEIGHT) * (1.0 - f * f * f * f).sqrt()).floor() as i32
}

/// The pit's spawner (Java `SPAWNER_NBT`): cave spiders in any light, slowly.
pub fn spawner_nbt() -> Nbt {
    let range = || Nbt::List(vec![Nbt::Int(0), Nbt::Int(15)]);
    // Vanilla reads these as shorts; Horizon's NBT reads any number.
    Nbt::compound()
        .with("id", Nbt::str("minecraft:mob_spawner"))
        .with(
            "SpawnData",
            Nbt::compound()
                .with(
                    "entity",
                    Nbt::compound().with("id", Nbt::str("minecraft:cave_spider")),
                )
                .with(
                    "custom_spawn_rules",
                    Nbt::compound()
                        .with("block_light_limit", range())
                        .with("sky_light_limit", range()),
                ),
        )
        .with("Delay", Nbt::Int(100))
        .with("MinSpawnDelay", Nbt::Int(200))
        .with("MaxSpawnDelay", Nbt::Int(500))
        .with("SpawnCount", Nbt::Int(2))
        .with("MaxNearbyEntities", Nbt::Int(6))
        .with("RequiredPlayerRange", Nbt::Int(16))
        .with("SpawnRange", Nbt::Int(3))
}

impl Piece for CavernPiece {
    fn kind(&self) -> &'static str {
        "cavern"
    }

    fn bbox(&self) -> BBox {
        self.base
            .bbox(-R, -FILL - PIT_DEPTH - 2, -R, R, HEIGHT + SHELL + 1, R)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let seed = self.base.seed;
        let fill = BlockSpec::new("minecraft:deepslate");
        let faerzress = BlockSpec::new(FAERZRESS_STONE);
        let rim_height = height(f64::from(RADIUS - 1)) + SHELL;
        for a in -R..=R {
            for c in -R..=R {
                let r = f64::from(a * a + c * c).sqrt();
                if r <= f64::from(RADIUS) {
                    let h = height(r);
                    let top = if noise(seed, a, -1, c) < 0.18 {
                        faerzress
                    } else {
                        fill
                    };
                    b.ground(a, c, FILL, h, fill, top);
                    for y in h + 1..=h + SHELL {
                        let state = rock(&mut b);
                        b.solidify(a, y, c, state);
                    }
                    // Veins of faerzress in the floor, levelled or not.
                    if noise(seed, a, -2, c) < 0.12
                        && r < f64::from(RADIUS - 2)
                        && b.get(a, -1, c).is_some_and(|p| !p.air && !p.fluid)
                    {
                        b.set(a, -1, c, faerzress);
                    }
                } else if r <= f64::from(RADIUS + SHELL) {
                    for y in -FILL..=rim_height {
                        let state = rock(&mut b);
                        b.solidify(a, y, c, state);
                    }
                }
            }
        }
        path(&mut b);
        pit(&mut b, seed);
        // Faerzress veins glowing on the dome's walls: a few lanterns hung from the roof well off the Spire.
        for i in 0..6 {
            let angle = f64::from(i) * std::f64::consts::PI / 3.0 + 0.4;
            let a = round(angle.cos() * 22.0);
            let c = round(angle.sin() * 22.0);
            let top = height(f64::from(a * a + c * c).sqrt());
            if top > 4 {
                b.hanging_lantern(a, top, c, 3, FAERIE_LANTERN);
            }
        }
    }
}

fn path(b: &mut Builder<'_>) {
    let polished = POLISHED_FAERZRESS.base();
    for c in DOOR_OUT..=RADIUS - 2 {
        for a in -1..=1 {
            b.set(a, -1, c, polished);
        }
        if (c - DOOR_OUT) % 6 == 3 {
            for side in [-2, 2] {
                b.set(side, 0, c, DROWSTONE_BRICKS.pillar(Axis::Y));
                b.standing_lantern(side, 1, c, FAERIE_LANTERN);
            }
        }
    }
}

fn pit(b: &mut Builder<'_>, seed: i64) {
    let bricks = DROWSTONE_BRICKS.base();
    let wall = DROWSTONE_BRICKS.wall();
    let half = PIT_SIZE / 2;
    for da in -half - 1..=half + 1 {
        for dc in -half - 1..=half + 1 {
            let a = PIT_A + da;
            let c = PIT_B + dc;
            let edge = da.abs() == half + 1 || dc.abs() == half + 1;
            for y in -PIT_DEPTH - 1..=-1 {
                if edge || y == -PIT_DEPTH - 1 {
                    b.set(a, y, c, bricks);
                } else {
                    b.set(
                        a,
                        y,
                        c,
                        if noise(seed, a, y, c) < 0.3 {
                            BlockSpec::new("minecraft:cobweb")
                        } else {
                            AIR
                        },
                    );
                }
            }
            if edge {
                // A low wall round the rim, with a gap facing the Spire's front.
                b.set(a, 0, c, if dc == half + 1 && da == 0 { AIR } else { wall });
            }
        }
    }
    let spawner = b.pos(PIT_A, -PIT_DEPTH - 1, PIT_B);
    b.set(
        PIT_A,
        -PIT_DEPTH - 1,
        PIT_B,
        BlockSpec::new("minecraft:spawner"),
    );
    b.set(PIT_A, -PIT_DEPTH, PIT_B, AIR);
    if b.canvas.contains(spawner) {
        b.canvas.block_entity(spawner, spawner_nbt());
    }
}
