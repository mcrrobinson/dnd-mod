//! A Duergar Hold's Taskmaster's tower by the lava (Java `DuergarTowerPiece`), its door towards local +b: a 7 x 7
//! tower with cut corners, a battered foot and an overhanging crown; a guard room, the vault behind a Locked Door
//! on the first floor with the strongbox, and the Taskmaster's quarters on top, often with a balcony and gibbet.

use super::masonry;
use super::{ARBALESTER, Building, CHAIN_CAGE, STRONGBOX_LOOT, TASKMASTER, duergar};
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::obstacles::Tier;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::drow::common::{self, BARREL_UP, LOCKED_DOOR};
use crate::world::underdark::piece::{CHAIN, UnderdarkBuilder};

pub const HALF: i32 = 3;
/// The first floor's and the top floor's y, and the roof's.
pub const FIRST: i32 = 4;
pub const TOP: i32 = 9;
pub const ROOF: i32 = 14;
/// Blocks from the centre to just outside the door.
pub const DOOR: i32 = HALF + 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TowerPiece {
    pub base: Building,
}

impl TowerPiece {
    pub fn vault_door(&self) -> Pos {
        self.base.at(-1, FIRST + 1, 0)
    }

    pub fn strongbox(&self) -> Pos {
        self.base.at(-2, FIRST + 1, -2)
    }
}

fn inside(a: i32, c: i32) -> bool {
    a.abs() <= HALF && c.abs() <= HALF && !(a.abs() == HALF && c.abs() == HALF)
}

fn ring(a: i32, c: i32) -> bool {
    if inside(a, c) {
        return false;
    }
    (-1..=1).any(|da| (-1..=1).any(|dc| inside(a + da, c + dc)))
}

fn inward(a: i32, c: i32) -> Dir {
    if a.abs() > c.abs() {
        if a > 0 { Dir::West } else { Dir::East }
    } else if c > 0 {
        Dir::North
    } else {
        Dir::South
    }
}

