//! The dungeon's surface entrance round the top of its stair (Java `EntrancePiece`): the Crypt's barrow, the
//! Goblin Warren's cave mouth behind a palisade and the Dwarven Ruin's broken gatehouse, each with the
//! Adventurer's Signpost on its approach.
//!
//! As in the Java, everything the layout depends on is drawn first from the piece's random; the earthworks
//! only fill air in the chunk being built, so later draws (block textures only) differ from chunk to chunk.

use crate::world::layout::block::{AIR, BlockSpec, pillar, slab};
use crate::world::layout::canvas::Probe;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::TARNISHED_GILDING;
use crate::world::layout::random::JavaRandom;

use super::campaign;
use super::dressing::rubble_layers;
use super::piece::{DungeonBuilder, DungeonPiece};
use super::theme::{Theme, jround};

pub const SIGNPOST: &str = "dndclasses:adventurers_signpost";

pub const BARROW_RADIUS: i32 = 13;
const STONE_RING: i32 = 12;
const BARROW_STONES: i32 = 9;
const MOUND_RADIUS: f64 = 9.5;
const MOUND_TOP: i32 = 4;
const SHAFT: i32 = 3;
const PASSAGE_END: i32 = 10;
const LINTEL_END: i32 = 7;
const PASSAGE_HEIGHT: i32 = 3;

const PALISADE: i32 = STONE_RING;
const TRAIL_GAP: f64 = 12.0;
const STAKES: [&str; 4] = [
    "minecraft:spruce_log",
    "minecraft:spruce_log",
    "minecraft:oak_log",
    "minecraft:stripped_spruce_log",
];

const HALL: i32 = 6;
const HALL_WALL: i32 = 5;
const TOWER: i32 = 7;
const HALL_CLEAR: i32 = 8;
const HALL_FOOTING: i32 = 8;

const GRASS: BlockSpec = BlockSpec::new("minecraft:grass_block");
const SKULL: BlockSpec = BlockSpec::new("minecraft:skeleton_skull");
const SPRUCE_FENCE: BlockSpec = BlockSpec::new("minecraft:spruce_fence");
const SPRUCE_LOG: BlockSpec = BlockSpec::new("minecraft:spruce_log");

/// The entrance's box round the stair top at (cx, top, cz).
pub fn entrance_box(cx: i32, cz: i32, top: i32) -> crate::world::layout::canvas::BBox {
    crate::world::layout::canvas::BBox::new(
        [cx - BARROW_RADIUS, top - 8, cz - BARROW_RADIUS],
        [cx + BARROW_RADIUS, top + 8, cz + BARROW_RADIUS],
    )
}

pub fn build(p: &DungeonPiece, b: &mut DungeonBuilder) {
    // Every theme gets the 27-wide box, so the Java's plain stone ring for other themes never applies.
    match p.theme() {
        Theme::Crypt => barrow(p, b),
        Theme::GoblinWarren => cave_mouth(p, b),
        Theme::DwarvenRuin => gatehouse(p, b),
    }
}

/// Air, a replaceable block or a fluid: what earthworks fill and footings go down through.
fn open(p: &Probe) -> bool {
    p.air || p.replaceable || p.fluid
}

/// `isFullCube`, approximated: a solid block that isn't leaves.
// TODO(horizon-api): Probe has no full-cube test.
fn full_cube(p: &Probe) -> bool {
    !p.soft() && !p.leaves
}

/// The local height of the ground at local (x, z), or `None` if the column isn't in this chunk.
fn ground_at(p: &DungeonPiece, b: &mut DungeonBuilder, x: i32, z: i32) -> Option<i32> {
    let pos = b.pos(x, 0, z);
    let chunk = b.canvas().chunk_box();
    if !chunk.contains([pos[0], chunk.min[1], pos[2]]) {
        return None;
    }
    let free = b.canvas().surface(pos[0], pos[2], true)?;
    Some(free - 1 - p.info.floor_y)
}

