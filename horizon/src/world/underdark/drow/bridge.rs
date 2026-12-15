//! A web bridge between two tower tops (Java `DrowBridgePiece`): a line of Web Bridge blocks at platform height
//! from one tower's centre to another's (or to the Spire's), through the gaps it cuts in their parapets, with
//! cobweb railings and tufts hanging under it and two lanterns.

use super::FAERIE_LANTERN;
use super::WEB_BRIDGE;
use super::common::Oriented;
use super::tower::HALF as TOWER_HALF;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::UnderdarkBuilder;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgePiece {
    /// Centred on the first tower, facing south.
    pub base: Oriented,
    /// The other end, from the first.
    pub dx: i32,
    pub dz: i32,
    pub platform: i32,
}

impl BridgePiece {
    pub fn new(from: Pos, to: Pos, platform: i32, seed: i64) -> Self {
        Self {
            base: Oriented::new(from, Dir::South, seed),
            dx: to[0] - from[0],
            dz: to[2] - from[2],
            platform,
        }
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        Ok(Self {
            base: Oriented::load(f)?,
            dx: f.get_int("DX")?,
            dz: f.get_int("DZ")?,
            platform: f.get_int("Platform")?,
        })
    }

    fn cheb(cell: [i32; 2], ox: i32, oz: i32) -> i32 {
        (cell[0] - ox).abs().max((cell[1] - oz).abs())
    }
}

/// The 4-connected line of cells from (x0, z0) to (x1, z1).
pub fn line(x0: i32, z0: i32, x1: i32, z1: i32) -> Vec<[i32; 2]> {
    let ax = (x1 - x0).abs();
    let az = (z1 - z0).abs();
    let sx = (x1 - x0).signum();
    let sz = (z1 - z0).signum();
    let (mut x, mut z, mut e) = (x0, z0, 0);
    let mut cells = vec![[x, z]];
    for _ in 0..ax + az {
        let ex = e + az;
        let ez = e - ax;
        if ex.abs() < ez.abs() {
            x += sx;
            e = ex;
        } else {
            z += sz;
            e = ez;
        }
        cells.push([x, z]);
    }
    cells
}

impl Piece for BridgePiece {
    fn kind(&self) -> &'static str {
        "bridge"
    }

    fn bbox(&self) -> BBox {
        self.base.bbox(
            self.dx.min(0) - TOWER_HALF,
            self.platform - 3,
            self.dz.min(0) - TOWER_HALF,
            self.dx.max(0) + TOWER_HALF,
            self.platform + 4,
            self.dz.max(0) + TOWER_HALF,
        )
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
        out.int("DX", self.dx)
            .int("DZ", self.dz)
            .int("Platform", self.platform);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let p = self.platform;
        let (dx, dz) = (self.dx, self.dz);
        let cells = line(0, 0, dx, dz);
        let deck: HashSet<[i32; 2]> = cells.iter().copied().collect();
        let side = if dx.abs() > dz.abs() { [0, 1] } else { [1, 0] };
        // The stretch that's out in the open (past both towers' parapets).
        let open: Vec<usize> = (0..cells.len())
            .filter(|&i| Self::cheb(cells[i], 0, 0) > 3 && Self::cheb(cells[i], dx, dz) > 3)
            .collect();
        let first = open.first().map_or(-1, |&i| i as i32);
        let last = open.last().map_or(-1, |&i| i as i32);
        for (i, &cell) in cells.iter().enumerate() {
            let [a, c] = cell;
            let from_a = Self::cheb(cell, 0, 0);
            let from_b = Self::cheb(cell, dx, dz);
            if from_a <= 2 || from_b <= 2 {
                continue; // on a platform
            }
            b.clear_column(a, c, p + 1, p + 3);
            if from_a == 3 || from_b == 3 {
                continue; // the gap in the parapet; the platform's rim is the deck here
            }
            b.solidify(a, p, c, BlockSpec::new(WEB_BRIDGE));
            if first < 0 {
                continue;
            }
            let along = i as i32 - first;
            let span = last - first + 1;
            if along % 2 == 0 && from_a > 4 && from_b > 4 {
                for s in [-1, 1] {
                    let ra = a + side[0] * s;
                    let rc = c + side[1] * s;
                    if !deck.contains(&[ra, rc]) {
                        b.solidify(ra, p + 1, rc, BlockSpec::new("minecraft:cobweb"));
                    }
                }
            }
            if along > span / 3 && along < span * 2 / 3 && along % 2 == 1 {
                b.solidify(a, p - 1, c, BlockSpec::new("minecraft:cobweb"));
            }
            if along == span / 4 || along == span * 3 / 4 {
                b.hanging_lantern(a, p - 1, c, 1, FAERIE_LANTERN);
            }
        }
    }
}
