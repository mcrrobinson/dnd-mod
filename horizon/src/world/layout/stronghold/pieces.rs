//! The hold's pieces (Java `GroundsPiece`, `FightingPitPiece`, `LonghousePiece`, `SmithyPiece`, `YurtPiece`,
//! `GatehousePiece`), in the hold's frame: a across, b from the back towards the gate, y = 0 the floor.

use super::{
    ARMORY_LOOT, BROWN_BEDROLL, CLEAR, DARK_OAK_TAVERN_TABLE, HIDE_RUG, HOARD_LOOT, PALISADE,
    PIT_A, PIT_B, SPRUCE_TAVERN_BENCH, Sb, TANNED_HIDE_CARPET, TUSK_RACK, WAR_DRUM, WAR_TOTEM,
    YURT_LOOT, bs, get_facing, skull, stake_wall,
};
use crate::world::layout::block::{AIR, BlockSpec, lantern, pillar, slab, stairs};
use crate::world::layout::builder::item_stack;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{
    BLOODTUSK_MUD_BRICKS, GREY_TANNED_HIDE, PAINTED_HIDE, PALE_TANNED_HIDE, SMITHY_SLAG,
    TANNED_HIDE,
};
use crate::world::layout::place::{self, Layer};
use crate::world::layout::random::JavaRandom;

// --- Grounds ------------------------------------------------------------------------------------------------

pub const HEADROOM: i32 = 32;
const GROUND_FOUNDATION: i32 = 16;
const WALL_HEIGHT: i32 = 4;
/// Warriors keep within this distance of the middle of the hold.
const WARRIOR_ROAM: i32 = 18;
/// Spots for totems and bone heaps, between the buildings.
const TOTEM_SPOTS: [[i32; 2]; 6] = [[-17, 7], [17, 7], [-8, -5], [8, -5], [-6, 18], [6, 18]];
/// Where warriors stand when the hold generates.
const WARRIOR_SPOTS: [[i32; 2]; 10] = [
    [-5, -6],
    [5, -6],
    [-4, 15],
    [4, 15],
    [-9, 5],
    [8, 7],
    [-8, -3],
    [0, 17],
    [-15, 8],
    [15, 8],
];

/// The three-wide road from the middle out of the gate.
fn on_road(a: i32, b: i32) -> bool {
    a.abs() <= 1 && b > PIT_B + 8
}

/// Whether a/b is under one of the gate towers (3x3 at a = +-4 on the wall).
fn under_tower(a: i32, b: i32) -> bool {
    (b - PALISADE).abs() <= 1 && ((a - 4).abs() <= 1 || (a + 4).abs() <= 1)
}

/// The hold's grounds: the clearing levelled (cut away above, terracotta filled beneath), a trampled floor,
/// the palisade topped with Sharpened Stake Walls, 2-4 War Totems and bone heaps, and 6-9 Orc Warriors.
pub fn grounds(b: &mut Sb) {
    for x in -CLEAR..=CLEAR {
        for z in -CLEAR..=CLEAR {
            let r = b.next_float();
            let r2 = b.next_float();
            let d = f64::from(x * x + z * z).sqrt();
            if d > f64::from(CLEAR) + 0.5 {
                continue;
            }
            b.air(x, 1, z, x, HEADROOM, z);
            b.foundation(x, 0, z, bs("minecraft:terracotta"), GROUND_FOUNDATION);
            b.set(x, 0, z, ground_floor(d, r, on_road(x, z)));
            let gate_gap = x.abs() <= 2 && z > 0;
            if d > f64::from(PALISADE) - 0.5
                && d <= f64::from(PALISADE) + 0.5
                && !gate_gap
                && !under_tower(x, z)
            {
                palisade(b, x, z, r, r2);
            }
        }
    }

    // Totem poles and bone heaps.
    let mut spots = TOTEM_SPOTS;
    let shuffle = b.next_long();
    JavaRandom::new(shuffle).shuffle(&mut spots);
    let totems = 2 + b.next_int(3);
    for spot in spots.iter().take(totems as usize) {
        if b.next_bool() {
            totem(b, spot[0], spot[1]);
        } else {
            bone_heap(b, spot[0], spot[1]);
        }
    }

    // The warriors.
    let mut stands = WARRIOR_SPOTS;
    let shuffle = b.next_long();
    JavaRandom::new(shuffle).shuffle(&mut stands);
    let warriors = 6 + b.next_int(4);
    let home = b.pos(0, 1, 0);
    for stand in stands.iter().take(warriors as usize) {
        b.orc(
            stand[0],
            1,
            stand[1],
            "dndclasses:orc_warrior",
            home,
            WARRIOR_ROAM,
        );
    }
}