/// `out` blocks along `way` and `side` blocks to its right from the middle: the signpost.
fn signpost(p: &DungeonPiece, b: &mut DungeonBuilder, c: i32, way: Dir, out: i32, side: i32) {
    let right = way.cw();
    let x = c + way.dx() * out + right.dx() * side;
    let z = c + way.dz() * out + right.dz() * side;
    let Some(ground) = ground_at(p, b, x, z) else {
        return;
    };
    b.set(
        x,
        ground + 1,
        z,
        BlockSpec::new(SIGNPOST).facing(way.opposite()),
    );
    b.set(x, ground + 2, z, AIR);
    let pos = b.pos(x, ground + 1, z);
    if b.contains(pos) {
        // TODO(merge): campaign — the signpost shows `DungeonState.name` and `tierText`; it's handed the raw ids.
        let nbt = campaign::signpost(p.info.start_key, p.theme().id(), p.info.tier);
        b.canvas().block_entity(pos, nbt);
    }
}

// ---------------------------------------------------------------- the Crypt's barrow

fn barrow(p: &DungeonPiece, b: &mut DungeonBuilder) {
    let ground = p.top - p.info.floor_y;
    let c = BARROW_RADIUS;
    let passage = Dir::from_horizontal(b.random().next_int_bound(4));
    let ring_offset = b.random().next_double() * std::f64::consts::PI * 2.0;
    let stone_seed = b.random().next_long();
    mound(p, b, ground, c);
    dromos(b, ground, c, passage);
    stone_ring(p, b, c, ring_offset, stone_seed);
    signpost(p, b, c, passage, PASSAGE_END + 1, 2);
}

/// The mound's height `r` blocks out from the shaft's middle.
pub fn mound_height(r: f64) -> i32 {
    if r <= f64::from(SHAFT) + 0.5 {
        return MOUND_TOP;
    }
    if r > MOUND_RADIUS {
        return 0;
    }
    let t = (r - f64::from(SHAFT) - 0.5) / (MOUND_RADIUS - f64::from(SHAFT) - 0.5);
    jround(f64::from(MOUND_TOP - 1) * (1.0 - t * t)) + i32::from(t < 0.2)
}

fn mound(p: &DungeonPiece, b: &mut DungeonBuilder, ground: i32, c: i32) {
    for x in 0..p.width() {
        for z in 0..p.depth() {
            let dx = x - c;
            let dz = z - c;
            if dx.abs().max(dz.abs()) <= SHAFT {
                let shell = b.theme.shell();
                b.set(x, ground + MOUND_TOP, z, shell);
                b.set(x, ground + MOUND_TOP + 1, z, GRASS);
                continue;
            }
            let h = mound_height(f64::from(dx * dx + dz * dz).sqrt());
            if h <= 0 {
                continue;
            }
            for y in ground - 4..=ground + h {
                let Some(now) = b.get(x, y, z) else { break };
                if open(&now) {
                    let earth = if y == ground + h {
                        GRASS
                    } else if b.random().next_float() < 0.85 {
                        BlockSpec::new("minecraft:dirt")
                    } else {
                        BlockSpec::new("minecraft:coarse_dirt")
                    };
                    b.set(x, y, z, earth);
                }
            }
        }
    }
}

fn dromos(b: &mut DungeonBuilder, ground: i32, c: i32, dir: Dir) {
    let side = dir.cw();
    for t in SHAFT - 1..=PASSAGE_END {
        for l in -2..=2 {
            let x = c + dir.dx() * t + side.dx() * l;
            let z = c + dir.dz() * t + side.dz() * l;
            let inside = l.abs() <= 1;
            if inside {
                if t > SHAFT {
                    let s = b.surface();
                    b.set(x, ground, z, s);
                }
                for y in 1..=PASSAGE_HEIGHT {
                    b.set(x, ground + y, z, AIR);
                }
            } else if t > SHAFT && t <= LINTEL_END {
                for y in 0..=PASSAGE_HEIGHT {
                    let s = b.surface();
                    b.set(x, ground + y, z, s);
                }
            }
            if t > SHAFT && t <= LINTEL_END {
                let s = b.surface();
                b.set(x, ground + PASSAGE_HEIGHT + 1, z, s);
            } else if inside && t > LINTEL_END + 1 {
                for y in PASSAGE_HEIGHT + 1..=MOUND_TOP + 1 {
                    b.set(x, ground + y, z, AIR);
                }
            }
        }
    }
    // The door stones and their capstone
    let t = LINTEL_END + 1;
    let accent = b.theme.accent();
    for l in -2..=2 {
        let x = c + dir.dx() * t + side.dx() * l;
        let z = c + dir.dz() * t + side.dz() * l;
        if l.abs() == 2 {
            for y in 0..=PASSAGE_HEIGHT + 1 {
                b.set(x, ground + y, z, accent);
            }
        } else {
            b.set(x, ground + PASSAGE_HEIGHT + 1, z, accent);
        }
        b.set(
            x,
            ground + PASSAGE_HEIGHT + 2,
            z,
            slab("minecraft:polished_deepslate_slab", false),
        );
    }
    // A soul lantern hangs from the roof where the passage meets the stair
    let x = c + dir.dx() * SHAFT + side.dx() * 2;
    let z = c + dir.dz() * SHAFT + side.dz() * 2;
    let light = b.theme.light(true);
    b.set(x, ground + PASSAGE_HEIGHT, z, light);
}

