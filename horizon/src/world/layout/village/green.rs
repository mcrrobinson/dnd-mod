//! The middle of the village (Java `VillageGreenPiece`): a round green with the party tree, long tables laden
//! with food, a striped pavilion, ale barrels and a bonfire, ringed by the path the lanes run into.

use super::hobbit::*;
use crate::world::layout::block::{BlockSpec, leaves, pillar, slab, stairs};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::site::Site;

pub const RADIUS: i32 = 10;
const SIZE: i32 = 2 * RADIUS + 1;
const HEIGHT: i32 = 16;
const C: i32 = RADIUS;

const AWNINGS: &[&str] = &[
    "minecraft:yellow_wool",
    "minecraft:green_wool",
    "minecraft:red_wool",
    "minecraft:light_blue_wool",
];

/// `Direction.Type.HORIZONTAL` order.
const HORIZONTAL: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];

/// The green centred on x/z with its box starting at y (draws its facing and seed from the start's random).
pub fn create(site: &mut dyn Site, x: i32, y: i32, z: i32) -> HobbitPiece {
    let bbox = centered_box(x, y, z, Dir::North, SIZE, HEIGHT, SIZE);
    let facing = HORIZONTAL[site.next_int_bound(4) as usize];
    HobbitPiece::new(Kind::Green, bbox, facing, site.next_long())
}

fn dist(x: i32, z: i32) -> f64 {
    f64::from((x - C) * (x - C) + (z - C) * (z - C)).sqrt()
}

pub fn build(_p: &HobbitPiece, b: &mut Builder) {
    // Lawn with a ring path round the edge, scattered with flowers.
    for x in 0..SIZE {
        for z in 0..SIZE {
            let d = dist(x, z);
            if d > f64::from(RADIUS) + 0.4 {
                continue;
            }
            let ring = d >= f64::from(RADIUS) - 1.5 && d < f64::from(RADIUS) - 0.4;
            let top = if ring {
                if b.chance(0.85) {
                    "minecraft:dirt_path"
                } else {
                    "minecraft:coarse_dirt"
                }
            } else {
                "minecraft:grass_block"
            };
            ground_id(b, x, z, top);
            b.air(x, 1, z, x, HEIGHT - 1, z);
            if !ring {
                let flowers = if d < 4.0 { 0.45 } else { 0.12 };
                if b.chance(flowers) {
                    flower(b, x, 1, z);
                } else if b.chance(0.15) {
                    b.set(x, 1, z, id("minecraft:short_grass"));
                }
            }
        }
    }

    party_tree(b);

    // Long tables on three sides, and one under the pavilion.
    table_along_x(b, 7, 13, 16);
    table_along_z(b, 4, 7, 13);
    table_along_z(b, 16, 7, 13);
    pavilion(b);
    table_along_x(b, 7, 13, 4);

    // Ale and seats in one corner, a bonfire in another, cakes and harvest in the others.
    b.barrel(15, 1, 15, Dir::Up, ALE);
    b.barrel(14, 1, 15, Dir::Up, ALE);
    b.barrel(15, 2, 15, Dir::Up, ALE);
    plate(b, 14, 2, 15);
    b.set(15, 1, 14, id("minecraft:hay_block"));
    b.set(5, 1, 15, id("minecraft:campfire"));
    b.set(4, 1, 15, id("minecraft:hay_block"));
    b.set(6, 1, 16, id("minecraft:hay_block"));
    b.set(
        5,
        1,
        14,
        stairs("minecraft:spruce_stairs", Dir::South, false),
    );
    b.barrel(15, 1, 5, Dir::Up, HARVEST);
    b.set(15, 2, 5, id("minecraft:pumpkin"));
    b.set(16, 1, 6, id("minecraft:melon"));
    b.set(5, 1, 5, id("minecraft:hay_block"));
    b.set(5, 2, 5, id("minecraft:cake"));
    b.barrel(4, 1, 6, Dir::Up, PANTRY);
    b.set(4, 2, 6, id("minecraft:cake"));

    // Lamp posts where the lanes come in.
    for [x, z] in [[3, 3], [17, 3], [3, 17], [17, 17]] {
        b.set(x, 1, z, id("minecraft:oak_fence"));
        lantern_free(b, x, 2, z);
    }

    hobbit(b, 8, 1, 8);
    hobbit(b, 13, 1, 13);
    hobbit(b, 8, 1, 13);
    hobbit(b, 10, 1, 15);
    // The Thain, the village elder who gives quests, holds court by the party tree.
    hobbit_with(b, 7, 1, 10, HOBBIT, make_elder);
    if b.chance(0.5) {
        hobbit(b, 13, 1, 8);
    }
}

