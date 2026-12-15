//! A fenced vegetable garden (Java `GardenPiece`): rows of ripe crops either side of a path, irrigation
//! channels, a pumpkin patch, a scarecrow, a beehive and a barrel of the harvest.

use super::hobbit::*;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::PIPEWEED_BUNDLE;
use crate::world::layout::site::Site;

const HEIGHT: i32 = 7;
const CROPS: &[&str] = &[
    "minecraft:wheat",
    "minecraft:carrots",
    "minecraft:potatoes",
    "minecraft:beetroots",
];

pub fn create(site: &mut dyn Site, x: i32, y: i32, z: i32, facing: Dir) -> HobbitPiece {
    let width = 11 + 2 * site.next_int_bound(3);
    let depth = 11 + 2 * site.next_int_bound(2);
    let bbox = centered_box(x, y, z, facing, width, HEIGHT, depth);
    HobbitPiece::new(Kind::Garden, bbox, facing, site.next_long())
}

pub fn build(p: &HobbitPiece, b: &mut Builder) {
    let w = p.width();
    let d = p.depth();
    let mid = w / 2;
    lawn(b, 0, 0, w - 1, d - 1, HEIGHT - 1);

    // Beds in groups of three columns, each group one crop, with a water channel between groups.
    let farmland = BlockSpec::new("minecraft:farmland").int("moisture", 7);
    for x in 1..w - 1 {
        let k = (x - mid).abs();
        if k == 0 {
            continue;
        }
        let crop = b.pick(CROPS);
        let patch = b.chance(0.2);
        for z in 1..d - 1 {
            if k % 4 == 0 && z > 1 && z < d - 2 {
                ground_id(b, x, z, "minecraft:water");
            } else if patch {
                let roll = b.next_float();
                let block = if roll < 0.3 {
                    "minecraft:pumpkin"
                } else if roll < 0.45 {
                    "minecraft:melon"
                } else {
                    "minecraft:air"
                };
                b.set(x, 1, z, id(block));
            } else {
                ground(b, x, z, farmland);
                b.set(x, 1, z, ripe(crop));
            }
        }
    }
    for z in 0..d - 1 {
        ground_id(b, mid, z, "minecraft:dirt_path");
    }

    // Fence, gate and lamps.
    let fence = id("minecraft:oak_fence");
    for x in 0..w {
        b.set(x, 1, 0, fence);
        b.set(x, 1, d - 1, fence);
    }
    for z in 0..d {
        b.set(0, 1, z, fence);
        b.set(w - 1, 1, z, fence);
    }
    gate(b, mid, 1, 0, "minecraft:oak_fence_gate", OUT);
    lantern_free(b, mid - 1, 2, 0);
    lantern_free(b, mid + 1, 2, 0);

    // Scarecrow
    let sx = mid + if b.next_bool() { 2 } else { -2 };
    let sz = d / 2;
    ground_id(b, sx, sz, "minecraft:grass_block");
    b.set(sx, 1, sz, fence);
    b.set(sx, 2, sz, id("minecraft:hay_block"));
    b.set(sx, 3, sz, id("minecraft:carved_pumpkin").facing(OUT));
    b.set(sx - 1, 2, sz, fence);
    b.set(sx + 1, 2, sz, fence);

    // Corners: beehive, compost, the harvest barrel and some hay.
    ground_id(b, 1, 1, "minecraft:grass_block");
    b.beehive(1, 1, 1, OUT, 2);
    ground_id(b, 1, d - 2, "minecraft:grass_block");
    b.set(1, 1, d - 2, id("minecraft:composter"));
    ground_id(b, w - 2, d - 2, "minecraft:grass_block");
    b.barrel(w - 2, 1, d - 2, Dir::Up, HARVEST);
    let produce = super::food::produce(&mut b.random);
    frame_item(b, w - 2, 2, d - 2, Dir::Up, produce);
    ground_id(b, w - 3, d - 2, "minecraft:grass_block");
    b.set(w - 3, 1, d - 2, id("minecraft:hay_block"));
    b.set(w - 3, 2, d - 2, air());
    ground_id(b, w - 2, 1, "minecraft:grass_block");
    b.set(w - 2, 1, 1, PIPEWEED_BUNDLE.base());

    if b.chance(0.6) {
        hobbit(b, mid, 1, d / 2);
    }
}
