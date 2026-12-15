//! An outpost's captive pen (Java `DrowPenPiece`): a Drowstone block of three barred cells with locked cage
//! doors, one or two captives kneeling in the first cells and a beast chained in the third.

use super::common::Oriented;
use super::{CHAIN_CAGE, FAERIE_LANTERN};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::DROWSTONE_BRICKS;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::{CHAIN, UnderdarkBuilder};

/// How far the cells reach back from the middle, and forward to the bars.
pub const DEPTH: i32 = 2;
/// Each cell's left (low a) column.
pub const CELLS: [i32; 3] = [-4, -1, 2];
/// Who the drow keep captive: a hobbit, a mountain dwarf or a wood elf.
pub const CAPTIVES: [&str; 3] = [
    "dndclasses:hobbit",
    "dndclasses:mountain_dwarf",
    "dndclasses:wood_elf",
];
/// `#dndclasses:underdark/pen_beasts`, in the tag's order.
// TODO(merge): data — the Java read the entity tag at build time; keep this in step with the tag's JSON.
pub const PEN_BEASTS: [&str; 2] = ["minecraft:spider", "dndclasses:troll"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PenPiece {
    pub base: Oriented,
}

impl PenPiece {
    pub fn new(center: Pos, front: Dir, seed: i64) -> Self {
        Self {
            base: Oriented::new(center, front, seed),
        }
    }

    /// The cage door of cell `i`.
    pub fn gate(&self, i: usize) -> Pos {
        self.base.at(CELLS[i] + 1, 0, DEPTH)
    }
}

fn is_gate(a: i32) -> bool {
    CELLS.iter().any(|left| a == left + 1)
}

impl Piece for PenPiece {
    fn kind(&self) -> &'static str {
        "pen"
    }

    fn bbox(&self) -> BBox {
        self.base.bbox(-6, -1, -DEPTH - 1, 5, 4, DEPTH + 1)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let bricks = DROWSTONE_BRICKS.base();
        let bars = BlockSpec::new("minecraft:iron_bars");
        let gate = BlockSpec::new(CHAIN_CAGE)
            .facing(Dir::South)
            .flag("locked", true);
        for a in -5..=4 {
            for c in -DEPTH..=DEPTH {
                for y in -1..=3 {
                    let state = if y == -1 || y == 3 || a == -5 || a == 4 || c == -DEPTH {
                        bricks
                    } else if c == DEPTH {
                        if is_gate(a) { gate } else { bars }
                    } else if a == -2 || a == 1 {
                        bars
                    } else {
                        AIR
                    };
                    b.set(a, y, c, state);
                }
            }
        }
        // Chains hanging in the back corners, and lanterns on the roof.
        for left in CELLS {
            b.set(left, 2, -1, BlockSpec::new(CHAIN));
        }
        b.standing_lantern(-5, 4, DEPTH, FAERIE_LANTERN);
        b.standing_lantern(4, 4, DEPTH, FAERIE_LANTERN);
        // The captives, and the beast.
        let first = CAPTIVES[b.next_int(CAPTIVES.len() as i32) as usize];
        let second = CAPTIVES[b.next_int(CAPTIVES.len() as i32) as usize];
        let two = b.next_bool();
        b.captive(CELLS[0] + 1, 0, 0, first, Dir::South);
        if two {
            b.captive(CELLS[1] + 1, 0, 0, second, Dir::South);
        }
        let roll = b.next_int(PEN_BEASTS.len().max(1) as i32) as usize;
        b.resident(CELLS[2], 0, 0, PEN_BEASTS[roll], 1, &mut |_| {});
    }
}