fn palisade(b: &mut Sb, x: i32, z: i32, r: f32, r2: f32) {
    let log = if r2 < 0.08 {
        "minecraft:red_terracotta"
    } else if r2 < 0.14 {
        "minecraft:blackstone"
    } else if r2 < 0.55 {
        "minecraft:dark_oak_log"
    } else {
        "minecraft:stripped_dark_oak_log"
    };
    let state = if log.ends_with("_log") {
        pillar(log, Axis::Y)
    } else {
        bs(log)
    };
    for y in 1..=WALL_HEIGHT {
        b.set(x, y, z, state);
    }
    if r < 0.9 {
        b.set(
            x,
            WALL_HEIGHT + 1,
            z,
            stake_wall(get_facing(f64::from(x), 0.0, f64::from(z))),
        );
    } else if r < 0.95 {
        b.set(x, WALL_HEIGHT + 1, z, bs("minecraft:torch"));
    }
}

/// A totem pole: stacked logs with fence "arms", a War Totem face and a skull on top.
fn totem(b: &mut Sb, x: i32, z: i32) {
    let skull = skull(&mut b.b.random);
    for y in 1..=4 {
        let log = if y % 2 == 0 {
            "minecraft:stripped_dark_oak_log"
        } else {
            "minecraft:dark_oak_log"
        };
        b.set(x, y, z, pillar(log, Axis::Y));
    }
    b.set(x, 3, z, bs(WAR_TOTEM).facing(Dir::South));
    b.set(x - 1, 4, z, bs("minecraft:dark_oak_fence"));
    b.set(x + 1, 4, z, bs("minecraft:dark_oak_fence"));
    b.set(x, 5, z, skull);
    b.set(x, 0, z, bs("minecraft:coarse_dirt"));
}

/// A heap of bones round a skull.
fn bone_heap(b: &mut Sb, x: i32, z: i32) {
    let skull = skull(&mut b.b.random);
    b.set(x, 1, z, pillar("minecraft:bone_block", Axis::Y));
    b.set(x + 1, 1, z, pillar("minecraft:bone_block", Axis::X));
    b.set(x, 1, z + 1, pillar("minecraft:bone_block", Axis::Z));
    b.set(x, 2, z, pillar("minecraft:bone_block", Axis::Y));
    b.set(x - 1, 1, z, skull);
    b.set(x, 3, z, bs("minecraft:skeleton_skull"));
}

/// The trampled floor `d` blocks from the middle.
fn ground_floor(d: f64, r: f32, road: bool) -> BlockSpec {
    if road && r < 0.75 {
        return bs("minecraft:packed_mud");
    }
    bs(if d > f64::from(PALISADE) + 0.5 {
        if r < 0.5 {
            "minecraft:red_sand"
        } else if r < 0.8 {
            "minecraft:terracotta"
        } else {
            "minecraft:coarse_dirt"
        }
    } else if r < 0.4 {
        "minecraft:coarse_dirt"
    } else if r < 0.65 {
        "minecraft:red_sand"
    } else if r < 0.8 {
        "minecraft:packed_mud"
    } else if r < 0.9 {
        "minecraft:terracotta"
    } else {
        "minecraft:gravel"
    })
}

