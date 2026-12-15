//! An Illithid Colony (Java `IllithidColonyStructure` / `IllithidColonyPiece`): organic, purple-grey chambers
//! swelling out of a wide cavern floor in the Faerzress Hollows, round a core chamber with a brine pool, a larder
//! of caged captives, 2 or 3 Mind Flayers and their thralls, and a chest in the den. The entrance faces the front
//! (local +b).

use super::{COLONY_LOOT, HORIZONTAL, frame, save_oriented};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::POLISHED_FAERZRESS;
use crate::world::layout::place;
use crate::world::layout::random::JavaRandom;
use crate::world::layout::site::Site;
use crate::world::layout::{Piece, PieceData, Start};
use crate::world::underdark::piece::{UnderdarkBuilder, noise};
use crate::world::underdark::site::{Floors, Rules};
use std::sync::Arc;

/// The chambers: local a, b of the floor's centre, radius, height. Core first.
pub const CHAMBERS: [[i32; 4]; 4] = [[0, 0, 9, 8], [0, -12, 5, 5], [11, 5, 5, 5], [-11, 5, 5, 5]];
pub const SHELL: i32 = 2;
pub const FILL: i32 = 3;
pub const POOL_RADIUS: f64 = 3.5;
pub const POOL_DEPTH: i32 = 3;
/// The entrance tunnel runs out to this local b.
pub const ENTRANCE: i32 = 15;
/// The larder cells (local a); captives kneel at b = CELL_B, the gates are one block in front.
pub const CELLS: [i32; 3] = [-2, 0, 2];
pub const CELL_B: i32 = -15;
/// Mind Flayer spots (local a, b): the core, the den, the hall (only with 3).
const FLAYERS: [[i32; 2]; 3] = [[-3, -5], [12, 7], [-12, 7]];
/// Thrall spots (local a, b).
const THRALLS: [[i32; 2]; 5] = [[5, 3], [-5, 4], [9, 3], [-9, 3], [3, -9]];
/// The den's chest (local a, b).
pub const CHEST: [i32; 2] = [14, 5];
pub const FLAYER_RANGE: i32 = 12;
pub const THRALL_RANGE: i32 = 14;
const CAPTIVES: [&str; 3] = [
    "dndclasses:hobbit",
    "dndclasses:mountain_dwarf",
    "dndclasses:wood_elf",
];
/// `#dndclasses:underdark/thralls` in tag order, without bosses (the drow matron) or anything not a mob.
// TODO(horizon-api): no entity-type tag reads during worldgen; the tag's contents are restated here.
const THRALL_KINDS: [&str; 6] = [
    "dndclasses:drow_warrior",
    "dndclasses:drow_mage",
    "dndclasses:drow_priestess",
    "dndclasses:drow_elite",
    "dndclasses:duergar_soldier",
    "dndclasses:duergar_arbalester",
];
/// Scoreboard tag a Mind Flayer near a thrall charms it by (Java `MindFlayerEntity.COLONY_THRALL_TAG`).
pub const COLONY_THRALL_TAG: &str = "dndclasses.colony_thrall";

const A: i32 = 19;
const B1: i32 = -20;
const B2: i32 = ENTRANCE + 1;
const TOP: i32 = 8 + SHELL + 1;

pub(super) const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:water",
    "minecraft:bubble_column",
    "minecraft:magma_block",
    "minecraft:deepslate",
    "minecraft:sculk",
    "minecraft:tuff",
    "minecraft:crying_obsidian",
    "minecraft:amethyst_block",
    "minecraft:smooth_basalt",
    "minecraft:skeleton_skull",
    "minecraft:candle",
    "minecraft:chest",
    "dndclasses:polished_faerzress",
    "dndclasses:faerzress_stone",
    "dndclasses:chain_cage",
];

