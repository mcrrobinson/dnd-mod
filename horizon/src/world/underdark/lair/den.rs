//! A Basilisk Den (Java `BasiliskDenStructure` / `BasiliskDenPiece`): a low dome of radius [`RADIUS`] and height
//! [`HEIGHT`] hollowed out of a cave floor of the Grey Reaches or the Faerzress Hollows, a garden of the
//! basilisk's petrified victims, a chest of their gear against the back wall and one Basilisk.

use super::{DEN_LOOT, HORIZONTAL, frame, save_oriented};
use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::petrified::{self as statues, StoneVictim as StatueKind};
use crate::world::layout::random::JavaRandom;
use crate::world::layout::site::Site;
use crate::world::layout::{Piece, PieceData, Start};
use crate::world::underdark::piece::{UnderdarkBuilder, noise, rock};
use crate::world::underdark::site::{Floors, Rules};
use std::sync::Arc;

pub const RADIUS: i32 = 10;
pub const HEIGHT: i32 = 7;
pub const SHELL: i32 = 2;
pub const FILL: i32 = 3;
pub const STATUES: i32 = 7;
pub const REMAINS: i32 = 5;
pub const MOUTH_WIDTH: i32 = 3;
pub const BASILISK_RANGE: i32 = 8;
/// The chest, local (0, 0, CHEST_B).
pub const CHEST_B: i32 = -RADIUS + 2;
const R: i32 = RADIUS + SHELL + 1;

/// A floor between y -220 and -110, flat to 3 blocks over 15 of 25 points 4 apart, with 7 blocks of air.
pub const RULES: Rules = Rules {
    min_y: -220,
    max_y: -110,
    grid: 5,
    spacing: 4,
    min_matches: 15,
    tolerance: 3,
    headroom: 7,
};

pub(super) const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:tuff",
    "minecraft:gravel",
    "minecraft:cobbled_deepslate",
    "minecraft:deepslate",
    "minecraft:bone_block",
    "minecraft:dripstone_block",
    "minecraft:skeleton_skull",
    "minecraft:cobweb",
    "minecraft:chest",
    "dndclasses:faerzress_stone",
    statues::PETRIFIED_REMAINS,
];

pub(super) fn locate(site: &mut dyn Site) -> Option<Start> {
    let found = Floors::new(site).find(RULES)?;
    let seed = site.next_long();
    let mut random = JavaRandom::new(seed);
    let front = HORIZONTAL[random.next_int_bound(4) as usize];
    Some(Start {
        pos: found.center,
        pieces: vec![Arc::new(DenPiece {
            center: found.center,
            front,
            seed: random.next_long(),
        })],
    })
}