// --- Fighting pit -------------------------------------------------------------------------------------------

pub const PIT_RADIUS: i32 = 7;
pub const PIT_DEPTH: i32 = 3;

/// The Fighting Pit in the middle of the hold: round, sunk, a sand floor, walls of Bloodtusk Mud Bricks and
/// plain mud, a fence ring round the rim, steps down on the gate side, and the War Drum on the far rim under a
/// red banner. (The Trial of Strength the drum starts belongs to the entities/campaign packages.)
pub fn pit(b: &mut Sb) {
    const R: i32 = PIT_RADIUS;
    const D: i32 = PIT_DEPTH;
    let mud = BLOODTUSK_MUD_BRICKS;
    for x in -R - 1..=R + 1 {
        for z in -R - 1..=R + 1 {
            let r = b.next_float();
            let d = f64::from(x * x + z * z).sqrt();
            let (a, bb) = (PIT_A + x, PIT_B + z);
            if d <= f64::from(R) + 0.5 {
                b.air(a, -D + 1, bb, a, 0, bb);
                b.set(
                    a,
                    -D,
                    bb,
                    bs(if r < 0.85 {
                        "minecraft:sand"
                    } else {
                        "minecraft:red_sand"
                    }),
                );
                b.foundation(a, -D, bb, bs("minecraft:sandstone"), 8);
            } else if d <= f64::from(R) + 1.5 {
                let wall = if r < 0.45 {
                    mud.base
                } else if r < 0.7 {
                    "minecraft:mud_bricks"
                } else if r < 0.85 {
                    "minecraft:packed_mud"
                } else {
                    "minecraft:red_terracotta"
                };
                b.fill(a, -D, bb, a, 0, bb, bs(wall));
                let entry = x.abs() <= 1 && z > 0;
                let drum = x == 0 && z < 0;
                if !entry && !drum {
                    b.set(a, 1, bb, bs("minecraft:dark_oak_fence"));
                    if r > 0.93 {
                        let s = skull(&mut b.b.random);
                        b.set(a, 2, bb, s);
                    }
                }
            }
        }
    }
    // Steps down on the gate side.
    for x in -1..=1 {
        b.fill(
            PIT_A + x,
            -D + 1,
            PIT_B + R,
            PIT_A + x,
            -D + 1,
            PIT_B + R,
            mud.base(),
        );
        b.set(PIT_A + x, -D + 2, PIT_B + R, mud.stairs(Dir::South, false));
        b.set(
            PIT_A + x,
            -D + 1,
            PIT_B + R - 1,
            mud.stairs(Dir::South, false),
        );
        b.set(PIT_A + x, 0, PIT_B + R + 1, mud.stairs(Dir::South, false));
    }
    // The war drum on the far rim.
    let drum_b = PIT_B - R - 1;
    b.set(PIT_A, 1, drum_b, bs(WAR_DRUM));
    b.set(
        PIT_A,
        2,
        drum_b,
        bs("minecraft:red_banner").int("rotation", 0),
    );
    b.patterns(
        PIT_A,
        2,
        drum_b,
        &[Layer(place::racial("bloodtusk"), "black")],
    );
    b.set(PIT_A - 1, 1, drum_b, bs("minecraft:dark_oak_fence"));
    b.set(PIT_A + 1, 1, drum_b, bs("minecraft:dark_oak_fence"));
    // Torches on posts round the rim.
    for [pa, pb] in [[-R - 2, 0], [R + 2, 0]] {
        b.set(PIT_A + pa, 1, PIT_B + pb, bs("minecraft:dark_oak_fence"));
        b.set(PIT_A + pa, 2, PIT_B + pb, bs("minecraft:torch"));
    }
}

// --- Longhouse ----------------------------------------------------------------------------------------------

