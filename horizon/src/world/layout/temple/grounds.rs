//! The terrace, grand stair, courtyard and training yard (Java `TerracePiece`, `GrandStairPiece`,
//! `CourtyardPiece`, `TrainingYardPiece`).

use super::statue::{GREAT_DEPTH, GREAT_WIDTH, SETBACK, plinth_depth, plinth_width};
use super::{
    Ancestry, BACK, COURT_DEPTH, COURT_WIDTH, DEPTH, EMBER_BRAZIER, SIDE_WIDTH, SPARRING_POST,
    TEMPLAR, WIDTH, dragonborn, foundation, masonry, paper_lantern, relief,
};
use crate::world::layout::block::{BlockSpec, lantern, stairs};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::TEMPLE_LACQUER_PLANKS;

fn b_(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

// --- Terrace ------------------------------------------------------------------------------------------------

/// How high above the floor the slope is cut away.
pub const TERRACE_CLEAR: i32 = 13;
/// The gap in the front parapet where the grand stair arrives (local x).
const GAP_MIN: i32 = WIDTH / 2 - 3;
const GAP_MAX: i32 = WIDTH / 2 + 3;

/// The terrace the temple stands on: levelled to one floor, built up beneath and faced with deepslate bricks,
/// a low parapet along the open edges.
pub fn terrace(b: &mut Builder) {
    let fill = b_("minecraft:cobbled_deepslate");
    let face = b_("minecraft:deepslate_bricks");
    for x in 0..WIDTH {
        for z in 0..DEPTH {
            let edge = x == 0 || z == 0 || x == WIDTH - 1 || z == DEPTH - 1;
            foundation(b, x, 0, z, if edge { face } else { fill });
            let top = if edge {
                "minecraft:polished_blackstone_bricks"
            } else if (x + z) % 7 == 0 {
                "minecraft:chiseled_deepslate"
            } else {
                "minecraft:polished_deepslate"
            };
            b.set(x, 0, z, b_(top));
            b.air(x, 1, z, x, TERRACE_CLEAR, z);
        }
    }
    // A parapet along the open edges: the front (but for the stair) and the yard's outer side and back.
    let wall = b_("minecraft:polished_blackstone_brick_wall");
    let gilded = b_("minecraft:gilded_blackstone");
    for x in 0..WIDTH {
        if !(GAP_MIN..=GAP_MAX).contains(&x) {
            b.set(x, 1, 0, if x % 6 == 0 { gilded } else { wall });
        }
    }
    for z in 1..DEPTH {
        b.set(0, 1, z, if z % 6 == 0 { gilded } else { wall });
    }
    for x in 1..SIDE_WIDTH {
        b.set(x, 1, DEPTH - 1, wall);
    }
    // Incense braziers at the front corners, so the temple shows from the valley at night.
    for x in [0, WIDTH - 1] {
        b.set(x, 1, 0, gilded);
        b.set(x, 2, 0, b_(EMBER_BRAZIER));
    }
}

// --- Grand stair --------------------------------------------------------------------------------------------

pub const STAIR_WIDTH: i32 = 7;
pub const STAIR_HEADROOM: i32 = 5;

/// The grand stair from the foot of the slope up to the courtyard: 5 wide, one step up per block.
pub fn stair(b: &mut Builder, rise: i32) {
    let fill = b_("minecraft:cobbled_deepslate");
    let rail = b_("minecraft:polished_blackstone_brick_wall");
    let bricks = b_("minecraft:polished_blackstone_bricks");
    for z in 0..=rise {
        for x in 0..STAIR_WIDTH {
            foundation(b, x, 0, z, fill);
            let wall = x == 0 || x == STAIR_WIDTH - 1;
            // Solid under the step, the step itself, and clear air above it.
            for y in 0..z {
                let block = if wall { bricks } else { masonry(b) };
                b.set(x, y, z, block);
            }
            if wall {
                b.set(x, z, z, bricks);
                let post = z % 4 == 0;
                let cap = if !post {
                    rail
                } else if z == 0 {
                    b_("minecraft:gilded_blackstone")
                } else {
                    relief(if x == 0 { Dir::East } else { Dir::West })
                };
                b.set(x, z + 1, z, cap);
                b.air(x, z + 2, z, x, z + STAIR_HEADROOM, z);
                if post && z > 0 {
                    b.set(x, z + 2, z, lantern(false));
                }
            } else {
                let edge = x == 1 || x == STAIR_WIDTH - 2;
                if z == 0 {
                    b.set(x, 0, z, bricks);
                } else {
                    let name = if edge {
                        "minecraft:polished_blackstone_brick_stairs"
                    } else {
                        "minecraft:deepslate_tile_stairs"
                    };
                    b.set(x, z, z, stairs(name, BACK, false));
                }
                b.air(x, z + 1, z, x, z + STAIR_HEADROOM, z);
            }
        }
    }
    // Incense braziers either side of the foot.
    for x in [0, STAIR_WIDTH - 1] {
        b.set(x, 1, 0, b_("minecraft:gilded_blackstone"));
        b.set(x, 2, 0, b_(EMBER_BRAZIER));
    }
}

// --- Courtyard ----------------------------------------------------------------------------------------------

const MID: i32 = COURT_WIDTH / 2;

/// Where a statue stands relative to the temple's centre line and the courtyard's front edge: {x across, z in}
/// of the middle of its box's front side.
pub fn statue_spot(kind: Ancestry) -> [i32; 2] {
    match kind {
        Ancestry::Frost => [-8, 0],
        Ancestry::Storm => [8, 0],
        Ancestry::Ember => [0, 3],
    }
}

/// Whether local x/z is under a statue's plinth.
fn under_statue(x: i32, z: i32) -> bool {
    Ancestry::ALL.into_iter().any(|kind| {
        let [sx, sz] = statue_spot(kind);
        let sx = MID + sx;
        let z0 = sz + SETBACK;
        (x - sx).abs() <= plinth_width(kind) / 2 && z >= z0 && z < z0 + plinth_depth(kind)
    })
}

/// The courtyard at the top of the stair, 21 by 15: a gilded path that parts round the great Ember statue,
/// brazier posts at the back corners, paper lanterns beside the path, Templars on watch.
pub fn courtyard(b: &mut Builder) {
    let ember_start = statue_spot(Ancestry::Ember)[1] + SETBACK;
    let around = GREAT_WIDTH / 2 + 1;
    let ember_end = ember_start + GREAT_DEPTH;
    for x in 0..COURT_WIDTH {
        for z in 0..COURT_DEPTH {
            if under_statue(x, z) {
                continue;
            }
            let from_mid = (x - MID).abs();
            let path = if z < ember_start - 1 {
                from_mid <= 2
            } else if z == ember_start - 1 || z >= ember_end {
                from_mid <= around + 1
            } else {
                from_mid >= around && from_mid <= around + 1
            };
            let trim = !path
                && if z < ember_start - 1 {
                    from_mid == 3
                } else {
                    from_mid == around + 2 && z < ember_end
                };
            let floor = if path {
                "minecraft:polished_blackstone_bricks"
            } else if trim {
                "minecraft:gilded_blackstone"
            } else if (x + z) % 2 == 0 {
                "minecraft:deepslate_tiles"
            } else {
                "minecraft:polished_deepslate"
            };
            b.set(x, 0, z, b_(floor));
        }
    }
    // Incense-brazier posts at the back corners, Frost and Storm on their guardians' sides.
    for x in [1, COURT_WIDTH - 2] {
        let z = COURT_DEPTH - 2;
        b.set(x, 1, z, b_("minecraft:chiseled_polished_blackstone"));
        b.fill(x, 2, z, x, 3, z, b_("minecraft:polished_blackstone_wall"));
        let kind = if x < MID {
            Ancestry::Frost
        } else {
            Ancestry::Storm
        };
        b.set(x, 4, z, kind.brazier());
    }
    // Paper lanterns on lacquered posts: either side of the path at the stair, and by the sanctum steps.
    for x in [MID - 4, MID + 4, MID - 7, MID + 7] {
        let z = if (x - MID).abs() == 4 {
            1
        } else {
            COURT_DEPTH - 3
        };
        b.fill(x, 1, z, x, 2, z, TEMPLE_LACQUER_PLANKS.fence());
        b.set(x, 3, z, paper_lantern(false));
    }
    // Templars on watch.
    dragonborn(b, MID - 7, 1, COURT_DEPTH - 5, TEMPLAR);
    dragonborn(b, MID + 7, 1, COURT_DEPTH - 5, TEMPLAR);
    if b.chance(0.5) {
        dragonborn(b, MID, 1, 1, TEMPLAR);
    }
}

// --- Training yard ------------------------------------------------------------------------------------------

const YARD_FLOOR: [&str; 5] = [
    "minecraft:coarse_dirt",
    "minecraft:coarse_dirt",
    "minecraft:gravel",
    "minecraft:packed_mud",
    "minecraft:dirt_path",
];

/// The training yard: a beaten floor, sparring posts, armour stands in the Knight set, a grindstone and an
/// anvil, and a Templar or two at drill.
pub fn yard(b: &mut Builder) {
    for x in 1..SIDE_WIDTH {
        for z in 1..DEPTH - 1 {
            let floor = b.pick(&YARD_FLOOR);
            b.set(x, 0, z, b_(floor));
        }
    }
    // More sparring posts along the outer parapet, facing in, each between paper lanterns on lacquered posts.
    let lacquer = TEMPLE_LACQUER_PLANKS;
    let mut z = 5;
    while z < DEPTH - 3 {
        b.set(1, 1, z, b_(SPARRING_POST).facing(Dir::East));
        b.set(1, 2, z, lacquer.slab(false));
        for dz in [-2, 2] {
            b.set(1, 1, z + dz, lacquer.fence());
            b.set(1, 2, z + dz, paper_lantern(false));
        }
        z += 6;
    }
    // Sparring posts, their padded fronts towards the middle of the yard.
    for z in [8, 14, 20] {
        b.set(3, 1, z, b_(SPARRING_POST).facing(Dir::East));
    }
    // Armour stands in the Knight set: the first in the full set, the others in what's left of it.
    b.armor_stand(
        5,
        1,
        8,
        Dir::West,
        &[
            "dndclasses:knight_helmet",
            "dndclasses:knight_chestplate",
            "dndclasses:knight_leggings",
            "dndclasses:knight_boots",
        ],
    );
    b.armor_stand(
        5,
        1,
        14,
        Dir::West,
        &[
            "",
            "dndclasses:knight_chestplate",
            "minecraft:chainmail_leggings",
        ],
    );
    b.armor_stand(
        5,
        1,
        20,
        Dir::West,
        &["dndclasses:knight_helmet", "minecraft:chainmail_chestplate"],
    );
    // Default states keep their default facing (north), turned with the piece as vanilla turns them.
    b.set(
        6,
        1,
        DEPTH - 3,
        b_("minecraft:grindstone").facing(Dir::North),
    );
    b.set(
        4,
        1,
        DEPTH - 3,
        b_("minecraft:chipped_anvil").facing(Dir::East),
    );
    b.set(2, 1, DEPTH - 3, b_("minecraft:barrel").facing(Dir::North));
    for z in [2, DEPTH - 3] {
        b.set(
            SIDE_WIDTH - 1,
            1,
            z,
            b_("minecraft:polished_blackstone_wall"),
        );
        b.set(SIDE_WIDTH - 1, 2, z, lantern(false));
    }

    dragonborn(b, 4, 1, 4, TEMPLAR);
    if b.chance(0.5) {
        dragonborn(b, 3, 1, 17, TEMPLAR);
    }
}