/// The dome's height at `r` blocks out: HEIGHT in the middle, 3 at the wall.
pub fn height(r: f64) -> i32 {
    let f = r / (f64::from(RADIUS) + 2.0);
    if f >= 1.0 {
        0
    } else {
        (f64::from(HEIGHT) * (1.0 - f * f).sqrt()).floor() as i32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DenPiece {
    pub center: Pos,
    pub front: Dir,
    pub seed: i64,
}

/// The den's floor: gravel, tuff, cobbled deepslate, the odd bone block.
fn floor(n: f32) -> BlockSpec {
    BlockSpec::new(if n < 0.35 {
        "minecraft:gravel"
    } else if n < 0.6 {
        "minecraft:tuff"
    } else if n < 0.85 {
        "minecraft:cobbled_deepslate"
    } else if n < 0.95 {
        "minecraft:deepslate"
    } else {
        "minecraft:bone_block"
    })
}

/// The shell: natural rock, veined with glowing Faerzress Stone (the rock is drawn either way).
fn wall(b: &mut Builder<'_>, n: f32) -> BlockSpec {
    let rock = rock(b);
    if n < 0.1 {
        BlockSpec::new("dndclasses:faerzress_stone")
    } else {
        rock
    }
}

impl DenPiece {
    /// The chest, in the world.
    pub fn chest(&self) -> Pos {
        frame(self.center, self.front).pos(0, 0, CHEST_B)
    }

    fn bones(&self, b: &mut Builder<'_>) {
        for _ in 0..14 {
            let a = b.next_int(2 * RADIUS - 3) - RADIUS + 2;
            let c = b.next_int(2 * RADIUS - 3) - RADIUS + 2;
            let kind = b.next_int(4);
            let rotation = b.next_int(16);
            let air = b.get(a, 0, c).is_some_and(|p| p.air);
            if !air || a * a + c * c > (RADIUS - 2) * (RADIUS - 2) || a * a + c * c < 4 {
                continue;
            }
            let state = match kind {
                0 => BlockSpec::new("minecraft:skeleton_skull").int("rotation", rotation),
                1 => BlockSpec::new("minecraft:bone_block"),
                _ => BlockSpec::new("minecraft:cobweb"),
            };
            b.set(a, 0, c, state);
        }
    }
}

impl Piece for DenPiece {
    fn kind(&self) -> &'static str {
        "basilisk_den"
    }

    fn bbox(&self) -> BBox {
        frame(self.center, self.front).bbox([-R, -FILL - 1, -R], [R, HEIGHT + SHELL + 1, R])
    }

    fn save(&self, out: &mut PieceData) {
        save_oriented(out, self.center, self.front, self.seed);
    }

    fn build(&self, canvas: &mut dyn Canvas) {
        let mut b = Builder::new(canvas, self.seed, frame(self.center, self.front));
        let fill = BlockSpec::new("minecraft:tuff");
        for a in -R..=R {
            for c in -R..=R {
                let r = f64::from(a * a + c * c).sqrt();
                let mouth = c > 0 && a.abs() <= MOUTH_WIDTH / 2;
                if r <= f64::from(RADIUS) {
                    let h = height(r);
                    b.ground(a, c, FILL, h, fill, fill);
                    b.set(a, -1, c, floor(noise(self.seed, a, -1, c)));
                    for y in h + 1..=h + SHELL {
                        let w = wall(&mut b, noise(self.seed, a, y, c));
                        b.solidify(a, y, c, w);
                    }
                } else if r <= f64::from(RADIUS + SHELL) {
                    let rim = height(f64::from(RADIUS)) + SHELL;
                    for y in -FILL..=rim {
                        let w = wall(&mut b, noise(self.seed, a, y, c));
                        if mouth && (0..=2).contains(&y) {
                            if y == 0 {
                                b.ground(a, c, FILL, 2, fill, floor(noise(self.seed, a, -1, c)));
                            }
                        } else if y < 0 {
                            b.solidify(a, y, c, w);
                        } else {
                            b.set(a, y, c, w);
                        }
                    }
                }
            }
        }
        self.bones(&mut b);
        // The victims, facing the middle where the gaze caught them: mostly drow and duergar.
        let turn = b.random.next_double() * std::f64::consts::PI * 2.0;
        let middle = b.pos(0, 0, 0);
        for i in 0..STATUES {
            let angle = turn
                + std::f64::consts::PI * 2.0 * f64::from(i) / f64::from(STATUES)
                + (b.random.next_double() - 0.5) * 0.5;
            let r = 3.5 + b.random.next_double() * 4.0;
            let a = (angle.cos() * r).round() as i32;
            let c = (angle.sin() * r).round() as i32;
            let who = b.random.next_float();
            let victim = if who < 0.45 {
                StatueKind::Drow
            } else if who < 0.85 {
                StatueKind::Duergar
            } else {
                StatueKind::Adventurer
            };
            let at = b.pos(a, 0, c);
            let clear = !(c > RADIUS - 4 && a.abs() <= 1) && !(c < CHEST_B + 2 && a.abs() <= 1);
            if clear {
                statues::statue(
                    b.canvas,
                    at,
                    f64::from(middle[0]),
                    f64::from(middle[2]),
                    victim,
                    &mut b.random,
                );
            }
        }
        // Remains kneeling out by the walls.
        for _ in 0..REMAINS {
            let angle = b.random.next_double() * std::f64::consts::PI * 2.0;
            let r = f64::from(RADIUS) - 2.5 + b.random.next_double();
            let a = (angle.cos() * r).round() as i32;
            let c = (angle.sin() * r).round() as i32;
            let air = b.get(a, 0, c).is_some_and(|p| p.air);
            if air && !(c > 0 && a.abs() <= MOUTH_WIDTH) {
                b.set(a, 0, c, statues::remains_facing([a, 0, c], 0, 0));
            }
        }
        b.chest(0, 0, CHEST_B, Dir::South, DEN_LOOT);
        b.set(-1, 0, CHEST_B, BlockSpec::new("minecraft:bone_block"));
        b.set(
            1,
            0,
            CHEST_B,
            BlockSpec::new("minecraft:skeleton_skull").int("rotation", 8),
        );
        b.resident(0, 0, 0, "dndclasses:basilisk", BASILISK_RANGE, &mut |_| {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;
    use crate::world::underdark::lair::BASILISK_DEN;

    #[test]
    fn builds_a_den() {
        let mut site = FlatSite::new([0, 0], 3, -150);
        (site.min_y, site.max_y) = (-256, -65);
        let start = locate(&mut site).expect("den");
        let rec = testing::build_all(&start);
        testing::assert_declared(&BASILISK_DEN, &rec);
        testing::assert_round_trip(&BASILISK_DEN, &start);
        assert!(rec.entities.iter().any(|e| e.get("id")
            == Some(&crate::world::layout::canvas::Nbt::str(
                "dndclasses:basilisk"
            ))));
        assert!(rec.entities.iter().any(|e| e.get("id")
            == Some(&crate::world::layout::canvas::Nbt::str(
                "minecraft:armor_stand"
            ))));
        super::super::tests::assert_chunks_match(&start);
    }
}