pub const LONG_A: i32 = 10;
pub const LONG_FRONT: i32 = -8;
pub const LONG_BACK: i32 = -18;
const RIDGE: i32 = -13;
const WALL_HEADS: [&str; 6] = [
    "minecraft:skeleton_wall_skull",
    "minecraft:skeleton_wall_skull",
    "minecraft:zombie_wall_head",
    "minecraft:creeper_wall_head",
    "minecraft:skeleton_wall_skull",
    "minecraft:wither_skeleton_wall_skull",
];
/// The hoard chest, beside the seat.
const HOARD_A: i32 = 3;
const HOARD_B: i32 = LONG_BACK + 1;
/// The seat.
const SEAT_B: i32 = LONG_BACK + 2;

fn roof_y(b: i32) -> i32 {
    4 + (5 - (b - RIDGE).abs())
}

fn rack(facing: Dir) -> BlockSpec {
    bs(TUSK_RACK).facing(facing)
}

/// The roof course over row `z`: a dark oak ridge, and spruce and dark oak stairs falling away from it.
fn roof(z: i32) -> BlockSpec {
    if z == RIDGE {
        return bs("minecraft:dark_oak_planks");
    }
    let stair = if (z - RIDGE).abs() % 2 == 0 {
        "minecraft:dark_oak_stairs"
    } else {
        "minecraft:spruce_stairs"
    };
    stairs(
        stair,
        if z > RIDGE { Dir::North } else { Dir::South },
        false,
    )
}

/// The end walls: a dark oak frame round spruce below and tanned hide in the gable, the Bloodtusk mark either
/// side of the king post; skulls on the side posts and the ridge ends outside, the roof one block past the wall.
fn gable_ends(b: &mut Sb) {
    for side in [-1, 1] {
        let x = side * LONG_A;
        let out = side * (LONG_A + 1);
        let outward = if side > 0 { Dir::East } else { Dir::West };
        for z in LONG_BACK..=LONG_FRONT {
            let top = roof_y(z);
            b.set(out, top, z, roof(z));
            if z == LONG_BACK || z == LONG_FRONT {
                continue;
            }
            b.set(x, 4, z, pillar("minecraft:dark_oak_log", Axis::Z));
            for y in 5..top {
                let s = if z == RIDGE {
                    pillar("minecraft:dark_oak_log", Axis::Y)
                } else {
                    TANNED_HIDE.base()
                };
                b.set(x, y, z, s);
            }
        }
        for z in [RIDGE - 3, RIDGE, RIDGE + 3] {
            for y in 1..=3 {
                b.set(x, y, z, pillar("minecraft:dark_oak_log", Axis::Y));
            }
        }
        b.set(x, 5, RIDGE - 2, PAINTED_HIDE.base());
        b.set(x, 5, RIDGE + 2, PAINTED_HIDE.base());
        for z in [RIDGE - 3, RIDGE + 3] {
            let head = b.pick(&WALL_HEADS);
            b.set(out, 3, z, bs(head).facing(outward));
        }
        let s = skull(&mut b.b.random);
        b.set(out, roof_y(RIDGE) + 1, RIDGE, s);
    }
}

