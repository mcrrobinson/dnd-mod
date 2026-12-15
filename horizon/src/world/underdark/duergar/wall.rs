//! A Duergar Hold's curtain wall and gatehouse (Java `DuergarWallPiece`), in the hold's own coordinates (gate
//! towards +b): two-thick forge-brick walls 6 high with Greysteel battlements round the land side, buttresses,
//! corner towers, two bastions flanking the gatehouse, and the gatehouse itself with its Greysteel portcullis worked
//! by a lever in the room over the passage, and two arbalesters on its roof.

use super::grounds::clear_at;
use super::masonry::{self, Mass};
use super::{ARBALESTER, LAKE_A1, LAKE_A2, WALL_BACK, WALL_FRONT, WALL_SIDE, duergar};
use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::GREYSTEEL_PLATE;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::drow::common::{HORIZONTAL_NESW, Oriented};
use crate::world::underdark::piece::UnderdarkBuilder;

/// The wall's height: bricks to 4, the Greysteel band at 5, battlements at 6.
pub const HEIGHT: i32 = 6;
/// The gatehouse: |a| up to this, b from `GATE_IN` to `GATE_OUT`.
pub const GATE_HALF: i32 = 4;
pub const GATE_IN: i32 = 23;
pub const GATE_OUT: i32 = 27;
/// The portcullis's b.
pub const GATE_B: i32 = 25;
/// The lever room's floor (the lintel's y).
pub const LINTEL: i32 = 2;
/// The gatehouse roof.
pub const ROOF: i32 = 7;
pub const LEVER_A: i32 = -2;
pub const LADDER_A: i32 = 3;
pub const LADDER_B: i32 = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WallPiece {
    pub base: Oriented,
}

impl WallPiece {
    /// Portcullis trapdoor `i` (0-2, a = i - 1), in the world.
    pub fn portcullis(&self, i: i32) -> Pos {
        self.base.at(i - 1, 1, GATE_B)
    }

    /// The lever, in the world.
    pub fn lever(&self) -> Pos {
        self.base.at(LEVER_A, LINTEL + 1, GATE_B)
    }
}

/// Air at hold-local a/y/b, but only inside the air the grounds cleared: higher up it would cut pockets into the
/// cave's rock where a later lava spring could open.
fn air(b: &mut Builder<'_>, a: i32, y: i32, c: i32) {
    if y <= clear_at(a.abs().max(c.abs())) {
        masonry::open_air(b, a, y, c);
    }
}

fn merlon(b: &mut Builder<'_>, a: i32, y: i32, c: i32, merlon: bool, state: BlockSpec) {
    if merlon {
        b.set(a, y, c, state);
    } else {
        air(b, a, y, c);
    }
}

/// Whether hold-local a/b is part of the curtain wall's two rows.
fn curtain(a: i32, c: i32) -> bool {
    let front = (c == WALL_FRONT || c == WALL_FRONT + 1) && a.abs() <= WALL_SIDE + 1;
    let sides =
        (a.abs() == WALL_SIDE || a.abs() == WALL_SIDE + 1) && (WALL_BACK..=WALL_FRONT).contains(&c);
    let back = (c == WALL_BACK || c == WALL_BACK + 1) && a.abs() <= WALL_SIDE;
    front || sides || back
}

/// A solid tower over a1..a2 / c1..c2 with its corners chamfered by `cut`, `top` high, with a battered skirt, an
/// overhanging crown of Greysteel merlons, slit windows and a brazier on the roof.
fn tower(b: &mut Builder<'_>, a1: i32, a2: i32, c1: i32, c2: i32, cut: i32, top: i32) {
    let mass = Mass::new(a1, a2, c1, c2).add(a1, a2, c1, c2, cut, top);
    for a in a1 - 1..=a2 + 1 {
        for c in c1 - 1..=c2 + 1 {
            if mass.contains(a, c) {
                for y in -1..=top {
                    let state = if y <= 1 {
                        masonry::base()
                    } else if y == top || y == top - 3 {
                        masonry::greysteel()
                    } else if mass.wall(a, y, c) && mass.corner(a, y, c) {
                        masonry::pillar()
                    } else {
                        masonry::bricks()
                    };
                    b.set(a, y, c, state);
                }
                air(b, a, top + 1, c);
                air(b, a, top + 2, c);
                continue;
            }
            let mut inward = None;
            for d in HORIZONTAL_NESW {
                if mass.contains(a + d.dx(), c + d.dz()) {
                    inward = Some(d);
                }
            }
            if inward.is_none() {
                'diag: for da in [-1, 1] {
                    for dc in [-1, 1] {
                        if mass.contains(a + da, c + dc) {
                            inward = Some(if da > 0 { Dir::East } else { Dir::West });
                            break 'diag;
                        }
                    }
                }
            }
            let Some(inward) = inward else {
                continue;
            };
            if !curtain(a, c) && !(a.abs() <= GATE_HALF && (GATE_IN..=GATE_OUT).contains(&c)) {
                b.set(a, -1, c, masonry::base());
                b.set(a, 0, c, masonry::base());
                b.set(a, 1, c, masonry::base_stairs(inward, false));
            }
            b.set(a, top - 1, c, masonry::base_stairs(inward, true));
            b.set(a, top, c, masonry::greysteel());
            merlon(
                b,
                a,
                top + 1,
                c,
                (a + c).rem_euclid(2) == 0,
                masonry::greysteel(),
            );
            air(b, a, top + 2, c);
        }
    }
    // Slits on every face, halfway up.
    let am = (a1 + a2) / 2;
    let cm = (c1 + c2) / 2;
    let bars = BlockSpec::new("minecraft:iron_bars");
    for y in top / 2..=top / 2 + 1 {
        b.set(a1, y, cm, bars);
        b.set(a2, y, cm, bars);
        b.set(am, y, c1, bars);
        b.set(am, y, c2, bars);
    }
    b.set(am, top + 1, cm, masonry::brazier());
}

