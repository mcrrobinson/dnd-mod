//! A market stall under a low thatched roof (Java `MarketStallPiece`): a counter piled with produce and baking,
//! bundles of pipe-weed round it and a wattle-and-daub back wall.

use super::hobbit::*;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{PIPEWEED_BUNDLE, TIMBERED_WATTLE_AND_DAUB, WATTLE_AND_DAUB};
use crate::world::layout::site::Site;

const WIDTH: i32 = 9;
const DEPTH: i32 = 7;
const HEIGHT: i32 = 6;
const AWNINGS: &[&str] = &[
    "minecraft:red_wool",
    "minecraft:yellow_wool",
    "minecraft:green_wool",
    "minecraft:blue_wool",
    "minecraft:orange_wool",
];
const PILES: &[&str] = &[
    "minecraft:pumpkin",
    "minecraft:melon",
    PIPEWEED_BUNDLE.base,
    "minecraft:pumpkin",
];

pub fn create(site: &mut dyn Site, x: i32, y: i32, z: i32, facing: Dir) -> HobbitPiece {
    let bbox = centered_box(x, y, z, facing, WIDTH, HEIGHT, DEPTH);
    HobbitPiece::new(Kind::Market, bbox, facing, site.next_long())
}

fn pile(b: &mut Builder) -> BlockSpec {
    BlockSpec::new(b.pick(PILES))
}

pub fn build(p: &HobbitPiece, b: &mut Builder) {
    for x in 0..WIDTH {
        for z in 0..DEPTH {
            let top = if b.chance(0.7) {
                "minecraft:dirt_path"
            } else {
                "minecraft:coarse_dirt"
            };
            ground_id(b, x, z, top);
            b.air(x, 1, z, x, HEIGHT - 1, z);
        }
    }

    // A low thatched roof, gabled along x: stairs at the eaves, a flat middle and a raised ridge.
    let stripe = b.pick(AWNINGS);
    for x in 0..WIDTH {
        b.set(x, 4, 0, p.thatch(x, 4, 0).stairs(IN, false));
        b.set(
            x,
            4,
            DEPTH - 1,
            p.thatch(x, 4, DEPTH - 1).stairs(OUT, false),
        );
        for z in 1..DEPTH - 1 {
            b.set(x, 4, z, p.thatch(x, 4, z).base());
        }
        b.set(x, 5, 2, p.thatch(x, 5, 2).stairs(IN, false));
        b.set(x, 5, 3, p.thatch(x, 5, 3).slab(false));
        b.set(x, 5, 4, p.thatch(x, 5, 4).stairs(OUT, false));
    }
    // A striped valance under the front eave.
    for x in 0..WIDTH {
        b.set(
            x,
            3,
            0,
            id(if x % 2 == 0 {
                "minecraft:white_wool"
            } else {
                stripe
            }),
        );
    }
    for [x, z] in [[1, 1], [7, 1], [1, 5], [7, 5]] {
        b.fill(x, 1, z, x, 3, z, id("minecraft:spruce_fence"));
    }
    // Back wall behind the stock.
    b.fill(1, 1, DEPTH - 1, 7, 2, DEPTH - 1, WATTLE_AND_DAUB.base());
    b.fill(
        1,
        3,
        DEPTH - 1,
        7,
        3,
        DEPTH - 1,
        TIMBERED_WATTLE_AND_DAUB.base(),
    );

    // Counter of barrels with goods on top, more stock behind.
    for x in 2..=6 {
        b.barrel(x, 1, 1, Dir::Up, HARVEST);
        match b.next_int(4) {
            0 => b.set(x, 2, 1, id("minecraft:cake")),
            1 => {
                let s = pile(b);
                b.set(x, 2, 1, s);
            }
            _ => {
                let item = super::food::produce(&mut b.random);
                frame_item(b, x, 2, 1, Dir::Up, item);
            }
        }
        b.barrel(x, 1, 5, OUT, if x % 2 == 0 { PANTRY } else { HARVEST });
        let s = pile(b);
        b.set(x, 2, 5, s);
    }
    for z in 2..=4 {
        let s = pile(b);
        b.set(0, 1, z, s);
        let s = pile(b);
        b.set(8, 1, z, s);
        if b.chance(0.5) {
            let s = pile(b);
            b.set(0, 2, z, s);
        }
    }
    lantern_hung(b, 2, 3, 3);
    lantern_hung(b, 6, 3, 3);

    hobbit(b, 4, 1, 3);
}
