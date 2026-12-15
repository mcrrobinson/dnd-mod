//! The monks' side of the courtyard (Java `CloisterPiece`): the monks' hall (cells, storerooms, prayer
//! wheels), a covered walk, and the three-storey library pagoda with the enchanting table, all whitewashed
//! calcite between lacquered timbers under Storm Dragonscale roofs.

use super::{
    BACK, CELL, DEPTH as TEMPLE_DEPTH, FRONT, PRAYER_WHEEL, SIDE_WIDTH, TEMPLAR, candle,
    dragonborn, foundation, hip_roof, horn, paper_lantern, relief,
};
use crate::world::layout::block::{BlockSpec, Family};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{STORM_DRAGONSCALE_TILES, TEMPLE_LACQUER_PLANKS};

/// The footprint is a block wider each side than the walls, for the eaves.
pub const WIDTH: i32 = SIDE_WIDTH + 2;
pub const HEIGHT: i32 = 25;
/// The walls' outer lines (local x).
const WEST: i32 = 1;
const EAST: i32 = WIDTH - 2;
const CORRIDOR: i32 = WIDTH / 2;
/// The monks' hall: its front and back walls, the cross-hall, and each room's first z (rooms are 3 deep).
const HALL_FRONT: i32 = 1;
const HALL_BACK: i32 = 15;
const CROSS: i32 = 2;
const ROOMS: [i32; 3] = [4, 8, 12];
const HALL_EAVE: i32 = 6;
/// The library tower's ground-floor walls, and its storeys' floors.
const TOWER_FRONT: i32 = 18;
const TOWER_BACK: i32 = 26;
const TOWER_MID: i32 = (TOWER_FRONT + TOWER_BACK) / 2;
const STOREY_2: i32 = 8;
const STOREY_3: i32 = 13;

const _: () = assert!(TOWER_BACK < TEMPLE_DEPTH);

