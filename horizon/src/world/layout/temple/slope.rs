//! Blends the terrace into its mountain (Java `SlopePiece`). Built before everything else, it reshapes the
//! ground round the terrace column by column, from what's there: clears the slope over the terrace, raises a
//! retaining wall of rough stone along the back and sides with a ledge behind it, cuts the ground beyond back
//! to a slope climbing about a block per block (each cut column keeps its own surface), and builds sloping
//! embankments of the column's own ground where it falls away. The cut fades out towards the box's edges.

use super::{DEPTH as TEMPLE_DEPTH, WIDTH as TEMPLE_WIDTH, hash, rubble};
use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::Probe;

/// How far the slope is reshaped beyond the terrace's back and sides, and in front of it.
pub const MARGIN: i32 = 20;
pub const FRONT_MARGIN: i32 = 10;
/// How far below and above the floor the box reaches.
pub const DOWN: i32 = 24;
pub const UP: i32 = 46;
/// The retaining wall's height above the floor, and the ledge behind it.
const WALL: i32 = 3;
const LEDGE: f32 = 3.5;

pub const WIDTH: i32 = TEMPLE_WIDTH + 2 * MARGIN;
pub const DEPTH: i32 = FRONT_MARGIN + TEMPLE_DEPTH + MARGIN;

pub fn build(b: &mut Builder, seed: i64) {
    let floor = DOWN;
    let top = DOWN + UP;
    let (tx0, tx1) = (MARGIN, MARGIN + TEMPLE_WIDTH - 1);
    let (tz0, tz1) = (FRONT_MARGIN, FRONT_MARGIN + TEMPLE_DEPTH - 1);
    for x in 0..WIDTH {
        for z in 0..DEPTH {
            if !b.in_chunk(x, floor, z) {
                continue;
            }
            let dx = (tx0 - x).max(x - tx1).max(0);
            let dz = (tz0 - z).max(z - tz1).max(0);
            if dx == 0 && dz == 0 {
                // On the terrace: clear the slope above the floor.
                b.air(x, floor + 1, z, x, top, z);
                continue;
            }
            column(
                b,
                seed,
                x,
                z,
                floor,
                top,
                ((dx * dx + dz * dz) as f32).sqrt(),
                z < tz0,
            );
        }
    }
}

/// Reshapes one column `d` blocks out from the terrace (in front of it if `front`).
fn column(b: &mut Builder, seed: i64, x: i32, z: i32, floor: i32, top: i32, d: f32, front: bool) {
    // The natural ground: the highest solid block, under any trees, plants and snow.
    let mut ground = -1;
    for y in (0..=top).rev() {
        let Some(p) = b.get(x, y, z) else { continue };
        if is_ground(&p) {
            ground = y;
            break;
        }
        if p.fluid {
            return; // a lake or a stream: leave it be
        }
    }
    let surface_probe = if ground >= 0 {
        b.get(x, ground, z)
    } else {
        None
    };
    let surface = surface_probe
        .as_ref()
        .map_or("minecraft:stone", |p| ground_block(&p.name));
    let under_probe = if ground >= 1 {
        b.get(x, ground - 1, z)
    } else {
        None
    };
    let mut under = match under_probe {
        Some(p) if is_ground(&p) => ground_block(&p.name),
        _ => surface,
    };
    if falls(under) {
        under = "minecraft:stone";
    }
    let (surface, under) = (BlockSpec::new(surface), BlockSpec::new(under));
    // How far the reshaping may move this column: it fades out towards the box's edges.
    let edge = x.min(WIDTH - 1 - x).min(z.min(DEPTH - 1 - z));
    let world = b.pos(x, 0, z);
    let noise = noise(seed, world[0], world[2]);
    let wall = !front && d <= 1.5;

    // Cut: the retaining wall and ledge, then the slope climbing away.
    let mut cut = if d <= LEDGE {
        floor + WALL
    } else {
        let t = d - LEDGE;
        floor + WALL + java_round(t + 0.06 * t * t + 1.5 * noise)
    };
    cut = cut.max(ground - 3 * edge / 2);
    if ground > cut {
        b.air(x, cut + 1, z, x, top, z);
        if !wall {
            b.set(x, cut, z, surface);
            b.set(x, cut - 1, z, under);
        }
    }
    if wall && ground > floor {
        // The retaining wall along the terrace's back and sides, as high as the ground behind it.
        for y in floor + 1..=ground.min(floor + WALL) {
            let p = b.pos(x, y, z);
            b.set(x, y, z, rubble(hash(p[0], p[1], p[2], seed)));
        }
        return;
    }

    // Fill: an embankment where the ground drops away below the terrace.
    let mut fill = floor - if front { 5 } else { WALL } - java_round(d + noise);
    fill = fill.min(ground + 3 * edge / 2);
    if ground < fill {
        for y in (ground + 1).max(0)..fill {
            b.set(x, y, z, under);
        }
        b.set(x, fill, z, surface);
    }
}

