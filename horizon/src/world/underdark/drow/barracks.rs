//! An outpost's barracks (Java `DrowBarracksPiece`): a squashed Drowstone dome with a curtained door, beds on a
//! spidersilk floor, a weapon rack of armour stands and a drow mage.

use super::common::Oriented;
use super::{DROW_MAGE, FAERIE_LANTERN, SPIDERSILK_CARPET, SPIDERSILK_CURTAIN};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::builder::{Builder, item_stack};
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{DROWSTONE_BRICKS, POLISHED_FAERZRESS};
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::UnderdarkBuilder;

pub const RADIUS: i32 = 5;
/// How much flatter than a hemisphere the dome is.
const SQUASH: f64 = 1.25;
/// The rack's tunics: leather dyed near-black.
const TUNIC: i32 = 0x1E1A24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarracksPiece {
    pub base: Oriented,
}

impl BarracksPiece {
    pub fn new(center: Pos, front: Dir, seed: i64) -> Self {
        Self {
            base: Oriented::new(center, front, seed),
        }
    }
}

impl Piece for BarracksPiece {
    fn kind(&self) -> &'static str {
        "barracks"
    }

    fn bbox(&self) -> BBox {
        self.base
            .bbox(-RADIUS - 1, -1, -RADIUS - 1, RADIUS + 1, RADIUS, RADIUS + 1)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let bricks = DROWSTONE_BRICKS.base();
        let polished = POLISHED_FAERZRESS.base();
        let r = f64::from(RADIUS);
        for a in -RADIUS - 1..=RADIUS + 1 {
            for c in -RADIUS - 1..=RADIUS + 1 {
                let flat = f64::from(a * a + c * c).sqrt();
                for y in -1..=RADIUS {
                    let ys = f64::from(y) * SQUASH;
                    let d = (f64::from(a * a + c * c) + ys * ys).sqrt();
                    if y == -1 {
                        if flat <= r + 0.5 {
                            b.set(a, y, c, if flat <= r - 0.6 { bricks } else { polished });
                        }
                    } else if d <= r - 0.6 {
                        b.set(a, y, c, AIR);
                    } else if d <= r + 0.5 {
                        b.set(a, y, c, if y == 1 { polished } else { bricks });
                    }
                }
            }
        }
        // The door, with a curtain.
        for c in RADIUS - 2..=RADIUS + 1 {
            b.clear(0, 0, c);
            b.clear(0, 1, c);
        }
        b.set(0, 0, RADIUS, BlockSpec::new(SPIDERSILK_CURTAIN));
        b.set(0, 1, RADIUS, BlockSpec::new(SPIDERSILK_CURTAIN));
        // Carpet, beds, lantern.
        for a in -1..=1 {
            for c in -1..=1 {
                b.set(a, 0, c, BlockSpec::new(SPIDERSILK_CARPET));
            }
        }
        bed(&mut b, -2, -2, Dir::North);
        bed(&mut b, 0, -2, Dir::North);
        bed(&mut b, 2, -2, Dir::North);
        bed(&mut b, -3, 1, Dir::West);
        b.hanging_lantern(0, 3, 0, 1, FAERIE_LANTERN);
        // The weapon rack.
        rack(&mut b, 3, 0, 1);
        rack(&mut b, 3, 0, -1);
        b.resident(0, 0, 1, DROW_MAGE, 5, &mut |_| {});
    }
}

/// A light grey bed, its foot at a/c and its head towards `head`.
fn bed(b: &mut Builder<'_>, a: i32, c: i32, head: Dir) {
    let state = BlockSpec::new("minecraft:light_gray_bed").facing(head);
    b.set(a, 0, c, state.with("part", "foot"));
    b.set(a + head.dx(), 0, c + head.dz(), state.with("part", "head"));
}

/// An armour stand with arms, holding an iron sword and wearing a dark tunic, facing local west.
fn rack(b: &mut Builder<'_>, a: i32, y: i32, c: i32) {
    let pos = b.pos(a, y, c);
    if !b.canvas.contains(pos) {
        return;
    }
    let tunic = item_stack("minecraft:leather_chestplate", 1).with(
        "components",
        Nbt::compound().with("minecraft:dyed_color", Nbt::Int(TUNIC)),
    );
    let nbt = Nbt::compound()
        .with("id", Nbt::str("minecraft:armor_stand"))
        .with(
            "Pos",
            Nbt::List(vec![
                Nbt::Double(f64::from(pos[0]) + 0.5),
                Nbt::Double(f64::from(pos[1])),
                Nbt::Double(f64::from(pos[2]) + 0.5),
            ]),
        )
        .with(
            "Rotation",
            Nbt::List(vec![Nbt::Float(b.dir(Dir::West).yaw()), Nbt::Float(0.0)]),
        )
        .with("ShowArms", Nbt::Byte(1))
        .with(
            "equipment",
            Nbt::compound()
                .with("mainhand", item_stack("minecraft:iron_sword", 1))
                .with("chest", tunic),
        );
    b.canvas.entity(nbt);
}