fn b_(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

fn tiles(_: i32) -> Family {
    STORM_DRAGONSCALE_TILES
}

pub fn build(b: &mut Builder) {
    let lacquer = TEMPLE_LACQUER_PLANKS;
    for x in WEST..=EAST {
        for z in HALL_FRONT..=TOWER_BACK {
            foundation(b, x, 0, z, b_("minecraft:cobbled_deepslate"));
        }
    }
    hall(b, lacquer);
    walk(b, lacquer);
    tower(b, lacquer);
}

/// A timber-framed wall from (x1, z1) to (x2, z2), y `y0` to `top`: lacquered posts at its ends and where
/// `post` says, a lacquered beam on top, a deepslate sill and calcite panels.
fn frame(
    b: &mut Builder,
    x1: i32,
    z1: i32,
    x2: i32,
    z2: i32,
    y0: i32,
    top: i32,
    post: &dyn Fn(i32) -> bool,
) {
    let axis = if x1 == x2 { Axis::Z } else { Axis::X };
    let (from, to) = if axis == Axis::Z {
        (z1.min(z2), z1.max(z2))
    } else {
        (x1.min(x2), x1.max(x2))
    };
    let beam = TEMPLE_LACQUER_PLANKS.base();
    for along in from..=to {
        let (x, z) = if axis == Axis::Z {
            (x1, along)
        } else {
            (along, z1)
        };
        let is_post = along == from || along == to || post(along);
        for y in y0..=top {
            let state = if is_post || y == top {
                beam
            } else if y == y0 {
                b_("minecraft:polished_deepslate")
            } else {
                b_("minecraft:calcite")
            };
            b.set(x, y, z, state);
        }
    }
}

/// The four walls of a box from (x1, z1) to (x2, z2).
fn frame_box(
    b: &mut Builder,
    x1: i32,
    z1: i32,
    x2: i32,
    z2: i32,
    y0: i32,
    top: i32,
    post: &dyn Fn(i32) -> bool,
) {
    frame(b, x1, z1, x1, z2, y0, top, post);
    frame(b, x2, z1, x2, z2, y0, top, post);
    frame(b, x1, z1, x2, z1, y0, top, post);
    frame(b, x1, z2, x2, z2, y0, top, post);
}

// --- The monks' hall ----------------------------------------------------------------------------------------

fn hall(b: &mut Builder, lacquer: Family) {
    let top = HALL_EAVE - 1;
    for x in WEST..=EAST {
        for z in HALL_FRONT..=HALL_BACK {
            let floor = if x == CORRIDOR || z == CROSS {
                "minecraft:polished_blackstone_bricks"
            } else {
                "minecraft:deepslate_tiles"
            };
            b.set(x, 0, z, b_(floor));
        }
    }
    frame(b, WEST, HALL_FRONT, WEST, HALL_BACK, 1, top, &|a| {
        a % 4 == 3
    });
    frame(b, EAST, HALL_FRONT, EAST, HALL_BACK, 1, top, &|a| {
        a % 4 == 3
    });
    frame(b, WEST, HALL_FRONT, EAST, HALL_FRONT, 1, top, &|a| {
        (a - CORRIDOR).abs() == 2
    });
    frame(b, WEST, HALL_BACK, EAST, HALL_BACK, 1, top, &|a| {
        (a - CORRIDOR).abs() == 2
    });
    // A flat lacquered ceiling under the roof.
    b.fill(
        WEST + 1,
        top,
        HALL_FRONT + 1,
        EAST - 1,
        top,
        HALL_BACK - 1,
        lacquer.base(),
    );

    // The rooms either side of the corridor, behind the cross-hall.
    for z in ROOMS[0] - 1..HALL_BACK {
        let cross_wall = z == ROOMS[0] - 1 || z == ROOMS[1] - 1 || z == ROOMS[2] - 1;
        for x in WEST + 1..EAST {
            let inner = (x - CORRIDOR).abs() == 1;
            if x != CORRIDOR && (inner || cross_wall) {
                let block = if inner && !cross_wall {
                    "minecraft:calcite"
                } else {
                    "minecraft:polished_deepslate"
                };
                b.fill(x, 1, z, x, top - 1, z, b_(block));
            }
        }
    }
    let cells = 4 + b.next_int(3);
    let mut made = 0;
    let mut slot = 0;
    for side in [-1, 1] {
        for z0 in ROOMS {
            let needed = cells - made;
            let cell = needed > 0 && (needed >= 6 - slot || b.chance(0.6));
            room(b, side, z0, cell);
            if cell {
                made += 1;
            }
            slot += 1;
        }
    }
    // The cloister walk: prayer wheels either side of each door, paper lanterns overhead.
    for z0 in ROOMS {
        for z in [z0, z0 + 2] {
            b.set(CORRIDOR - 1, 1, z, b_(PRAYER_WHEEL));
            b.set(CORRIDOR + 1, 1, z, b_(PRAYER_WHEEL));
        }
        b.set(CORRIDOR, top - 1, z0 + 1, paper_lantern(true));
    }
    b.set(CORRIDOR, top - 1, CROSS, paper_lantern(true));

    // Doors onto the courtyard and out the back to the covered walk, and a lattice window under the gable.
    b.air(WEST, 1, CROSS, WEST, 3, CROSS);
    b.set(WEST, 4, CROSS, b_("minecraft:gilded_blackstone"));
    b.air(CORRIDOR, 1, HALL_BACK, CORRIDOR, 3, HALL_BACK);
    for x in CORRIDOR - 1..=CORRIDOR + 1 {
        b.fill(x, 2, HALL_FRONT, x, 3, HALL_FRONT, lacquer.fence());
    }
    let tiles = STORM_DRAGONSCALE_TILES;

    // The gabled roof, its ridge running front to back, overhanging the walls and gable ends by a block.
    gable(b, HALL_FRONT - 1, HALL_BACK + 1, HALL_EAVE, tiles);
    // The gable ends: calcite under a lacquered king post, an Ancestor Relief over the front window.
    for z in [HALL_FRONT, HALL_BACK] {
        for x in WEST + 1..EAST {
            let peak = HALL_EAVE + (x - WEST).min(EAST - x) - 1;
            for y in HALL_EAVE..=peak {
                let block = if x == CORRIDOR || y == HALL_EAVE {
                    lacquer.base()
                } else {
                    b_("minecraft:calcite")
                };
                b.set(x, y, z, block);
            }
        }
    }
    b.set(CORRIDOR, HALL_EAVE + 1, HALL_FRONT, relief(FRONT));

    dragonborn(b, CORRIDOR, 1, CROSS, TEMPLAR);
}

/// A gabled roof over the full width from z1 to z2, eaves at `y`: stairs rising to a ridge of double slabs, a
/// dark crest along the ridge and a horn at each end.
fn gable(b: &mut Builder, z1: i32, z2: i32, y: i32, tiles: Family) {
    let rise = [0, 0, 1, 2, 3];
    let ridge = BlockSpec::new(tiles.slab).with("type", "double");
    let last = rise[rise.len() - 1];
    for z in z1..=z2 {
        for x in 0..WIDTH {
            let k = x.min(WIDTH - 1 - x);
            if k >= rise.len() as i32 {
                b.set(x, y + last + 1, z, ridge);
            } else {
                let up = if x < CORRIDOR { Dir::East } else { Dir::West };
                b.set(x, y + rise[k as usize], z, tiles.stairs(up, false));
            }
        }
    }
    let crest = y + last + 2;
    b.fill(
        CORRIDOR,
        crest,
        z1 + 1,
        CORRIDOR,
        crest,
        z2 - 1,
        b_("minecraft:polished_blackstone_brick_wall"),
    );
    b.set(CORRIDOR, crest, z1, horn(FRONT));
    b.set(CORRIDOR, crest, z2, horn(BACK));
}

/// One room off the corridor: `side` -1 is the courtyard side, +1 the valley side.
fn room(b: &mut Builder, side: i32, z0: i32, cell: bool) {
    let door = CORRIDOR + side;
    let wall = if side < 0 { WEST + 1 } else { EAST - 1 };
    let inside = if side < 0 { WEST + 2 } else { EAST - 2 };
    b.air(door, 1, z0 + 1, door, 2, z0 + 1);
    if cell {
        // A monk's cell: a red-lacquered floor.
        b.fill(
            wall.min(inside),
            0,
            z0,
            wall.max(inside),
            0,
            z0 + 2,
            TEMPLE_LACQUER_PLANKS.base(),
        );
        b.bed(wall, 1, z0, Dir::North, "red");
        b.chest(
            wall,
            1,
            z0 + 2,
            if side < 0 { Dir::East } else { Dir::West },
            CELL,
        );
        let c = candle(b, "minecraft:red_candle");
        b.set(inside, 1, z0 + 2, c);
    } else {
        b.container(wall, 1, z0, b_("minecraft:barrel").facing(Dir::Up), CELL);
        b.set(wall, 1, z0 + 2, b_("minecraft:barrel").facing(Dir::North));
        b.set(inside, 1, z0 + 2, b_("minecraft:composter"));
    }
    // A lattice window in the outer wall.
    let outer = if side < 0 { WEST } else { EAST };
    b.fill(
        outer,
        2,
        z0 + 1,
        outer,
        3,
        z0 + 1,
        TEMPLE_LACQUER_PLANKS.fence(),
    );
}

// --- The covered walk ---------------------------------------------------------------------------------------

fn walk(b: &mut Builder, lacquer: Family) {
    for z in HALL_BACK + 1..TOWER_FRONT {
        b.set(CORRIDOR, 0, z, b_("minecraft:polished_blackstone_bricks"));
        for x in [CORRIDOR - 1, CORRIDOR + 1] {
            b.set(x, 0, z, b_("minecraft:deepslate_tiles"));
            b.fill(x, 1, z, x, 3, z, lacquer.fence());
            b.set(
                x,
                4,
                z,
                lacquer.stairs(if x < CORRIDOR { Dir::East } else { Dir::West }, false),
            );
        }
        b.set(
            CORRIDOR,
            4,
            z,
            BlockSpec::new(lacquer.slab).with("type", "double"),
        );
    }
    b.set(CORRIDOR, 3, HALL_BACK + 2, paper_lantern(true));
}

// --- The library tower --------------------------------------------------------------------------------------

fn tower(b: &mut Builder, lacquer: Family) {
    let mid = TOWER_MID;
    let posts = |a: i32| a == CORRIDOR || a == mid;
    for x in WEST..=EAST {
        for z in TOWER_FRONT..=TOWER_BACK {
            let floor = if (x + z) % 2 == 0 {
                "minecraft:deepslate_tiles"
            } else {
                "minecraft:polished_deepslate"
            };
            b.set(x, 0, z, b_(floor));
        }
    }

    // Storey 1, the library: 9 by 9, a door from the walk, lattice windows either side of each face's post.
    frame_box(
        b,
        WEST,
        TOWER_FRONT,
        EAST,
        TOWER_BACK,
        1,
        STOREY_2 - 2,
        &posts,
    );
    for d in [-2, 2] {
        b.fill(
            CORRIDOR + d,
            3,
            TOWER_FRONT,
            CORRIDOR + d,
            4,
            TOWER_FRONT,
            lacquer.fence(),
        );
        b.fill(
            CORRIDOR + d,
            3,
            TOWER_BACK,
            CORRIDOR + d,
            4,
            TOWER_BACK,
            lacquer.fence(),
        );
        b.fill(WEST, 3, mid + d, WEST, 4, mid + d, lacquer.fence());
        b.fill(EAST, 3, mid + d, EAST, 4, mid + d, lacquer.fence());
    }
    b.air(CORRIDOR, 1, TOWER_FRONT, CORRIDOR, 3, TOWER_FRONT);
    b.set(CORRIDOR, 4, TOWER_FRONT, b_("minecraft:gilded_blackstone"));
    // The enchanting table in a ring of bookshelves two blocks off, open towards the door.
    let table = mid - 1;
    b.set(CORRIDOR, 1, table, b_("minecraft:enchanting_table"));
    for dx in -2..=2_i32 {
        for dz in -2..=2_i32 {
            let ring = dx.abs() == 2 || dz.abs() == 2;
            if ring && !(dz == -2 && dx.abs() <= 1) {
                let corner = dx.abs() == 2 && dz.abs() == 2;
                b.set(CORRIDOR + dx, 1, table + dz, b_("minecraft:bookshelf"));
                let upper = if corner {
                    candle(b, "minecraft:white_candle")
                } else {
                    b_("minecraft:bookshelf")
                };
                b.set(CORRIDOR + dx, 2, table + dz, upper);
            }
        }
    }
    b.fill(
        WEST + 1,
        1,
        TOWER_BACK - 1,
        EAST - 3,
        2,
        TOWER_BACK - 1,
        b_("minecraft:bookshelf"),
    );
    b.set(CORRIDOR, STOREY_2 - 2, table, paper_lantern(true));
    // The floor of the reading room, with a ladder up through it on a post in the back corner.
    b.fill(
        WEST + 1,
        STOREY_2 - 1,
        TOWER_FRONT + 1,
        EAST - 1,
        STOREY_2 - 1,
        TOWER_BACK - 1,
        lacquer.base(),
    );
    b.fill(
        EAST - 2,
        1,
        TOWER_BACK - 1,
        EAST - 2,
        STOREY_2 - 2,
        TOWER_BACK - 1,
        lacquer.base(),
    );
    for y in 1..STOREY_2 {
        b.set(
            EAST - 2,
            y,
            TOWER_BACK - 2,
            b_("minecraft:ladder").facing(FRONT),
        );
    }
    hip_roof(
        b,
        WEST - 1,
        TOWER_FRONT - 1,
        EAST + 1,
        TOWER_BACK + 1,
        STOREY_2 - 1,
        &[0, 0],
        tiles,
        true,
    );

    // Storey 2, the reading room: 7 by 7, lecterns back to back, a shelf and a candle.
    frame_box(
        b,
        WEST + 1,
        TOWER_FRONT + 1,
        EAST - 1,
        TOWER_BACK - 1,
        STOREY_2,
        STOREY_3 - 2,
        &posts,
    );
    for d in [-2, 2] {
        b.set(CORRIDOR + d, STOREY_2 + 2, TOWER_FRONT + 1, lacquer.fence());
        b.set(CORRIDOR + d, STOREY_2 + 2, TOWER_BACK - 1, lacquer.fence());
        b.set(WEST + 1, STOREY_2 + 2, mid + d, lacquer.fence());
        b.set(EAST - 1, STOREY_2 + 2, mid + d, lacquer.fence());
    }
    b.set(
        CORRIDOR,
        STOREY_2,
        mid - 1,
        b_("minecraft:lectern")
            .facing(FRONT)
            .flag("has_book", false),
    );
    b.set(
        CORRIDOR,
        STOREY_2,
        mid + 1,
        b_("minecraft:lectern").facing(BACK).flag("has_book", false),
    );
    b.fill(
        WEST + 2,
        STOREY_2,
        mid - 1,
        WEST + 2,
        STOREY_2 + 1,
        mid + 1,
        b_("minecraft:bookshelf"),
    );
    let c = candle(b, "minecraft:white_candle");
    b.set(WEST + 2, STOREY_2 + 2, mid, c);
    b.set(CORRIDOR, STOREY_3 - 2, mid, paper_lantern(true));
    b.fill(
        WEST + 2,
        STOREY_3 - 1,
        TOWER_FRONT + 2,
        EAST - 2,
        STOREY_3 - 1,
        TOWER_BACK - 2,
        lacquer.base(),
    );
    hip_roof(
        b,
        WEST,
        TOWER_FRONT,
        EAST,
        TOWER_BACK,
        STOREY_3 - 1,
        &[0, 0],
        tiles,
        true,
    );

    // Storey 3: 5 by 5 and closed, under the pyramid roof and its horned finial.
    frame_box(
        b,
        WEST + 2,
        TOWER_FRONT + 2,
        EAST - 2,
        TOWER_BACK - 2,
        STOREY_3,
        STOREY_3 + 2,
        &posts,
    );
    for d in [-1, 1] {
        b.set(CORRIDOR + d, STOREY_3 + 1, TOWER_FRONT + 2, lacquer.fence());
        b.set(CORRIDOR + d, STOREY_3 + 1, TOWER_BACK - 2, lacquer.fence());
        b.set(WEST + 2, STOREY_3 + 1, mid + d, lacquer.fence());
        b.set(EAST - 2, STOREY_3 + 1, mid + d, lacquer.fence());
    }
    let roof_y = STOREY_3 + 3;
    hip_roof(
        b,
        WEST + 1,
        TOWER_FRONT + 1,
        EAST - 1,
        TOWER_BACK - 1,
        roof_y,
        &[0, 0, 1, 2],
        tiles,
        true,
    );
    b.set(CORRIDOR, roof_y + 3, mid, b_("minecraft:gold_block"));
    b.set(
        CORRIDOR,
        roof_y + 4,
        mid,
        b_("minecraft:polished_blackstone_wall"),
    );
    b.set(CORRIDOR, roof_y + 5, mid, horn(Dir::Up));
    // Paper lanterns hung under the lowest eaves' corners.
    for x in [WEST - 1, EAST + 1] {
        for z in [TOWER_FRONT - 1, TOWER_BACK + 1] {
            b.set(x, STOREY_2 - 2, z, paper_lantern(true));
        }
    }
}
