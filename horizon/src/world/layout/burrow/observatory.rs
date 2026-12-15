//! The observatory on the surface, Cogsdeep's front door (Java `ObservatoryPiece`): a round tower of gnomish bricks
//! under a hemispherical cut-copper dome with a slit to the north, the telescope on a gallery against the north
//! wall, the stairwell in the middle, a cartography desk, a lectern, bookshelves and a chest. Trees and plants round
//! it are cleared; the floor sits on a foundation down to the ground.
//!
//! In a desolate Cogsdeep the dome has caved in ([`Cave`]): all worked out from the piece's seed, never from
//! blocks, so every chunk agrees on it. y = 0 is where you stand on the floor.

use super::{COMMONS_LOOT, TELESCOPE_LENS, cut_copper, foundation, hanging_lantern, masonry};
use crate::world::layout::block::{AIR, BlockSpec, door, int_str, slab, stairs};
use crate::world::layout::builder::{Builder, item_stack};
use crate::world::layout::desolation::{self, Level};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{CUT_RIVETED_BRASS, GNOMISH_BRICKS, RIVETED_BRASS};
use crate::world::layout::place::{self, Layer};
use crate::world::layout::random::java_round;
use std::collections::VecDeque;

pub const RADIUS: f64 = 6.5;
const WALL_HEIGHT: i32 = 5;
/// The dome's sphere: centre height and radius.
const DOME_BASE: i32 = WALL_HEIGHT;
const DOME: f64 = 6.5;
/// Trees and plants are cleared out to this radius, this high.
pub const CLEAR_RADIUS: i32 = 9;
pub const CLEAR_HEIGHT: i32 = 16;
/// The gallery's floor block (you stand one above it), and its south edge.
pub const GALLERY: i32 = 4;
const GALLERY_B: i32 = -2;
/// The telescope: the tube's height, its eyepiece's b, and how many rods long.
const SCOPE_Y: i32 = DOME_BASE + 1;
pub const SCOPE_B: i32 = -4;
const TUBE: i32 = 4;
/// Half the slit's width: it's 3 blocks wide.
const SLIT: i32 = 1;

fn b(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

fn r(a: i32, c: i32) -> f64 {
    f64::from(a * a + c * c).sqrt()
}

/// Whether a/c is a plank of the gallery's floor, the ladder's gap left out.
fn gallery(a: i32, c: i32) -> bool {
    a.abs() <= 2
        && (-6..=GALLERY_B).contains(&c)
        && r(a, c) <= RADIUS - 1.0
        && !(a == -1 && c == SCOPE_B - 1)
}

/// Whether a/y/c is a block of the dome's copper shell (the slit left out).
fn shell(a: i32, y: i32, c: i32) -> bool {
    if y < DOME_BASE || a.abs() <= SLIT && c < 0 && y > DOME_BASE {
        return false;
    }
    let d = f64::from(a * a + c * c + (y - DOME_BASE) * (y - DOME_BASE)).sqrt();
    d <= DOME && d > DOME - 1.15
}

/// Window `i` of 8 (a/c): every 45 degrees, but not by the door or the telescope.
fn window(i: i32) -> [i32; 2] {
    let angle = f64::from(i) * std::f64::consts::PI / 4.0 + std::f64::consts::PI / 8.0;
    [java_round(angle.sin() * 6.0), java_round(angle.cos() * 6.0)]
}

/// Whether a/c is in the tower's wall.
fn wall(a: i32, c: i32) -> bool {
    let r = r(a, c);
    r <= RADIUS && r > RADIUS - 1.0
}

/// Logs, wood and stems (`#minecraft:logs`).
fn is_log(name: &str) -> bool {
    name.ends_with("_log")
        || name.ends_with("_wood")
        || name.ends_with("_stem")
        || name.ends_with("_hyphae")
}

/// `#minecraft:dirt`.
fn is_dirt(name: &str) -> bool {
    matches!(
        name,
        "minecraft:dirt"
            | "minecraft:grass_block"
            | "minecraft:podzol"
            | "minecraft:coarse_dirt"
            | "minecraft:mycelium"
            | "minecraft:rooted_dirt"
            | "minecraft:moss_block"
            | "minecraft:pale_moss_block"
            | "minecraft:mud"
            | "minecraft:muddy_mangrove_roots"
    )
}

const HORIZONTAL: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];
const SECTORS: usize = 10;
const CAVE_TOP: i32 = DOME_BASE + 7;
/// How far along a row a block of the shell can reach from one that's standing on something.
const REACH: i32 = 2;
const CUT: [&str; 4] = [
    "minecraft:cut_copper",
    "minecraft:exposed_cut_copper",
    "minecraft:weathered_cut_copper",
    "minecraft:oxidized_cut_copper",
];
const SLABS: [&str; 4] = [
    "minecraft:cut_copper_slab",
    "minecraft:exposed_cut_copper_slab",
    "minecraft:weathered_cut_copper_slab",
    "minecraft:oxidized_cut_copper_slab",
];
const STAIRS: [&str; 4] = [
    "minecraft:cut_copper_stairs",
    "minecraft:exposed_cut_copper_stairs",
    "minecraft:weathered_cut_copper_stairs",
    "minecraft:oxidized_cut_copper_stairs",
];