fn stone_ring(p: &DungeonPiece, b: &mut DungeonBuilder, c: i32, ring_offset: f64, seed: i64) {
    let t = b.theme;
    for i in 0..BARROW_STONES {
        let mut random = JavaRandom::new(seed.wrapping_add(i64::from(i)));
        let angle =
            ring_offset + f64::from(i) * std::f64::consts::PI * 2.0 / f64::from(BARROW_STONES);
        let ox = angle.cos();
        let oz = angle.sin();
        let x = c + jround(ox * f64::from(STONE_RING));
        let z = c + jround(oz * f64::from(STONE_RING));
        let height = 2 + random.next_int_bound(3);
        let fallen = random.next_float() < 0.25;
        let skull = random.next_float() < 0.35;
        let Some(ground) = ground_at(p, b, x, z) else {
            continue;
        };
        b.set(x, ground - 1, z, t.surface(&mut random));
        b.set(x, ground, z, t.surface(&mut random));
        if fallen {
            // A low line of stone on the grass, toppled in towards the mound
            for k in 0..height {
                let s = t.surface(&mut random);
                b.set(
                    x - jround(ox * f64::from(k)),
                    ground + 1,
                    z - jround(oz * f64::from(k)),
                    s,
                );
            }
            continue;
        }
        for y in 1..=height {
            let s = if y == height {
                t.accent()
            } else {
                t.surface(&mut random)
            };
            b.set(x, ground + y, z, s);
        }
        if skull {
            b.set(x, ground + height + 1, z, SKULL);
        }
    }
}

// ---------------------------------------------------------------- the Goblin Warren's cave mouth

fn cave_mouth(p: &DungeonPiece, b: &mut DungeonBuilder) {
    let ground = p.top - p.info.floor_y;
    let c = BARROW_RADIUS;
    let mouth = Dir::from_horizontal(b.random().next_int_bound(4));
    let seed = b.random().next_long();
    knoll(p, b, ground, c, seed);
    tunnel(b, ground, c, mouth, seed);
    signpost(p, b, c, mouth, PALISADE + 1, 3);
    palisade(p, b, c, mouth, seed);
    totems(p, b, c, mouth, seed);
}

/// A random of its own position, so every chunk draws the same texture there.
fn at(seed: i64, x: i32, y: i32, z: i32) -> JavaRandom {
    let mix = i64::from(x)
        .wrapping_mul(341_873_128_712)
        .wrapping_add(i64::from(y).wrapping_mul(9_123_456_789))
        .wrapping_add(i64::from(z).wrapping_mul(132_897_987_541));
    JavaRandom::new(seed ^ mix)
}

fn rock(r: &mut JavaRandom) -> BlockSpec {
    let f = r.next_float();
    BlockSpec::new(if f < 0.45 {
        "minecraft:stone"
    } else if f < 0.7 {
        "minecraft:cobblestone"
    } else if f < 0.85 {
        "minecraft:mossy_cobblestone"
    } else {
        "minecraft:andesite"
    })
}

fn knoll_top(r: &mut JavaRandom) -> BlockSpec {
    let f = r.next_float();
    BlockSpec::new(if f < 0.35 {
        "minecraft:grass_block"
    } else if f < 0.6 {
        "minecraft:coarse_dirt"
    } else if f < 0.8 {
        "minecraft:mossy_cobblestone"
    } else {
        "minecraft:stone"
    })
}

