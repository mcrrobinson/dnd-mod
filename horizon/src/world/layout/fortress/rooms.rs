//! The fortress rooms (Java `GatePiece`, `HallPiece`, `CorridorPiece`, `ThroneRoomPiece`, `TreasuryPiece`,
//! `ForgePiece`, `BarracksPiece`, `BrewhallPiece`, `MinePiece`).

use super::{
    ALE_KEG_WALL, BARRACKS, BREWHALL, COIN_PILE, FORGE, Fb, FortressPiece, IN, MINE,
    MITHRAL_LATTICE, OUT, Obstacle, REAGENTS, RUNIC, TAVERN_BENCH, TAVERN_TABLE, TREASURY,
    VERTICAL_SLAB, WANTED_POSTER, WAYSTONE, bs, chiseled_runic, masonry, mc_hash,
};
use crate::world::layout::block::{AIR, BlockSpec, lantern, pillar, slab, stairs};
use crate::world::layout::builder::item_stack;
use crate::world::layout::canvas::{BBox, Nbt, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{
    CRACKED_RUNIC_DEEPSLATE_BRICKS, FORGE_BRICKS, GOLD_VEINED_PILLAR,
};
use crate::world::layout::place::{self, Layer};
use crate::world::layout::withering::{Laid, Ruin};

// --- Gate ---------------------------------------------------------------------------------------------------

pub const GATE_WIDTH: i32 = 21;
pub const GATE_DEPTH: i32 = 10;
pub const GATE_HEIGHT: i32 = 18;
/// The terrace runs from the front edge up to the facade.
pub const FACADE: i32 = 4;

fn clan_anvil(color: &'static str) -> Layer {
    Layer(place::racial("clan_anvil"), color)
}

/// The great gate: a paved terrace with braziers, guards and a waystone in front of a towering runic brick
/// facade, flanked by gold-veined pillars and banners, with a chiseled runic doorway under a raised portcullis
/// and the clan crest above it.
///
/// In a desolate fortress the gate is where it was attacked ([`gate_ruin`]).
pub fn gate(b: &mut Fb) {
    const W: i32 = GATE_WIDTH;
    const D: i32 = GATE_DEPTH;
    const H: i32 = GATE_HEIGHT;
    const MID: i32 = W / 2;
    let banner = b.pick(&["red", "blue", "black", "purple"]);

    // Terrace: paved, open to the sky, with a low parapet and a gap for the approach.
    for x in 0..W {
        for z in 0..FACADE {
            b.foundation(x, z);
            let pave = if z == 0 || x == 0 || x == W - 1 {
                "minecraft:deepslate_tiles"
            } else {
                "minecraft:polished_deepslate"
            };
            b.set(x, 0, z, bs(pave));
            b.air(x, 1, z, x, H - 1, z);
        }
    }
    b.fill(MID - 1, 0, 0, MID + 1, 0, FACADE - 1, RUNIC.base());
    for x in 0..W {
        if (x - MID).abs() > 3 {
            b.set(x, 1, 0, RUNIC.wall());
        }
    }
    for z in 1..FACADE {
        b.set(0, 1, z, RUNIC.wall());
        b.set(W - 1, 1, z, RUNIC.wall());
    }
    // Runic Column posts along the parapet, each with a lantern on top.
    for x in [0, MID - 4, MID + 4, W - 1] {
        b.runic_column(x, 1, 2, 0);
        b.set(x, 3, 0, lantern(false));
    }
    b.brazier(2, 1, 2);
    b.brazier(W - 3, 1, 2);

    // The facade: solid masonry from the terrace to the back of the piece.
    for x in 0..W {
        for z in FACADE..D {
            b.foundation(x, z);
            b.set(x, 0, z, bs("minecraft:polished_deepslate"));
            for y in 1..H {
                let m = masonry(&mut b.b);
                b.set(x, y, z, m);
            }
        }
    }
    // Base course, string course and a gold band.
    b.fill(0, 1, FACADE, W - 1, 1, FACADE, RUNIC.base());
    b.fill(0, 11, FACADE, W - 1, 11, FACADE, chiseled_runic());
    b.fill(
        0,
        15,
        FACADE,
        W - 1,
        15,
        FACADE,
        bs("minecraft:gilded_blackstone"),
    );
    // A battered plinth.
    for x in 0..W {
        if (x - MID).abs() > 3 {
            b.set(x, 1, FACADE - 1, RUNIC.stairs(IN, false));
        }
    }
    // Buttresses up the facade's corners: vertical slabs on the plinth.
    for x in [0, W - 1] {
        b.fill(
            x,
            2,
            FACADE - 1,
            x,
            14,
            FACADE - 1,
            bs(VERTICAL_SLAB).facing(OUT),
        );
    }
    // Corbels under the cornice.
    for x in (1..W).step_by(2) {
        b.corbel(x, 15, FACADE - 1, OUT);
    }
    // Cornice overhanging the terrace, and battlements along the top.
    for x in 0..W {
        b.set(
            x,
            16,
            FACADE - 1,
            stairs("minecraft:deepslate_tile_stairs", OUT, true),
        );
        if x % 2 == 1 {
            b.set(x, H - 1, FACADE, AIR);
        } else {
            b.set(x, H - 1, FACADE, RUNIC.wall());
        }
    }

    // The passage, five wide and seven tall, with a portcullis drawn up into the arch.
    b.air(MID - 2, 1, FACADE, MID + 2, 7, D - 1);
    b.fill(MID - 2, 0, FACADE, MID + 2, 0, D - 1, RUNIC.base());
    b.fill(
        MID - 1,
        1,
        FACADE,
        MID + 1,
        1,
        D - 1,
        bs("minecraft:red_carpet"),
    );
    b.fill(
        MID - 2,
        7,
        FACADE + 1,
        MID + 2,
        7,
        FACADE + 1,
        bs("minecraft:iron_bars"),
    );
    b.arch_top(MID - 2, MID + 2, 7, FACADE);
    b.set(MID, 7, D - 2, lantern(true));
    // Chiseled runic door frame with a gold keystone.
    b.fill(MID - 3, 1, FACADE, MID - 3, 8, FACADE, chiseled_runic());
    b.fill(MID + 3, 1, FACADE, MID + 3, 8, FACADE, chiseled_runic());
    b.fill(MID - 3, 8, FACADE, MID + 3, 8, FACADE, chiseled_runic());
    b.set(MID, 8, FACADE, bs("minecraft:gold_block"));

    // The clan crest above the door, in a gilded lozenge.
    b.crest(MID, 13, FACADE, OUT);
    for [dx, y] in [[-1, 12], [1, 12], [-1, 14], [1, 14], [-2, 13], [2, 13]] {
        b.set(MID + dx, y, FACADE, bs("minecraft:gilded_blackstone"));
    }
    b.set(MID, 12, FACADE, chiseled_runic());
    b.set(MID, 14, FACADE, chiseled_runic());

    // Pillars standing out in front of the facade, with banners between them and the door.
    for x in [4, W - 5] {
        b.column(x, FACADE - 1, 14, &[IN]);
        b.set(x, 15, FACADE - 1, bs("minecraft:gold_block"));
    }
    b.banner(
        MID - 5,
        10,
        FACADE - 1,
        OUT,
        banner,
        &[clan_anvil("yellow")],
    );
    b.banner(
        MID + 5,
        10,
        FACADE - 1,
        OUT,
        banner,
        &[clan_anvil("yellow")],
    );
    b.set(MID - 5, 6, FACADE - 1, lantern(false));
    b.set(MID - 5, 5, FACADE - 1, RUNIC.wall());
    b.set(MID + 5, 6, FACADE - 1, lantern(false));
    b.set(MID + 5, 5, FACADE - 1, RUNIC.wall());
    b.fill(MID - 5, 1, FACADE - 1, MID - 5, 4, FACADE - 1, RUNIC.wall());
    b.fill(MID + 5, 1, FACADE - 1, MID + 5, 4, FACADE - 1, RUNIC.wall());

    // Arrow slits.
    for x in [2, W - 3] {
        b.fill(x, 8, FACADE, x, 9, FACADE, bs("minecraft:iron_bars"));
        b.corbel(x, 7, FACADE - 1, OUT);
    }

    // Wanted Posters either side of the door.
    b.set(
        MID - 4,
        3,
        FACADE - 1,
        bs(WANTED_POSTER).facing(OUT).int("sketch", 1),
    );
    b.set(
        MID + 4,
        2,
        FACADE - 1,
        bs(WANTED_POSTER).facing(OUT).int("sketch", 3),
    );

    b.dwarf(MID - 3, 1, 2);
    b.dwarf(MID + 3, 1, 2);

    // The waystone beside the approach.
    b.set(
        MID + 2,
        1,
        1,
        bs(WAYSTONE).facing(OUT).with("half", "lower"),
    );
    b.set(
        MID + 2,
        2,
        1,
        bs(WAYSTONE).facing(OUT).with("half", "upper"),
    );
}

/// The pillars standing out in front of the gate's facade, and how high they go.
const GATE_PILLARS: [i32; 2] = [4, GATE_WIDTH - 5];
const PILLAR_TOP: i32 = 14;
/// The great hall behind the gate: its inside starts this far in from either side, and goes up to here.
const HALL_SIDE: i32 = 3;
const HALL_TOP: i32 = 11;
/// How far out in front of the facade, and past its ends, rubble lies.
const SCREE_OUT: i32 = 12;
const SCREE_SIDE: i32 = 6;

/// Java `Math.round(float)`.
fn jround(v: f32) -> i32 {
    (v + 0.5).floor() as i32
}

fn laid(b: BlockSpec) -> Laid {
    (
        b.name.to_string(),
        b.props().iter().map(|(k, v)| (*k, v.to_string())).collect(),
    )
}

/// The siege of a desolate fortress, scaled by its level's `siege` (Java `GatePiece.ruin`): the doorway smashed in,
/// holes knocked deep into the facade (through to the hall behind, some of them), the battlements and top of the
/// facade broken off in a ragged line, the pillars in front toppled and lying on the ground, gaps in the parapet,
/// and the knocked-out masonry thrown out and heaped down the slope in front.
pub fn gate_ruin(ruin: &mut dyn Ruin, gate: &FortressPiece) -> bool {
    const W: i32 = GATE_WIDTH;
    const D: i32 = GATE_DEPTH;
    const H: i32 = GATE_HEIGHT;
    const MID: i32 = W / 2;
    let siege = ruin.level().params().siege;
    let out = gate.world_direction(0, -1);
    let cover = gate.bbox.max[1];
    let reach = 2 + (4.0 * siege) as i32;
    let at = |x: i32, y: i32, z: i32| gate.world_pos(x, y, z);
    let stone = [
        RUNIC.base,
        RUNIC.base,
        "minecraft:deepslate_bricks",
        "minecraft:cobbled_deepslate",
        "minecraft:polished_deepslate",
        CRACKED_RUNIC_DEEPSLATE_BRICKS.base,
    ];
    // Where the holes are (local x, radius), for the heaps under them.
    let room = 2 + (1.0 + 6.0 * siege) as usize;
    let mut holes: Vec<(f32, f32)> = Vec::with_capacity(room);

    // The doorway smashed in: frame, keystone, arch and portcullis.
    let smashed = ruin.roll(0, 0, 0, 100) < 0.25 + siege;
    if smashed {
        let x = MID as f32 + (ruin.roll(0, 1, 0, 100) - 0.5) * 3.0;
        let radius = 2.5 + 1.5 * siege + ruin.roll(0, 2, 0, 100);
        ruin.breach(
            at(jround(x), 6, FACADE - 1),
            at(jround(x), 5, FACADE + 2),
            radius,
            out,
            reach,
        );
        holes.push((x, radius));
    }
    // Holes knocked into the facade. Most of them (more the worse the siege) go right through it and the hall's
    // front wall behind, into the dark of the hall; the rest are craters a few blocks deep.
    let mean = 1.0 + 6.0 * siege;
    let breaches = mean as i32 + i32::from(ruin.roll(1, 0, 0, 101) < mean % 1.0);
    for j in 0..breaches {
        let through = ruin.roll(j, 0, 0, 102) < 0.3 + 0.6 * siege;
        let x = if through {
            HALL_SIDE + (ruin.roll(j, 1, 0, 102) * (W - 2 * HALL_SIDE) as f32) as i32
        } else {
            1 + (ruin.roll(j, 1, 0, 102) * (W - 2) as f32) as i32
        };
        let y = if through {
            2 + (ruin.roll(j, 2, 0, 102) * (HALL_TOP - 3) as f32) as i32
        } else {
            2 + (ruin.roll(j, 2, 0, 102) * 13.0) as i32
        };
        let radius = 1.5 + ruin.roll(j, 3, 0, 102) * (0.5 + 2.0 * siege);
        let depth = if through {
            D + 1 - FACADE
        } else {
            1 + (ruin.roll(j, 4, 0, 102) * 3.0) as i32
        };
        let dx = ((ruin.roll(j, 5, 0, 102) - 0.5) * 4.0) as i32;
        let dy = ((ruin.roll(j, 6, 0, 102) - 0.5) * 3.0) as i32;
        ruin.breach(
            at(x, y, FACADE - 1),
            at(x + dx, 2.max(y + dy), FACADE + depth),
            radius,
            out,
            reach,
        );
        if holes.len() < room {
            holes.push((x as f32, radius));
        }
    }

    // Pillars toppled: broken off and lying on the terrace and the slope in front.
    let mut toppled = [false; GATE_PILLARS.len()];
    for (i, &px) in GATE_PILLARS.iter().enumerate() {
        let n = i as i32;
        if ruin.roll(n, 0, 0, 103) >= 0.1 + 0.8 * siege {
            continue;
        }
        toppled[i] = true;
        let from = 2 + (ruin.roll(n, 1, 0, 103) * 6.0) as i32;
        let foot = at(px, from, FACADE - 1);
        ruin.crumble(
            foot[0],
            foot[2],
            at(px, H + 1, 0)[1],
            foot[1],
            cover,
            out,
            1,
        );
        // Its capital's stairs go with it.
        for (sx, sz) in [(px - 1, FACADE - 1), (px + 1, FACADE - 1), (px, FACADE - 2)] {
            let s = at(sx, PILLAR_TOP - 1, sz);
            ruin.crumble(s[0], s[2], s[1], s[1], cover, out, 1);
        }
        let fallen: Vec<Laid> = (from..=PILLAR_TOP)
            .map(|y| {
                laid(if y == PILLAR_TOP {
                    chiseled_runic()
                } else {
                    GOLD_VEINED_PILLAR.pillar(Axis::Y)
                })
            })
            .collect();
        ruin.topple(at(px, from, FACADE - 3), out, &fallen);
    }

    // The top broken off in a ragged line: battlements, cornice, gold band and the masonry behind, stepping down
    // towards the front.
    for x in 0..W {
        let n = ruin.patches(x, 0, 4, 104);
        let rows =
            (n * n * (1.0 + 9.0 * siege)) as i32 + i32::from(ruin.roll(x, 0, 0, 105) < 0.3 * siege);
        for dz in -1..=2 {
            let z = FACADE + dz;
            if dz == -1
                && (x == GATE_PILLARS[0] && toppled[0] || x == GATE_PILLARS[1] && toppled[1])
            {
                continue;
            }
            let r = if dz <= 0 {
                rows
            } else {
                rows - 2 * dz + i32::from(ruin.roll(x, dz, 0, 106) < 0.5)
            };
            if r <= 0 {
                continue;
            }
            let top = at(x, H + 1, z);
            ruin.crumble(
                top[0],
                top[2],
                top[1],
                at(0, H - r, 0)[1],
                cover,
                out,
                reach,
            );
        }
    }

    // Great bites out of the top, right back through the facade.
    let mean = 2.0 * siege;
    let bites = mean as i32 + i32::from(ruin.roll(2, 0, 0, 101) < mean % 1.0);
    for j in 0..bites {
        let cx = ruin.roll(j, 0, 0, 109) * (W - 1) as f32;
        let half = 2.0 + ruin.roll(j, 1, 0, 109) * 3.0;
        let deep = 4.0 + ruin.roll(j, 2, 0, 109) * 6.0 * siege;
        for x in (cx - half).floor() as i32..=(cx + half).ceil() as i32 {
            if !(0..W).contains(&x) {
                continue;
            }
            let rows = jround(deep * (1.0 - (x as f32 - cx).abs() / half))
                + i32::from(ruin.roll(x, j, 1, 109) < 0.4);
            if rows <= 0 {
                continue;
            }
            for z in FACADE - 1..D {
                let top = at(x, H + 1, z);
                ruin.crumble(
                    top[0],
                    top[2],
                    top[1],
                    at(0, H - rows, 0)[1],
                    cover,
                    out,
                    reach,
                );
            }
        }
    }

    // Gaps in the parapet, and lantern posts knocked down.
    for x in 0..W {
        for z in 0..FACADE {
            if z > 0 && x > 0 && x < W - 1 || ruin.roll(x, z, 0, 107) >= 0.55 * siege {
                continue;
            }
            let top = at(x, 3, z);
            ruin.crumble(top[0], top[2], top[1], at(0, 1, 0)[1], cover, out, 2);
        }
    }

    // A scree of masonry down the slope in front, thickest at the foot of the wall and under the holes.
    for x in -SCREE_SIDE..W + SCREE_SIDE {
        let lateral = if x < 0 {
            1.0 + x as f32 / SCREE_SIDE as f32
        } else if x >= W {
            1.0 - (x - W + 1) as f32 / SCREE_SIDE as f32
        } else {
            1.0
        };
        for z in FACADE - SCREE_OUT..FACADE {
            let dist = FACADE - z;
            let under: f32 = holes
                .iter()
                .filter(|(hx, hr)| (x as f32 - hx).abs() <= hr + 1.0)
                .map(|_| 0.5)
                .sum();
            let fade = (f64::from(-(dist - 1) as f32 / 3.5)).exp() as f32;
            let amount = siege
                * lateral
                * (1.2 + under.min(1.0))
                * fade
                * (0.35 + ruin.patches(x, z, 3, 108));
            let p = at(x, if dist <= 2 { 9 } else { H + 2 }, z);
            ruin.scree(p[0], p[1], p[2], amount, &stone);
        }
    }
    // And in the passage, under the smashed doorway.
    if smashed {
        for x in MID - 2..=MID + 2 {
            for z in FACADE..D {
                let fade = (f64::from(-(z - FACADE) as f32 / 2.5)).exp() as f32;
                let amount = siege * fade * (0.35 + ruin.patches(x, z, 3, 108));
                let p = at(x, 6, z);
                ruin.scree(p[0], p[1], p[2], amount, &stone);
            }
        }
    }

    let b = gate.bbox;
    ruin.tidy(BBox::new(
        [b.min[0] - 1, b.min[1], b.min[2] - 1],
        [b.max[0] + 1, b.max[1] + 2, b.max[2] + 1],
    ));
    true
}

// --- Great hall ---------------------------------------------------------------------------------------------

pub const HALL_WIDTH: i32 = 17;
pub const HALL_HEIGHT: i32 = 13;
const HALL_MID: i32 = HALL_WIDTH / 2;
/// Pillars stand every `BAY` blocks; side doorways open in every other bay.
pub const BAY: i32 = 7;
const FIRST_PILLAR: i32 = 5;
const PILLAR_X: [i32; 2] = [3, HALL_WIDTH - 4];

/// The z of each pair of side doorways: the middle of every other bay.
fn exit_zs(depth: i32) -> Vec<i32> {
    let mut zs = Vec::new();
    let mut z = FIRST_PILLAR + BAY / 2 + 1;
    while z + 4 < depth {
        zs.push(z);
        z += 2 * BAY;
    }
    zs
}

/// Where the side corridors start, just outside each side doorway, and which way they head.
pub fn hall_exits(hall: &FortressPiece) -> Vec<(Pos, Dir)> {
    let mut exits = Vec::new();
    for z in exit_zs(hall.depth()) {
        exits.push((hall.world_pos(-1, 0, z), hall.world_direction(-1, 0)));
        exits.push((hall.world_pos(HALL_WIDTH, 0, z), hall.world_direction(1, 0)));
    }
    exits
}

/// The great hall: a long, high hall of runic brick with two rows of gold-veined pillars hung with banners,
/// ancestor statues set into the walls, chandeliers down the middle, feasting tables, and doorways under clan
/// crests down both sides.
pub fn hall(b: &mut Fb, piece: &FortressPiece) {
    const W: i32 = HALL_WIDTH;
    const MID: i32 = HALL_MID;
    let length = piece.depth();
    let top = HALL_HEIGHT - 1;
    let exits = exit_zs(length);
    let near_exit = |z: i32, margin: i32| exits.iter().any(|e| (e - z).abs() <= margin);
    let colours = b.pick(&[
        ["red", "yellow"],
        ["blue", "yellow"],
        ["black", "orange"],
        ["purple", "yellow"],
    ]);

    b.shell(W, HALL_HEIGHT, length, bs("minecraft:polished_deepslate"));
    for z in 1..length - 1 {
        let tiled = (z - FIRST_PILLAR) % BAY == 0;
        for x in 1..W - 1 {
            if tiled {
                b.set(x, 0, z, bs("minecraft:deepslate_tiles"));
            }
        }
        b.fill(MID - 1, 0, z, MID + 1, 0, z, RUNIC.base());
        b.fill(MID - 1, 1, z, MID + 1, 1, z, bs("minecraft:red_carpet"));
        // A gold band round the walls and a coved ceiling.
        b.set(0, 6, z, bs("minecraft:gilded_blackstone"));
        b.set(W - 1, 6, z, bs("minecraft:gilded_blackstone"));
        b.set(
            1,
            top - 1,
            z,
            stairs("minecraft:deepslate_tile_stairs", Dir::East, true),
        );
        b.set(
            W - 2,
            top - 1,
            z,
            stairs("minecraft:deepslate_tile_stairs", Dir::West, true),
        );
    }
    for x in 0..W {
        b.set(x, 6, 0, bs("minecraft:gilded_blackstone"));
        b.set(x, 6, length - 1, bs("minecraft:gilded_blackstone"));
    }

    b.doorway(MID, 0, 5, 7);
    b.doorway(MID, length - 1, 5, 7);
    b.crest(MID, 9, 0, IN);
    b.crest(MID, 9, length - 1, OUT);
    for &z in &exits {
        side_doorway(b, 0, z);
        side_doorway(b, W - 1, z);
        b.crest(0, 6, z, Dir::East);
        b.crest(W - 1, 6, z, Dir::West);
    }

    // Ancestor statues set into the walls of the bays without doorways, on chiseled plinths.
    let mut z = FIRST_PILLAR + BAY / 2;
    while z <= length - 5 {
        for az in z..=z + 1 {
            if near_exit(az, 3) {
                continue;
            }
            b.set(0, 2, az, chiseled_runic());
            b.ancestor(0, 3, az, Dir::East);
            b.set(W - 1, 2, az, chiseled_runic());
            b.ancestor(W - 1, 3, az, Dir::West);
        }
        z += BAY;
    }

    // Pillars, each with a banner on its aisle side and a lamp on the wall behind it.
    let mut z = FIRST_PILLAR;
    while z <= length - 5 {
        let bay = (z - FIRST_PILLAR) / BAY;
        let colour = colours[(bay % 2) as usize];
        // The clan's anvil on every banner, in the hall's other colour.
        let anvil = clan_anvil(colours[((bay + 1) % 2) as usize]);
        for x in PILLAR_X {
            let west = x < MID;
            b.column(x, z, top - 1, &[if west { Dir::West } else { Dir::East }]);
            b.banner(
                if west { x + 1 } else { x - 1 },
                9,
                z,
                if west { Dir::East } else { Dir::West },
                colour,
                &[anvil],
            );
        }
        b.corbel(1, 5, z, Dir::East);
        b.set(1, 4, z, lantern(true));
        b.corbel(W - 2, 5, z, Dir::West);
        b.set(W - 2, 4, z, lantern(true));
        // A stepped arch from this pillar to the next one down the hall.
        if z + BAY <= length - 5 {
            for x in PILLAR_X {
                b.fill(x, top - 1, z + 1, x, top - 1, z + BAY - 1, RUNIC.base());
                b.set(x, top - 2, z + 2, RUNIC.slab(true));
                b.set(x, top - 2, z + BAY - 2, RUNIC.slab(true));
            }
        }
        b.banner(1, 9, z, Dir::East, colour, &[anvil]);
        b.banner(W - 2, 9, z, Dir::West, colour, &[anvil]);
        z += BAY;
    }

    // Chandeliers down the middle, and froglights set into the ceiling between them.
    let mut z = FIRST_PILLAR + 4;
    while z <= length - 5 {
        b.chandelier(MID, top, z, 4);
        z += BAY;
    }
    let froglight = pillar("minecraft:ochre_froglight", Axis::Y);
    let mut z = 2;
    while z < length - 1 {
        b.set(MID, top, z, froglight);
        b.set(4, top, z + 3, froglight);
        b.set(W - 5, top, z + 3, froglight);
        z += BAY;
    }

    // Feasting tables either side of the aisle, in the bays without doorways.
    for z in FIRST_PILLAR + 1..=length - 5 {
        if (z - FIRST_PILLAR) % BAY == 0 || near_exit(z, 3) {
            continue;
        }
        for x in [5, W - 6] {
            b.set(x, 1, z, slab("minecraft:dark_oak_slab", true));
            table_top(b, x, z);
            b.set(
                x - 1,
                1,
                z,
                stairs("minecraft:dark_oak_stairs", Dir::West, false),
            );
            b.set(
                x + 1,
                1,
                z,
                stairs("minecraft:dark_oak_stairs", Dir::East, false),
            );
        }
    }

    let dwarves = 4 + b.next_int(3);
    for _ in 0..dwarves {
        let x = MID + b.next_int(3) - 1;
        let z = 3 + b.next_int(length - 6);
        b.dwarf(x, 1, z);
    }
}

/// A three-wide, four-tall doorway in a side wall (constant x), framed in chiseled runic brick.
fn side_doorway(b: &mut Fb, x: i32, z: i32) {
    b.air(x, 1, z - 1, x, 4, z + 1);
    b.fill(x, 1, z - 2, x, 4, z - 2, chiseled_runic());
    b.fill(x, 1, z + 2, x, 4, z + 2, chiseled_runic());
    b.fill(x, 5, z - 2, x, 5, z + 2, chiseled_runic());
    b.set(x, 4, z - 1, RUNIC.stairs(Dir::South, true));
    b.set(x, 4, z + 1, RUNIC.stairs(Dir::North, true));
}

fn table_top(b: &mut Fb, x: i32, z: i32) {
    let roll = b.next_int(10);
    if roll < 2 {
        let candle = b.candle();
        b.set(x, 2, z, candle);
    } else if roll < 4 {
        b.item_frame_item(x, 2, z, Dir::Up, "minecraft:cooked_beef");
    } else if roll < 5 {
        b.item_frame_item(x, 2, z, Dir::Up, "minecraft:bread");
    } else if roll < 6 {
        b.item_frame_item(x, 2, z, Dir::Up, "minecraft:honey_bottle");
    } else if roll < 7 {
        b.set(x, 2, z, bs("minecraft:flower_pot"));
    }
}

// --- Corridor -----------------------------------------------------------------------------------------------

/// A short vaulted passage from a side doorway of the great hall to one of the rooms.
pub fn corridor(b: &mut Fb) {
    const W: i32 = 5;
    const D: i32 = 5;
    b.shell(W, 6, D, bs("minecraft:polished_deepslate"));
    b.air(1, 1, 0, 3, 4, 0);
    b.air(1, 1, D - 1, 3, 4, D - 1);
    b.fill(2, 0, 0, 2, 0, D - 1, RUNIC.base());
    for z in 0..D {
        b.set(
            1,
            4,
            z,
            stairs("minecraft:deepslate_tile_stairs", Dir::East, true),
        );
        b.set(
            3,
            4,
            z,
            stairs("minecraft:deepslate_tile_stairs", Dir::West, true),
        );
    }
    b.set(2, 4, D / 2, lantern(true));
}

// --- Throne room --------------------------------------------------------------------------------------------

/// The dais top is this far above the floor; the treasury door opens from it.
pub const DAIS_HEIGHT: i32 = 2;

/// The throne room: pillars, a two-step dais with a gold throne, braziers, the king's ancestors on the back
/// wall, and the treasury door hidden behind the throne.
pub fn throne_room(b: &mut Fb) {
    const W: i32 = 19;
    const D: i32 = 17;
    const H: i32 = 15;
    const MID: i32 = W / 2;
    let top = H - 1;
    let back = D - 1;
    let colour = b.pick(&["red", "blue", "purple"]);

    b.shell(W, H, D, bs("minecraft:polished_deepslate"));
    b.doorway(MID, 0, 5, 7);
    for z in 0..D {
        b.set(0, 6, z, bs("minecraft:gilded_blackstone"));
        b.set(W - 1, 6, z, bs("minecraft:gilded_blackstone"));
        b.set(0, 10, z, bs("minecraft:gold_block"));
        b.set(W - 1, 10, z, bs("minecraft:gold_block"));
    }
    for x in 0..W {
        b.set(x, 10, back, bs("minecraft:gold_block"));
    }

    // The carpet up to the dais.
    b.fill(MID - 1, 0, 1, MID + 1, 0, 10, RUNIC.base());
    b.fill(MID - 1, 1, 1, MID + 1, 1, 10, bs("minecraft:red_carpet"));

    // Pillars down both sides.
    for z in [3, 7, 11] {
        b.column(3, z, top - 1, &[Dir::West]);
        b.column(W - 4, z, top - 1, &[Dir::East]);
        b.banner(4, 10, z, Dir::East, colour, &[]);
        b.banner(W - 5, 10, z, Dir::West, colour, &[]);
        if z + 4 <= 11 {
            for x in [3, W - 4] {
                b.fill(x, top - 1, z + 1, x, top - 1, z + 3, RUNIC.base());
                b.set(x, top - 2, z + 2, RUNIC.slab(true));
            }
        }
    }
    // Corbels under the gold band down both walls.
    for z in (1..D - 1).step_by(2) {
        b.corbel(1, 9, z, Dir::East);
        b.corbel(W - 2, 9, z, Dir::West);
    }

    // The dais: two broad steps up to the throne.
    b.fill(4, 1, 12, W - 5, 1, back - 1, RUNIC.base());
    b.fill(4, 1, 11, W - 5, 1, 11, RUNIC.stairs(IN, false));
    b.fill(6, 2, 13, W - 7, 2, back - 1, RUNIC.base());
    b.fill(6, 2, 12, W - 7, 2, 12, RUNIC.stairs(IN, false));
    b.fill(MID - 1, 3, 13, MID + 1, 3, 13, bs("minecraft:red_carpet"));
    // Balustrades along the sides of the dais.
    b.fill(4, 2, 13, 4, 2, back - 1, RUNIC.wall());
    b.fill(W - 5, 2, 13, W - 5, 2, back - 1, RUNIC.wall());

    // The throne.
    b.set(MID, 3, 14, RUNIC.stairs(IN, false));
    b.set(MID - 1, 3, 14, bs("minecraft:gold_block"));
    b.set(MID + 1, 3, 14, bs("minecraft:gold_block"));
    b.set(MID - 1, 4, 14, RUNIC.slab(false));
    b.set(MID + 1, 4, 14, RUNIC.slab(false));
    b.fill(
        MID,
        3,
        back - 1,
        MID,
        6,
        back - 1,
        bs("minecraft:gold_block"),
    );
    b.set(MID, 5, back - 1, bs("minecraft:gilded_blackstone"));
    b.set(MID, 7, back - 1, chiseled_runic());
    b.crest(MID, 8, back - 1, OUT);
    // Mithral grilles either side of the throne, and the king's ancestors on the back wall.
    b.fill(MID - 2, 3, 14, MID - 2, 4, 14, bs(MITHRAL_LATTICE));
    b.fill(MID + 2, 3, 14, MID + 2, 4, 14, bs(MITHRAL_LATTICE));
    for x in [MID - 3, MID + 3] {
        b.set(x, 4, back, chiseled_runic());
        b.ancestor(x, 5, back, OUT);
    }
    b.banner(MID - 3, 9, back - 1, OUT, colour, &[]);
    b.banner(MID + 3, 9, back - 1, OUT, colour, &[]);
    b.brazier(4, 2, 12);
    b.brazier(W - 5, 2, 12);
    b.brazier(6, 3, 13);
    b.brazier(W - 7, 3, 13);

    // The treasury door, hidden behind the throne at dais height.
    b.air(
        MID - 1,
        DAIS_HEIGHT + 1,
        back,
        MID + 1,
        DAIS_HEIGHT + 3,
        back,
    );
    b.set(MID - 1, DAIS_HEIGHT + 1, back - 1, AIR);
    b.set(MID + 1, DAIS_HEIGHT + 1, back - 1, AIR);

    b.chandelier(MID, top, 5, 5);
    b.chandelier(MID, top, 10, 5);
    let froglight = pillar("minecraft:ochre_froglight", Axis::Y);
    for z in (2..D - 1).step_by(5) {
        b.set(5, top, z, froglight);
        b.set(W - 6, top, z, froglight);
    }

    b.dwarf_with(MID, 3, 13, crown);
    b.dwarf(MID - 3, 1, 9);
    b.dwarf(MID + 3, 1, 9);
}

/// `MountainDwarfEntity.crown()`: the king's tag and regalia. The name ("King <name>") and 64 max health are
/// applied by `entities::settlement::dwarves` on the dwarf's first join when it sees the tag.
fn crown(nbt: &mut Nbt) {
    place::tag(nbt, "dndclasses.role.dwarf_king");
    nbt.put(
        "equipment",
        Nbt::compound()
            .with("head", item_stack("minecraft:golden_helmet", 1))
            .with("chest", item_stack("minecraft:golden_chestplate", 1))
            .with("mainhand", item_stack("minecraft:netherite_axe", 1)),
    );
    nbt.put(
        "drop_chances",
        Nbt::compound().with("head", Nbt::Float(1.0)),
    );
}

// --- Treasury -----------------------------------------------------------------------------------------------

/// The treasury behind the throne: coin heaps along the walls, treasure chests on plinths, amethyst between
/// runic columns at the back, and a Clockwork Door (Hard) in the doorway.
pub fn treasury(b: &mut Fb) {
    const W: i32 = 13;
    const D: i32 = 11;
    const H: i32 = 7;
    const MID: i32 = W / 2;
    b.shell(W, H, D, RUNIC.base());
    b.air(MID - 1, 1, 0, MID + 1, 3, 0);
    b.fill(MID - 1, 1, 1, MID + 1, 1, 1, bs(MITHRAL_LATTICE));
    b.set(MID, 1, 1, AIR);
    for x in 1..W - 1 {
        b.set(x, H - 1, 1, bs("minecraft:gilded_blackstone"));
        b.set(x, H - 1, D - 2, bs("minecraft:gilded_blackstone"));
    }

    // Heaps of coins along the walls, highest in the corners, with the odd gold or emerald block showing.
    let hoard = [COIN_PILE, COIN_PILE, COIN_PILE, "minecraft:gold_block"];
    for x in 1..W - 1 {
        for z in 2..D - 1 {
            let edge = (x - 1).min(W - 2 - x).min(D - 2 - z);
            if edge > 1 || (x - MID).abs() <= 1 {
                continue;
            }
            let heap = 2 - edge + i32::from(b.chance(0.4));
            for y in 1..=heap {
                let emerald = b.chance(0.04);
                let block = if emerald {
                    "minecraft:emerald_block"
                } else {
                    b.pick(&hoard)
                };
                if block == COIN_PILE || (y == heap && !emerald) {
                    let layers = if y < heap {
                        8
                    } else {
                        3 + (x * 31 + z * 17).rem_euclid(5)
                    };
                    b.set(x, y, z, bs(COIN_PILE).int("layers", layers));
                } else {
                    b.set(x, y, z, bs(block));
                }
            }
        }
    }
    if b.chance(0.35) {
        b.set(1, 4, D - 2, bs("minecraft:diamond_block"));
    }

    // Treasure chests on plinths down the middle.
    let mut z = 4;
    while z <= D - 3 {
        b.set(MID - 2, 1, z, bs("minecraft:gilded_blackstone"));
        b.chest(MID - 2, 2, z, Dir::East, TREASURY);
        b.set(MID + 2, 1, z, bs("minecraft:gilded_blackstone"));
        b.chest(MID + 2, 2, z, Dir::West, TREASURY);
        z += 3;
    }
    b.set(MID, 1, D - 2, bs("minecraft:amethyst_block"));
    b.runic_column(MID - 1, 1, H - 2, D - 2);
    b.runic_column(MID + 1, 1, H - 2, D - 2);
    b.set(
        MID,
        2,
        D - 2,
        bs("minecraft:amethyst_cluster").facing(Dir::Up),
    );

    for z in (3..D - 1).step_by(3) {
        b.set(MID, H - 2, z, lantern(true));
    }
    b.dwarf(MID, 1, 3);

    // Last, so the randoms above match treasuries generated before the door was added.
    b.obstacle(MID - 1, 1, 0, MID + 1, 3, 0, Obstacle::ClockworkDoor);
}

// --- Forge --------------------------------------------------------------------------------------------------

/// The forge: blast furnaces under a forge-brick hood, anvils and smithing tables, a lava hearth, a lava
/// channel behind a grate, and the reagent cache under an Alchemical Seal (Medium).
pub fn forge(b: &mut Fb) {
    const W: i32 = 13;
    const D: i32 = 13;
    const H: i32 = 9;
    const MID: i32 = W / 2;
    let back = D - 1;
    let fb = FORGE_BRICKS;
    b.shell(W, H, D, bs("minecraft:polished_deepslate"));
    b.doorway(MID, 0, 3, 4);
    b.fill(1, 0, 1, 3, 0, back - 1, fb.base());
    b.fill(W - 4, 0, 1, W - 2, 0, back - 1, fb.base());
    b.fill(MID - 2, 0, 4, MID + 2, 0, 8, fb.base());

    // The lava channel, one deep, behind a grate.
    for x in 2..=W - 3 {
        b.set(x, -1, back - 1, fb.base());
        b.set(x, 0, back - 1, bs("minecraft:lava"));
        b.set(x, 1, back - 1, bs("minecraft:iron_bars"));
        b.set(x, 2, back - 1, AIR);
    }
    b.set(1, 0, back - 1, bs("minecraft:magma_block"));
    b.set(W - 2, 0, back - 1, bs("minecraft:magma_block"));
    b.fill(
        1,
        H - 2,
        back - 1,
        W - 2,
        H - 2,
        back - 1,
        stairs("minecraft:deepslate_tile_stairs", OUT, true),
    );

    // Blast furnaces down the left wall, a chimney breast and hood over them.
    let mut z = 2;
    while z <= back - 3 {
        b.set(
            1,
            1,
            z,
            bs("minecraft:blast_furnace")
                .facing(Dir::East)
                .flag("lit", true),
        );
        b.set(1, 2, z, fb.base());
        b.set(1, 1, z + 1, bs("minecraft:smoker").facing(Dir::East));
        z += 2;
    }
    b.fill(1, 2, 2, 1, H - 2, back - 2, fb.base());
    for z in 1..back - 1 {
        b.set(2, 4, z, fb.stairs(Dir::West, true));
        b.set(2, 5, z, fb.stairs(Dir::West, false));
    }

    // Anvils, smithing tables and a grindstone down the right wall.
    let anvils = [
        "minecraft:anvil",
        "minecraft:chipped_anvil",
        "minecraft:damaged_anvil",
    ];
    let a1 = b.pick(&anvils);
    b.set(W - 2, 1, 2, bs(a1).facing(IN));
    b.set(W - 2, 1, 3, bs("minecraft:smithing_table"));
    let a2 = b.pick(&anvils);
    b.set(W - 2, 1, 5, bs(a2).facing(IN));
    b.set(W - 2, 1, 6, bs("minecraft:stonecutter"));
    b.set(W - 2, 1, 8, bs("minecraft:grindstone").facing(Dir::West));
    b.set(W - 2, 1, 9, bs("minecraft:smithing_table"));
    b.set(W - 2, 1, 4, fb.slab(true));
    b.set(W - 2, 1, 7, fb.slab(true));

    // The great hearth.
    b.fill(
        MID - 1,
        1,
        5,
        MID + 1,
        1,
        7,
        bs("minecraft:gilded_blackstone"),
    );
    b.set(MID, 1, 6, bs("minecraft:lava_cauldron"));
    b.set(MID - 1, 2, 5, bs("minecraft:campfire"));
    b.set(MID + 1, 2, 7, bs("minecraft:campfire"));
    b.fill(MID - 1, 5, 5, MID + 1, 5, 7, fb.base());
    b.set(MID, 5, 6, bs("minecraft:iron_bars"));
    b.set(MID - 1, 6, 6, fb.stairs(Dir::East, false));
    b.set(MID + 1, 6, 6, fb.stairs(Dir::West, false));
    b.set(MID, 6, 5, fb.stairs(IN, false));
    b.set(MID, 6, 7, fb.stairs(OUT, false));
    for [dx, z] in [[-1, 5], [1, 5], [-1, 7], [1, 7]] {
        b.set(MID + dx, 6, z, fb.slab(false));
    }
    b.fill(MID, 6, 6, MID, H - 2, 6, bs("minecraft:iron_chain"));
    b.set(MID - 1, 4, 5, lantern(true));
    b.set(MID + 1, 4, 7, lantern(true));

    // Chests of tools and ingots, and work hung on the walls.
    b.chest(2, 1, back - 2, Dir::East, FORGE);
    b.chest(W - 3, 1, back - 2, Dir::West, FORGE);
    let work = [
        "minecraft:iron_axe",
        "minecraft:iron_pickaxe",
        "minecraft:golden_axe",
        "minecraft:iron_shovel",
        "minecraft:shield",
        "minecraft:iron_sword",
    ];
    let mut z = 2;
    while z <= back - 3 {
        let item = b.pick(&work);
        b.item_frame_item(W - 2, 3, z, Dir::West, item);
        z += 3;
    }
    b.set(3, H - 2, 3, lantern(true));
    b.set(W - 4, H - 2, 3, lantern(true));

    b.dwarf(MID - 2, 1, 3);
    b.dwarf(MID + 2, 1, 8);

    // The reagent cache. Last, so the randoms above match forges generated before it was added.
    b.b.container(
        1,
        1,
        back - 1,
        bs("minecraft:barrel").facing(Dir::Up),
        REAGENTS,
    );
    b.obstacle(1, 2, back - 1, 1, 2, back - 1, Obstacle::AlchemicalSeal);
}

// --- Barracks -----------------------------------------------------------------------------------------------

/// The barracks: bunks and footlockers down both walls, armour stands down the middle, a weapon rack and the
/// quartermaster's chest.
pub fn barracks(b: &mut Fb) {
    const W: i32 = 13;
    const D: i32 = 13;
    const H: i32 = 8;
    const MID: i32 = W / 2;
    let back = D - 1;
    let blanket = b.pick(&["red", "blue", "gray", "brown"]);
    b.shell(W, H, D, bs("minecraft:spruce_planks"));
    b.doorway(MID, 0, 3, 4);

    let mut z = 2;
    while z <= back - 2 {
        b.bed(2, 1, z, Dir::West, blanket);
        b.bed(W - 3, 1, z, Dir::East, blanket);
        if z % 4 == 2 {
            b.barrel(3, 1, z, Dir::Up, BARRACKS);
            b.barrel(W - 4, 1, z, Dir::Up, BARRACKS);
        }
        if z % 4 == 0 {
            b.set(1, 2, z, bs("minecraft:spruce_fence"));
            b.set(1, 3, z, lantern(false));
            b.set(W - 2, 2, z, bs("minecraft:spruce_fence"));
            b.set(W - 2, 3, z, lantern(false));
        }
        z += 2;
    }

    // Armour stands down the middle.
    let mut z = 3;
    while z <= back - 3 {
        let helmet = if b.chance(0.3) {
            "minecraft:golden_helmet"
        } else {
            "minecraft:iron_helmet"
        };
        b.armor_stand(
            MID,
            1,
            z,
            OUT,
            &[
                helmet,
                "minecraft:iron_chestplate",
                "minecraft:chainmail_leggings",
                "minecraft:iron_boots",
            ],
        );
        b.set(MID, 0, z, bs("minecraft:polished_blackstone_bricks"));
        z += 3;
    }

    // The weapon rack and the quartermaster's chest.
    let mut x = 2;
    while x <= W - 3 {
        let axe = if b.chance(0.25) {
            "minecraft:golden_axe"
        } else {
            "minecraft:iron_axe"
        };
        b.item_frame_item(x, 3, back - 1, OUT, axe);
        x += 2;
    }
    b.chest(MID, 1, back - 1, OUT, BARRACKS);
    b.fill(
        1,
        5,
        back - 1,
        W - 2,
        5,
        back - 1,
        bs("minecraft:spruce_planks"),
    );
    for x in (1..=W - 2).step_by(2) {
        b.corbel(x, 4, back - 1, OUT);
    }
    b.set(MID, H - 2, 3, lantern(true));
    b.set(MID, H - 2, back - 3, lantern(true));

    for i in 0..3 {
        b.dwarf(MID + (i - 1) * 2, 1, 5 + i * 2);
    }
}

// --- Brewhall -----------------------------------------------------------------------------------------------

/// A mead hall: walls lined with stacked ale casks, a long table laid with roasts and mugs, and a roaring
/// forge-brick hearth at the back between walls of ale kegs.
pub fn brewhall(b: &mut Fb) {
    const W: i32 = 13;
    const D: i32 = 13;
    const H: i32 = 9;
    const MID: i32 = W / 2;
    let back = D - 1;
    let fb = FORGE_BRICKS;
    b.shell(W, H, D, bs("minecraft:dark_oak_planks"));
    b.doorway(MID, 0, 3, 4);

    // Casks two high down both walls, a third of them still full.
    for z in 2..=back - 2 {
        for y in 1..=2 {
            if b.chance(0.35) {
                b.barrel(1, y, z, Dir::East, BREWHALL);
            } else {
                b.set(1, y, z, bs("minecraft:barrel").facing(Dir::East));
            }
            if b.chance(0.35) {
                b.barrel(W - 2, y, z, Dir::West, BREWHALL);
            } else {
                b.set(W - 2, y, z, bs("minecraft:barrel").facing(Dir::West));
            }
        }
        b.set(1, 3, z, slab("minecraft:dark_oak_slab", false));
        b.set(W - 2, 3, z, slab("minecraft:dark_oak_slab", false));
    }

    // The long table with tavern benches down both sides.
    let feast = [
        "minecraft:cooked_beef",
        "minecraft:cooked_porkchop",
        "minecraft:bread",
        "minecraft:honey_bottle",
        "minecraft:mushroom_stew",
        "minecraft:cooked_mutton",
        "minecraft:baked_potato",
    ];
    for z in 3..=back - 3 {
        for x in MID - 1..=MID + 1 {
            b.set(x, 1, z, bs(TAVERN_TABLE));
            if x != MID && b.chance(0.6) {
                let item = b.pick(&feast);
                b.item_frame_item(x, 2, z, Dir::Up, item);
            } else if x == MID && z % 3 == 0 {
                let candle = b.candle();
                b.set(x, 2, z, candle);
            }
        }
        b.set(MID - 2, 1, z, bs(TAVERN_BENCH).axis(Axis::Z));
        b.set(MID + 2, 1, z, bs(TAVERN_BENCH).axis(Axis::Z));
    }

    // Ale kegs filling the back wall either side of the hearth.
    b.fill(1, 1, back, MID - 3, 4, back, bs(ALE_KEG_WALL).facing(OUT));
    b.fill(
        MID + 3,
        1,
        back,
        W - 2,
        4,
        back,
        bs(ALE_KEG_WALL).facing(OUT),
    );

    // The hearth in the back wall.
    b.fill(MID - 2, 1, back - 1, MID + 2, 4, back - 1, fb.base());
    b.set(MID, 1, back - 1, bs("minecraft:campfire").facing(OUT));
    b.air(MID, 2, back - 1, MID, 2, back - 1);
    b.fill(MID, 3, back - 1, MID, H - 1, back - 1, fb.base());
    b.fill(
        MID - 3,
        1,
        back - 1,
        MID - 3,
        5,
        back - 1,
        bs(VERTICAL_SLAB).facing(OUT),
    );
    b.fill(
        MID + 3,
        1,
        back - 1,
        MID + 3,
        5,
        back - 1,
        bs(VERTICAL_SLAB).facing(OUT),
    );
    b.set(MID - 2, 5, back - 1, fb.stairs(Dir::East, false));
    b.fill(MID - 1, 5, back - 1, MID + 1, 5, back - 1, fb.base());
    b.set(MID + 2, 5, back - 1, fb.stairs(Dir::West, false));
    b.set(MID - 1, 6, back - 1, fb.stairs(Dir::East, false));
    b.set(MID + 1, 6, back - 1, fb.stairs(Dir::West, false));
    b.set(MID - 1, 1, back - 1, bs("minecraft:smoker").facing(OUT));
    b.set(MID + 1, 1, back - 1, bs("minecraft:smoker").facing(OUT));
    b.fill(
        MID - 2,
        5,
        back - 2,
        MID + 2,
        5,
        back - 2,
        fb.stairs(OUT, true),
    );
    b.set(MID - 2, 6, back - 2, lantern(false));
    b.set(MID + 2, 6, back - 2, lantern(false));

    b.chandelier(MID, H - 1, 6, 3);
    b.dwarf(MID - 2, 1, 5);
    b.dwarf(MID + 2, 1, 7);
    b.dwarf(MID, 1, back - 2);
}

// --- Mine ---------------------------------------------------------------------------------------------------

const MINE_W: i32 = 13;
const MINE_D: i32 = 13;
const MINE_H: i32 = 10;
const MINE_MID: i32 = MINE_W / 2;
const ORES: [&str; 12] = [
    "minecraft:deepslate_iron_ore",
    "minecraft:deepslate_iron_ore",
    "minecraft:deepslate_iron_ore",
    "minecraft:deepslate_gold_ore",
    "minecraft:deepslate_gold_ore",
    "minecraft:deepslate_copper_ore",
    "minecraft:deepslate_coal_ore",
    "minecraft:deepslate_coal_ore",
    "minecraft:deepslate_lapis_ore",
    "minecraft:deepslate_redstone_ore",
    "minecraft:deepslate_emerald_ore",
    "minecraft:deepslate_diamond_ore",
];

/// The cavern: a lumpy dome over the whole floor, opening onto the corridor at the front.
fn mine_open(x: i32, y: i32, z: i32, seed: i64) -> bool {
    if !(1..=MINE_H - 2).contains(&y) || !(1..=MINE_W - 2).contains(&x) || z > MINE_D - 2 {
        return false;
    }
    if z == 0 {
        return (x - MINE_MID).abs() <= 1 && y <= 4;
    }
    let dx = f64::from(x - MINE_MID) / 5.5;
    let dy = f64::from(y - 1) / 7.5;
    let dz = (f64::from(z) - f64::from(MINE_D) / 2.0) / 6.0;
    let h = mc_hash(x, y, z) ^ seed;
    let wobble = (((h as u64) >> 16) & 0xFF) as f64 / 255.0 * 0.35;
    dx * dx + dy * dy + dz * dz < 1.0 - wobble || ((x - MINE_MID).abs() <= 1 && y <= 4 && z <= 3)
}

/// A working mine: a rough cavern studded with ore and amethyst, shored up with timber, a rail line and an ore
/// cart down the middle, and an ore pocket behind a Collapsed Passage (Medium) in the back left corner.
pub fn mine(b: &mut Fb) {
    const MID: i32 = MINE_MID;
    let shape = b.next_long();
    for x in 0..MINE_W {
        for z in 0..MINE_D {
            b.foundation(x, z);
            let floor = if b.chance(0.3) {
                "minecraft:cobbled_deepslate"
            } else {
                "minecraft:deepslate"
            };
            b.set(x, 0, z, bs(floor));
            for y in 1..MINE_H {
                let roll = b.next_float();
                if mine_open(x, y, z, shape) {
                    b.set(x, y, z, AIR);
                    continue;
                }
                let exposed = mine_open(x + 1, y, z, shape)
                    || mine_open(x - 1, y, z, shape)
                    || mine_open(x, y + 1, z, shape)
                    || mine_open(x, y - 1, z, shape)
                    || mine_open(x, y, z + 1, shape)
                    || mine_open(x, y, z - 1, shape);
                if exposed && roll < 0.14 {
                    let ore = b.pick(&ORES);
                    b.set(x, y, z, bs(ore));
                } else if exposed && roll < 0.17 {
                    b.set(x, y, z, bs("minecraft:amethyst_block"));
                } else {
                    b.set(
                        x,
                        y,
                        z,
                        bs(if roll < 0.3 {
                            "minecraft:tuff"
                        } else {
                            "minecraft:deepslate"
                        }),
                    );
                }
            }
        }
    }

    // The rail line in from the corridor, with an ore cart on it. A rail's shape turns with the piece (Java
    // `BlockState.rotate`); `BlockSpec::rotated` only turns properties it is given, so the shape is set here.
    let rail_shape = match b.frame {
        crate::world::layout::builder::Frame::Facing {
            facing: Dir::East | Dir::West,
            ..
        } => "east_west",
        _ => "north_south",
    };
    for z in 0..=MINE_D - 3 {
        b.set(MID, 0, z, bs("minecraft:polished_deepslate"));
        b.set(MID, 1, z, bs("minecraft:rail").with("shape", rail_shape));
    }
    b.chest_cart(MID, 1, MINE_D - 4, MINE);

    // Timber shoring and lamps.
    for z in [3, 8] {
        for x in [MID - 3, MID + 3] {
            b.fill(x, 1, z, x, 3, z, pillar("minecraft:dark_oak_log", Axis::Y));
        }
        b.fill(
            MID - 3,
            4,
            z,
            MID + 3,
            4,
            z,
            pillar("minecraft:dark_oak_log", Axis::X),
        );
        b.set(
            MID - 2,
            3,
            z,
            stairs("minecraft:dark_oak_stairs", Dir::West, true),
        );
        b.set(
            MID + 2,
            3,
            z,
            stairs("minecraft:dark_oak_stairs", Dir::East, true),
        );
        b.set(MID - 1, 3, z, lantern(true));
        b.set(MID + 1, 3, z, lantern(true));
    }

    // Amethyst growing up from the floor, and the miners' gear.
    for [x, z] in [[2, 6], [MINE_W - 3, 5], [3, 10]] {
        b.set(x, 0, z, bs("minecraft:amethyst_block"));
        b.set(x, 1, z, bs("minecraft:amethyst_cluster").facing(Dir::Up));
    }
    b.chest(MID + 2, 1, 4, Dir::West, MINE);
    b.set(MID - 2, 1, 4, bs("minecraft:crafting_table"));
    b.item_frame_item(MID - 2, 2, 4, Dir::Up, "minecraft:iron_pickaxe");

    for i in 0..2 {
        b.dwarf_with(MID + if i == 0 { -2 } else { 2 }, 1, 6, |nbt| {
            nbt.put(
                "equipment",
                Nbt::compound().with("mainhand", item_stack("minecraft:iron_pickaxe", 1)),
            );
        });
    }

    ore_pocket(b);
}

/// The ore pocket in the back left corner, walled off and choked by a 2x2x2 Collapsed Passage.
fn ore_pocket(b: &mut Fb) {
    b.fill(1, 1, 9, 4, 3, 9, bs("minecraft:deepslate"));
    b.fill(1, 3, 10, 4, 3, 11, bs("minecraft:deepslate"));
    b.air(1, 1, 10, 2, 2, 11);
    b.air(5, 1, 10, 5, 2, 11);
    for [x, y, z] in [
        [0, 1, 10],
        [0, 2, 11],
        [1, 3, 11],
        [2, 3, 10],
        [1, 2, 12],
        [2, 1, 12],
        [1, 1, 9],
    ] {
        let ore = b.pick(&ORES);
        b.set(x, y, z, bs(ore));
    }
    b.set(2, 3, 11, bs("minecraft:amethyst_block"));
    b.chest(1, 1, 11, Dir::East, MINE);
    b.obstacle(3, 1, 10, 4, 2, 11, Obstacle::CollapsedPassage);
}
