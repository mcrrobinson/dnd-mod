//! The spiral stair from the observatory floor down to the Commons (Java `ShaftPiece`): a 3 by 3 pillar of gnomish
//! brick and brass clockwork on the stair's axis, the stair winding round it one block wide (16 steps a turn),
//! a sealed wall of masonry 7 by 7, and at the top a railed opening and the pillar's clock-faced brass cap.
//! y = 0 is the burrow floor; `top` is the observatory's floor block.

use super::{CLOCKFACE, COGWORK_PANEL, GEARWALL, from_vector, masonry};
use crate::world::layout::block::{AIR, BlockSpec, stairs};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{CUT_RIVETED_BRASS, GNOMISH_BRICKS, RIVETED_BRASS};

/// The ring round the pillar, walking down from the top step (a/b; the first is by the door, then clockwise).
pub const RING: [[i32; 2]; 16] = [
    [0, 2],
    [1, 2],
    [2, 2],
    [2, 1],
    [2, 0],
    [2, -1],
    [2, -2],
    [1, -2],
    [0, -2],
    [-1, -2],
    [-2, -2],
    [-2, -1],
    [-2, 0],
    [-2, 1],
    [-2, 2],
    [-1, 2],
];
/// The pillar's brass bands, one every this many blocks up from the Commons floor.
const BAND_EVERY: i32 = 5;
const LIGHT: &str = "dndclasses:glowcrystal_amber";
/// The walls start at the Commons' ceiling.
const WALLS_FROM: i32 = super::commons::TOP;

fn b(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

/// The step `i` below the top (0 is the landing by the gap), in local a, y, b.
fn step(top: i32, i: i32) -> [i32; 3] {
    let cell = RING[(i % RING.len() as i32) as usize];
    [cell[0], top - i, cell[1]]
}

pub fn build(bd: &mut Builder, top: i32) {
    for y in -1..=top {
        for a in -3i32..=3 {
            for c in -3i32..=3 {
                let ring = a.abs().max(c.abs());
                if ring <= 1 {
                    let s = if y < 0 || y >= top {
                        GNOMISH_BRICKS.base()
                    } else {
                        pillar(a, y, c)
                    };
                    bd.set(a, y, c, s);
                } else if ring == 2 {
                    bd.set(a, y, c, if y == -1 { GNOMISH_BRICKS.base() } else { AIR });
                } else if y >= WALLS_FROM && y < top {
                    let m = masonry(bd);
                    bd.set(a, y, c, m);
                } else if y == top {
                    bd.set(a, y, c, b("minecraft:spruce_planks"));
                }
            }
        }
    }
    // The steps, each on a block of its own. Step 0, the landing by the gap, is a spruce stair onto the floor.
    let landing =
        from_vector(RING[0][0] - RING[1][0], RING[0][1] - RING[1][1]).unwrap_or(Dir::South);
    bd.set(
        RING[0][0],
        top,
        RING[0][1],
        stairs("minecraft:spruce_stairs", landing, false),
    );
    for i in 1..=top {
        let s = step(top, i);
        let up = RING[((i - 1) % 16) as usize];
        let down = RING[((i + 1) % 16) as usize];
        let climb = from_vector(up[0] - s[0], up[1] - s[2]).unwrap_or(Dir::North);
        let inward = from_vector(s[0] - down[0], s[2] - down[1]);
        bd.set(
            s[0],
            s[1],
            s[2],
            GNOMISH_BRICKS.stairs(inward.unwrap_or(climb), false),
        );
        if s[1] > 0 {
            bd.set(s[0], s[1] - 1, s[2], GNOMISH_BRICKS.base());
        }
        // An amber Glowcrystal in the pillar beside every few steps, halfway up a bay.
        if (s[1] + 1).rem_euclid(BAND_EVERY) == 2 && s[1] + 1 < top {
            let pa = s[0].clamp(-1, 1);
            let pb = s[2].clamp(-1, 1);
            bd.set(pa, s[1] + 1, pb, b(LIGHT));
        }
    }
    // The rail round the opening, open only onto the landing by the first step.
    for a in -3i32..=3 {
        for c in -3i32..=3 {
            if a.abs().max(c.abs()) == 3 && !(c == 3 && a == 0) {
                bd.set(a, top + 1, c, b("minecraft:spruce_fence"));
            }
        }
    }
    let last = RING[RING.len() - 1];
    bd.set(last[0], top + 1, last[1], b("minecraft:spruce_fence"));
    // The pillar stands a block proud of the floor: riveted brass corners and a clock face on each side,
    // brass slabs over the clocks and the copper beacon in the middle.
    for a in -1..=1 {
        for c in -1..=1 {
            if a == 0 && c == 0 {
                bd.set(a, top + 1, c, RIVETED_BRASS.base());
                bd.set(a, top + 2, c, b("minecraft:copper_block"));
            } else if let Some(side) = from_vector(a, c) {
                bd.set(a, top + 1, c, b(CLOCKFACE).facing(side));
                bd.set(a, top + 2, c, CUT_RIVETED_BRASS.slab(false));
            } else {
                bd.set(a, top + 1, c, RIVETED_BRASS.base());
            }
        }
    }
    bd.set(0, top + 3, 0, b("minecraft:lightning_rod").facing(Dir::Up));
}

/// The pillar's block at a/y/c (ring 0 or 1, 0 <= y < top).
fn pillar(a: i32, y: i32, c: i32) -> BlockSpec {
    let bay = y.rem_euclid(BAND_EVERY);
    if y == 0 {
        return RIVETED_BRASS.base();
    }
    if bay == 0 {
        return CUT_RIVETED_BRASS.base();
    }
    if a == 0 || c == 0 {
        return b(if bay == 1 || bay == BAND_EVERY - 1 {
            COGWORK_PANEL
        } else {
            GEARWALL
        });
    }
    GNOMISH_BRICKS.base()
}