/// The Great Longhouse at the back of the hold: an A-frame hall round a fire pit, with benches, feasting
/// tables, War Drums, a trophy wall, Tusk Racks, the War Chief's seat on a dais and the hoard chest beside it.
pub fn longhouse(b: &mut Sb) {
    const A: i32 = LONG_A;
    for x in -A..=A {
        for z in LONG_BACK..=LONG_FRONT {
            b.set(
                x,
                0,
                z,
                bs(if z % 3 == 0 {
                    "minecraft:dark_oak_planks"
                } else {
                    "minecraft:spruce_planks"
                }),
            );
            let top = roof_y(z);
            let long_wall = z == LONG_BACK || z == LONG_FRONT;
            let end_wall = x == -A || x == A;
            for y in 1..top {
                if end_wall || (long_wall && y <= 3) {
                    let post = (long_wall && (x + A) % 4 == 0) || (end_wall && long_wall);
                    b.set(
                        x,
                        y,
                        z,
                        if post {
                            pillar("minecraft:dark_oak_log", Axis::Y)
                        } else {
                            bs("minecraft:spruce_planks")
                        },
                    );
                } else {
                    b.set(x, y, z, AIR);
                }
            }
            b.set(x, top, z, roof(z));
        }
    }
    gable_ends(b);
    // The door, facing the pit, under a hide flap, the Bloodtusk mark either side of it.
    b.air(-1, 1, LONG_FRONT, 1, 2, LONG_FRONT);
    for x in -1..=1 {
        b.set(x, 3, LONG_FRONT, TANNED_HIDE.slab(true));
    }
    b.set(-3, 2, LONG_FRONT, PAINTED_HIDE.base());
    b.set(3, 2, LONG_FRONT, PAINTED_HIDE.base());
    b.set(
        -2,
        3,
        LONG_FRONT + 1,
        bs("minecraft:wall_torch").facing(Dir::South),
    );
    b.set(
        2,
        3,
        LONG_FRONT + 1,
        bs("minecraft:wall_torch").facing(Dir::South),
    );

    // The fire pit, benches round it, feasting tables beyond them.
    b.fill(-1, 0, RIDGE, 1, 0, RIDGE + 2, bs("minecraft:blackstone"));
    b.set(0, 1, RIDGE + 1, bs("minecraft:campfire"));
    let feast = [
        "minecraft:cooked_beef",
        "minecraft:cooked_mutton",
        "minecraft:cooked_porkchop",
        "minecraft:bone",
    ];
    for z in RIDGE - 1..=RIDGE + 3 {
        for side in [-1, 1] {
            b.set(side * 4, 1, z, bs(SPRUCE_TAVERN_BENCH).axis(Axis::Z));
            b.set(side * 6, 1, z, bs(DARK_OAK_TAVERN_TABLE));
            b.set(side * 7, 1, z, bs(SPRUCE_TAVERN_BENCH).axis(Axis::Z));
            if b.chance(0.5) {
                let item = b.pick(&feast);
                b.item_frame(side * 6, 2, z, Dir::Up, item_stack(item, 1));
            }
        }
    }
    // War drums.
    for side in [-1, 1] {
        b.set(side * 8, 1, LONG_FRONT - 2, bs(WAR_DRUM));
        b.set(side * 8, 1, LONG_BACK + 3, bs(WAR_DRUM));
    }
    // Tusk racks on the end walls, over the benches.
    b.set(-A + 1, 3, RIDGE, rack(Dir::East));
    b.set(A - 1, 3, RIDGE, rack(Dir::West));
    // Lanterns hung from the ridge.
    for x in [-6, 0, 6] {
        b.set(x, roof_y(RIDGE) - 1, RIDGE, lantern(true));
    }
    // The trophy wall: mob heads on the back wall either side of the seat.
    for x in [-8, -6, -4, 4, 6, 8] {
        for y in 2..=3 {
            let head = b.pick(&WALL_HEADS);
            b.set(x, y, LONG_BACK + 1, bs(head).facing(Dir::South));
        }
    }
    // The War Chief's seat: blackstone and gold on a dais.
    b.fill(
        -2,
        0,
        LONG_BACK + 1,
        2,
        0,
        SEAT_B + 1,
        bs("minecraft:polished_blackstone"),
    );
    b.set(
        0,
        1,
        SEAT_B,
        stairs("minecraft:blackstone_stairs", Dir::North, false),
    );
    b.set(-1, 1, SEAT_B, bs("minecraft:gold_block"));
    b.set(1, 1, SEAT_B, bs("minecraft:gold_block"));
    b.set(
        0,
        1,
        LONG_BACK + 1,
        bs("minecraft:chiseled_polished_blackstone"),
    );
    b.set(0, 2, LONG_BACK + 1, bs("minecraft:gold_block"));
    b.set(0, 3, LONG_BACK + 1, rack(Dir::South));
    // The Hide Rug before the seat.
    b.fill(-1, 1, SEAT_B + 1, 1, 1, SEAT_B + 3, bs(HIDE_RUG));
    b.war_banner(-2, 3, LONG_BACK + 1, Dir::South);
    b.war_banner(2, 3, LONG_BACK + 1, Dir::South);
    // The hoard (lockpick DC 15) and the chief's barrels.
    b.container(
        HOARD_A,
        1,
        HOARD_B,
        bs("minecraft:chest").facing(Dir::South),
        HOARD_LOOT,
    );
    b.set(-HOARD_A, 1, HOARD_B, bs("minecraft:barrel").facing(Dir::Up));
    b.set(
        -HOARD_A - 1,
        1,
        HOARD_B,
        bs("minecraft:barrel").facing(Dir::Up),
    );

    let seat = b.pos(0, 1, SEAT_B + 2);
    b.orc(0, 1, SEAT_B + 2, "dndclasses:orc_war_chief", seat, 6);
}

