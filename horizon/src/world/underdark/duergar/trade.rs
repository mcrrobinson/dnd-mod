//! A Duergar Hold's Trade Hall, the factor's home (Java `DuergarTradePiece`), its door towards local +b: an 11 x 9
//! chamfered hall, most often with a taller counting house over the back half, a portico, an outside chimney, a
//! Greysteel counter with the factor behind it, barrels of stock and a brazier hearth.

use super::masonry::{self, Mass};
use super::{Building, FACTOR, TRADE_LOOT, duergar};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::UnderdarkBuilder;

pub const HALF_A: i32 = 5;
pub const HALF_B: i32 = 4;
/// The hall's walls' top course; the counting house's.
pub const ROOF: i32 = 5;
pub const UPPER: i32 = 9;
/// Blocks from the centre to just outside the door.
pub const DOOR: i32 = 8;
/// The counter's b.
pub const COUNTER: i32 = -1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradePiece {
    pub base: Building,
}

impl TradePiece {
    /// Where the factor lives, behind the counter.
    pub fn factor_home(&self) -> Pos {
        self.base.at(0, 0, COUNTER - 1)
    }
}

impl Piece for TradePiece {
    fn kind(&self) -> &'static str {
        "trade"
    }

    fn bbox(&self) -> BBox {
        self.base.bbox(-8, -3, -6, 7, UPPER + 4, DOOR)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let style = self.base.style();
        let upper = b.next_int(5) < 3;
        let stack = 8 + b.next_int(3);

        let mut mass = Mass::new(-HALF_A, HALF_A, -HALF_B, HALF_B)
            .add(-HALF_A, HALF_A, -HALF_B, HALF_B, 2, ROOF);
        if upper {
            mass = mass.add(-3, 3, -HALF_B, COUNTER, 0, UPPER);
        }
        masonry::build(&mut b, &mut mass, style, 3, &|a, c| {
            c == HALF_B + 1 && a.abs() <= 3
        });
        let bricks = masonry::bricks();
        let polished = BlockSpec::new("minecraft:polished_deepslate");
        let bars = BlockSpec::new("minecraft:iron_bars");

        // The door, under an arch, and the portico in front.
        for a in -1..=1 {
            for y in 0..=2 {
                b.clear(a, y, HALF_B);
            }
            b.set(a, -1, HALF_B, polished);
            b.set(a, 3, HALF_B, masonry::greysteel());
        }
        b.set(-1, 2, HALF_B, masonry::base_stairs(Dir::West, true));
        b.set(1, 2, HALF_B, masonry::base_stairs(Dir::East, true));
        for a in -3..=3 {
            for c in HALF_B + 1..=HALF_B + 2 {
                b.set(
                    a,
                    -1,
                    c,
                    if a.abs() <= 2 {
                        polished
                    } else {
                        masonry::base()
                    },
                );
                for y in 0..=3 {
                    b.set(
                        a,
                        y,
                        c,
                        if a.abs() == 3 && c == HALF_B + 2 {
                            masonry::pillar()
                        } else {
                            AIR
                        },
                    );
                }
                b.set(
                    a,
                    4,
                    c,
                    if a.abs() == 3 {
                        masonry::base()
                    } else {
                        masonry::base_slab(true)
                    },
                );
            }
            // Its roof slopes on up into the hall's.
            b.set(a, 3, HALF_B + 3, masonry::base_stairs(Dir::North, true));
            b.set(a, 4, HALF_B + 3, style.roof_stairs(Dir::North, false));
            b.set(a, 5, HALF_B + 2, style.roof_stairs(Dir::North, false));
            b.set(a, 5, HALF_B + 1, style.roof_block());
            b.set(a, 6, HALF_B + 1, style.roof_stairs(Dir::North, false));
        }
        b.hanging_lantern(0, 3, HALF_B + 1, 1, "minecraft:soul_lantern");

        // Windows: shuttered on the sides, plain either side of the door, slits in the counting house.
        masonry::window(&mut b, -3, 1, HALF_B, Dir::South, 2, false);
        masonry::window(&mut b, 3, 1, HALF_B, Dir::South, 2, false);
        masonry::window(&mut b, -HALF_A, 1, -2, Dir::West, 2, true);
        masonry::window(&mut b, HALF_A, 1, -2, Dir::East, 2, true);
        masonry::window(&mut b, HALF_A, 1, 1, Dir::East, 2, true);
        if upper {
            for a in [-1, 1] {
                b.set(a, 7, -HALF_B, bars);
                b.set(a, 8, -HALF_B, bars);
            }
            for a in [-3, 3] {
                b.set(a, 7, -2, bars);
                b.set(a, 8, -2, bars);
            }
            b.set(0, 7, COUNTER, bars);
            b.set(0, 8, COUNTER, bars);
            b.hanging_lantern(0, UPPER, -2, 3, "minecraft:soul_lantern");
        }
        // Buttresses on the back.
        let height = if upper { 6 } else { 4 };
        masonry::buttress(&mut b, -2, -HALF_B - 1, Dir::North, height);
        masonry::buttress(&mut b, 2, -HALF_B - 1, Dir::North, height);

        // The counter: Greysteel slabs on top, a brick end, a gap at the other end.
        for a in -3..=3 {
            b.set(a, 0, COUNTER, masonry::greysteel_slab(true));
        }
        b.set(-4, 0, COUNTER, bricks);
        // Barrels of stock along the back wall.
        for a in [-3, -2, 2, 3] {
            b.barrel(a, 0, -HALF_B + 1, Dir::Up, TRADE_LOOT);
        }
        b.set(0, 1, -HALF_B + 1, BlockSpec::new("minecraft:soul_lantern"));
        b.set(0, 0, -HALF_B + 1, masonry::pillar());
        // The hearth: a brazier in a brick fireplace, a basalt chimney breast, the stack outside the wall.
        b.set(-HALF_A + 1, -1, 1, bricks);
        b.set(-HALF_A + 1, 0, 1, masonry::brazier());
        b.set(-HALF_A + 1, 0, 0, masonry::brick_wall());
        b.set(-HALF_A + 1, 0, 2, masonry::brick_wall());
        b.set(-HALF_A + 1, 1, 0, masonry::base_stairs(Dir::North, true));
        b.set(-HALF_A + 1, 1, 2, masonry::base_stairs(Dir::South, true));
        for y in 2..=ROOF - 1 {
            b.set(-HALF_A + 1, y, 1, masonry::pillar());
        }
        masonry::chimney(&mut b, -HALF_A - 1, -HALF_A - 1, 0, 2, -1, stack);
        b.hanging_lantern(2, ROOF, 2, 1, "minecraft:soul_lantern");
        b.hanging_lantern(-2, ROOF, 2, 1, "minecraft:soul_lantern");
        // Braziers either side of the portico.
        b.set(-4, 0, HALF_B + 3, masonry::brazier());
        b.set(4, 0, HALF_B + 3, masonry::brazier());
        duergar(&mut b, 0, 0, COUNTER - 1, FACTOR, 3);
    }
}