fn party_tree(b: &mut Builder) {
    // Canopy first, so the trunk and boughs cut through it.
    for dx in -6..=7 {
        for dz in -6..=7 {
            for dy in -3..=3 {
                let fx = (f64::from(dx) - 0.5) / 6.2;
                let fz = (f64::from(dz) - 0.5) / 6.2;
                let fy = f64::from(dy) / 3.3;
                let e = fx * fx + fy * fy + fz * fz;
                let keep = e <= 1.0 && (dy <= 0 || f64::from(b.next_float()) > (e - 0.6) * 1.5);
                if keep {
                    let l = if b.chance(0.15) {
                        "minecraft:flowering_azalea_leaves"
                    } else {
                        "minecraft:oak_leaves"
                    };
                    b.set(C + dx, 10 + dy, C + dz, leaves(l));
                }
            }
        }
    }
    let log = |a| pillar("minecraft:oak_log", a);
    b.fill(C, 1, C, C + 1, 9, C + 1, log(Axis::Y));
    // Roots
    b.set(C - 1, 1, C, log(Axis::X));
    b.set(C + 2, 1, C + 1, log(Axis::X));
    b.set(C + 1, 1, C - 1, log(Axis::Z));
    b.set(C, 1, C + 2, log(Axis::Z));
    // Boughs
    b.fill(C + 2, 7, C, C + 4, 8, C, log(Axis::X));
    b.fill(C - 3, 8, C + 1, C - 1, 8, C + 1, log(Axis::X));
    b.fill(C + 1, 8, C + 2, C + 1, 8, C + 4, log(Axis::Z));
    b.fill(C, 7, C - 3, C, 7, C - 1, log(Axis::Z));

    // Lanterns hanging from the underside of the canopy.
    for i in 0..12 {
        let angle = f64::from(i) * std::f64::consts::PI / 6.0 + f64::from(b.next_float()) * 0.3;
        let r = 3.5 + f64::from(b.next_float()) * 2.0;
        let dx = jround(angle.cos() * r);
        let dz = jround(angle.sin() * r);
        let fx = (f64::from(dx) - 0.5) / 6.2;
        let fz = (f64::from(dz) - 0.5) / 6.2;
        let rest = 1.0 - fx * fx - fz * fz;
        if rest <= 0.0 {
            continue;
        }
        let bottom = 10 - (3.3 * rest.sqrt()).floor() as i32;
        lantern_hung(b, C + dx, bottom - 1, C + dz);
    }
}

fn table_along_x(b: &mut Builder, x0: i32, x1: i32, z: i32) {
    for x in x0..=x1 {
        b.set(x, 1, z, slab("minecraft:spruce_slab", true));
        b.set(x, 2, z, air());
        table_food(b, x, 2, z);
        if (x - x0) % 2 == 0 {
            b.set(x, 1, z - 1, stairs("minecraft:oak_stairs", OUT, false));
            b.set(x, 1, z + 1, stairs("minecraft:oak_stairs", IN, false));
        } else {
            b.set(x, 1, z - 1, air());
            b.set(x, 1, z + 1, air());
        }
    }
}

fn table_along_z(b: &mut Builder, x: i32, z0: i32, z1: i32) {
    for z in z0..=z1 {
        b.set(x, 1, z, slab("minecraft:spruce_slab", true));
        b.set(x, 2, z, air());
        table_food(b, x, 2, z);
        if (z - z0) % 2 == 0 {
            b.set(
                x - 1,
                1,
                z,
                stairs("minecraft:oak_stairs", Dir::West, false),
            );
            b.set(
                x + 1,
                1,
                z,
                stairs("minecraft:oak_stairs", Dir::East, false),
            );
        } else {
            b.set(x - 1, 1, z, air());
            b.set(x + 1, 1, z, air());
        }
    }
}

/// A striped awning on four posts over the south table, peaked along its middle.
fn pavilion(b: &mut Builder) {
    let stripe = b.pick(AWNINGS);
    for x in 6..=14 {
        let wool = BlockSpec::new(if x % 2 == 0 {
            "minecraft:white_wool"
        } else {
            stripe
        });
        for z in 2..=6 {
            b.set(x, 4, z, wool);
        }
        b.set(x, 5, 4, wool);
    }
    for [x, z] in [[6, 2], [14, 2], [6, 6], [14, 6]] {
        b.fill(x, 1, z, x, 3, z, id("minecraft:spruce_fence"));
    }
    lantern_hung(b, 8, 3, 4);
    lantern_hung(b, 12, 3, 4);
}