impl Piece for TowerPiece {
    fn kind(&self) -> &'static str {
        "tower"
    }

    fn bbox(&self) -> BBox {
        self.base
            .bbox(-HALF - 2, -1, -HALF - 1, HALF + 1, ROOF + 3, HALF + 2)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let bricks = masonry::bricks();
        let greysteel = masonry::greysteel();
        let pillar = masonry::pillar();
        let bars = BlockSpec::new("minecraft:iron_bars");
        let soul = "minecraft:soul_lantern";
        let balcony = b.next_int(4) != 0;
        let pinnacles = b.next_bool();
        let span = HALF + 1;
        for a in -span..=span {
            for c in -span..=span {
                if inside(a, c) {
                    let wall = a.abs() == HALF || c.abs() == HALF;
                    let corner = a.abs() >= HALF - 1 && c.abs() >= HALF - 1 && wall;
                    for y in -1..=ROOF {
                        if wall {
                            let state = if y <= 1 {
                                masonry::base()
                            } else if y == FIRST || y == TOP || y == ROOF {
                                greysteel
                            } else if corner {
                                pillar
                            } else {
                                bricks
                            };
                            b.set(a, y, c, state);
                        } else if y == -1 || y == FIRST || y == TOP {
                            b.set(
                                a,
                                y,
                                c,
                                if y == -1 {
                                    BlockSpec::new("minecraft:deepslate_tiles")
                                } else {
                                    bricks
                                },
                            );
                        } else if y == ROOF {
                            b.set(a, y, c, greysteel);
                        } else {
                            b.clear(a, y, c);
                        }
                    }
                    masonry::open_air(&mut b, a, ROOF + 1, c);
                } else if ring(a, c) {
                    // The battered foot and the overhanging crown.
                    let inward = inward(a, c);
                    b.set(a, -1, c, masonry::base());
                    b.set(a, 0, c, masonry::base());
                    b.set(a, 1, c, masonry::base_stairs(inward, false));
                    b.set(a, ROOF - 2, c, masonry::base_stairs(inward, true));
                    b.set(a, ROOF - 1, c, bricks);
                    b.set(a, ROOF, c, greysteel);
                    let notch = a.abs() == HALF && c.abs() == HALF;
                    if notch {
                        b.set(a, ROOF + 1, c, greysteel);
                        b.set(
                            a,
                            ROOF + 2,
                            c,
                            if pinnacles {
                                masonry::brazier()
                            } else {
                                masonry::brick_wall()
                            },
                        );
                    } else {
                        masonry::merlon(
                            &mut b,
                            a,
                            ROOF + 1,
                            c,
                            (a + c).rem_euclid(2) == 0,
                            greysteel,
                        );
                    }
                }
                masonry::open_air(&mut b, a, ROOF + 2, c);
                masonry::open_air(&mut b, a, ROOF + 3, c);
            }
        }
        // The door, recessed in a portal, and the windows.
        masonry::portal(&mut b, 0, 0, 2, HALF);
        b.set(0, FIRST + 2, -HALF, bars);
        b.set(HALF, FIRST + 2, 0, bars);
        b.set(HALF, FIRST + 3, 0, bars);
        b.set(-HALF, FIRST + 2, 1, bars);
        b.set(1, FIRST + 2, HALF, bars);
        b.set(HALF + 1, FIRST + 2, -1, masonry::shutter(Dir::East));
        b.set(HALF + 1, FIRST + 3, -1, masonry::shutter(Dir::East));
        b.set(HALF + 1, FIRST + 2, 1, masonry::shutter(Dir::East));
        b.set(HALF + 1, FIRST + 3, 1, masonry::shutter(Dir::East));
        for y in TOP + 1..=TOP + 2 {
            b.set(0, y, -HALF, bars);
            b.set(HALF, y, 0, bars);
            b.set(1, y, HALF, bars);
            b.set(-1, y, HALF, bars);
        }
        b.set(-1, TOP + 2, -HALF, bars);
        b.set(1, TOP + 2, -HALF, bars);
        if balcony {
            // A balcony off the Taskmaster's floor towards the lake, a gibbet cage hanging under it.
            for c in -1..=1 {
                for a in -HALF - 2..=-HALF - 1 {
                    b.set(a, TOP, c, masonry::base());
                    b.set(a, TOP - 1, c, masonry::base_stairs(Dir::East, true));
                    b.clear(a, TOP + 1, c);
                    b.clear(a, TOP + 2, c);
                }
                b.set(-HALF - 2, TOP + 1, c, masonry::brick_wall());
            }
            for a in -HALF - 2..=-HALF - 1 {
                b.set(a, TOP + 1, -2, masonry::brick_wall());
                b.set(a, TOP + 1, 2, masonry::brick_wall());
            }
            b.clear(-HALF, TOP + 1, 0);
            b.clear(-HALF, TOP + 2, 0);
            b.set(-HALF - 2, TOP - 2, 1, BlockSpec::new(CHAIN));
            b.set(-HALF - 2, TOP - 3, 1, BlockSpec::new(CHAIN_CAGE));
            b.set(-HALF - 2, TOP + 2, -1, BlockSpec::new(soul));
        } else {
            b.set(-HALF, TOP + 1, 0, bars);
            b.set(-HALF, TOP + 2, 0, bars);
        }
        // A brazier beside the door.
        b.set(-2, 0, HALF + 2, masonry::brazier());
        // The ladder up the back corner, through every floor and the roof.
        let ladder = BlockSpec::new("minecraft:ladder").facing(Dir::South);
        for y in 0..=ROOF {
            b.set(2, y, -2, ladder);
        }
        // Ground floor: the guard room.
        b.set(-2, 0, -2, BARREL_UP);
        b.set(-2, 1, -2, BARREL_UP);
        b.set(-2, 0, -1, BARREL_UP);
        b.set(-2, 0, 2, masonry::brazier());
        b.hanging_lantern(0, FIRST - 1, 0, 1, soul);
        // First floor: the vault in the back left corner, behind a Locked Door.
        for y in FIRST + 1..TOP {
            b.set(0, y, -2, bricks);
            b.set(0, y, -1, bricks);
            b.set(0, y, 0, bricks);
            b.set(-2, y, 0, bricks);
            b.set(-1, y, 0, bricks);
        }
        b.chest(-2, FIRST + 1, -2, Dir::South, STRONGBOX_LOOT);
        b.set(-1, FIRST + 1, -2, BlockSpec::new("minecraft:gold_block"));
        let group = b.next_long();
        for y in FIRST + 1..=FIRST + 2 {
            common::obstacle(&mut b, -1, y, 0, LOCKED_DOOR, Tier::Hard, false, group);
        }
        b.hanging_lantern(1, TOP - 1, 1, 1, soul);
        // Top floor: the Taskmaster's quarters.
        let bed = BlockSpec::new("minecraft:red_bed").facing(Dir::South);
        b.set(-2, TOP + 1, 1, bed.with("part", "foot"));
        b.set(-2, TOP + 1, 2, bed.with("part", "head"));
        b.set(2, TOP + 1, 2, masonry::brazier());
        b.set(-2, TOP + 1, -2, BARREL_UP);
        b.set(0, TOP + 1, 2, masonry::greysteel_slab(true));
        b.hanging_lantern(0, ROOF - 1, -1, 1, soul);
        duergar(&mut b, 0, TOP + 1, 0, TASKMASTER, 3);
        if b.next_bool() {
            duergar(&mut b, 0, ROOF + 1, 0, ARBALESTER, 2);
        }
    }
}
