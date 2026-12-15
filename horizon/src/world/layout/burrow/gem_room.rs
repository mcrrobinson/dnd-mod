//! The gem-polishing room south of the Commons (Java `GemRoomPiece`): 13 by 15, 5 high, polishing benches along
//! both side walls, calcite pedestals of amethyst between tinted glass, glowcrystals, and the gem chest (DC 10).

use super::{GEM_LOOT, doorway, glowcrystal, hanging_lantern, room, tinker};
use crate::world::layout::block::{BlockSpec, slab};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;

pub const HALF: i32 = 7;
pub const NEAR: i32 = super::commons::HALF;
pub const FAR: i32 = 22;
pub const TOP: i32 = 5;

fn b(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

pub fn build(bd: &mut Builder) {
    room(bd, -HALF, NEAR, HALF, FAR, TOP, b("minecraft:calcite"));
    doorway(bd, 0, NEAR, true, 3, 3);
    for a in -HALF + 1..HALF {
        for c in NEAR + 1..FAR {
            if (a + c) % 2 != 0 {
                bd.set(a, -1, c, b("minecraft:smooth_basalt"));
            }
        }
    }
    // Polishing benches: grindstone, stonecutter, a smooth stone slab with an end rod lamp.
    let mut c = NEAR + 2;
    while c <= FAR - 2 {
        for wall in [-1, 1] {
            let a = wall * (HALF - 1);
            let inward = if wall < 0 { Dir::East } else { Dir::West };
            bd.set(
                a,
                0,
                c,
                b("minecraft:grindstone")
                    .with("face", "floor")
                    .facing(inward),
            );
            bd.set(a, 0, c + 1, b("minecraft:stonecutter").facing(inward));
            bd.set(a, 0, c + 2, slab("minecraft:smooth_stone_slab", true));
            bd.set(a, 1, c + 2, b("minecraft:end_rod").facing(Dir::Up));
            // A glowcrystal set into the wall over each bench.
            let g = glowcrystal(bd);
            bd.set(wall * HALF, 2, c + 1, g);
        }
        c += 3;
    }
    // Pedestals of calcite with amethyst on show, between tinted glass.
    let gems = [
        "minecraft:amethyst_cluster",
        "minecraft:large_amethyst_bud",
        "minecraft:medium_amethyst_bud",
        "minecraft:amethyst_cluster",
    ];
    let mut c = NEAR + 4;
    while c <= FAR - 4 {
        let mut a = -2;
        while a <= 2 {
            bd.set(a, 0, c, b("minecraft:calcite"));
            let gem = bd.pick(&gems);
            bd.set(a, 1, c, b(gem).facing(Dir::Up));
            if a < 2 {
                bd.set(a + 1, 0, c, b("minecraft:tinted_glass"));
            }
            a += 2;
        }
        c += 3;
    }
    let g = glowcrystal(bd);
    bd.set(-3, 0, FAR - 1, g);
    let g = glowcrystal(bd);
    bd.set(3, 0, FAR - 1, g);
    bd.container(
        0,
        0,
        FAR - 1,
        b("minecraft:chest").facing(Dir::North),
        GEM_LOOT,
    );
    let mut c = NEAR + 3;
    while c < FAR {
        hanging_lantern(bd, 0, TOP - 1, c, 1);
        c += 5;
    }
    tinker(bd, 3, 0, NEAR + 4, 6);
}
