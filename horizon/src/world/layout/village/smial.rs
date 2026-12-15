//! A hobbit hole (Java `SmialPiece`): rooms dug into a grassy hill, a round door and windows in a front wall
//! under the hill's cut turf face, a fenced front garden, and inside a panelled hall with a fireplace, a
//! kitchen, and a table laid for second breakfast. Bigger smials add a pantry and a bedroom.
//!
//! Each smial's outside is picked from its seed ([`Look`]), hashed rather than drawn from the builder's random,
//! so the smials of a village don't look alike and every chunk agrees.

use super::hobbit::*;
use crate::world::layout::block::{BlockSpec, leaves, pillar, slab, stairs, trapdoor};
use crate::world::layout::builder::{Builder, item_stack};
use crate::world::layout::canvas::Nbt;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{
    HEARTH_STONE, SMIAL_TURF_WALL, TIMBERED_WATTLE_AND_DAUB, WATTLE_AND_DAUB,
};
use crate::world::layout::place;
use crate::world::layout::site::Site;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    pub fn from_ordinal(i: i32) -> Size {
        match i {
            0 => Size::Small,
            1 => Size::Medium,
            _ => Size::Large,
        }
    }
    fn ordinal(self) -> i32 {
        self as i32
    }
    fn half(self) -> i32 {
        match self {
            Size::Small => 5,
            Size::Medium => 8,
            Size::Large => 9,
        }
    }
    fn depth(self) -> i32 {
        match self {
            Size::Small => 7,
            Size::Medium => 8,
            Size::Large => 10,
        }
    }
}

