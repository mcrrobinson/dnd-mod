//! The rift's sinkhole (Java `RiftSinkholePiece`): a ragged 7x7 shaft from the chasm's floor up to the surface,
//! ringed with tuff and cobbled deepslate at the top under a two-block lip of coarse dirt, with lanterns on
//! posts. One-wide ledges spiral up its walls: step k of the climb is ring cell `k % 24` of the shaft's outer
//! ring, at height [`ledge_y`] (one block up every [`CELLS_PER_RISE`] cells).

use super::{CEILING, FLOOR, dir_from, noise, pos_add};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::CHAIN;

/// The shaft's open half-width (7 wide); its wall ring, then a two-block shell.
pub const RADIUS: i32 = 3;
const WALL: i32 = RADIUS + 1;
const SHELL: i32 = WALL + 2;
/// Cells walked per block climbed along the ledge.
pub const CELLS_PER_RISE: i32 = 2;
/// Cells in the ring at [`RADIUS`].
pub const RING_LEN: i32 = 8 * RADIUS;
pub const LAP_RISE: i32 = RING_LEN / CELLS_PER_RISE;
/// How far above the ground the shaft is cleared (hillsides, trees).
const CLEAR_ABOVE: i32 = 8;

/// The square ring at [`RADIUS`], walked clockwise (seen from above) from its north-west corner.
pub fn ring() -> Vec<[i32; 2]> {
    let r = RADIUS;
    let mut cells = Vec::with_capacity(RING_LEN as usize);
    for x in -r..r {
        cells.push([x, -r]);
    }
    for z in -r..r {
        cells.push([r, z]);
    }
    for x in (-r + 1..=r).rev() {
        cells.push([x, r]);
    }
    for z in (-r + 1..=r).rev() {
        cells.push([-r, z]);
    }
    cells
}