/// Natural ground the slope recognises and can copy: the static id it rebuilds a column with.
const GROUND: &[&str] = &[
    "minecraft:stone",
    "minecraft:granite",
    "minecraft:diorite",
    "minecraft:andesite",
    "minecraft:deepslate",
    "minecraft:tuff",
    "minecraft:calcite",
    "minecraft:dirt",
    "minecraft:coarse_dirt",
    "minecraft:grass_block",
    "minecraft:podzol",
    "minecraft:mycelium",
    "minecraft:rooted_dirt",
    "minecraft:moss_block",
    "minecraft:snow_block",
    "minecraft:ice",
    "minecraft:packed_ice",
    "minecraft:blue_ice",
    "minecraft:gravel",
    "minecraft:sand",
    "minecraft:red_sand",
    "minecraft:sandstone",
    "minecraft:red_sandstone",
    "minecraft:terracotta",
    "minecraft:clay",
    "minecraft:mud",
    "minecraft:smooth_basalt",
    "minecraft:dripstone_block",
    "minecraft:cobblestone",
    "minecraft:mossy_cobblestone",
];

/// The copyable id for a ground block (stone for ores and anything not listed).
pub fn ground_block(name: &str) -> &'static str {
    GROUND
        .iter()
        .copied()
        .find(|g| *g == name)
        .unwrap_or("minecraft:stone")
}

fn falls(name: &str) -> bool {
    matches!(
        name,
        "minecraft:gravel" | "minecraft:sand" | "minecraft:red_sand"
    )
}

/// Solid natural ground: not air, liquid, plants, snow layers, logs or leaves (Java `isGround`).
// TODO(horizon-api): no `isOpaque`/material/`#logs` test from a piece; natural ground is recognised by id.
fn is_ground(p: &Probe) -> bool {
    if p.soft() || p.leaves {
        return false;
    }
    GROUND.contains(&p.name.as_str()) || p.name.ends_with("_ore") || p.name.ends_with("_terracotta")
}

/// Smooth value noise in -1..1 over the world's x/z, about 7 blocks across.
fn noise(seed: i64, wx: i32, wz: i32) -> f32 {
    let fx = wx as f32 / 7.0;
    let fz = wz as f32 / 7.0;
    let x0 = fx.floor() as i32;
    let z0 = fz.floor() as i32;
    let tx = smooth(fx - x0 as f32);
    let tz = smooth(fz - z0 as f32);
    let a = lerp(tx, corner(seed, x0, z0), corner(seed, x0 + 1, z0));
    let c = lerp(tx, corner(seed, x0, z0 + 1), corner(seed, x0 + 1, z0 + 1));
    lerp(tz, a, c)
}

/// Java `Math.round(float)`: halves round up.
fn java_round(v: f32) -> i32 {
    (v + 0.5).floor() as i32
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

fn corner(seed: i64, x: i32, z: i32) -> f32 {
    (hash(x, 0, z, seed).rem_euclid(2001) - 1000) as f32 / 1000.0
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}
