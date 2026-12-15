//! The rift's chasm (Java `RiftChasmPiece`): a jagged slit about 7 wide, 21 long and 28 tall in the deepslate,
//! from y [`FLOOR`] to about [`CEILING`], along the axis (ux, uz). A 3x5 pool of Rift Veil edged with Faerzress
//! Stone lies at its back end (local t -9..-5), a 4x4 ledge of Collapsed Rubble beside it (t -3..0), and the
//! sinkhole comes down at its front end. Its walls are a quarter Faerzress Stone and hung with glow lichen, with
//! dripstone from the roof, and a two-block shell of deepslate keeps water and lava out.
//!
//! Local coordinates: t runs along the chasm (+ toward the sinkhole), s across it.

use super::{CEILING, CEILING_JAG, FLOOR, dir_from, noise};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::random::JavaRandom;
use crate::world::layout::{Piece, PieceData};

const HALF_WIDTH: i32 = 3;
const HALF_LENGTH: i32 = 10;
const SHELL: i32 = 3;
pub const POOL_T0: i32 = -9;
pub const POOL_T1: i32 = -5;
const LEDGE_T0: i32 = -3;
const LEDGE_T1: i32 = 0;
const LEDGE_S0: i32 = -2;
const LEDGE_S1: i32 = 1;
const FAERZRESS_WALL: f32 = 0.25;
const LICHEN: f32 = 0.22;
const DRIPSTONES: i32 = 9;
const RUBBLE_MAX_LAYERS: i32 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChasmPiece {
    pub center: Pos,
    pub ux: i32,
    pub uz: i32,
    pub seed: i64,
}

impl ChasmPiece {
    /// The world position of local (t, s) at height y.
    pub fn at(&self, t: i32, y: i32, s: i32) -> Pos {
        [
            self.center[0] + t * self.ux - s * self.uz,
            y,
            self.center[2] + t * self.uz + s * self.ux,
        ]
    }

    /// Where someone coming up through a Rift Anchor arrives: on the rubble ledge, feet a block above it.
    pub fn ledge(&self) -> Pos {
        self.at(-2, FLOOR + 2, 0)
    }

    /// The middle of the Rift Veil pool (at the veil's level).
    pub fn pool_center(&self) -> Pos {
        self.at((POOL_T0 + POOL_T1) / 2, FLOOR, 0)
    }

    fn half_width(&self, t: i32, y: i32) -> i32 {
        HALF_WIDTH + i32::from(noise(self.seed, t >> 1, y >> 2, 11) > 0.6)
    }

    fn half_length(&self, s: i32, y: i32) -> i32 {
        HALF_LENGTH + i32::from(noise(self.seed, s, y >> 2, 23) > 0.7)
    }

    fn ceiling(&self, t: i32, s: i32) -> i32 {
        CEILING + (noise(self.seed, t >> 1, 37, s >> 1) * (CEILING_JAG + 1) as f32) as i32
    }

    /// An open cell: air, or glow lichen on the side wall it backs onto.
    fn open(&self, t: i32, y: i32, s: i32, hw: i32, n: f32) -> BlockSpec {
        if s.abs() == hw && y > FLOOR + 1 && n < LICHEN && t < 3 {
            let ws = if s > 0 { 1 } else { -1 };
            if let Some(wall) = dir_from(-ws * self.uz, ws * self.ux) {
                return BlockSpec::new("minecraft:glow_lichen").flag(wall.name(), true);
            }
        }
        AIR
    }
}

/// The floor: deepslate and tuff, with the veil pool edged in Faerzress Stone at the back end.
fn floor(t: i32, s: i32, n: f32) -> BlockSpec {
    if (POOL_T0..=POOL_T1).contains(&t) && s.abs() <= 1 {
        return BlockSpec::new("dndclasses:rift_veil");
    }
    if (POOL_T0 - 1..=POOL_T1 + 1).contains(&t) && s.abs() <= 2 {
        return BlockSpec::new("dndclasses:faerzress_stone");
    }
    BlockSpec::new(if n < 0.5 {
        "minecraft:deepslate"
    } else if n < 0.75 {
        "minecraft:tuff"
    } else {
        "minecraft:cobbled_deepslate"
    })
}