/// The y of the ledge block of climbing step k (you stand a block above it). Steps 0 and 1 are the floor.
pub fn ledge_y(k: i32) -> i32 {
    FLOOR + k / CELLS_PER_RISE
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkholePiece {
    /// The shaft's axis at the chasm floor's height.
    pub bottom: Pos,
    /// The ground's y at the top.
    pub top: i32,
    pub ux: i32,
    pub uz: i32,
    pub seed: i64,
}

/// What a cell holds.
#[allow(clippy::large_enum_variant)] // short-lived, one per block
enum Cell {
    Leave,
    /// Rock only where it's air, fluid or replaceable.
    Fill,
    Set(BlockSpec),
}

impl SinkholePiece {
    /// The shaft's axis at ground level (the top of the hole).
    pub fn mouth(&self) -> Pos {
        [self.bottom[0], self.top, self.bottom[2]]
    }

    /// How many steps the climb has: the last one is level with the ground.
    pub fn steps(&self) -> i32 {
        (self.top - FLOOR) * CELLS_PER_RISE + 1
    }

    /// Where your feet are on climbing step k.
    pub fn step_feet(&self, k: i32) -> Pos {
        let cell = ring()[(k % RING_LEN) as usize];
        [
            self.bottom[0] + cell[0],
            ledge_y(k) + 1,
            self.bottom[2] + cell[1],
        ]
    }

    fn block_at(&self, dx: i32, y: i32, dz: i32, ring: i32, cell: Option<i32>, n: f32) -> Cell {
        if ring <= RADIUS {
            if y > self.top {
                return Cell::Set(AIR);
            }
            if let Some(cell) = cell {
                // A ledge cell carries step k = cell + 24m at ledgeY(k), one block thick under it.
                let mut k = cell;
                while k < self.steps() {
                    let ly = ledge_y(k);
                    if ly > FLOOR && (y == ly || y == ly - 1) {
                        return Cell::Set(if y > self.top - 4 {
                            BlockSpec::new("minecraft:tuff")
                        } else {
                            rock(y, n)
                        });
                    }
                    k += RING_LEN;
                }
                // Glow lichen on the wall behind, now and then.
                if y > CEILING + 3 && n < 0.12 && !(dx.abs() == RADIUS && dz.abs() == RADIUS) {
                    let ox = if dx.abs() == RADIUS { dx.signum() } else { 0 };
                    let oz = if dz.abs() == RADIUS { dz.signum() } else { 0 };
                    if let Some(out) = dir_from(ox, oz) {
                        return Cell::Set(
                            BlockSpec::new("minecraft:glow_lichen").flag(out.name(), true),
                        );
                    }
                }
            }
            return Cell::Set(AIR);
        }
        if y <= CEILING {
            return Cell::Leave; // the chasm's own walls
        }
        if ring == WALL {
            if y > self.top {
                return Cell::Set(AIR);
            }
            if y == self.top {
                return Cell::Set(BlockSpec::new("minecraft:coarse_dirt"));
            }
            if y > self.top - 6 {
                return Cell::Set(BlockSpec::new(if n < 0.55 {
                    "minecraft:tuff"
                } else {
                    "minecraft:cobbled_deepslate"
                }));
            }
            return Cell::Set(rock(y, n));
        }
        // The shell.
        if y > self.top {
            return if ring == WALL + 1 && y <= self.top + 2 {
                Cell::Set(AIR)
            } else {
                Cell::Leave
            };
        }
        if y == self.top && ring == WALL + 1 {
            return Cell::Set(BlockSpec::new("minecraft:coarse_dirt"));
        }
        if y < self.top {
            Cell::Fill
        } else {
            Cell::Leave
        }
    }
}

fn rock(y: i32, n: f32) -> BlockSpec {
    BlockSpec::new(if y < 0 {
        if n < 0.8 {
            "minecraft:deepslate"
        } else {
            "minecraft:cobbled_deepslate"
        }
    } else if n < 0.8 {
        "minecraft:stone"
    } else {
        "minecraft:andesite"
    })
}

impl Piece for SinkholePiece {
    fn kind(&self) -> &'static str {
        "rift_sinkhole"
    }

    fn bbox(&self) -> BBox {
        let [x, y, z] = self.bottom;
        BBox::new(
            [x - SHELL, y, z - SHELL],
            [x + SHELL, self.top + CLEAR_ABOVE, z + SHELL],
        )
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Bottom", self.bottom)
            .int("Top", self.top)
            .int("UX", self.ux)
            .int("UZ", self.uz)
            .long("Seed", self.seed);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let [sx, _, sz] = self.bottom;
        let ring_cells = ring();
        let chunk = c.chunk_box();
        for dx in -SHELL..=SHELL {
            for dz in -SHELL..=SHELL {
                if !chunk.contains([sx + dx, chunk.min[1], sz + dz]) {
                    continue;
                }
                let ring = dx.abs().max(dz.abs());
                let cell = if ring == RADIUS {
                    ring_cells
                        .iter()
                        .position(|&p| p == [dx, dz])
                        .map(|i| i as i32)
                } else {
                    None
                };
                for y in FLOOR + 1..=self.top + CLEAR_ABOVE {
                    let pos = [sx + dx, y, sz + dz];
                    let n = noise(self.seed, pos[0], y, pos[2]);
                    match self.block_at(dx, y, dz, ring, cell, n) {
                        Cell::Leave => {}
                        Cell::Fill => {
                            if c.probe(pos).is_some_and(|p| p.soft()) {
                                c.set(pos, rock(y, n));
                            }
                        }
                        Cell::Set(state) => c.set(pos, state),
                    }
                }
            }
        }
        // Lanterns on posts at the four corners of the lip.
        for [ox, oz] in [[-1, -1], [1, -1], [1, 1], [-1, 1]] {
            let base = [sx + ox * (WALL + 1), self.top, sz + oz * (WALL + 1)];
            c.set(base, BlockSpec::new("minecraft:cobbled_deepslate"));
            c.set(
                pos_add(base, [0, 1, 0]),
                BlockSpec::new("minecraft:cobbled_deepslate_wall"),
            );
            c.set(pos_add(base, [0, 2, 0]), BlockSpec::new(CHAIN));
            c.set(
                pos_add(base, [0, 3, 0]),
                BlockSpec::new("minecraft:lantern").flag("hanging", false),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_walks_each_cell_once_next_to_the_last() {
        let r = ring();
        assert_eq!(r.len(), RING_LEN as usize);
        for i in 0..r.len() {
            let [a, b] = r[i];
            let [c, d] = r[(i + 1) % r.len()];
            assert_eq!((a - c).abs() + (b - d).abs(), 1);
        }
        assert_eq!(r[0], [-3, -3]);
    }
}