// --- Smithy -------------------------------------------------------------------------------------------------

pub const SMITHY_A1: i32 = 12;
pub const SMITHY_A2: i32 = 19;
pub const SMITHY_B1: i32 = -5;
pub const SMITHY_B2: i32 = 5;
/// How far past the side the slag heap reaches.
pub const SLAG_B: i32 = 2;

/// The smithy on the side of the yard: an open-sided shed, a blackstone forge with furnaces and a lava
/// channel, an anvil, a grindstone, a smithing table, the armoury chest and a heap of Smithy Slag.
pub fn smithy(b: &mut Sb) {
    const A1: i32 = SMITHY_A1;
    const A2: i32 = SMITHY_A2;
    const B1: i32 = SMITHY_B1;
    const B2: i32 = SMITHY_B2;
    for x in A1..=A2 {
        for z in B1..=B2 {
            let floor = if b.chance(0.3) {
                "minecraft:cobbled_deepslate"
            } else {
                "minecraft:packed_mud"
            };
            b.set(x, 0, z, bs(floor));
            b.set(x, 5, z, slab("minecraft:dark_oak_slab", false));
        }
    }
    for x in [A1, A2] {
        for z in [B1, B2] {
            b.fill(x, 1, z, x, 4, z, pillar("minecraft:dark_oak_log", Axis::Y));
        }
    }
    // The forge.
    b.fill(
        A2,
        1,
        B1 + 1,
        A2,
        4,
        B2 - 1,
        bs("minecraft:polished_blackstone_bricks"),
    );
    b.set(A2, 2, 0, bs("minecraft:cracked_polished_blackstone_bricks"));
    b.set(
        A2 - 1,
        1,
        -2,
        bs("minecraft:blast_furnace").facing(Dir::West),
    );
    b.set(A2 - 1, 1, 2, bs("minecraft:furnace").facing(Dir::West));
    b.fill(A2 - 1, -1, -1, A2 - 1, -1, 1, bs("minecraft:blackstone"));
    b.fill(A2 - 1, 0, -1, A2 - 1, 0, 1, bs("minecraft:lava"));
    b.fill(
        A2 - 2,
        0,
        -1,
        A2 - 2,
        0,
        1,
        bs("minecraft:polished_blackstone"),
    );
    b.fill(
        A2 - 2,
        1,
        -1,
        A2 - 2,
        1,
        1,
        slab("minecraft:polished_blackstone_slab", false),
    );
    for z in -1..=1 {
        b.set(A2 - 1, 1, z, bs("minecraft:iron_bars"));
    }
    b.set(A2 - 1, 0, -2, bs("minecraft:blackstone"));
    b.set(A2 - 1, 0, 2, bs("minecraft:blackstone"));
    // Tools of the trade.
    b.set(A1 + 3, 1, -3, bs("minecraft:anvil").facing(Dir::North));
    b.set(
        A1 + 3,
        1,
        3,
        bs("minecraft:grindstone").with("face", "floor"),
    );
    b.set(A1 + 1, 1, 3, bs("minecraft:smithing_table"));
    b.container(
        A1 + 1,
        1,
        -4,
        bs("minecraft:chest").facing(Dir::East),
        ARMORY_LOOT,
    );
    b.set(A1 + 2, 1, -4, bs("minecraft:barrel").facing(Dir::Up));
    b.set(A2 - 1, 4, 0, lantern(true));

    // The slag heap outside the forge end.
    for x in A2 - 3..=A2 {
        for z in B2 + 1..=B2 + SLAG_B {
            if (x == A2 - 3 && z == B2 + SLAG_B) || b.chance(0.15) {
                continue;
            }
            b.set(x, 1, z, SMITHY_SLAG.base());
            if x >= A2 - 1 && z == B2 + 1 {
                b.set(x, 2, z, SMITHY_SLAG.base());
            }
        }
    }

    let home = b.pos(A1 + 3, 1, 0);
    b.orc(A1 + 3, 1, 0, "dndclasses:orc_quartermaster", home, 4);
}

