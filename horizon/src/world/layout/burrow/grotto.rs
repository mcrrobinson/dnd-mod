//! The lush grotto beyond the east workshop (Java `GrottoPiece`): a cave of moss round a clay-bottomed pool,
//! carved as a lumpy ellipsoid 37 blocks east of the stair, reached by a short tunnel from the workshop's far
//! doorway, its shell always built whole. Azaleas, dripleaf, glow berries, spore blossoms, roots and lichen.

use super::{masonry, sentinel};
use crate::world::layout::block::{AIR, BlockSpec, leaves};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;

pub const CENTER: i32 = 37;
const RX: f64 = 8.5;
const RY: f64 = 5.0;
const RZ: f64 = 9.5;
/// The ellipsoid's middle height (the floor is near y -1).
const MID: i32 = 3;
/// Shell thickness, in units of the normalised radius.
const SHELL: f64 = 1.4;
/// The tunnel from the workshop runs from here to the cave.
pub const TUNNEL_FROM: i32 = super::workshop::FAR;

fn b(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

/// Normalised distance from the middle, roughened with a little cheap noise so it's not a perfect egg.
fn distance(a: i32, y: i32, c: i32) -> f64 {
    let dx = f64::from(a - CENTER) / RX;
    let dy = f64::from(y - MID) / RY;
    let dz = f64::from(c) / RZ;
    let wobble = 0.08 * (f64::from(a) * 0.9 + f64::from(c) * 0.4).sin()
        + 0.06 * (f64::from(c) * 1.1 - f64::from(y) * 0.7).cos();
    (dx * dx + dy * dy + dz * dz).sqrt() + wobble
}

fn in_pool(a: i32, c: i32) -> bool {
    let da = a - (CENTER + 2);
    f64::from(da * da) / 9.0 + f64::from(c * c) / 12.0 <= 1.0
}

pub fn build(bd: &mut Builder) {
    let min_a = TUNNEL_FROM + 1;
    let max_a = CENTER + 12;
    // Carve the cave and its shell. The floor is flattened at y -1, so the ellipsoid's lower cap is solid.
    for a in min_a..=max_a {
        for c in -14..=14 {
            for y in -4..=11 {
                let d = distance(a, y, c);
                if d > SHELL {
                    continue;
                }
                if d <= 1.0 && y >= 0 {
                    bd.set(a, y, c, AIR);
                } else if y <= 0 {
                    let s = if bd.chance(0.15) {
                        "minecraft:rooted_dirt"
                    } else {
                        "minecraft:moss_block"
                    };
                    bd.set(a, y, c, b(s));
                } else {
                    let r = bd.next_float();
                    let s = if r < 0.35 {
                        "minecraft:moss_block"
                    } else if r < 0.5 {
                        "minecraft:rooted_dirt"
                    } else if r < 0.6 {
                        "minecraft:clay"
                    } else {
                        "minecraft:stone"
                    };
                    bd.set(a, y, c, b(s));
                }
            }
        }
    }
    // The tunnel from the workshop's doorway, three wide and four high, in a shell of masonry.
    for a in TUNNEL_FROM + 1..=TUNNEL_FROM + 4 {
        for c in -2i32..=2 {
            for y in -1..=4 {
                let shell = c.abs() == 2 || y == -1 || y == 4;
                if shell && distance(a, y, c) > 1.0 {
                    let block = if y == -1 {
                        b("minecraft:moss_block")
                    } else {
                        masonry(bd)
                    };
                    bd.set(a, y, c, block);
                } else if !shell {
                    bd.set(a, y, c, AIR);
                }
            }
        }
    }

    // The floor and ceiling dressing, column by column.
    for a in min_a..=max_a {
        for c in -13..=13 {
            if distance(a, 0, c) > 1.0 {
                continue;
            }
            if in_pool(a, c) {
                bd.set(a, -2, c, b("minecraft:clay"));
                bd.set(a, -1, c, b("minecraft:water"));
                if bd.chance(0.3) {
                    // Big dripleaf: a stem standing in the water on the clay, the leaf just above it.
                    bd.set(
                        a,
                        -1,
                        c,
                        b("minecraft:big_dripleaf_stem")
                            .facing(Dir::North)
                            .flag("waterlogged", true),
                    );
                    bd.set(a, 0, c, b("minecraft:big_dripleaf").facing(Dir::North));
                }
            } else {
                bd.set(a, -1, c, b("minecraft:moss_block"));
                let r = bd.next_float();
                let plant = if r < 0.25 {
                    Some("minecraft:moss_carpet")
                } else if r < 0.33 {
                    Some("minecraft:azalea")
                } else if r < 0.38 {
                    Some("minecraft:flowering_azalea")
                } else if r < 0.5 {
                    Some("minecraft:short_grass")
                } else {
                    None
                };
                if let Some(plant) = plant {
                    bd.set(a, 0, c, b(plant));
                } else if r < 0.55 {
                    let leaf = b("minecraft:small_dripleaf").facing(Dir::East);
                    bd.set(a, 0, c, leaf.with("half", "lower"));
                    bd.set(a, 1, c, leaf.with("half", "upper"));
                }
            }
            // Hang things from the ceiling: the first solid block above the cave's air in this column.
            let ceiling = (1..=10).find(|&y| distance(a, y, c) > 1.0).unwrap_or(-1);
            if ceiling < 3 {
                continue;
            }
            let r = bd.next_float();
            if r < 0.14 {
                let length = 1 + bd.next_int(3.min(ceiling - 2));
                for i in 1..=length {
                    let end = i == length;
                    let vine = if end {
                        "minecraft:cave_vines"
                    } else {
                        "minecraft:cave_vines_plant"
                    };
                    let berries = bd.chance(0.6);
                    bd.set(a, ceiling - i, c, b(vine).flag("berries", berries));
                }
            } else if r < 0.18 {
                bd.set(a, ceiling - 1, c, b("minecraft:spore_blossom"));
            } else if r < 0.24 {
                bd.set(a, ceiling, c, b("minecraft:rooted_dirt"));
                bd.set(a, ceiling - 1, c, b("minecraft:hanging_roots"));
            } else if r < 0.32 {
                bd.set(
                    a,
                    ceiling - 1,
                    c,
                    b("minecraft:glow_lichen").flag("up", true),
                );
            }
        }
    }
    // A rooted azalea tree stump: a few azalea leaves round a log by the pool.
    let ta = CENTER - 3;
    let tc = -4;
    bd.set(ta, 0, tc, b("minecraft:oak_log"));
    bd.set(ta, 1, tc, b("minecraft:oak_log"));
    for d in [Dir::North, Dir::East, Dir::South, Dir::West] {
        bd.set(
            ta + d.dx(),
            2,
            tc + d.dz(),
            leaves("minecraft:flowering_azalea_leaves"),
        );
    }
    bd.set(ta, 2, tc, leaves("minecraft:azalea_leaves"));
    bd.set(ta, -1, tc, b("minecraft:rooted_dirt"));

    sentinel(bd, CENTER - 4, 0, 3, 10);
}
