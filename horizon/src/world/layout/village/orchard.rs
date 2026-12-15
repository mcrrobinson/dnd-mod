//! A fenced orchard of blossoming apple trees (Java `OrchardPiece`), with beehives, wildflowers and barrels
//! of apples.

use super::hobbit::*;
use crate::world::layout::block::{leaves, pillar};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::site::Site;

const SIZE: i32 = 13;
const HEIGHT: i32 = 9;

pub fn create(site: &mut dyn Site, x: i32, y: i32, z: i32, facing: Dir) -> HobbitPiece {
    let bbox = centered_box(x, y, z, facing, SIZE, HEIGHT, SIZE);
    HobbitPiece::new(Kind::Orchard, bbox, facing, site.next_long())
}

pub fn build(_p: &HobbitPiece, b: &mut Builder) {
    let mid = SIZE / 2;
    lawn(b, 0, 0, SIZE - 1, SIZE - 1, HEIGHT - 1);
    for x in 1..SIZE - 1 {
        for z in 1..SIZE - 1 {
            if b.chance(0.25) {
                flower(b, x, 1, z);
            } else if b.chance(0.2) {
                b.set(x, 1, z, id("minecraft:short_grass"));
            }
        }
    }
    for z in 0..mid {
        ground_id(b, mid, z, "minecraft:dirt_path");
        b.set(mid, 1, z, air());
        b.set(mid, 2, z, air());
    }

    for [x, z] in [[3, 3], [9, 3], [3, 9], [9, 9]] {
        apple_tree(b, x, z);
    }
    b.beehive(3, 2, 2, OUT, 3);
    b.beehive(9, 3, 10, IN, 2);

    // Apple barrels and a hay stack in the middle.
    b.set(mid, 1, mid, id("minecraft:hay_block"));
    b.set(mid, 2, mid, air());
    b.barrel(mid - 1, 1, mid, Dir::Up, HARVEST);
    frame_item(b, mid - 1, 2, mid, Dir::Up, "minecraft:apple");
    b.barrel(mid + 1, 1, mid, Dir::Up, HARVEST);
    frame_item(b, mid + 1, 2, mid, Dir::Up, "minecraft:apple");
    b.set(mid, 1, mid + 1, id("minecraft:composter"));

    let fence = id("minecraft:oak_fence");
    for x in 0..SIZE {
        b.set(x, 1, 0, fence);
        b.set(x, 1, SIZE - 1, fence);
    }
    for z in 0..SIZE {
        b.set(0, 1, z, fence);
        b.set(SIZE - 1, 1, z, fence);
    }
    gate(b, mid, 1, 0, "minecraft:oak_fence_gate", OUT);
    lantern_free(b, mid - 1, 2, 0);
    lantern_free(b, mid + 1, 2, 0);

    if b.chance(0.5) {
        hobbit(b, mid, 1, mid - 2);
    }
}

fn apple_tree(b: &mut Builder, x: i32, z: i32) {
    for dx in -2..=2_i32 {
        for dz in -2..=2_i32 {
            for y in 3..=5 {
                let r = if y == 5 { 1 } else { 2 };
                let corner = dx.abs() == 2 && dz.abs() == 2;
                if dx.abs() > r || dz.abs() > r || (corner && y > 3) || (corner && b.chance(0.5)) {
                    continue;
                }
                let l = if b.chance(0.3) {
                    "minecraft:flowering_azalea_leaves"
                } else {
                    "minecraft:oak_leaves"
                };
                b.set(x + dx, y, z + dz, leaves(l));
            }
        }
    }
    b.fill(x, 1, z, x, 4, z, pillar("minecraft:oak_log", Axis::Y));
}