fn knoll(p: &DungeonPiece, b: &mut DungeonBuilder, ground: i32, c: i32, seed: i64) {
    for x in 0..p.width() {
        for z in 0..p.depth() {
            let dx = x - c;
            let dz = z - c;
            let mut r = at(seed, x, 0, z);
            if dx.abs().max(dz.abs()) <= SHAFT {
                let shell = b.theme.shell();
                b.set(x, ground + MOUND_TOP, z, shell);
                b.set(x, ground + MOUND_TOP + 1, z, knoll_top(&mut r));
                continue;
            }
            let h = mound_height(f64::from(dx * dx + dz * dz).sqrt());
            if h <= 0 {
                continue;
            }
            let h = 1.max(h + r.next_int_bound(3) - 1);
            for y in ground - 4..=ground + h {
                let Some(now) = b.get(x, y, z) else { break };
                if open(&now) {
                    let s = if y == ground + h {
                        knoll_top(&mut r)
                    } else if r.next_float() < 0.7 {
                        rock(&mut r)
                    } else {
                        BlockSpec::new("minecraft:dirt")
                    };
                    b.set(x, y, z, s);
                }
            }
        }
    }
}

fn tunnel(b: &mut DungeonBuilder, ground: i32, c: i32, dir: Dir, seed: i64) {
    let side = dir.cw();
    for t in SHAFT - 1..=PASSAGE_END {
        for l in -2..=2 {
            let x = c + dir.dx() * t + side.dx() * l;
            let z = c + dir.dz() * t + side.dz() * l;
            let mut r = at(seed, x, 1, z);
            let inside = l.abs() <= 1;
            if inside {
                if t > SHAFT {
                    let s = if r.next_float() < 0.7 {
                        "minecraft:coarse_dirt"
                    } else {
                        "minecraft:cobblestone"
                    };
                    b.set(x, ground, z, BlockSpec::new(s));
                }
                for y in 1..=PASSAGE_HEIGHT {
                    b.set(x, ground + y, z, AIR);
                }
            } else if t > SHAFT && t <= LINTEL_END {
                for y in 0..=PASSAGE_HEIGHT {
                    b.set(x, ground + y, z, rock(&mut r));
                }
            }
            if t > SHAFT && t <= LINTEL_END {
                b.set(x, ground + PASSAGE_HEIGHT + 1, z, rock(&mut r));
            } else if inside && t > LINTEL_END + 1 {
                for y in PASSAGE_HEIGHT + 1..=MOUND_TOP + 1 {
                    b.set(x, ground + y, z, AIR);
                }
            }
        }
    }
    // The timber frame at the mouth
    let t = LINTEL_END + 1;
    let across = side.axis();
    for l in -2..=2 {
        let x = c + dir.dx() * t + side.dx() * l;
        let z = c + dir.dz() * t + side.dz() * l;
        if l.abs() == 2 {
            for y in 0..=PASSAGE_HEIGHT {
                b.set(x, ground + y, z, SPRUCE_LOG);
            }
            b.set(x, ground + PASSAGE_HEIGHT + 1, z, SPRUCE_LOG);
            b.set(
                x,
                ground + PASSAGE_HEIGHT + 2,
                z,
                SKULL.int("rotation", dir.horizontal() * 4 % 16),
            );
        } else {
            b.set(
                x,
                ground + PASSAGE_HEIGHT + 1,
                z,
                pillar("minecraft:spruce_log", across),
            );
        }
    }
    // A lantern hangs where the tunnel meets the stair
    let x = c + dir.dx() * SHAFT + side.dx() * 2;
    let z = c + dir.dz() * SHAFT + side.dz() * 2;
    let light = b.theme.light(true);
    b.set(x, ground + PASSAGE_HEIGHT, z, light);
}