/// How a desolate Cogsdeep's dome caved in (Java `ObservatoryPiece.Cave`).
struct Cave {
    seed: i64,
    rim_max: i32,
    wall_drop: i32,
    holes: f32,
    debris: f32,
    askew: f32,
    age: usize,
    rim: [i32; SECTORS],
    slumped: [bool; SECTORS],
    /// The wall's top row in each column.
    wall_top: [[i32; 15]; 15],
    /// The wall and shell blocks still standing, at [a + 7][y][c + 7].
    kept: Vec<[[bool; 15]; 15]>,
}

impl Cave {
    fn new(seed: i64, level: Level) -> Self {
        // rim_min, rim_max, slump, wall_drop, holes, debris, askew, age
        let (rim_min, rim_max, slump, wall_drop, holes, debris, askew, age) = match level {
            Level::Raided => (0, 3, 0.25, 2, 0.12, 0.55, 0.25, 0),
            Level::Abandoned => (2, 4, 0.0, 1, 0.05, 0.4, 0.75, 0),
            Level::Forsaken => (1, 3, 0.2, 2, 0.1, 0.5, 0.45, 1),
            Level::Overgrown => (0, 3, 0.3, 2, 0.15, 0.5, 0.2, 1),
        };
        let mut cave = Cave {
            seed,
            rim_max,
            wall_drop,
            holes,
            debris,
            askew,
            age,
            rim: [0; SECTORS],
            slumped: [false; SECTORS],
            wall_top: [[0; 15]; 15],
            kept: vec![[[false; 15]; 15]; (CAVE_TOP + 1) as usize],
        };
        for s in 0..SECTORS {
            let si = s as i32;
            cave.rim[s] =
                rim_min + (cave.roll(si, 0, 0, 80) * (rim_max - rim_min + 1) as f32) as i32;
            cave.slumped[s] = cave.roll(si, 0, 0, 81) < slump;
        }
        let forced = (cave.roll(0, 0, 0, 82) * SECTORS as f32) as usize;
        cave.slumped[forced] = true;
        for s in 0..SECTORS {
            if cave.slumped[s] {
                cave.rim[s] = -2;
            }
        }

        for a in -7..=7 {
            for c in -7..=7 {
                let mut top = WALL_HEIGHT - 1;
                let u = sector(a, c);
                let nearest = (u.floor() as i32).rem_euclid(SECTORS as i32) as usize;
                // The wall top only breaks in the middle of a slumped sector, and never by the door or ladder.
                if wall(a, c)
                    && a.abs() > 2
                    && cave.slumped[nearest]
                    && (u - u.floor() - 0.5).abs() < 0.35
                {
                    top -= if cave.wall_drop == 1 {
                        1
                    } else {
                        1 + i32::from(cave.roll(a, 0, c, 85) < 0.55)
                    };
                }
                cave.wall_top[(a + 7) as usize][(c + 7) as usize] = top;
            }
        }
        // A window's top course stands on its glass: with the wall beside it broken down, it comes down too.
        for i in 0..8 {
            let w = window(i);
            for side in HORIZONTAL {
                let na = w[0] + side.dx();
                let nc = w[1] + side.dz();
                if wall(na, nc)
                    && cave.wall_top[(na + 7) as usize][(nc + 7) as usize] < WALL_HEIGHT - 1
                {
                    cave.wall_top[(w[0] + 7) as usize][(w[1] + 7) as usize] = 1;
                }
            }
        }
        for a in -7..=7 {
            for c in -7..=7 {
                let top = cave.wall_top[(a + 7) as usize][(c + 7) as usize];
                let rim_here = cave.rim_at(a, c, sector(a, c));
                for y in 0..=CAVE_TOP {
                    let keep = if y < WALL_HEIGHT {
                        wall(a, c) && y <= top
                    } else if shell(a, y, c) {
                        let dy = y - DOME_BASE;
                        dy <= rim_here
                            && cave.roll(a, y, c, 84)
                                >= if dy == 0 {
                                    cave.holes * 0.4
                                } else {
                                    cave.holes
                                }
                    } else {
                        false
                    };
                    cave.kept[y as usize][(a + 7) as usize][(c + 7) as usize] = keep;
                }
            }
        }
        cave.settle();
        cave
    }