/// One column of the wall: bricks to 4, a band at 5 (Greysteel outside), a battlement on the outer row.
fn wall(b: &mut Builder<'_>, a: i32, c: i32, outer: bool) {
    let bricks = masonry::bricks();
    let greysteel = masonry::greysteel();
    for y in -1..HEIGHT - 1 {
        b.set(a, y, c, bricks);
    }
    b.set(a, HEIGHT - 1, c, if outer { greysteel } else { bricks });
    if outer && (a + c).rem_euclid(2) == 0 {
        b.set(a, HEIGHT, c, greysteel);
    } else {
        b.clear(a, HEIGHT, c);
    }
}

fn gatehouse(b: &mut Builder<'_>) {
    let bricks = masonry::bricks();
    let greysteel = masonry::greysteel();
    let h = GATE_HALF;
    for a in -h..=h {
        for c in GATE_IN..=GATE_OUT {
            let edge = a.abs() == h || c == GATE_IN || c == GATE_OUT;
            for y in -1..=ROOF {
                let state = if edge && y <= 1 {
                    masonry::base()
                } else if edge && (y == 3 || y == 5) {
                    greysteel
                } else {
                    bricks
                };
                b.set(a, y, c, state);
            }
            merlon(
                b,
                a,
                ROOF + 1,
                c,
                edge && (a + c).rem_euclid(2) == 0,
                greysteel,
            );
            air(b, a, ROOF + 2, c);
            air(b, a, ROOF + 3, c);
        }
    }
    // The passage, its road and lintel.
    for c in GATE_IN..=GATE_OUT {
        for a in -1..=1 {
            let road = if (a + c).rem_euclid(3) == 0 {
                "minecraft:polished_deepslate"
            } else {
                "minecraft:smooth_basalt"
            };
            b.set(a, -1, c, BlockSpec::new(road));
            b.clear(a, 0, c);
            b.clear(a, 1, c);
            b.set(a, LINTEL, c, if c == GATE_B { greysteel } else { bricks });
        }
    }
    // Machicolations overhang the gate on corbels, and a hood on basalt posts frames the arch.
    for a in -h..=h {
        let c = GATE_OUT + 1;
        b.set(a, ROOF - 2, c, masonry::base_stairs(Dir::North, true));
        b.set(a, ROOF - 1, c, bricks);
        b.set(a, ROOF, c, greysteel);
        merlon(b, a, ROOF + 1, c, a.rem_euclid(2) == 0, greysteel);
        if a.abs() <= 2 {
            b.set(
                a,
                LINTEL,
                c,
                if a.abs() == 2 {
                    masonry::base()
                } else {
                    masonry::base_stairs(Dir::North, true)
                },
            );
            b.set(a, LINTEL + 1, c, masonry::base_stairs(Dir::North, false));
        }
        if a.abs() <= 1 {
            b.set(
                a,
                LINTEL,
                GATE_IN - 1,
                masonry::base_stairs(Dir::South, true),
            );
        }
    }
    for a in [-2, 2] {
        b.set(a, 0, GATE_OUT + 1, masonry::pillar());
        b.set(a, 1, GATE_OUT + 1, masonry::pillar());
    }
    // The portcullis: open (standing against each cell's west side) while the lever is on.
    let trapdoor = GREYSTEEL_PLATE
        .trapdoor(Dir::East, false)
        .flag("open", true)
        .flag("powered", true);
    for a in -1..=1 {
        b.set(a, 1, GATE_B, trapdoor);
    }
    // The lever room over the passage.
    for a in -h + 1..=LADDER_A - 1 {
        for c in GATE_IN + 1..=GATE_OUT - 1 {
            for y in LINTEL + 1..=ROOF - 1 {
                b.clear(a, y, c);
            }
        }
    }
    b.set(
        LEVER_A,
        LINTEL + 1,
        GATE_B,
        BlockSpec::new("minecraft:lever")
            .with("face", "floor")
            .facing(Dir::North)
            .flag("powered", true),
    );
    for a in -1..=1 {
        b.set(
            a,
            LINTEL + 1,
            GATE_B,
            BlockSpec::new("minecraft:redstone_wire")
                .with("east", "side")
                .with("west", "side")
                .int("power", 14 - a),
        );
    }
    b.hanging_lantern(0, ROOF - 1, GATE_B - 1, 1, "minecraft:soul_lantern");
    // The ladder from the yard-side door to the roof.
    b.clear(LADDER_A, 0, GATE_IN);
    b.clear(LADDER_A, 1, GATE_IN);
    let ladder = BlockSpec::new("minecraft:ladder").facing(Dir::North);
    for y in 0..=ROOF {
        b.set(LADDER_A, y, LADDER_B, ladder);
    }
    // Braziers flanking the gate outside and in.
    for a in [-3, 3] {
        b.set(a, 0, GATE_OUT + 1, masonry::brazier());
    }
    b.set(-3, 0, GATE_IN - 1, masonry::brazier());
    // Two arbalesters on the roof.
    duergar(b, -2, ROOF + 1, GATE_B, ARBALESTER, 2);
    duergar(b, 1, ROOF + 1, GATE_B + 1, ARBALESTER, 2);
}

