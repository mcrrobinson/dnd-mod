//! The Commons at the foot of the spiral stair, Cogsdeep's hearth (Java `CommonsPiece`): a 15 by 15 hall, 6 high,
//! with a brick fireplace, bunks and bookshelves, a long table, the Tinker's counter, the burrow's chest, lanterns
//! on chains, glowcrystal lamps and pipework, and doorways to the four rooms round it.

use super::{COMMONS_LOOT, doorway, glowcrystal, hanging_lantern, pipes, room, sentinel, tinker};
use crate::world::layout::block::{AIR, BlockSpec, slab, stairs};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::GNOMISH_BRICKS;

/// Half the hall's outer width (walls at +-8).
pub const HALF: i32 = 8;
/// The ceiling's height: the hall is 6 high inside.
pub const TOP: i32 = 6;

fn b(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

pub fn build(bd: &mut Builder) {
    room(
        bd,
        -HALF,
        -HALF,
        HALF,
        HALF,
        TOP,
        b("minecraft:spruce_planks"),
    );
    // A ring of gnomish bricks round the stair's foot, copper inlay at its edge.
    for a in -HALF + 1..=HALF - 1 {
        for c in -HALF + 1..=HALF - 1 {
            let ring = a.abs().max(c.abs());
            if ring == 3 {
                bd.set(a, -1, c, GNOMISH_BRICKS.base());
            } else if ring == 4 && (a + c) % 2 == 0 {
                bd.set(a, -1, c, b("minecraft:cut_copper"));
            }
        }
    }
    doorway(bd, HALF, 0, false, 3, 4);
    doorway(bd, -HALF, 0, false, 3, 4);
    doorway(bd, 0, -HALF, true, 3, 4);
    doorway(bd, 0, HALF, true, 3, 4);

    // The fireplace: a campfire in a brick alcove on the north wall, its flue rising to the ceiling.
    let bricks = b("minecraft:bricks");
    bd.fill(-6, 0, -7, -6, 3, -7, bricks);
    bd.fill(-2, 0, -7, -2, 3, -7, bricks);
    bd.fill(-6, 4, -7, -2, 5, -7, bricks);
    bd.fill(-5, 3, -7, -3, 3, -7, bricks);
    bd.set(-4, 3, -7, AIR);
    bd.set(-4, 4, -7, AIR);
    bd.set(-4, 5, -7, AIR);
    bd.set(-4, 0, -7, b("minecraft:campfire"));
    bd.set(-5, 0, -7, b("minecraft:brick_slab"));
    bd.set(-3, 0, -7, b("minecraft:brick_slab"));

    // Bunks and bookshelves on the west wall.
    bed(bd, -7, -5);
    bed(bd, -7, -3);
    bd.fill(-7, 0, 3, -7, 2, 6, b("minecraft:bookshelf"));
    bd.set(-7, 3, 4, b("minecraft:lantern"));

    // A long table with stools by the east doorway's north side.
    for a in 3..=6 {
        bd.set(a, 0, -5, slab("minecraft:spruce_slab", true));
        bd.set(
            a,
            0,
            -6,
            stairs("minecraft:spruce_stairs", Dir::South, false),
        );
        bd.set(
            a,
            0,
            -4,
            stairs("minecraft:spruce_stairs", Dir::North, false),
        );
    }
    bd.set(4, 1, -5, b("minecraft:lantern"));
    bd.set(6, 1, -5, b("minecraft:flower_pot"));

    // The Tinker's counter: barrels and a lectern facing into the hall.
    bd.set(4, 0, 6, b("minecraft:barrel").facing(Dir::Up));
    bd.set(5, 0, 6, b("minecraft:barrel").facing(Dir::Up));
    bd.set(6, 0, 6, b("minecraft:lectern").facing(Dir::North));
    bd.set(6, 0, 5, b("minecraft:crafting_table"));
    bd.set(6, 0, 4, b("minecraft:smithing_table"));
    bd.set(4, 1, 6, b("minecraft:lantern"));

    bd.container(
        -7,
        0,
        6,
        b("minecraft:chest").facing(Dir::East),
        COMMONS_LOOT,
    );

    for [a, c] in [[-5, -5], [5, -5], [-5, 5], [5, 5]] {
        hanging_lantern(bd, a, TOP - 1, c, 1);
    }
    // Glowcrystal lamps set into the walls round the hall.
    for [a, y, c] in [
        [8, 2, -4],
        [8, 2, 4],
        [-8, 3, -4],
        [-8, 3, 2],
        [2, 2, -8],
        [6, 2, -8],
        [-4, 2, 8],
        [4, 2, 8],
    ] {
        let g = glowcrystal(bd);
        bd.set(a, y, c, g);
    }
    // Pipework along the ceiling down both sides, wall to wall.
    pipes(bd, 6, TOP - 1, -7, 6, 7);
    pipes(bd, -6, TOP - 1, -6, -6, 7);

    tinker(bd, 5, 0, 4, 6);
    sentinel(bd, -5, 0, 2, 10);
}

/// A bed along the west wall, its head against it.
fn bed(bd: &mut Builder, a: i32, c: i32) {
    let head = b("minecraft:brown_bed")
        .facing(Dir::West)
        .with("part", "head");
    bd.set(a, 0, c, head);
    bd.set(a + 1, 0, c, head.with("part", "foot"));
}