    fn roll(&self, a: i32, y: i32, c: i32, k: i32) -> f32 {
        desolation::roll(self.seed, a, y, c, k)
    }

    fn kept(&self, a: i32, y: i32, c: i32) -> bool {
        self.kept[y as usize][(a + 7) as usize][(c + 7) as usize]
    }

    /// How many rows above the walls the shell still stands at a/c: the sectors' rims blended, a block either way.
    fn rim_at(&self, a: i32, c: i32, u: f64) -> i32 {
        let v = u - 0.5;
        let s0 = v.floor() as i32;
        let t = v - f64::from(s0);
        let jitter = (self.roll(a, 0, c, 83) - 0.5) * 1.6;
        let h = f64::from(self.rim[s0.rem_euclid(SECTORS as i32) as usize]) * (1.0 - t)
            + f64::from(self.rim[(s0 + 1).rem_euclid(SECTORS as i32) as usize]) * t
            + f64::from(jitter);
        self.rim_max.min((h + 0.5).floor() as i32)
    }

    /// Takes out, row by row from the walls up, every block of the shell left with nothing holding it up.
    fn settle(&mut self) {
        for y in DOME_BASE..=CAVE_TOP {
            let yu = y as usize;
            let mut reach = [[-1_i32; 15]; 15];
            let mut queue = VecDeque::new();
            for i in 0..15 {
                for j in 0..15 {
                    let on_gallery = y - 1 == GALLERY && gallery(i as i32 - 7, j as i32 - 7);
                    if self.kept[yu][i][j] && (self.kept[yu - 1][i][j] || on_gallery) {
                        reach[i][j] = 0;
                        queue.push_back((i, j));
                    }
                }
            }
            while let Some((ci, cj)) = queue.pop_front() {
                let d = reach[ci][cj];
                if d >= REACH {
                    continue;
                }
                for side in HORIZONTAL {
                    let i = ci as i32 + side.dx();
                    let j = cj as i32 + side.dz();
                    if (0..15).contains(&i) && (0..15).contains(&j) {
                        let (i, j) = (i as usize, j as usize);
                        if self.kept[yu][i][j] && reach[i][j] < 0 {
                            reach[i][j] = d + 1;
                            queue.push_back((i, j));
                        }
                    }
                }
            }
            for i in 0..15 {
                for j in 0..15 {
                    if reach[i][j] < 0 {
                        self.kept[yu][i][j] = false;
                    }
                }
            }
        }
    }