/// `MathHelper.wrapDegrees(double)`.
fn wrap_degrees(degrees: f64) -> f64 {
    let mut d = degrees % 360.0;
    if d >= 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

fn palisade(p: &DungeonPiece, b: &mut DungeonBuilder, c: i32, mouth: Dir, seed: i64) {
    let trail = f64::from(mouth.dz()).atan2(f64::from(mouth.dx()));
    let mut done = std::collections::HashSet::new();
    for i in 0..96 {
        let angle = f64::from(i) * std::f64::consts::PI * 2.0 / 96.0;
        let x = c + jround(angle.cos() * f64::from(PALISADE));
        let z = c + jround(angle.sin() * f64::from(PALISADE));
        if !done.insert((x, z)) {
            continue;
        }
        let off = wrap_degrees((angle - trail).to_degrees()).abs();
        let mut r = at(seed, x, 2, z);
        let f = r.next_float();
        if off < TRAIL_GAP || f < 0.15 {
            continue;
        }
        let Some(ground) = ground_at(p, b, x, z) else {
            continue;
        };
        if f < 0.3 {
            for y in 1..=2 {
                b.set(x, ground + y, z, SPRUCE_FENCE);
            }
            continue;
        }
        let height = 2 + r.next_int_bound(2);
        let stake = BlockSpec::new(STAKES[r.next_int_bound(STAKES.len() as i32) as usize]);
        for y in 1..=height {
            b.set(x, ground + y, z, stake);
        }
        let topper = r.next_float();
        if topper < 0.06 {
            b.set(x, ground + height + 1, z, BlockSpec::new("minecraft:torch"));
        } else if topper < 0.35 {
            b.set(x, ground + height + 1, z, SPRUCE_FENCE);
        }
    }
    // The gate posts either side of the trail
    let side = mouth.cw();
    for l in [-2, 2] {
        let x = c + mouth.dx() * PALISADE + side.dx() * l;
        let z = c + mouth.dz() * PALISADE + side.dz() * l;
        let Some(ground) = ground_at(p, b, x, z) else {
            continue;
        };
        for y in 1..=3 {
            b.set(x, ground + y, z, SPRUCE_LOG);
        }
        let mut r = at(seed, x, 3, z);
        let head = if r.next_float() < 0.2 {
            "minecraft:zombie_head"
        } else {
            "minecraft:skeleton_skull"
        };
        b.set(
            x,
            ground + 4,
            z,
            BlockSpec::new(head).int("rotation", r.next_int_bound(16)),
        );
    }
}

fn totems(p: &DungeonPiece, b: &mut DungeonBuilder, c: i32, mouth: Dir, seed: i64) {
    let side = mouth.cw();
    let mut spots = Vec::new();
    for l in [-3, 3] {
        spots.push([
            c + mouth.dx() * 11 + side.dx() * l,
            c + mouth.dz() * 11 + side.dz() * l,
        ]);
    }
    for l in [-10, 10] {
        spots.push([
            c - mouth.dx() * 4 + side.dx() * l,
            c - mouth.dz() * 4 + side.dz() * l,
        ]);
    }
    for [x, z] in spots {
        let Some(ground) = ground_at(p, b, x, z) else {
            continue;
        };
        let mut r = at(seed, x, 4, z);
        b.set(x, ground, z, BlockSpec::new("minecraft:coarse_dirt"));
        b.set(x, ground + 1, z, SPRUCE_LOG);
        b.set(
            x,
            ground + 2,
            z,
            BlockSpec::new("minecraft:stripped_spruce_log"),
        );
        for l in [-1, 1] {
            if r.next_float() < 0.7 {
                b.set(
                    x + side.dx() * l,
                    ground + 2,
                    z + side.dz() * l,
                    SPRUCE_FENCE,
                );
            }
        }
        let head = if r.next_float() < 0.7 {
            BlockSpec::new("minecraft:carved_pumpkin").facing(mouth)
        } else {
            SKULL.int("rotation", r.next_int_bound(16))
        };
        b.set(x, ground + 3, z, head);
    }
}

// ---------------------------------------------------------------- the Dwarven Ruin's gatehouse

fn gate_stone(t: Theme, r: &mut JavaRandom) -> BlockSpec {
    if r.next_float() < 0.03 {
        BlockSpec::new("minecraft:gilded_blackstone")
    } else {
        t.surface(r)
    }
}

fn gatehouse(p: &DungeonPiece, b: &mut DungeonBuilder) {
    let ground = p.top - p.info.floor_y;
    let c = BARROW_RADIUS;
    let mouth = Dir::from_horizontal(b.random().next_int_bound(4));
    let seed = b.random().next_long();
    let mut fallen = [false; 4];
    let fallen_count = 1 + b.random().next_int_bound(2);
    for _ in 0..fallen_count {
        fallen[b.random().next_int_bound(4) as usize] = true;
    }
    hall(b, ground, c, seed, &fallen);
    gateway(b, ground, c, mouth, seed);
    ruined_surrounds(p, b, c, mouth, seed);
    signpost(p, b, c, mouth, BARROW_RADIUS - 2, 3);
}

fn tower_at(dx: i32, dz: i32) -> i32 {
    if dx.abs() < HALL - 1 || dz.abs() < HALL - 1 {
        return -1;
    }
    i32::from(dx > 0) + if dz > 0 { 2 } else { 0 }
}

/// Fills down from local y `ground - 1` with the foundation block through open blocks, at most `HALL_FOOTING`.
fn footing(b: &mut DungeonBuilder, x: i32, z: i32, ground: i32) {
    let f = b.theme.foundation();
    for y in (ground - HALL_FOOTING..=ground - 1).rev() {
        match b.get(x, y, z) {
            Some(now) if open(&now) => b.set(x, y, z, f),
            _ => break,
        }
    }
}

fn hall(b: &mut DungeonBuilder, ground: i32, c: i32, seed: i64, fallen: &[bool; 4]) {
    let t = b.theme;
    for x in c - HALL..=c + HALL {
        for z in c - HALL..=c + HALL {
            let dx = x - c;
            let dz = z - c;
            let ring = dx.abs().max(dz.abs());
            if ring <= SHAFT {
                continue;
            }
            let mut r = at(seed, x, 0, z);
            // Footing down to solid ground
            footing(b, x, z, ground);
            let floor = if ring == HALL {
                gate_stone(t, &mut r)
            } else {
                t.floor(&mut r)
            };
            b.set(x, ground, z, floor);
            let tower = tower_at(dx, dz);
            let height = if tower >= 0 {
                if fallen[tower as usize] {
                    1 + r.next_int_bound(2)
                } else {
                    TOWER + r.next_int_bound(2)
                }
            } else if ring == HALL {
                if r.next_float() < 0.35 {
                    r.next_int_bound(HALL_WALL)
                } else {
                    HALL_WALL
                }
            } else {
                0
            };
            // Collapsed Rubble drifted over the hall floor, deepest against the walls
            let rubble = if tower < 0
                && ring < HALL
                && ring > SHAFT + 1
                && r.next_float() < if ring == HALL - 1 { 0.45 } else { 0.15 }
            {
                1 + r.next_int_bound(if ring == HALL - 1 { 4 } else { 2 })
            } else {
                0
            };
            for y in 1..=HALL_CLEAR {
                let s = if y == 1 && rubble > 0 {
                    rubble_layers(rubble)
                } else if y <= height {
                    gate_stone(t, &mut r)
                } else if tower >= 0
                    && !fallen[tower as usize]
                    && y == height + 1
                    && dx.abs() == HALL
                    && dz.abs() == HALL
                {
                    t.surface_wall()
                } else if tower < 0 && ring == HALL - 1 && y == HALL_WALL && r.next_float() < 0.3 {
                    // What's left of the roof: a ledge along the inside of the walls
                    slab("minecraft:polished_blackstone_brick_slab", true)
                } else {
                    AIR
                };
                b.set(x, ground + y, z, s);
            }
        }
    }
}

fn gateway(b: &mut DungeonBuilder, ground: i32, c: i32, dir: Dir, seed: i64) {
    let t = b.theme;
    let side = dir.cw();
    let broken_side = if at(seed, c, 5, c).next_boolean() {
        1
    } else {
        -1
    };
    for l in -2..=2 {
        let x = c + dir.dx() * HALL + side.dx() * l;
        let z = c + dir.dz() * HALL + side.dz() * l;
        if l.abs() == 2 {
            for y in 1..=HALL_WALL + 1 {
                b.set(x, ground + y, z, TARNISHED_GILDING.base());
            }
            b.set(x, ground + HALL_WALL + 2, z, t.accent());
            continue;
        }
        for y in 1..=4 {
            b.set(x, ground + y, z, AIR);
        }
        b.set(
            x,
            ground + 5,
            z,
            if l == broken_side { AIR } else { t.accent() },
        );
        b.set(x, ground, z, t.trim());
    }
    // The approach
    for step in HALL + 1..=BARROW_RADIUS {
        for l in -1..=1 {
            let x = c + dir.dx() * step + side.dx() * l;
            let z = c + dir.dz() * step + side.dz() * l;
            let mut r = at(seed, x, 6, z);
            footing(b, x, z, ground);
            let s = if r.next_float() < 0.7 {
                t.floor(&mut r)
            } else {
                BlockSpec::new("minecraft:cobbled_deepslate")
            };
            b.set(x, ground, z, s);
            for y in 1..=4 {
                b.set(x, ground + y, z, AIR);
            }
        }
    }
    // The fallen piece of the lintel, in front of the doorway
    let x = c + dir.dx() * (HALL + 2) + side.dx() * (broken_side * 2);
    let z = c + dir.dz() * (HALL + 2) + side.dz() * (broken_side * 2);
    b.set(x, ground + 1, z, t.accent());
}

fn ruined_surrounds(p: &DungeonPiece, b: &mut DungeonBuilder, c: i32, mouth: Dir, seed: i64) {
    let t = b.theme;
    let mut layout = at(seed, 0, 7, 0);
    let side = mouth.cw();
    for _ in 0..14 {
        let angle = layout.next_double() * std::f64::consts::PI * 2.0;
        let dist = f64::from(HALL + 2) + layout.next_double() * f64::from(BARROW_RADIUS - HALL - 3);
        let x = c + jround(angle.cos() * dist);
        let z = c + jround(angle.sin() * dist);
        let drum = layout.next_float() < 0.3;
        let lying = Dir::from_horizontal(layout.next_int_bound(4));
        let lateral = (x - c) * side.dx() + (z - c) * side.dz();
        let ahead = (x - c) * mouth.dx() + (z - c) * mouth.dz();
        if lateral.abs() <= 3 && ahead > 0 {
            continue; // keep the approach clear
        }
        let Some(ground) = ground_at(p, b, x, z) else {
            continue;
        };
        let mut r = at(seed, x, 8, z);
        match b.get(x, ground + 1, z) {
            Some(here) if here.air || here.replaceable => {}
            _ => continue,
        }
        if drum {
            let fallen = TARNISHED_GILDING.base().axis(lying.axis());
            b.set(x, ground + 1, z, fallen);
            b.set(x + lying.dx(), ground + 1, z + lying.dz(), fallen);
        } else {
            let s = if r.next_float() < 0.6 {
                BlockSpec::new("minecraft:cobbled_deepslate")
            } else {
                gate_stone(t, &mut r)
            };
            b.set(x, ground + 1, z, s);
            if r.next_float() < 0.4 {
                b.set(
                    x,
                    ground + 2,
                    z,
                    slab("minecraft:cobbled_deepslate_slab", false),
                );
            }
            // and the heap's spill of rubble beside it, where the ground is level
            let spill = Dir::from_horizontal(r.next_int_bound(4));
            let sx = x + spill.dx();
            let sz = z + spill.dz();
            let beside = b.get(sx, ground + 1, sz);
            let under = b.get(sx, ground, sz);
            if let (Some(beside), Some(under)) = (beside, under)
                && beside.air
                && full_cube(&under)
            {
                b.set(sx, ground + 1, sz, rubble_layers(1 + r.next_int_bound(3)));
            }
        }
    }
    for l in [-3, 3] {
        let x = c + mouth.dx() * (HALL + 4) + side.dx() * l;
        let z = c + mouth.dz() * (HALL + 4) + side.dz() * l;
        let Some(ground) = ground_at(p, b, x, z) else {
            continue;
        };
        b.set(x, ground, z, t.trim());
        b.set(
            x,
            ground + 1,
            z,
            BlockSpec::new("minecraft:polished_blackstone_bricks"),
        );
        b.set(
            x,
            ground + 2,
            z,
            BlockSpec::new("minecraft:polished_deepslate"),
        );
        b.set(
            x,
            ground + 3,
            z,
            BlockSpec::new("minecraft:chiseled_deepslate"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::dir::Axis;

    #[test]
    fn mound_slopes_from_the_shaft() {
        assert_eq!(mound_height(0.0), MOUND_TOP);
        assert_eq!(mound_height(10.0), 0);
        assert!(mound_height(6.0) < MOUND_TOP && mound_height(6.0) > 0);
    }

    #[test]
    fn wrap_degrees_like_minecraft() {
        assert_eq!(wrap_degrees(190.0), -170.0);
        assert_eq!(wrap_degrees(-190.0), 170.0);
        assert_eq!(wrap_degrees(180.0), -180.0);
    }

    #[test]
    fn towers_are_the_corners() {
        assert_eq!(tower_at(0, 6), -1);
        assert_eq!(tower_at(5, 6), 3);
        assert_eq!(tower_at(-6, -5), 0);
    }

    #[test]
    fn pillar_axis_is_horizontal() {
        assert_eq!(
            pillar("minecraft:spruce_log", Axis::X).prop("axis"),
            Some("x")
        );
    }
}
