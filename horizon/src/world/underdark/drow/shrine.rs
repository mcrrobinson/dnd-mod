//! An outpost's spider shrine (Java `DrowShrinePiece`): a paved court with lantern posts, a spider idol of
//! Drowstone with crying-obsidian eyes and eight wall-block legs, an altar, a reliquary niche behind the idol
//! sealed by a Dread Ward, a poisoned dart trap on the way in, and the priestess.

use super::common::{DREAD_WARD, Oriented, obstacle, round};
use super::{DART_LAUNCHER, DROW_PRIESTESS, FAERIE_LANTERN, SHRINE_LOOT, SPIDER_SIGIL_STONE};
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{DROWSTONE_BRICKS, POLISHED_FAERZRESS};
use crate::world::layout::obstacles::Tier;
use crate::world::layout::warren::traps::{self, Trap, TrapKind};
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::UnderdarkBuilder;

pub const HALF: i32 = 5;
/// The back wall of the reliquary niche.
pub const NICHE_BACK: i32 = -9;
/// The trap's pressure plate, on the way in.
pub const TRAP_B: i32 = 7;
/// The dart trap's tier.
pub const TRAP_TIER: i32 = 2;

/// The sigil inlays' turns, laid in reading order.
pub const TURNS: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShrinePiece {
    pub base: Oriented,
}

impl ShrinePiece {
    pub fn new(center: Pos, front: Dir, seed: i64) -> Self {
        Self {
            base: Oriented::new(center, front, seed),
        }
    }

    /// Where the reliquary's chest stands.
    pub fn reliquary(&self) -> Pos {
        self.base.at(0, 0, NICHE_BACK + 1)
    }
}

/// Whether local a/y/c is inside the idol's abdomen.
pub fn in_abdomen(a: i32, y: i32, c: i32) -> bool {
    let x = f64::from(a) / 1.6;
    let h = (f64::from(y) - 2.0) / 1.4;
    let z = (f64::from(c) + 2.5) / 1.8;
    x * x + h * h + z * z <= 1.0
}

impl Piece for ShrinePiece {
    fn kind(&self) -> &'static str {
        "shrine"
    }

    fn bbox(&self) -> BBox {
        self.base
            .bbox(-HALF - 1, -2, NICHE_BACK - 1, HALF + 1, 6, TRAP_B + 1)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let bricks = DROWSTONE_BRICKS.base();
        let polished = POLISHED_FAERZRESS.base();
        // The floor, and air over it.
        for a in -HALF..=HALF {
            for c in -HALF..=HALF {
                let edge = a.abs() == HALF || c.abs() == HALF;
                b.set(a, -1, c, if edge { polished } else { bricks });
                b.clear_column(a, c, 0, 5);
            }
        }
        // The sigil inlay in front of the altar.
        let mut t = 0;
        for c in 3..=4 {
            for a in -1..=1 {
                b.set(
                    a,
                    -1,
                    c,
                    BlockSpec::new(SPIDER_SIGIL_STONE).facing(TURNS[t % TURNS.len()]),
                );
                t += 1;
            }
        }
        // Lantern posts at the corners.
        for a in [-HALF, HALF] {
            for c in [-HALF, HALF] {
                b.set(a, 0, c, DROWSTONE_BRICKS.pillar(Axis::Y));
                b.set(a, 1, c, DROWSTONE_BRICKS.pillar(Axis::Y));
                b.standing_lantern(a, 2, c, FAERIE_LANTERN);
            }
        }
        idol(&mut b, bricks, polished);
        // The altar.
        b.set(0, 0, 2, polished);
        b.set(-1, 0, 2, DROWSTONE_BRICKS.stairs(Dir::East, true));
        b.set(1, 0, 2, DROWSTONE_BRICKS.stairs(Dir::West, true));
        b.standing_lantern(0, 1, 2, FAERIE_LANTERN);
        niche(&mut b, bricks);
        trap(&mut b);
        b.resident(2, 0, 3, DROW_PRIESTESS, 6, &mut |_| {});
    }
}