    /// The dome's block at a/y/c, `copper` as the living dome draws it: gone, or still there and older.
    fn shell(&self, a: i32, y: i32, c: i32, copper: &str) -> BlockSpec {
        if !self.kept(a, y, c) {
            return AIR;
        }
        let mut stage = 0;
        while stage < CUT.len() - 1 && CUT[stage] != copper {
            stage += 1;
        }
        if self.age > 0 && self.roll(a, y, c, 90) < 0.6 {
            stage = (stage + self.age).min(CUT.len() - 1);
        }
        b(CUT[stage])
    }

    /// How weathered a fallen piece of copper is: about as the dome's, plus the level's age.
    fn stage(&self, a: i32, y: i32, c: i32) -> usize {
        let r = self.roll(a, y, c, 91);
        let stage = if r < 0.45 {
            0
        } else if r < 0.7 {
            1
        } else if r < 0.9 {
            2
        } else {
            3
        };
        (stage + self.age).min(CUT.len() - 1)
    }

    /// The top of a heap of fallen copper: a block, a slab, a stair lying at some angle, or rubble.
    fn piece(&self, a: i32, y: i32, c: i32) -> BlockSpec {
        let stage = self.stage(a, y, c);
        let r = self.roll(a, y, c, 86);
        if r < 0.25 {
            return b(CUT[stage]);
        }
        if r < 0.5 {
            return slab(SLABS[stage], false);
        }
        if r < 0.85 {
            let facing = Dir::from_horizontal((self.roll(a, y, c, 87) * 4.0) as i32);
            return stairs(STAIRS[stage], facing, self.roll(a, y, c, 88) < 0.2);
        }
        b("dndclasses:collapsed_rubble")
            .with("layers", int_str(1 + (self.roll(a, y, c, 89) * 3.0) as i32))
    }

    /// How high the copper lies at a/c on the floor: a heap against the wall under a slumped sector.
    fn heap(&self, a: i32, c: i32) -> i32 {
        let rr = r(a, c);
        if self.slumped[(sector(a, c).floor() as i32).rem_euclid(SECTORS as i32) as usize] {
            return 3.min(1 + i32::from(rr > 4.4) + i32::from(self.roll(a, 0, c, 92) < 0.45));
        }
        if self.roll(a, 0, c, 93) >= self.debris {
            return 0;
        }
        if self.roll(a, 0, c, 94) < 0.2 { 2 } else { 1 }
    }

    /// Piles copper from `y` up at a/c, `height` high, on air only.
    fn pile(&self, bd: &mut Builder, a: i32, y: i32, c: i32, height: i32) {
        for i in 0..height {
            if !bd.in_chunk(a, y + i, c) || !bd.get(a, y + i, c).is_some_and(|p| p.air) {
                return;
            }
            let block = if i == height - 1 {
                self.piece(a, y + i, c)
            } else {
                b(CUT[self.stage(a, y + i, c)])
            };
            bd.set(a, y + i, c, block);
        }
    }