impl Piece for ChasmPiece {
    fn kind(&self) -> &'static str {
        "rift_chasm"
    }

    fn bbox(&self) -> BBox {
        let [x, _, z] = self.center;
        BBox::new(
            [x - 15, FLOOR - SHELL - 1, z - 15],
            [x + 15, CEILING + CEILING_JAG + SHELL + 1, z + 15],
        )
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center)
            .int("UX", self.ux)
            .int("UZ", self.uz)
            .long("Seed", self.seed);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let bbox = self.bbox();
        let chunk = c.chunk_box();
        let [cx, _, cz] = self.center;
        for x in bbox.min[0].max(chunk.min[0])..=bbox.max[0].min(chunk.max[0]) {
            for z in bbox.min[2].max(chunk.min[2])..=bbox.max[2].min(chunk.max[2]) {
                let t = (x - cx) * self.ux + (z - cz) * self.uz;
                let s = -(x - cx) * self.uz + (z - cz) * self.ux;
                if t.abs() > HALF_LENGTH + 1 + SHELL || s.abs() > HALF_WIDTH + 1 + SHELL {
                    continue;
                }
                let ceiling = self.ceiling(t, s);
                for y in bbox.min[1]..=bbox.max[1] {
                    let pos = [x, y, z];
                    let n = noise(self.seed, x, y, z);
                    let hw = self.half_width(t, y);
                    let hl = self.half_length(s, y);
                    let footprint = s.abs() <= hw && t.abs() <= hl;
                    if y > FLOOR && y <= ceiling && footprint {
                        c.set(pos, self.open(t, y, s, hw, n));
                    } else if y == FLOOR && footprint {
                        c.set(pos, floor(t, s, n));
                    } else {
                        let d = (s.abs() - hw)
                            .max(t.abs() - hl)
                            .max((y - ceiling).max(FLOOR - y));
                        if d == 1 {
                            let under_pool = y == FLOOR - 1
                                && (POOL_T0 - 1..=POOL_T1 + 1).contains(&t)
                                && s.abs() <= 2;
                            let name = if under_pool || n < FAERZRESS_WALL {
                                "dndclasses:faerzress_stone"
                            } else {
                                "minecraft:deepslate"
                            };
                            c.set(pos, BlockSpec::new(name));
                        } else if d <= SHELL && c.probe(pos).is_some_and(|p| p.soft()) {
                            c.set(pos, BlockSpec::new("minecraft:deepslate"));
                        }
                    }
                }
            }
        }

        // The rubble ledge beside the pool, where the anchor brings you up.
        for t in LEDGE_T0..=LEDGE_T1 {
            for s in LEDGE_S0..=LEDGE_S1 {
                let corner = (t == LEDGE_T0 || t == LEDGE_T1) && (s == LEDGE_S0 || s == LEDGE_S1);
                c.set(
                    self.at(t, FLOOR + 1, s),
                    BlockSpec::new("dndclasses:collapsed_rubble")
                        .int("layers", if corner { 4 } else { RUBBLE_MAX_LAYERS }),
                );
            }
        }

        // Dripstone from the roof, clear of the sinkhole's end.
        let mut random = JavaRandom::new(self.seed);
        for _ in 0..DRIPSTONES {
            let t = -9 + random.next_int_bound(13);
            let s = -2 + random.next_int_bound(5);
            let length = 1 + random.next_int_bound(3);
            let top = self.ceiling(t, s);
            for k in 0..length {
                let mut thickness = if k == length - 1 {
                    "tip"
                } else if k == 0 && length > 2 {
                    "base"
                } else if length == 1 {
                    "tip"
                } else {
                    "middle"
                };
                if k == length - 2 && length > 1 {
                    thickness = "frustum";
                }
                c.set(
                    self.at(t, top - k, s),
                    BlockSpec::new("minecraft:pointed_dripstone")
                        .with("vertical_direction", "down")
                        .with("thickness", thickness),
                );
            }
            c.set(
                self.at(t, top + 1, s),
                BlockSpec::new("minecraft:dripstone_block"),
            );
        }
    }
}