impl Piece for WallPiece {
    fn kind(&self) -> &'static str {
        "wall"
    }

    fn bbox(&self) -> BBox {
        self.base.bbox(
            -WALL_SIDE - 4,
            -1,
            WALL_BACK - 3,
            WALL_SIDE + 4,
            ROOF + 5,
            GATE_OUT + 2,
        )
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let side = WALL_SIDE;
        // Front, either side of the gatehouse.
        for a in -side - 1..=side + 1 {
            if a.abs() > GATE_HALF {
                wall(&mut b, a, WALL_FRONT, false);
                wall(&mut b, a, WALL_FRONT + 1, true);
            }
        }
        // Sides.
        for c in WALL_BACK..=WALL_FRONT - 1 {
            wall(&mut b, -side, c, false);
            wall(&mut b, -side - 1, c, true);
            wall(&mut b, side, c, false);
            wall(&mut b, side + 1, c, true);
        }
        // Back, up to the lake's shore.
        for a in -side + 1..=side - 1 {
            if !(LAKE_A1 - 1..=LAKE_A2 + 1).contains(&a) {
                wall(&mut b, a, WALL_BACK + 1, false);
                wall(&mut b, a, WALL_BACK, true);
            }
        }
        // Buttresses along the outside.
        for a in [-17, -11, 11, 17] {
            masonry::buttress(&mut b, a, WALL_FRONT + 2, Dir::South, HEIGHT - 2);
        }
        for c in [-8, 0, 8, 16] {
            masonry::buttress(&mut b, -side - 2, c, Dir::West, HEIGHT - 2);
            masonry::buttress(&mut b, side + 2, c, Dir::East, HEIGHT - 2);
        }
        for a in [-20, -14, 14, 20] {
            masonry::buttress(&mut b, a, WALL_BACK - 1, Dir::North, HEIGHT - 2);
        }
        // Towers on the four corners, and two bastions flanking the gate.
        let tower_top = 9 + b.next_int(2);
        for s in [-1, 1] {
            tower(
                &mut b,
                s * (side + 1) - 2,
                s * (side + 1) + 2,
                WALL_FRONT - 1,
                WALL_FRONT + 3,
                1,
                tower_top,
            );
            tower(
                &mut b,
                s * (side + 1) - 2,
                s * (side + 1) + 2,
                WALL_BACK - 2,
                WALL_BACK + 2,
                1,
                tower_top,
            );
            let (x1, x2) = (s * (GATE_HALF + 1), s * (GATE_HALF + 4));
            tower(
                &mut b,
                x1.min(x2),
                x1.max(x2),
                GATE_IN + 1,
                GATE_OUT + 1,
                2,
                ROOF + 1,
            );
        }
        gatehouse(&mut b);
    }
}