// --- Yurt ---------------------------------------------------------------------------------------------------

const YURT_RADIUS: f64 = 4.5;
pub const YURT_HEIGHT: i32 = 7;
const HIDES: [&str; 5] = [
    TANNED_HIDE.base,
    TANNED_HIDE.base,
    PALE_TANNED_HIDE.base,
    GREY_TANNED_HIDE.base,
    TANNED_HIDE.base,
];

/// A hide yurt: round, 9 across and 7 high, under a conical roof round a centre pole, the door facing the
/// middle of the hold and the Bloodtusk mark painted at the back; a carpet, bedrolls, a chest and a cauldron.
pub fn yurt(b: &mut Sb, [ya, yb]: [i32; 2]) {
    let len = f64::from(ya * ya + yb * yb).sqrt();
    let da = -f64::from(ya) / len;
    let db = -f64::from(yb) / len;
    for x in -5..=5 {
        for z in -5..=5 {
            let hide = bs(b.pick(&HIDES));
            let d = f64::from(x * x + z * z).sqrt();
            if d > YURT_RADIUS {
                continue;
            }
            let (a, bb) = (ya + x, yb + z);
            let top = YURT_HEIGHT - (d * 4.0 / YURT_RADIUS).round() as i32;
            b.set(a, 0, bb, bs("minecraft:coarse_dirt"));
            if d < 2.5 {
                b.set(a, 1, bb, bs(TANNED_HIDE_CARPET));
            }
            let wall = d > YURT_RADIUS - 1.0;
            let to_door = (f64::from(x) * da + f64::from(z) * db) / d.max(0.01);
            let door = wall && to_door > 0.85;
            let painted = wall && to_door < -0.9;
            for y in (if d < 2.5 { 2 } else { 1 })..top {
                let block = if painted && y == 3 {
                    PAINTED_HIDE.base()
                } else {
                    hide
                };
                b.set(
                    a,
                    y,
                    bb,
                    if wall && !(door && y <= 2) {
                        block
                    } else {
                        AIR
                    },
                );
            }
            b.set(a, top, bb, hide);
        }
    }
    // The centre pole and the smoke hole round its top.
    for y in 1..YURT_HEIGHT {
        b.set(ya, y, yb, bs("minecraft:spruce_fence"));
    }
    b.set(
        ya,
        YURT_HEIGHT,
        yb,
        pillar("minecraft:stripped_spruce_log", Axis::Y),
    );
    // A chest of supplies at the back.
    let back_a = ya - (da * 3.0).round() as i32;
    let back_b = yb - (db * 3.0).round() as i32;
    b.container(
        back_a,
        1,
        back_b,
        bs("minecraft:chest").facing(get_facing(da, 0.0, db)),
        YURT_LOOT,
    );
    // Two bedrolls either side of the pole, heads towards the back.
    let back = get_facing(-da, 0.0, -db);
    for s in [-1, 1] {
        let foot_a = ya + s * (db * 2.0).round() as i32;
        let foot_b = yb - s * (da * 2.0).round() as i32;
        b.set(
            foot_a,
            1,
            foot_b,
            bs(BROWN_BEDROLL).facing(back).with("part", "foot"),
        );
        b.set(
            foot_a + back.dx(),
            1,
            foot_b + back.dz(),
            bs(BROWN_BEDROLL).facing(back).with("part", "head"),
        );
    }
    b.set(
        ya + (da * 2.0).round() as i32,
        1,
        yb + (db * 2.0).round() as i32,
        bs("minecraft:cauldron"),
    );
}

