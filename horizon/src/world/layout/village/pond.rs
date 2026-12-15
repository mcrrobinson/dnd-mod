//! A lily pond fringed with reeds, with a little jetty to fish from (Java `PondPiece`).

use super::hobbit::*;
use crate::world::layout::block::slab;
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;
use crate::world::layout::site::Site;

const WIDTH: i32 = 11;
const DEPTH: i32 = 9;
const HEIGHT: i32 = 4;

pub fn create(site: &mut dyn Site, x: i32, y: i32, z: i32, facing: Dir) -> HobbitPiece {
    let bbox = centered_box(x, y, z, facing, WIDTH, HEIGHT, DEPTH);
    HobbitPiece::new(Kind::Pond, bbox, facing, site.next_long())
}

fn shape(x: i32, z: i32) -> f64 {
    let fx = f64::from(x - 5) / 4.6;
    let fz = (f64::from(z) - 4.5) / 3.6;
    fx * fx + fz * fz
}

pub fn build(_p: &HobbitPiece, b: &mut Builder) {
    lawn(b, 0, 0, WIDTH - 1, DEPTH - 1, HEIGHT - 1);
    for x in 0..WIDTH {
        for z in 0..DEPTH {
            let e = shape(x, z);
            if e <= 1.0 {
                b.set(x, 0, z, id("minecraft:water"));
                b.set(
                    x,
                    -1,
                    z,
                    id(if e < 0.55 {
                        "minecraft:water"
                    } else {
                        "minecraft:clay"
                    }),
                );
                let bed = if b.chance(0.5) {
                    "minecraft:clay"
                } else {
                    "minecraft:sand"
                };
                b.set(x, -2, z, id(bed));
                if e < 0.8 && b.chance(0.14) {
                    b.set(x, 1, z, id("minecraft:lily_pad"));
                }
            } else if e <= 1.45 {
                let next_to_water = shape(x + 1, z) <= 1.0
                    || shape(x - 1, z) <= 1.0
                    || shape(x, z + 1) <= 1.0
                    || shape(x, z - 1) <= 1.0;
                if next_to_water && b.chance(0.35) {
                    b.set(x, 1, z, id("minecraft:sugar_cane"));
                    if b.chance(0.6) {
                        b.set(x, 2, z, id("minecraft:sugar_cane"));
                    }
                } else if b.chance(0.25) {
                    flower(b, x, 1, z);
                }
            } else if b.chance(0.12) {
                flower(b, x, 1, z);
            }
        }
    }

    // Jetty from the front edge out over the water.
    let mid = WIDTH / 2;
    ground_id(b, mid, 0, "minecraft:dirt_path");
    b.set(mid, 1, 0, air());
    b.set(mid, 2, 0, air());
    for z in 1..=3 {
        b.set(mid, 1, z, slab("minecraft:spruce_slab", false));
        b.set(mid, 2, z, air());
    }
    b.barrel(mid + 1, 1, 0, Dir::Up, HARVEST);
    b.set(mid - 1, 1, 0, id("minecraft:oak_fence"));
    lantern_free(b, mid - 1, 2, 0);

    if b.chance(0.5) {
        hobbit(b, mid, 1, 2);
    }
}