pub(super) fn locate(site: &mut dyn Site) -> Option<Start> {
    let found = Floors::new(site).find(Rules::SETTLEMENT)?;
    let seed = site.next_long();
    let mut random = JavaRandom::new(seed);
    let front = HORIZONTAL[random.next_int_bound(4) as usize];
    Some(Start {
        pos: found.center,
        pieces: vec![Arc::new(ColonyPiece {
            center: found.center,
            front,
            seed: random.next_long(),
        })],
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColonyPiece {
    pub center: Pos,
    pub front: Dir,
    pub seed: i64,
}

fn sq(d: f64) -> f64 {
    d * d
}

fn polished() -> BlockSpec {
    POLISHED_FAERZRESS.base()
}

/// The chambers' floor: Polished Faerzress, sculk, Faerzress Stone, tuff, crying obsidian.
fn floor(n: f32) -> BlockSpec {
    if n < 0.45 {
        return polished();
    }
    BlockSpec::new(if n < 0.62 {
        "minecraft:sculk"
    } else if n < 0.8 {
        "dndclasses:faerzress_stone"
    } else if n < 0.92 {
        "minecraft:tuff"
    } else {
        "minecraft:crying_obsidian"
    })
}

/// The chambers' organic shell.
fn wall(n: f32) -> BlockSpec {
    if (0.13..0.55).contains(&n) {
        return polished();
    }
    BlockSpec::new(if n < 0.08 {
        "minecraft:crying_obsidian"
    } else if n < 0.13 {
        "minecraft:amethyst_block"
    } else if n < 0.72 {
        "dndclasses:faerzress_stone"
    } else if n < 0.86 {
        "minecraft:tuff"
    } else {
        "minecraft:smooth_basalt"
    })
}

impl ColonyPiece {
    /// The middle of the brine pool's surface, in the world.
    pub fn pool(&self) -> Pos {
        frame(self.center, self.front).pos(0, -1, 0)
    }

    /// Larder cell `i`'s gate, in the world.
    pub fn gate(&self, i: usize) -> Pos {
        frame(self.center, self.front).pos(CELLS[i], 0, CELL_B + 1)
    }

    fn column(&self, b: &mut Builder<'_>, a: i32, c: i32) {
        let rough = (f64::from(noise(self.seed, a >> 1, 0, c >> 1)) - 0.5) * 1.4;
        let mut foot = f64::MAX;
        for ch in CHAMBERS {
            foot = foot.min(
                (sq(f64::from(a - ch[0])) + sq(f64::from(c - ch[1]))).sqrt() - f64::from(ch[2]),
            );
        }
        foot += rough;
        if foot > f64::from(SHELL + 1) {
            return;
        }
        let pool = f64::from(a * a + c * c).sqrt();
        for y in -POOL_DEPTH - 1..=TOP {
            let n = noise(self.seed, a, y, c);
            if y < 0 {
                if y < -FILL && pool > POOL_RADIUS + 1.0 {
                    continue;
                }
                if pool <= POOL_RADIUS && y >= -POOL_DEPTH {
                    // Bubbles pulled down over the magma, still water round its edge.
                    b.set(
                        a,
                        y,
                        c,
                        if pool <= POOL_RADIUS - 1.0 {
                            BlockSpec::new("minecraft:bubble_column").flag("drag", true)
                        } else {
                            BlockSpec::new("minecraft:water")
                        },
                    );
                } else if pool <= POOL_RADIUS && y == -POOL_DEPTH - 1 && pool <= POOL_RADIUS - 1.0 {
                    b.set(a, y, c, BlockSpec::new("minecraft:magma_block"));
                } else if pool <= POOL_RADIUS + 1.0 && y >= -POOL_DEPTH - 1 {
                    b.set(a, y, c, polished());
                } else if foot <= 0.0 {
                    let state = if y == -1 {
                        floor(n)
                    } else if n < 0.2 {
                        BlockSpec::new("dndclasses:faerzress_stone")
                    } else {
                        BlockSpec::new("minecraft:deepslate")
                    };
                    b.set(a, y, c, state);
                } else if foot <= f64::from(SHELL) {
                    b.set(a, y, c, wall(n));
                } else {
                    b.solidify(a, y, c, wall(n));
                }
                continue;
            }
            let mut out = f64::MAX;
            for ch in CHAMBERS {
                let hr = (sq(f64::from(a - ch[0])) + sq(f64::from(c - ch[1]))).sqrt();
                let v = (sq(hr / f64::from(ch[2])) + sq(f64::from(y) / f64::from(ch[3]))).sqrt();
                out = out.min((v - 1.0) * f64::from(ch[2]));
            }
            out += rough;
            if out < 0.0 {
                b.clear(a, y, c);
            } else if out < f64::from(SHELL) {
                b.set(a, y, c, wall(n));
            } else if out < f64::from(SHELL + 1) {
                b.solidify(a, y, c, wall(n));
            }
        }
    }

    /// The tunnel in through the core's front wall.
    fn entrance(&self, b: &mut Builder<'_>) {
        for c in 6..=ENTRANCE {
            for a in -2i32..=2 {
                for y in -1..=3 {
                    let side = a.abs() == 2 || y == 3;
                    if y == -1 {
                        b.set(a, y, c, polished());
                    } else if side {
                        if c >= 9 {
                            b.set(a, y, c, wall(noise(self.seed, a, y, c)));
                        }
                    } else {
                        b.clear(a, y, c);
                    }
                }
            }
        }
        b.set(-2, 1, ENTRANCE, BlockSpec::new("minecraft:crying_obsidian"));
        b.set(2, 1, ENTRANCE, BlockSpec::new("minecraft:crying_obsidian"));
    }

    /// The larder's cells: Polished Faerzress stalls behind locked Chain Cage gates, and their captives.
    fn larder(&self, b: &mut Builder<'_>) {
        let gate = BlockSpec::new("dndclasses:chain_cage")
            .facing(Dir::South)
            .flag("locked", true);
        for a in -3..=3 {
            for c in CELL_B - 1..=CELL_B + 1 {
                b.set(a, -1, c, polished());
                for y in 0..=2 {
                    let stall = a == -2 || a == 0 || a == 2;
                    let cell = stall && c == CELL_B && y <= 1;
                    let front = stall && c == CELL_B + 1 && y <= 1;
                    b.set(
                        a,
                        y,
                        c,
                        if cell {
                            AIR
                        } else if front {
                            gate
                        } else {
                            polished()
                        },
                    );
                }
            }
        }
        for (i, &cell) in CELLS.iter().enumerate() {
            let kind = CAPTIVES[b.next_int(CAPTIVES.len() as i32) as usize];
            let held = i < 2 || b.next_bool();
            if held {
                b.captive(cell, 0, CELL_B, kind, Dir::South);
            }
        }
    }

    /// The Mind Flayers and their thralls.
    fn folk(&self, b: &mut Builder<'_>) {
        let flayers = 2 + i32::from(b.next_bool());
        for spot in FLAYERS.iter().take(flayers as usize) {
            b.resident(
                spot[0],
                0,
                spot[1],
                "dndclasses:mind_flayer",
                FLAYER_RANGE,
                &mut |nbt| {
                    // TODO(merge): entities — MindFlayerEntity.setPendingThralls(0): it calls up no thralls of its own.
                    place::attach(
                        nbt,
                        "pending_thralls",
                        Nbt::compound().with("count", Nbt::Int(0)),
                    );
                },
            );
        }
        let thralls = 3 + b.next_int(3);
        for spot in THRALLS.iter().take(thralls as usize) {
            let kind = THRALL_KINDS[b.next_int(THRALL_KINDS.len() as i32) as usize];
            b.resident(spot[0], 0, spot[1], kind, THRALL_RANGE, &mut |nbt| {
                place::tag(nbt, COLONY_THRALL_TAG)
            });
        }
    }
}

impl Piece for ColonyPiece {
    fn kind(&self) -> &'static str {
        "illithid_colony"
    }

    fn bbox(&self) -> BBox {
        frame(self.center, self.front).bbox([-A, -POOL_DEPTH - 2, B1], [A, TOP, B2])
    }

    fn save(&self, out: &mut PieceData) {
        save_oriented(out, self.center, self.front, self.seed);
    }

    fn build(&self, canvas: &mut dyn Canvas) {
        let mut b = Builder::new(canvas, self.seed, frame(self.center, self.front));
        for a in -A..=A {
            for c in B1..=B2 {
                self.column(&mut b, a, c);
            }
        }
        self.entrance(&mut b);
        self.larder(&mut b);
        self.folk(&mut b);
        b.chest(CHEST[0], 0, CHEST[1], Dir::West, COLONY_LOOT);
        b.set(
            CHEST[0],
            0,
            CHEST[1] - 1,
            BlockSpec::new("minecraft:skeleton_skull"),
        );
        b.set(
            CHEST[0],
            0,
            CHEST[1] + 1,
            BlockSpec::new("minecraft:candle")
                .flag("lit", true)
                .int("candles", 3),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;
    use crate::world::underdark::lair::ILLITHID_COLONY;

    #[test]
    fn builds_a_colony() {
        let mut site = FlatSite::new([2, -1], 4, -160);
        (site.min_y, site.max_y) = (-256, -65);
        let start = locate(&mut site).expect("colony");
        let rec = testing::build_all(&start);
        testing::assert_declared(&ILLITHID_COLONY, &rec);
        testing::assert_round_trip(&ILLITHID_COLONY, &start);
        let flayers = rec
            .entities
            .iter()
            .filter(|e| e.get("id") == Some(&Nbt::str("dndclasses:mind_flayer")))
            .count();
        assert!((2..=3).contains(&flayers));
        super::super::tests::assert_chunks_match(&start);
    }
}