fn idol(b: &mut Builder<'_>, bricks: BlockSpec, polished: BlockSpec) {
    for a in -2i32..=2 {
        for c in -3..=0 {
            b.set(a, 0, c, polished);
        }
    }
    // The abdomen: an egg of Drowstone, its top smoothed with Polished Faerzress.
    for a in -2i32..=2 {
        for y in 1..=4 {
            for c in -5..=0 {
                if in_abdomen(a, y, c) {
                    b.set(
                        a,
                        y,
                        c,
                        if in_abdomen(a, y + 1, c) {
                            bricks
                        } else {
                            polished
                        },
                    );
                }
            }
        }
    }
    // The head, and its eyes.
    for a in -1..=1 {
        for y in 1..=2 {
            b.set(a, y, 1, bricks);
            b.set(a, y, 0, bricks);
        }
    }
    b.set(-1, 2, 1, BlockSpec::new("minecraft:crying_obsidian"));
    b.set(1, 2, 1, BlockSpec::new("minecraft:crying_obsidian"));
    // Eight legs: from the body's side up to a knee and out and down to a foot on the floor.
    let legs = [[0, 2], [-1, 0], [-2, -2], [-3, -4]];
    let wall = DROWSTONE_BRICKS.wall();
    for side in [-1, 1] {
        for leg in legs {
            let kc = f64::from(leg[0] + leg[1]) / 2.0;
            let s = f64::from(side);
            limb(b, wall, s * 2.0, 2.0, f64::from(leg[0]), s * 3.0, 4.0, kc);
            limb(b, wall, s * 3.0, 4.0, kc, s * 5.0, 0.0, f64::from(leg[1]));
        }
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
        if a.abs() > 2 || y > 0 {
            b.set(a, y, c, wall);
        }
    }
}

fn niche(b: &mut Builder<'_>, bricks: BlockSpec) {
    for a in -2i32..=2 {
        for c in NICHE_BACK..=-HALF {
            for y in -1..=3 {
                let shell = y == -1 || y == 3 || a.abs() == 2 || c == NICHE_BACK;
                if c == -HALF {
                    continue; // the archway, below
                }
                b.set(a, y, c, if shell { bricks } else { AIR });
            }
        }
    }
    b.set(
        0,
        1,
        NICHE_BACK,
        BlockSpec::new(SPIDER_SIGIL_STONE).facing(Dir::South),
    );
    b.hanging_lantern(0, 2, NICHE_BACK + 2, 1, FAERIE_LANTERN);
    b.chest(0, 0, NICHE_BACK + 1, Dir::South, SHRINE_LOOT);
    // The archway: open 3 wide and 3 high, the ward stones round it.
    let group = b.next_long();
    for a in -2i32..=2 {
        for y in 0..=3 {
            if a.abs() == 2 || y == 3 {
                obstacle(b, a, y, -HALF, DREAD_WARD, Tier::Medium, false, group);
            } else {
                b.clear(a, y, -HALF);
            }
        }
    }
}

fn trap(b: &mut Builder<'_>) {
    let la = 3;
    b.set(la, 0, TRAP_B, DROWSTONE_BRICKS.base());
    b.set(
        la,
        1,
        TRAP_B,
        BlockSpec::new(DART_LAUNCHER).facing(Dir::West),
    );
    b.set(la, 2, TRAP_B, DROWSTONE_BRICKS.wall());
    let plate = b.pos(0, -1, TRAP_B);
    if !b.canvas.contains(plate) {
        return;
    }
    let launcher = [b.pos(la, 1, TRAP_B)];
    let trap = Trap {
        linked: &launcher,
        drow_poison: true,
        ..Trap::new(TrapKind::Dart, TRAP_TIER)
    };
    traps::setup(b.canvas, plate, &trap);
}