// --- Gatehouse ----------------------------------------------------------------------------------------------

pub const TOWER_HEIGHT: i32 = 9;
const TOWER_A: i32 = 4;

/// The gatehouse: two 9-high dark oak watchtowers with ladders and archer platforms either side of a
/// five-wide gate under a skull-lined lintel, war banners and a Painted Hide on the towers, an Orc Archer on each.
pub fn gatehouse(b: &mut Sb) {
    let w = PALISADE;
    for side in [-1, 1] {
        let x = side * TOWER_A;
        for y in 0..TOWER_HEIGHT {
            for dx in -1..=1 {
                for dz in -1_i32..=1 {
                    let corner = dx != 0 && dz.abs() == 1;
                    let log = if corner {
                        "minecraft:dark_oak_log"
                    } else {
                        "minecraft:stripped_dark_oak_log"
                    };
                    b.set(x + dx, y, w + dz, pillar(log, Axis::Y));
                }
            }
            b.foundation(x, 0, w, bs("minecraft:terracotta"), 16);
        }
        for y in 1..=TOWER_HEIGHT {
            b.set(x, y, w - 2, bs("minecraft:ladder").facing(Dir::North));
        }
        for dx in -2_i32..=2 {
            for dz in -2_i32..=2 {
                if dx == 0 && dz == -2 {
                    continue;
                }
                b.set(
                    x + dx,
                    TOWER_HEIGHT,
                    w + dz,
                    bs("minecraft:dark_oak_planks"),
                );
                if dx.abs() == 2 && dz.abs() == 2 {
                    b.set(x + dx, TOWER_HEIGHT + 1, w + dz, stake_wall(Dir::South));
                }
            }
        }
        b.set(x - 2 * side, TOWER_HEIGHT + 2, w + 2, bs("minecraft:torch"));
        b.set(x, 4, w + 1, PAINTED_HIDE.base());
        b.war_banner(x, TOWER_HEIGHT - 2, w + 2, Dir::South);
        b.war_banner(x + side, TOWER_HEIGHT - 3, w - 2, Dir::North);
        let post = b.pos(x + side, TOWER_HEIGHT + 1, w);
        b.orc(
            x + side,
            TOWER_HEIGHT + 1,
            w,
            "dndclasses:orc_archer",
            post,
            2,
        );
    }
    // The gate: posts, a lintel of logs and a row of skulls.
    for y in 1..=5 {
        b.set(-2, y, w, pillar("minecraft:dark_oak_log", Axis::Y));
        b.set(2, y, w, pillar("minecraft:dark_oak_log", Axis::Y));
    }
    for x in -2..=2 {
        b.set(x, 6, w, pillar("minecraft:dark_oak_log", Axis::X));
    }
    for x in -2..=2 {
        let s = if x == 0 {
            bs("minecraft:wither_skeleton_skull")
        } else {
            skull(&mut b.b.random)
        };
        b.set(x, 7, w, s);
    }
    b.set(-1, 5, w, lantern(true));
    b.set(1, 5, w, lantern(true));
}
