//! One of the two workshop halls either side of the Commons (Java `WorkshopPiece`; side +1 east, -1 west): 17 by
//! 11, 6 high, benches of unpowered contraptions along both long walls, two machine islands, a blueprint table.
//! The east hall opens onto the grotto; the west hall ends in a forge.

use super::{
    BLUEPRINT_TABLE, COGWORK_PANEL, WORKSHOP_LOOT, doorway, glowcrystal, hanging_lantern, pipes,
    room, sentinel, tinker,
};
use crate::world::layout::block::{BlockSpec, int_str};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{CUT_RIVETED_BRASS, RIVETED_BRASS};

/// The hall's inner end (by the Commons) and outer end, in |a|.
pub const NEAR: i32 = super::commons::HALF;
pub const FAR: i32 = 26;
pub const HALF_WIDTH: i32 = 6;
pub const TOP: i32 = 6;

fn b(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

fn rail() -> BlockSpec {
    b("minecraft:rail").with("shape", "east_west")
}

pub fn build(bd: &mut Builder, s: i32) {
    room(
        bd,
        (s * NEAR).min(s * FAR),
        -HALF_WIDTH,
        (s * NEAR).max(s * FAR),
        HALF_WIDTH,
        TOP,
        b("minecraft:stone"),
    );
    // A smooth stone aisle down the middle.
    for a in NEAR + 1..FAR {
        for c in -1..=1 {
            bd.set(s * a, -1, c, b("minecraft:smooth_stone"));
        }
    }
    // A band of cut riveted brass round the walls under the ceiling.
    for a in NEAR..=FAR {
        bd.set(s * a, TOP - 1, -HALF_WIDTH, CUT_RIVETED_BRASS.base());
        bd.set(s * a, TOP - 1, HALF_WIDTH, CUT_RIVETED_BRASS.base());
    }
    for c in -HALF_WIDTH..=HALF_WIDTH {
        bd.set(s * NEAR, TOP - 1, c, CUT_RIVETED_BRASS.base());
        bd.set(s * FAR, TOP - 1, c, CUT_RIVETED_BRASS.base());
    }
    doorway(bd, s * NEAR, 0, false, 3, 4);

    // Benches against both long walls, one contraption every three blocks.
    let mut a = NEAR + 2;
    while a <= FAR - 3 {
        for wall in [-1, 1] {
            let kind = bd.next_int(8);
            contraption(bd, s * a, wall * (HALF_WIDTH - 1), wall, kind);
            // A cogwork panel set into the wall above each bench.
            bd.set(s * a, 3, wall * HALF_WIDTH, b(COGWORK_PANEL));
        }
        a += 3;
    }
    // Two machine islands either side of the aisle.
    island(bd, s * (NEAR + 6), -3);
    island(bd, s * (FAR - 6), 3);

    if s > 0 {
        // The far end opens onto the lush grotto.
        doorway(bd, s * FAR, 0, false, 3, 4);
    } else {
        // The forge: furnaces and a blast furnace along the far wall, a cauldron and an anvil.
        let a = s * (FAR - 1);
        let inward = Dir::East;
        bd.set(a, 0, -2, b("minecraft:furnace").facing(inward));
        bd.set(a, 0, -1, b("minecraft:blast_furnace").facing(inward));
        bd.set(a, 0, 0, b("minecraft:furnace").facing(inward));
        bd.set(a, 0, 1, b("minecraft:blast_furnace").facing(inward));
        bd.set(a, 0, 2, b("minecraft:cauldron"));
        bd.fill(a, 1, -2, a, 1, 1, b("minecraft:bricks"));
        bd.set(a, 2, -1, b("minecraft:lantern"));
        bd.set(a + 2, 0, -3, b("minecraft:anvil").facing(Dir::North));
    }
    bd.container(
        s * (FAR - 2),
        0,
        -HALF_WIDTH + 1,
        b("minecraft:chest").facing(Dir::South),
        WORKSHOP_LOOT,
    );

    let mut a = NEAR + 3;
    while a < FAR {
        hanging_lantern(bd, s * a, TOP - 1, 0, 1);
        a += 5;
    }
    // Pipework along the ceiling, wall to wall, either side of the lanterns.
    pipes(bd, s * (NEAR + 1), TOP - 1, -3, s * (FAR - 1), -3);
    pipes(bd, s * (NEAR + 1), TOP - 1, 3, s * (FAR - 1), 3);
    // The hall's blueprint table, by the first machine island.
    bd.set(s * (NEAR + 9), 0, -3, b(BLUEPRINT_TABLE).facing(Dir::South));

    tinker(bd, s * (NEAR + 8), 0, 0, 8);
    sentinel(bd, s * (FAR - 4), 0, 0, 12);
}

/// One cosmetic contraption against a long wall at a, c (`wall` -1 north, +1 south): none of them is powered.
fn contraption(bd: &mut Builder, a: i32, c: i32, wall: i32, kind: i32) {
    let out = if wall < 0 { Dir::South } else { Dir::North };
    match kind {
        0 => {
            // A piston tower: piston, cogwork, a glowcrystal lamp.
            bd.set(a, 0, c, b("minecraft:piston").facing(Dir::Up));
            bd.set(a, 1, c, b(COGWORK_PANEL));
            let g = glowcrystal(bd);
            bd.set(a, 2, c, g);
        }
        1 => {
            // A dropper feeding a hopper into a barrel of parts.
            bd.set(a, 1, c, b("minecraft:dropper").facing(Dir::Down));
            bd.set(a, 0, c, b("minecraft:hopper").facing(Dir::East));
            bd.container(
                a + 1,
                0,
                c,
                b("minecraft:barrel").facing(Dir::Up),
                WORKSHOP_LOOT,
            );
        }
        2 => {
            // A repeater and comparator line on smooth stone.
            bd.set(a, 0, c, b("minecraft:smooth_stone"));
            bd.set(a + 1, 0, c, b("minecraft:smooth_stone"));
            bd.set(a - 1, 0, c, b("minecraft:smooth_stone"));
            let delay = 1 + bd.next_int(4);
            bd.set(
                a - 1,
                1,
                c,
                b("minecraft:repeater")
                    .facing(Dir::East)
                    .with("delay", int_str(delay)),
            );
            bd.set(a, 1, c, b("minecraft:redstone_wire"));
            bd.set(a + 1, 1, c, b("minecraft:comparator").facing(Dir::West));
        }
        3 => {
            // A sticky piston shoving at a slime block, a cogwork housing behind it.
            bd.set(a - 1, 0, c, b(COGWORK_PANEL));
            bd.set(a, 0, c, b("minecraft:sticky_piston").facing(Dir::East));
            bd.set(a + 1, 0, c, b("minecraft:slime_block"));
        }
        4 => {
            // Note blocks under a lamp.
            bd.set(a, 0, c, b("minecraft:note_block"));
            bd.set(a + 1, 0, c, b("minecraft:note_block"));
            let g = glowcrystal(bd);
            bd.set(a, 1, c, g);
        }
        5 => {
            // A lightning-rod coil on a brass housing, chains from the ceiling.
            bd.set(a, 0, c, RIVETED_BRASS.base());
            bd.set(a, 1, c, b("minecraft:lightning_rod").facing(Dir::Up));
            bd.set(a, 2, c, b("minecraft:lightning_rod").facing(Dir::Up));
            bd.fill(a, 3, c, a, TOP - 1, c, b("minecraft:iron_chain"));
        }
        6 => {
            // A tool bench: crafting table, stonecutter and a fletching table.
            bd.set(a - 1, 0, c, b("minecraft:crafting_table"));
            bd.set(a, 0, c, b("minecraft:stonecutter").facing(out));
            bd.set(a + 1, 0, c, b("minecraft:fletching_table"));
        }
        _ => {
            // A dispenser over a rail stub.
            bd.set(a, 1, c, b("minecraft:dispenser").facing(out));
            bd.set(a, 0, c, CUT_RIVETED_BRASS.base());
            bd.set(a, 0, c - wall, rail());
        }
    }
}

/// A machine island two blocks deep on a brass housing: pistons and cogwork round two lamps, a rail loop on top.
fn island(bd: &mut Builder, a: i32, c: i32) {
    let dc = if c < 0 { -1 } else { 1 };
    for i in -1..=1 {
        bd.set(a + i, 0, c, CUT_RIVETED_BRASS.base());
        bd.set(a + i, 0, c + dc, CUT_RIVETED_BRASS.base());
    }
    bd.set(a - 1, 1, c, b("minecraft:piston").facing(Dir::Up));
    bd.set(a + 1, 1, c, b("minecraft:sticky_piston").facing(Dir::Up));
    bd.set(a, 1, c, b(COGWORK_PANEL));
    let g = glowcrystal(bd);
    bd.set(a, 2, c, g);
    bd.set(a - 1, 1, c + dc, rail());
    bd.set(a, 1, c + dc, rail());
    bd.set(a + 1, 1, c + dc, rail());
    let g = glowcrystal(bd);
    bd.set(a + 1, 2, c, g);
}