/// Doors: mostly green, the Bag End way, with the odd red or yellow door. (door, planks)
const DOORS: [(&str, &str); 7] = [
    ("minecraft:warped_door", "minecraft:warped_planks"),
    ("minecraft:warped_door", "minecraft:warped_planks"),
    ("minecraft:warped_door", "minecraft:warped_planks"),
    ("minecraft:mangrove_door", "minecraft:mangrove_planks"),
    ("minecraft:oak_door", "minecraft:oak_planks"),
    ("minecraft:birch_door", "minecraft:birch_planks"),
    ("minecraft:crimson_door", "minecraft:crimson_planks"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Front {
    Earth,
    Fieldstone,
    Mud,
    Daub,
    Timber,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum DoorFrame {
    Stone,
    Timber,
    Brick,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fence {
    Oak,
    Spruce,
    Birch,
    Hedge,
    Wall,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum PathKind {
    Dirt,
    Gravel,
    Stepping,
}

/// A smial's outside. `arch`: the wall's top curves down towards the ends. `windows`: x offsets from the
/// door. `flip`: the water butt and bench swap sides. `lamps`: 0 none, 1 on both gate posts, 2 on one.
struct Look {
    front: Front,
    arch: bool,
    frame: DoorFrame,
    round_windows: bool,
    windows: &'static [i32],
    drape: bool,
    fence: Fence,
    path: PathKind,
    flip: bool,
    lamps: i32,
}

const FRONTS: [Front; 6] = [
    Front::Earth,
    Front::Fieldstone,
    Front::Fieldstone,
    Front::Mud,
    Front::Daub,
    Front::Timber,
];
const SMALL_WINDOWS: &[&[i32]] = &[&[-4, 4], &[-4], &[4]];
const MEDIUM_WINDOWS: &[&[i32]] = &[&[-4, 4, 7], &[-7, -4, 4], &[-4, 5]];
const LARGE_WINDOWS: &[&[i32]] = &[&[-8, -4, 5], &[-7, 4, 8], &[-8, -4, 4], &[-5, 4]];
const RUGS: &[&str] = &["red", "orange", "brown", "green", "yellow"];
const CROPS: &[&str] = &[
    "minecraft:carrots",
    "minecraft:potatoes",
    "minecraft:beetroots",
    "minecraft:wheat",
];

/// Blocks of hillside around the rooms.
const SLOPE: i32 = 10;
/// z of the front wall; the garden is in front of it.
const FACADE: i32 = 5;
const HEIGHT: i32 = 13;

pub fn create(site: &mut dyn Site, x: i32, y: i32, z: i32, facing: Dir) -> HobbitPiece {
    let roll = site.next_int_bound(10);
    let size = if roll < 4 {
        Size::Small
    } else if roll < 8 {
        Size::Medium
    } else {
        Size::Large
    };
    let bbox = centered_box(x, y, z, facing, width(size), HEIGHT, depth(size));
    let seed = site.next_long();
    let mut p = HobbitPiece::new(Kind::Smial, bbox, facing, seed);
    p.size = size.ordinal();
    p.door = site.next_int_bound(DOORS.len() as i32);
    p
}

fn width(size: Size) -> i32 {
    2 * (SLOPE + size.half() + 1) + 1
}

fn depth(size: Size) -> i32 {
    FACADE + size.depth() + 2 + SLOPE
}

/// The smial's seed-derived shape, separate from the builder so it can be asked from `HobbitPiece`.
struct Smial<'a> {
    p: &'a HobbitPiece,
    size: Size,
}

/// Local x of the front door (the entrance lanes lead to).
pub fn door_x(p: &HobbitPiece) -> i32 {
    Smial::new(p).door_x()
}

impl<'a> Smial<'a> {
    fn new(p: &'a HobbitPiece) -> Self {
        Self {
            p,
            size: Size::from_ordinal(p.size),
        }
    }

    fn seed(&self) -> i64 {
        self.p.seed
    }

    fn cx(&self) -> i32 {
        SLOPE + self.size.half() + 1
    }

    fn back_wall(&self) -> i32 {
        FACADE + self.size.depth() + 1
    }

    /// Height of the hill at a column, or -1 for none.
    fn hill_top(&self, x: i32, z: i32) -> i32 {
        if self.garden(x, z) {
            return -1;
        }
        let x0 = self.cx() - self.size.half() - 1;
        let x1 = self.cx() + self.size.half() + 1;
        let z1 = self.back_wall();
        let left = x < self.cx();
        let reach = if left {
            self.span(20, 6.0, 8.5)
        } else {
            self.span(21, 6.0, 8.5)
        };
        let ddx = if x < x0 { x0 - x } else { (x - x1).max(0) };
        let dx = f64::from(ddx) * 8.0 / reach;
        let dz = f64::from(if z > z1 { z - z1 } else { 0 }) * 8.0 / self.span(22, 6.0, 8.5);
        // In front of the facade the hill runs out over a different distance each side.
        let front = if z < FACADE {
            f64::from(FACADE - z)
                * if left {
                    self.span(23, 0.9, 2.0)
                } else {
                    self.span(24, 0.9, 2.0)
                }
        } else {
            0.0
        };
        let d = (dx * dx + dz * dz + front * front).sqrt()
            + 1.5 * self.noise(f64::from(x), f64::from(z), 4.5, 25);
        let mut top = 0;
        if d < 8.0 {
            let crown =
                7.0 + (1.8 * self.noise(f64::from(x), f64::from(z), 7.0, 26) + 0.5).max(0.0);
            top = jround(crown * 0.5 * (1.0 + (std::f64::consts::PI * d.max(0.0) / 8.0).cos()));
        }
        top = top.max(self.mound(x, z, x0, x1, z1));
        // Over the front wall the hill comes down to the turf lip, then rises behind it.
        top = top.min(if z >= FACADE { 6 + (z - FACADE) } else { 6 });
        if top >= 1 { top } else { -1 }
    }

    /// Whether x/z is on the garden's fence line.
    fn rim(&self, x: i32, z: i32) -> bool {
        if !self.garden(x, z) {
            return false;
        }
        z == 0
            || (!self.garden(x - 1, z) && self.hill_top(x - 1, z) < 1)
            || (!self.garden(x + 1, z) && self.hill_top(x + 1, z) < 1)
    }

    /// Height of the smaller second mound some hills have, or 0.
    fn mound(&self, x: i32, z: i32, x0: i32, x1: i32, z1: i32) -> i32 {
        let place = self.style(44, 5);
        if place >= 3 {
            return 0; // two in five hills have none
        }
        let mx = match place {
            0 => f64::from(x0) - self.span(45, 1.0, 3.0),
            1 => f64::from(x1) + self.span(45, 1.0, 3.0),
            _ => self.span(45, f64::from(x0 + 2), f64::from(x1 - 2)),
        };
        let mz = if place == 2 {
            f64::from(z1) + self.span(46, 1.0, 3.0)
        } else {
            self.span(46, f64::from(FACADE + 2), f64::from(z1))
        };
        let radius = self.span(47, 4.0, 6.5);
        let (fx, fz) = (f64::from(x) - mx, f64::from(z) - mz);
        let d = (fx * fx + fz * fz).sqrt() + self.noise(f64::from(x), f64::from(z), 3.5, 48);
        if d >= radius {
            return 0;
        }
        jround(
            self.span(49, 4.0, 7.0)
                * 0.5
                * (1.0 + (std::f64::consts::PI * d.max(0.0) / radius).cos()),
        )
    }

    /// How far the cutting in front of the wall is open on each side of the door, at the wall.
    fn open_half(&self, left: bool) -> i32 {
        let x0 = self.cx() - self.size.half() - 1;
        let x1 = self.cx() + self.size.half() + 1;
        let full = if left {
            self.door_x() - x0 - 1
        } else {
            x1 - self.door_x() - 1
        };
        4 + self.style(if left { 40 } else { 41 }, (full - 3).max(1))
    }

    /// Whether x/z is in the front garden.
    fn garden(&self, x: i32, z: i32) -> bool {
        let x0 = self.cx() - self.size.half() - 1;
        let x1 = self.cx() + self.size.half() + 1;
        if !(0..FACADE).contains(&z) || x < x0 || x > x1 {
            return false;
        }
        let left = x < self.door_x();
        let spread = self.span(if left { 42 } else { 43 }, 0.0, 1.3);
        f64::from((x - self.door_x()).abs())
            <= f64::from(self.open_half(left)) + f64::from(FACADE - 1 - z) * spread
    }

    /// A number between `min` and `max` from the seed and `salt`.
    fn span(&self, salt: i32, min: f64, max: f64) -> f64 {
        min + (max - min) * f64::from(self.style(salt, 1000)) / 999.0
    }

    /// Smooth value noise in [-1, 1] at local x/z, with features about `scale` blocks across.
    fn noise(&self, x: f64, z: f64, scale: f64, salt: i32) -> f64 {
        let fx = x / scale;
        let fz = z / scale;
        let ix = fx.floor() as i32;
        let iz = fz.floor() as i32;
        let mut tx = fx - f64::from(ix);
        let mut tz = fz - f64::from(iz);
        tx = tx * tx * (3.0 - 2.0 * tx);
        tz = tz * tz * (3.0 - 2.0 * tz);
        let lerp = |t: f64, a: f64, b: f64| a + t * (b - a);
        lerp(
            tz,
            lerp(
                tx,
                self.lattice(ix, iz, salt),
                self.lattice(ix + 1, iz, salt),
            ),
            lerp(
                tx,
                self.lattice(ix, iz + 1, salt),
                self.lattice(ix + 1, iz + 1, salt),
            ),
        )
    }

    fn lattice(&self, x: i32, z: i32, salt: i32) -> f64 {
        let h = (mc_hash(x, salt, z) ^ self.seed()).wrapping_mul(GOLDEN);
        (((h as u64) >> 40) & 0xFFFF) as f64 / 32767.5 - 1.0
    }

    /// A number in [0, n) from the seed and `salt`.
    fn style(&self, salt: i32, n: i32) -> i32 {
        let h = (self.seed() ^ i64::from(salt).wrapping_mul(0x632B_E59B_D9B4_E019))
            .wrapping_mul(GOLDEN);
        ((h as u64) >> 33).rem_euclid(n as u64) as i32
    }

    /// A number in [0, n) for the block at local x/y/z, from the seed.
    fn mix(&self, x: i32, y: i32, z: i32, n: i32) -> i32 {
        let h = (mc_hash(x, y, z) ^ self.seed()).wrapping_mul(GOLDEN);
        ((h as u64) >> 33).rem_euclid(n as u64) as i32
    }

    fn look(&self) -> Look {
        let front = FRONTS[self.style(1, FRONTS.len() as i32) as usize];
        let layouts = match self.size {
            Size::Small => SMALL_WINDOWS,
            Size::Medium => MEDIUM_WINDOWS,
            Size::Large => LARGE_WINDOWS,
        };
        Look {
            front,
            arch: front != Front::Earth && self.style(2, 4) != 0,
            frame: [DoorFrame::Stone, DoorFrame::Timber, DoorFrame::Brick]
                [self.style(3, 3) as usize],
            round_windows: self.style(4, 3) != 0,
            windows: layouts[self.style(5, layouts.len() as i32) as usize],
            drape: self.style(6, 2) == 0,
            fence: [
                Fence::Oak,
                Fence::Spruce,
                Fence::Birch,
                Fence::Hedge,
                Fence::Wall,
            ][self.style(7, 5) as usize],
            path: [PathKind::Dirt, PathKind::Gravel, PathKind::Stepping][self.style(8, 3) as usize],
            flip: self.style(9, 2) == 0,
            lamps: self.style(10, 3),
        }
    }

    /// Local x of the front door: a little off the middle of the front, either way.
    fn door_x(&self) -> i32 {
        let most = if self.size == Size::Small { 1 } else { 2 };
        self.cx() + self.style(11, 2 * most + 1) - most
    }
}

const GOLDEN: i64 = 0x9E37_79B9_7F4A_7C15_u64 as i64;

fn fieldstone(b: &mut Builder) -> BlockSpec {
    id(if b.chance(0.4) {
        "minecraft:mossy_cobblestone"
    } else {
        "minecraft:cobblestone"
    })
}

fn carpet(color: &str) -> BlockSpec {
    BlockSpec::new(place::dyed(color, "carpet"))
}

pub fn build(p: &HobbitPiece, b: &mut Builder) {
    let s = Smial::new(p);
    let cx = s.cx();
    let h = s.size.half();
    let x0 = cx - h - 1;
    let x1 = cx + h + 1;
    let iz0 = FACADE + 1;
    let iz1 = FACADE + s.size.depth();
    let back = iz1 + 1;

    let look = s.look();
    lawn(b, x0, 0, x1, FACADE - 1, 10);
    build_hill(&s, b);
    build_rooms(&s, b, cx, x0, x1, iz0, iz1, back);
    build_garden(&s, b, &look, s.door_x(), x0, x1);
    build_facade(&s, b, &look, s.door_x(), x0, x1);

    let hx0 = if s.size == Size::Small {
        cx - h
    } else {
        cx - 5
    };
    let hx1 = if s.size == Size::Large {
        cx + 5
    } else {
        cx + h
    };
    furnish_hall(&s, b, cx, hx0, hx1, iz0, iz1);
    if s.size != Size::Small {
        furnish_pantry(b, cx - h, cx - 7, iz0, iz1);
    }
    if s.size == Size::Large {
        furnish_bedroom(b, cx + 7, cx + h, iz0, iz1);
    }
}

fn build_hill(s: &Smial, b: &mut Builder) {
    let bush = leaves("minecraft:azalea_leaves");
    let flowering = leaves("minecraft:flowering_azalea_leaves");
    for x in 0..s.p.width() {
        for z in 0..s.p.depth() {
            let top = s.hill_top(x, z);
            if top < 1 {
                continue;
            }
            // Where a wing meets the front garden its side is a bare bank: earth with boulders showing.
            let bank = z < FACADE && (s.garden(x - 1, z) || s.garden(x + 1, z));
            ground_id(b, x, z, "minecraft:dirt");
            for y in 1..top {
                let state = if bank {
                    bank_block(s, x, z, y)
                } else {
                    id("minecraft:dirt")
                };
                b.set(x, y, z, state);
            }
            b.set(x, top, z, id("minecraft:grass_block"));
            // Long grass and flowers come in patches, with the odd bush or mossy boulder.
            let meadow = s.noise(f64::from(x), f64::from(z), 3.5, 30);
            let roll = s.mix(x, top + 1, z, 1000);
            if roll < 8 && !bank {
                b.set(x, top + 1, z, if roll < 3 { flowering } else { bush });
            } else if roll < 11 && !bank {
                b.set(x, top + 1, z, id("minecraft:mossy_cobblestone"));
            } else if meadow > 0.35 && roll < 400 {
                flower(b, x, top + 1, z);
            } else if roll < 300 + (meadow * 300.0) as i32 {
                b.set(
                    x,
                    top + 1,
                    z,
                    id(if roll % 7 == 0 {
                        "minecraft:fern"
                    } else {
                        "minecraft:short_grass"
                    }),
                );
            } else {
                b.set(x, top + 1, z, air());
            }
        }
    }
}

/// A block in a wing's bare bank beside the garden: earth, with boulders in patches.
fn bank_block(s: &Smial, x: i32, z: i32, y: i32) -> BlockSpec {
    let rock = s.noise(
        f64::from(z) + f64::from(x) * 7.0,
        f64::from(y) * 1.5,
        2.5,
        31,
    );
    if rock > 0.3 {
        return id(if s.mix(x, y, z, 3) == 0 {
            "minecraft:mossy_cobblestone"
        } else {
            "minecraft:stone"
        });
    }
    let roll = s.mix(x, y, z, 10);
    id(if roll < 6 {
        "minecraft:dirt"
    } else if roll < 8 {
        "minecraft:coarse_dirt"
    } else {
        "minecraft:rooted_dirt"
    })
}

fn build_rooms(
    s: &Smial,
    b: &mut Builder,
    cx: i32,
    x0: i32,
    x1: i32,
    iz0: i32,
    iz1: i32,
    back: i32,
) {
    let h = s.size.half();
    let oak = id("minecraft:oak_planks");
    b.fill(x0, 0, FACADE, x1, 0, back, id("minecraft:spruce_planks"));
    b.fill(x0, 1, iz0, x0, 4, back, oak);
    b.fill(x1, 1, iz0, x1, 4, back, oak);
    b.fill(x0, 1, back, x1, 4, back, oak);
    b.fill(x0, 5, FACADE, x1, 5, back, oak);
    b.air(cx - h, 1, iz0, cx + h, 4, iz1);

    // Ceiling beams and the posts holding them up.
    let mut z = iz0 + 1;
    while z <= iz1 {
        b.fill(
            cx - h,
            5,
            z,
            cx + h,
            5,
            z,
            pillar("minecraft:stripped_spruce_log", Axis::X),
        );
        b.fill(x0, 1, z, x0, 4, z, pillar("minecraft:spruce_log", Axis::Y));
        b.fill(x1, 1, z, x1, 4, z, pillar("minecraft:spruce_log", Axis::Y));
        z += 3;
    }

    // Partitions for the pantry (left) and bedroom (right), with a doorway near the front.
    let mut hx0 = cx - h;
    let mut hx1 = cx + h;
    if s.size != Size::Small {
        b.fill(cx - 6, 1, iz0, cx - 6, 4, iz1, oak);
        b.air(cx - 6, 1, iz0 + 1, cx - 6, 2, iz0 + 1);
        hx0 = cx - 5;
    }
    if s.size == Size::Large {
        b.fill(cx + 6, 1, iz0, cx + 6, 4, iz1, oak);
        b.air(cx + 6, 1, iz0 + 1, cx + 6, 2, iz0 + 1);
        hx1 = cx + 5;
    }

    // Rounded ceiling edges along the hall walls.
    for z in iz0..=iz1 {
        b.set(hx0, 4, z, stairs("minecraft:oak_stairs", Dir::West, true));
        b.set(hx1, 4, z, stairs("minecraft:oak_stairs", Dir::East, true));
    }
    for x in hx0..=hx1 {
        if (x - cx).abs() > 2 {
            b.set(x, 4, iz1, stairs("minecraft:oak_stairs", IN, true));
        }
    }

    // Fireplace in the back wall on a sooty hearth, with the chimney poking out of the hill.
    b.fill(cx - 2, 1, back, cx + 2, 4, back, HEARTH_STONE.base());
    b.set(cx, 1, back, id("minecraft:campfire").facing(OUT));
    b.set(cx, 2, back, air());
    b.fill(
        cx - 1,
        1,
        back + 1,
        cx + 1,
        2,
        back + 1,
        HEARTH_STONE.base(),
    );
    let chimney = s.hill_top(cx, back + 1).max(4) + 2;
    b.fill(
        cx,
        3,
        back + 1,
        cx,
        chimney,
        back + 1,
        id("minecraft:bricks"),
    );
    b.set(cx, chimney + 1, back + 1, id("minecraft:campfire"));
    b.fill(
        cx - 2,
        3,
        iz1,
        cx + 2,
        3,
        iz1,
        slab("minecraft:spruce_slab", true),
    );
    candles(b, cx - 2, 4, iz1);
    pot(b, cx - 1, 4, iz1);
    candles(b, cx + 1, 4, iz1);
    pot(b, cx + 2, 4, iz1);
    if s.size == Size::Large {
        let mut ring = item_stack("minecraft:gold_nugget", 1);
        ring.put(
            "components",
            Nbt::compound().with("minecraft:custom_name", Nbt::str("A Magic Ring")),
        );
        b.item_frame(cx, 4, iz1, OUT, ring);
    } else {
        candles(b, cx, 4, iz1);
    }
}

/// `cx` here is the door's x, which the windows, the arch and the posts are laid out from.
fn build_facade(s: &Smial, b: &mut Builder, look: &Look, cx: i32, x0: i32, x1: i32) {
    for x in x0..=x1 {
        let top = wall_top(s, look, x, cx);
        for y in 1..=5 {
            let state = if y > top {
                earth(s, x, y)
            } else if y == 1 {
                if look.front == Front::Earth {
                    id("minecraft:coarse_dirt")
                } else {
                    fieldstone(b)
                }
            } else {
                wall(s, look.front, x, y, top, cx, x0, x1)
            };
            b.set(x, y, FACADE, state);
        }
        // The cut turf lip only where the hill comes down to it; where it rises higher, more bare earth.
        let lip = if s.hill_top(x, FACADE) > 6 {
            earth(s, x, 6)
        } else {
            SMIAL_TURF_WALL.base()
        };
        b.set(x, 6, FACADE, lip);
    }

    let (door_id, planks) = DOORS[s.p.door.clamp(0, DOORS.len() as i32 - 1) as usize];
    match look.frame {
        DoorFrame::Stone => round_door(b, cx, 1, FACADE, door_id, planks),
        DoorFrame::Timber => round_door_with(
            b,
            cx,
            1,
            FACADE,
            door_id,
            planks,
            pillar("minecraft:stripped_spruce_log", Axis::Y),
            pillar("minecraft:stripped_spruce_log", Axis::X),
            pillar("minecraft:spruce_log", Axis::Z),
            stairs("minecraft:spruce_stairs", Dir::West, true),
            stairs("minecraft:spruce_stairs", Dir::East, true),
        ),
        DoorFrame::Brick => round_door_with(
            b,
            cx,
            1,
            FACADE,
            door_id,
            planks,
            id("minecraft:bricks"),
            id("minecraft:bricks"),
            id("minecraft:chiseled_stone_bricks"),
            stairs("minecraft:brick_stairs", Dir::West, true),
            stairs("minecraft:brick_stairs", Dir::East, true),
        ),
    }

    for &offset in look.windows {
        if cx + offset < x0 + 2
            || cx + offset > x1 - 2
            || offset.abs() + 1 > s.open_half(offset < 0)
        {
            continue; // past the end of the wall, or behind the hill where it wraps round the wall
        }
        if look.round_windows {
            round_window(b, cx + offset, 3, FACADE, true);
        } else {
            square_window(b, cx + offset);
        }
    }

    // Leaves spilling over the turf lip here and there.
    if look.drape {
        let l = [
            leaves("minecraft:azalea_leaves"),
            leaves("minecraft:flowering_azalea_leaves"),
        ];
        for x in x0..=x1 {
            let roll = s.mix(x, 6, FACADE - 1, 6);
            if roll < 3 && s.garden(x, FACADE - 1) {
                b.set(x, 6, FACADE - 1, l[(roll % 2) as usize]);
                if roll == 0 && (x - cx).abs() > 2 {
                    b.set(x, 5, FACADE - 1, l[1]);
                }
            }
        }
    }
}

/// Height of the front wall's top course at x: 5, or curving down to 3 at the ends when it arches.
fn wall_top(s: &Smial, look: &Look, x: i32, cx: i32) -> i32 {
    if !look.arch {
        return 5;
    }
    let d = f64::from(x - cx) / (f64::from(s.size.half()) + 1.0);
    2.max(5 - jround(2.4 * d * d))
}

/// Bare earth in the hill's face.
fn earth(s: &Smial, x: i32, y: i32) -> BlockSpec {
    let roll = s.mix(x, y, FACADE, 20);
    id(if roll < 12 {
        "minecraft:dirt"
    } else if roll < 17 {
        "minecraft:coarse_dirt"
    } else {
        "minecraft:rooted_dirt"
    })
}

/// The front wall's block at x/y, above the footing and up to its top course `top`.
fn wall(s: &Smial, front: Front, x: i32, y: i32, top: i32, cx: i32, x0: i32, x1: i32) -> BlockSpec {
    let d = (x - cx).abs();
    let post = x == x0 || x == x1 || d == 3 || d == 7;
    match front {
        Front::Earth => {
            if s.mix(x, y, FACADE, 9) == 0 {
                id("minecraft:moss_block")
            } else {
                earth(s, x, y)
            }
        }
        Front::Fieldstone => {
            let roll = s.mix(x, y, FACADE, 10);
            id(if roll < 4 {
                "minecraft:cobblestone"
            } else if roll < 7 {
                "minecraft:mossy_cobblestone"
            } else if roll < 9 {
                "minecraft:stone"
            } else {
                "minecraft:andesite"
            })
        }
        Front::Mud => id(if y == top {
            "minecraft:mud_bricks"
        } else {
            "minecraft:packed_mud"
        }),
        Front::Daub => {
            if y == top {
                TIMBERED_WATTLE_AND_DAUB.base()
            } else if post {
                pillar("minecraft:spruce_log", Axis::Y)
            } else {
                WATTLE_AND_DAUB.base()
            }
        }
        Front::Timber => {
            if y == top {
                pillar("minecraft:stripped_spruce_log", Axis::X)
            } else if post {
                pillar("minecraft:dark_oak_log", Axis::Y)
            } else {
                id("minecraft:spruce_planks")
            }
        }
    }
}

/// A square window three wide and two high, under a little trapdoor hood.
fn square_window(b: &mut Builder, x: i32) {
    b.fill(
        x - 1,
        2,
        FACADE,
        x + 1,
        3,
        FACADE,
        id("minecraft:glass_pane"),
    );
    b.fill(
        x - 1,
        4,
        FACADE - 1,
        x + 1,
        4,
        FACADE - 1,
        trapdoor("minecraft:spruce_trapdoor", OUT, true),
    );
}

/// `cx` here is the door's x: the path, the gate and the beds either side are laid out from it.
fn build_garden(s: &Smial, b: &mut Builder, look: &Look, cx: i32, x0: i32, x1: i32) {
    let fence = match look.fence {
        Fence::Oak => id("minecraft:oak_fence"),
        Fence::Spruce => id("minecraft:spruce_fence"),
        Fence::Birch => id("minecraft:birch_fence"),
        Fence::Hedge => leaves("minecraft:oak_leaves"),
        Fence::Wall => id("minecraft:mossy_cobblestone_wall"),
    };
    let gate_id = match look.fence {
        Fence::Spruce | Fence::Hedge => "minecraft:spruce_fence_gate",
        Fence::Birch => "minecraft:birch_fence_gate",
        _ => "minecraft:oak_fence_gate",
    };
    // The fence runs along the front, and up the sides only where no bank of the hill closes the garden in.
    for x in x0..=x1 {
        for z in 0..FACADE {
            if s.rim(x, z) {
                b.set(x, 1, z, fence);
            }
        }
    }
    for z in 0..FACADE {
        let top = match look.path {
            PathKind::Dirt => "minecraft:dirt_path",
            PathKind::Gravel => "minecraft:gravel",
            PathKind::Stepping => {
                if z % 2 == 0 {
                    if s.mix(cx, 0, z, 2) == 0 {
                        "minecraft:cobblestone"
                    } else {
                        "minecraft:mossy_cobblestone"
                    }
                } else {
                    "minecraft:dirt_path"
                }
            }
        };
        ground_id(b, cx, z, top);
    }
    gate(b, cx, 1, 0, gate_id, OUT);
    let near = if look.flip { -1 } else { 1 };
    if look.lamps == 1 {
        lantern_free(b, cx - 1, 2, 0);
        lantern_free(b, cx + 1, 2, 0);
    } else if look.lamps == 2 {
        lantern_free(b, cx + near, 2, 0);
    }

    // A bed of flowers, vegetables or pumpkins and berries either side of the path.
    for side in [-1, 1] {
        let kind = b.next_int(3);
        let crop = b.pick(CROPS);
        let from = if side < 0 { x0 + 1 } else { cx + 1 };
        let to = if side < 0 { cx - 1 } else { x1 - 1 };
        for x in from..=to {
            for z in 1..FACADE {
                if !s.garden(x, z) || s.rim(x, z) {
                    continue; // under the hill, or the fence
                }
                if z == FACADE - 1 && (x - cx).abs() == 1 {
                    continue; // doorstep
                }
                if kind == 0 || (x - cx).abs() == 1 {
                    if b.chance(0.7) {
                        flower(b, x, 1, z);
                    }
                } else if kind == 1 {
                    ground(b, x, z, id("minecraft:farmland").int("moisture", 7));
                    b.set(x, 1, z, ripe(crop));
                } else {
                    let roll = b.next_float();
                    if roll < 0.3 {
                        b.set(
                            x,
                            1,
                            z,
                            id(if roll < 0.2 {
                                "minecraft:pumpkin"
                            } else {
                                "minecraft:melon"
                            }),
                        );
                    } else if roll < 0.55 {
                        b.set(x, 1, z, id("minecraft:sweet_berry_bush").int("age", 3));
                    } else if roll < 0.75 {
                        flower(b, x, 1, z);
                    }
                }
            }
        }
    }

    // A water butt by the door and a bench against the wall, on either side.
    b.set(
        cx - 2 * near,
        1,
        FACADE - 1,
        id("minecraft:water_cauldron").int("level", 3),
    );
    b.set(cx - 2 * near, 2, FACADE - 1, air());
    b.set(
        cx + 2 * near,
        1,
        FACADE - 1,
        stairs("minecraft:oak_stairs", IN, false),
    );
    b.set(
        cx + 3 * near,
        1,
        FACADE - 1,
        stairs("minecraft:oak_stairs", IN, false),
    );
    b.set(cx + 2 * near, 2, FACADE - 1, air());
    b.set(cx + 3 * near, 2, FACADE - 1, air());
}

fn furnish_hall(s: &Smial, b: &mut Builder, cx: i32, hx0: i32, hx1: i32, iz0: i32, iz1: i32) {
    let tz0 = iz0 + s.size.depth() / 2 - 1;
    let tz1 = tz0 + 1;

    // Rug, table laid with food, and chairs round it.
    let rug = b.pick(RUGS);
    b.fill(cx - 3, 1, tz0 - 1, cx + 3, 1, tz1 + 1, carpet(rug));
    b.fill(
        cx - 2,
        1,
        tz0,
        cx + 2,
        1,
        tz1,
        slab("minecraft:spruce_slab", true),
    );
    for x in cx - 2..=cx + 2 {
        for z in tz0..=tz1 {
            table_food(b, x, 2, z);
        }
    }
    let mut x = cx - 2;
    while x <= cx + 2 {
        b.set(x, 1, tz0 - 1, stairs("minecraft:oak_stairs", OUT, false));
        b.set(x, 1, tz1 + 1, stairs("minecraft:oak_stairs", IN, false));
        x += 2;
    }

    // Kitchen along the left wall, hams and loaves hanging above it.
    let start = if s.size == Size::Small {
        iz0 + 1
    } else {
        iz0 + 2
    };
    for z in start..iz1 {
        match (z - start) % 5 {
            0 => {
                b.barrel(hx0, 1, z, Dir::Up, PANTRY);
                b.set(hx0, 2, z, id("minecraft:cake"));
            }
            1 => b.set(hx0, 1, z, id("minecraft:smoker").facing(Dir::East)),
            2 => b.set(hx0, 1, z, id("minecraft:furnace").facing(Dir::East)),
            3 => b.set(hx0, 1, z, id("minecraft:water_cauldron").int("level", 3)),
            _ => {
                larder(b, hx0, 1, z, Dir::East, LARDER);
                plate(b, hx0, 2, z);
            }
        }
        let item = super::food::hanging(&mut b.random);
        frame_item(b, hx0, 3, z, Dir::East, item);
        if (z - start) % 2 == 0 {
            herbs(b, hx0 + 1, 4, z, (z - start) % 4 == 0);
        }
    }
    larder(b, hx0, 1, iz1, Dir::East, PANTRY);
    larder(b, hx0, 2, iz1, Dir::East, LARDER);

    // A reading nook along the right wall.
    let start = if s.size == Size::Large {
        iz0 + 2
    } else {
        iz0 + 1
    };
    for z in start..iz1 {
        match (z - start) % 4 {
            0 => {
                b.set(hx1, 1, z, id("minecraft:bookshelf"));
                b.set(hx1, 2, z, id("minecraft:bookshelf"));
                pot(b, hx1, 3, z);
            }
            1 | 3 => {
                b.set(
                    hx1,
                    1,
                    z,
                    stairs("minecraft:spruce_stairs", Dir::East, false),
                );
                if b.chance(0.5) {
                    frame_item(b, hx1, 3, z, Dir::West, "minecraft:map");
                }
            }
            _ => {
                b.set(hx1, 1, z, slab("minecraft:spruce_slab", true));
                table_food(b, hx1, 2, z);
            }
        }
    }
    b.chest(hx1, 1, iz1, Dir::West, LARDER);
    b.set(hx1, 2, iz1, air());
    pot(b, hx0, 1, iz0);
    if s.size != Size::Large {
        pot(b, hx1, 1, iz0);
    }

    lantern_hung(b, cx, 4, iz0);
    lantern_hung(b, cx - 3, 4, tz1);
    lantern_hung(b, cx + 3, 4, tz0);
    lantern_hung(b, cx, 4, iz1 - 1);

    hobbit(b, cx + 3, 1, iz0);
    if s.size != Size::Small {
        hobbit(b, cx - 3, 1, iz1 - 1);
    }
}

fn furnish_pantry(b: &mut Builder, px0: i32, px1: i32, iz0: i32, iz1: i32) {
    // Barrels all along the outer wall, more food stacked on top, and more hanging above.
    const STACKED: &[&str] = &[
        "minecraft:hay_block",
        "minecraft:pumpkin",
        "minecraft:melon",
        "minecraft:barrel",
        "minecraft:beehive",
    ];
    for z in iz0..=iz1 {
        if z % 2 == 0 {
            b.barrel(px0, 1, z, Dir::East, PANTRY);
        } else {
            larder(b, px0, 1, z, Dir::East, LARDER);
        }
        let top = b.pick(STACKED);
        match top {
            "minecraft:hay_block" => larder(b, px0, 2, z, Dir::East, PANTRY),
            "minecraft:barrel" => b.barrel(px0, 2, z, Dir::Up, PANTRY),
            "minecraft:beehive" => b.beehive(px0, 2, z, Dir::East, 0),
            other => b.set(px0, 2, z, id(other)),
        }
        let item = super::food::hanging(&mut b.random);
        frame_item(b, px0, 3, z, Dir::East, item);
        if z % 3 == 0 {
            herbs(b, px0, 4, z, z % 2 == 0);
        }
    }
    if px1 > px0 + 1 {
        for z in iz0 + 3..=iz1 {
            if z % 2 == 1 {
                b.chest(px1, 1, z, Dir::West, LARDER);
                b.set(px1, 2, z, id("minecraft:cake"));
            } else {
                larder(b, px1, 1, z, Dir::West, PANTRY);
                b.set(px1, 2, z, id("minecraft:pumpkin"));
            }
        }
    }
    lantern_hung(b, px1, 4, iz0 + 2);
    lantern_hung(b, px1, 4, iz1 - 1);
}

fn furnish_bedroom(b: &mut Builder, bx0: i32, bx1: i32, iz0: i32, iz1: i32) {
    let color = b.pick(&["red", "yellow", "green", "orange", "lime"]);
    b.fill(bx0, 1, iz0, bx1, 1, iz1, carpet(color));
    b.bed(bx1, 1, iz1 - 1, IN, color);
    b.set(bx1, 1, iz1 - 2, slab("minecraft:spruce_slab", true));
    candles(b, bx1, 2, iz1 - 2);
    b.chest(bx1, 1, iz1 - 3, Dir::West, LARDER);
    b.set(bx0, 1, iz1, id("minecraft:bookshelf"));
    b.set(bx0, 2, iz1, id("minecraft:bookshelf"));
    pot(b, bx0, 3, iz1);
    b.barrel(bx1, 1, iz0, Dir::West, PANTRY);
    plate(b, bx1, 2, iz0);
    lantern_hung(b, bx0 + 1, 4, iz0 + 3);
    hobbit(b, bx0 + 1, 1, iz0 + 2);
}