    /// The rest of the cave-in, once the observatory is built (the shell's already gone by `shell`).
    fn ruin(&self, bd: &mut Builder) {
        // The wall top that came down with a slumped section, windows and all.
        for a in -7..=7 {
            for c in -7..=7 {
                if wall(a, c) {
                    for y in self.wall_top[(a + 7) as usize][(c + 7) as usize] + 1..WALL_HEIGHT {
                        bd.set(a, y, c, AIR);
                    }
                }
            }
        }

        // The telescope: slid off true down onto the gallery, or knocked off its tripod.
        for c in SCOPE_B - TUBE..=SCOPE_B {
            bd.set(0, SCOPE_Y, c, AIR);
        }
        let rod_north = b("minecraft:lightning_rod").facing(Dir::North);
        if self.roll(0, 0, 0, 95) < self.askew {
            bd.set(
                0,
                GALLERY + 1,
                SCOPE_B + 1,
                b("minecraft:end_rod").facing(Dir::South),
            );
            bd.set(0, GALLERY + 1, SCOPE_B, rod_north);
            bd.set(0, SCOPE_Y, SCOPE_B - 1, rod_north);
            bd.set(0, SCOPE_Y, SCOPE_B - 2, rod_north);
            bd.set(
                0,
                SCOPE_Y,
                SCOPE_B - 3,
                b(TELESCOPE_LENS).facing(Dir::North),
            );
        } else {
            let rod_east = b("minecraft:lightning_rod").facing(Dir::East);
            bd.set(0, GALLERY + 1, SCOPE_B - 1, AIR);
            bd.set(
                -1,
                GALLERY + 1,
                SCOPE_B + 1,
                b("minecraft:end_rod").facing(Dir::West),
            );
            bd.set(0, GALLERY + 1, SCOPE_B + 1, rod_east);
            bd.set(1, GALLERY + 1, SCOPE_B + 1, rod_east);
            bd.set(4, 0, -2, b(TELESCOPE_LENS).facing(Dir::East));
        }
        // The lightning rod from the top of the dome.
        bd.set(-4, 0, -1, b("minecraft:lightning_rod").facing(Dir::East));

        // Copper on the floor, kept off the stairwell's rail and the way in from the door.
        for a in -6i32..=6 {
            for c in -6i32..=6 {
                if a.abs().max(c.abs()) <= 3 || r(a, c) > RADIUS - 1.05 || c >= 4 && a.abs() <= 1 {
                    continue;
                }
                let h = self.heap(a, c);
                self.pile(bd, a, 0, c, h);
            }
        }
        // And on the gallery, clear of the top of the ladder.
        for a in -2..=2 {
            for c in -6..=GALLERY_B {
                if gallery(a, c)
                    && !(a == -1 && c >= SCOPE_B - 1)
                    && self.roll(a, GALLERY, c, 96) < self.debris * 0.5
                {
                    self.pile(bd, a, GALLERY + 1, c, 1);
                }
            }
        }
    }
}

/// Where a/c lies round the middle, in sectors from due north (0) going east.
fn sector(a: i32, c: i32) -> f64 {
    let angle = f64::from(a).atan2(f64::from(-c));
    let angle = if angle < 0.0 {
        angle + 2.0 * std::f64::consts::PI
    } else {
        angle
    };
    angle / (2.0 * std::f64::consts::PI) * SECTORS as f64
}

pub fn build(bd: &mut Builder, seed: i64, level: Option<Level>) {
    let cave = level.map(|l| Cave::new(seed, l));
    // Clear trees and plants round the tower (never the ground itself), and everything inside it.
    for a in -CLEAR_RADIUS..=CLEAR_RADIUS {
        for c in -CLEAR_RADIUS..=CLEAR_RADIUS {
            let rr = r(a, c);
            if rr > f64::from(CLEAR_RADIUS) + 0.5 {
                continue;
            }
            for y in 0..=CLEAR_HEIGHT {
                if !bd.in_chunk(a, y, c) {
                    continue;
                }
                let Some(probe) = bd.get(a, y, c) else {
                    continue;
                };
                if rr <= RADIUS
                    || is_log(&probe.name)
                    || probe.leaves
                    || probe.replaceable && !probe.fluid && !probe.air
                {
                    bd.set(a, y, c, AIR);
                }
            }
        }
    }

    for a in -7..=7 {
        for c in -7..=7 {
            let rr = r(a, c);
            if rr > RADIUS {
                continue;
            }
            let is_wall = rr > RADIUS - 1.0;
            // Floor (and a foundation down to the ground).
            let floor = if is_wall {
                RIVETED_BRASS.base()
            } else if rr > 4.4 && rr <= 5.4 {
                CUT_RIVETED_BRASS.base()
            } else {
                b("minecraft:spruce_planks")
            };
            bd.set(a, -1, c, floor);
            foundation(bd, a, -1, c, GNOMISH_BRICKS.base(), 8);
            if is_wall {
                // Gnomish bricks in a brass frame: a riveted brass footing, a cut brass course under the dome.
                for y in 0..WALL_HEIGHT {
                    let block = if y == 0 {
                        RIVETED_BRASS.base()
                    } else if y == WALL_HEIGHT - 1 {
                        CUT_RIVETED_BRASS.base()
                    } else {
                        masonry(bd)
                    };
                    bd.set(a, y, c, block);
                }
            }
        }
    }
    // Windows every 45 degrees, but not by the door or the telescope.
    for i in 0..8 {
        let w = window(i);
        bd.set(w[0], 2, w[1], b("minecraft:glass_pane"));
        bd.set(w[0], 3, w[1], b("minecraft:glass_pane"));
    }

    // The dome: a shell of cut copper on the walls, with a slit 3 wide open to the north.
    for a in -7..=7 {
        for c in -7..=7 {
            for y in DOME_BASE..=DOME_BASE + 7 {
                let d = f64::from(a * a + c * c + (y - DOME_BASE) * (y - DOME_BASE)).sqrt();
                if d > DOME {
                    continue;
                }
                let slit = a.abs() <= SLIT && c < 0 && y > DOME_BASE;
                if d > DOME - 1.15 && !slit {
                    // The copper's drawn either way, so a caved-in dome leaves the rest of the build as it was.
                    let copper = cut_copper(bd);
                    let block = match &cave {
                        None => b(copper),
                        Some(cave) => cave.shell(a, y, c, copper),
                    };
                    bd.set(a, y, c, block);
                } else {
                    bd.set(a, y, c, AIR);
                }
            }
        }
    }
    if cave.is_none() {
        bd.set(
            0,
            DOME_BASE + 7,
            0,
            b("minecraft:lightning_rod").facing(Dir::Up),
        );
        hanging_lantern(bd, 0, DOME_BASE + 5, 0, 2);
    }

    // The door, facing out to the south, and a dirt path from it.
    bd.set(
        0,
        0,
        6,
        door("minecraft:spruce_door", Dir::North, false).with("hinge", "left"),
    );
    bd.set(
        0,
        1,
        6,
        door("minecraft:spruce_door", Dir::North, true).with("hinge", "left"),
    );
    // On a slope the ground before the door can stand higher than the floor: cut a way through it.
    for c in 7..=12 {
        for a in -1..=1 {
            let rnd = bd.next_float();
            if !bd.in_chunk(a, -1, c) {
                continue;
            }
            for y in 0..=3 {
                if bd.get(a, y, c).is_some_and(|p| !p.air) {
                    bd.set(a, y, c, AIR);
                }
            }
            if c <= 8 {
                foundation(bd, a, -1, c, b("minecraft:cobblestone"), 3);
            }
            if let Some(ground) = bd.get(a, -1, c)
                && (is_dirt(&ground.name) || ground.air && c <= 8)
            {
                let path = if a == 0 || rnd < 0.6 {
                    "minecraft:dirt_path"
                } else {
                    "minecraft:coarse_dirt"
                };
                bd.set(a, -1, c, b(path));
            }
        }
    }

    // The Gnome Cog banner over the door, brass on blue.
    bd.banner(
        0,
        4,
        7,
        Dir::South,
        "blue",
        &[Layer(place::racial("gnome_cog"), "yellow")],
    );

    // Lanterns on gnomish brick posts either side of the door.
    bd.set(-1, 2, 7, b("minecraft:lantern"));
    bd.set(1, 2, 7, b("minecraft:lantern"));
    bd.set(-1, 1, 7, GNOMISH_BRICKS.wall());
    bd.set(1, 1, 7, GNOMISH_BRICKS.wall());
    bd.set(-1, 0, 7, GNOMISH_BRICKS.wall());
    bd.set(1, 0, 7, GNOMISH_BRICKS.wall());

    // The gallery: spruce planks from the north wall out over the stairwell's rail, railed with fences.
    for a in -2..=2 {
        for c in -6..=GALLERY_B {
            if r(a, c) > RADIUS - 1.0 || a == -1 && c == SCOPE_B - 1 {
                continue;
            }
            bd.set(a, GALLERY, c, b("minecraft:spruce_planks"));
            // (Where the dome's shell already comes down to the gallery, it's the rail.)
            let dy = GALLERY + 1 - DOME_BASE;
            let dome = f64::from(a * a + c * c + dy * dy).sqrt() > DOME - 1.15;
            if (c == GALLERY_B || a.abs() == 2) && !dome {
                bd.set(a, GALLERY + 1, c, b("minecraft:spruce_fence"));
            }
        }
    }
    for a in [-2, 2] {
        for y in 0..GALLERY {
            bd.set(a, y, SCOPE_B, b("minecraft:spruce_log"));
        }
    }
    for y in 0..=GALLERY {
        bd.set(-1, y, SCOPE_B - 1, b("minecraft:ladder").facing(Dir::South));
    }

    // The telescope: an end rod eyepiece, a tube of lightning rods on a fence tripod, out through the slit.
    bd.set(
        0,
        SCOPE_Y,
        SCOPE_B,
        b("minecraft:end_rod").facing(Dir::South),
    );
    for i in 1..TUBE {
        bd.set(
            0,
            SCOPE_Y,
            SCOPE_B - i,
            b("minecraft:lightning_rod").facing(Dir::North),
        );
    }
    bd.set(
        0,
        SCOPE_Y,
        SCOPE_B - TUBE,
        b(TELESCOPE_LENS).facing(Dir::North),
    );
    bd.set(0, GALLERY + 1, SCOPE_B - 1, b("minecraft:spruce_fence"));
    bd.set(
        1,
        GALLERY + 1,
        SCOPE_B - 1,
        stairs("minecraft:spruce_stairs", Dir::East, false),
    );

    // A cartography desk with a spyglass lying on it, a lectern, bookshelves and the chest.
    bd.set(4, 0, -3, b("minecraft:cartography_table"));
    bd.item_frame(4, 1, -3, Dir::Up, item_stack("minecraft:spyglass", 1));
    bd.set(
        3,
        0,
        -4,
        stairs("minecraft:spruce_stairs", Dir::East, false),
    );
    bd.set(-4, 0, -3, b("minecraft:lectern").facing(Dir::East));
    bd.set(-5, 0, 1, b("minecraft:bookshelf"));
    bd.set(-5, 1, 1, b("minecraft:bookshelf"));
    bd.set(-5, 0, 2, b("minecraft:bookshelf"));
    bd.set(-5, 1, 2, b("minecraft:bookshelf"));
    bd.set(-5, 2, 2, b("minecraft:lantern"));
    bd.container(
        5,
        0,
        1,
        b("minecraft:chest").facing(Dir::West),
        COMMONS_LOOT,
    );
    bd.set(5, 0, 2, b("minecraft:barrel"));
    bd.set(5, 1, 2, b("minecraft:lantern"));

    if let Some(cave) = &cave {
        cave.ruin(bd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cave_always_slumps_a_sector_and_keeps_the_crown_gone() {
        for level in Level::ALL {
            let cave = Cave::new(42, level);
            assert!(cave.slumped.iter().any(|s| *s));
            // The crown (top of the dome) never stays up.
            assert!(!cave.kept(0, CAVE_TOP, 0));
        }
    }
}
