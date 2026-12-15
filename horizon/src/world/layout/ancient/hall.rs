//! Everything under the caldera (Java `HoardHallPiece`): the stairwell winding down under the perch (with a dart
//! trap and a covered pit), the kobold barracks and trap workshop off it, and the domed hoard hall under the crater
//! with its coins, heaps of gold, sleeping hollow, fallen heroes, four hoard chests and the Hoard Coffer.

use super::guard_post;
use super::layout::*;
use crate::world::layout::block::{AIR, BlockSpec, lantern, stairs};
use crate::world::layout::builder::{Builder, Frame, item_stack};
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos, as_long};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::place;
use crate::world::layout::random::JavaRandom;
use crate::world::layout::warren::traps::{self, Trap, TrapKind};
use crate::world::layout::{Piece, PieceData};
use std::collections::HashMap;
use std::sync::LazyLock;

/// Trap tier of the stairwell's traps (DC 15).
pub const TRAP_TIER: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Full,
    Stair,
    Dart,
    Pit,
    Crumble,
}

/// The stairwell's own directions: `a` is towards the back, `b` to the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    PlusA,
    MinusA,
    PlusB,
    MinusB,
}

impl Way {
    fn of(da: i32, db: i32) -> Way {
        match (da.signum(), db.signum()) {
            (1, 0) => Way::PlusA,
            (-1, 0) => Way::MinusA,
            (0, -1) => Way::MinusB,
            _ => Way::PlusB,
        }
    }

    fn delta(self) -> (i32, i32) {
        match self {
            Way::PlusA => (1, 0),
            Way::MinusA => (-1, 0),
            Way::PlusB => (0, 1),
            Way::MinusB => (0, -1),
        }
    }

    fn world(self, l: &Layout) -> Dir {
        match self {
            Way::PlusA => l.back(),
            Way::MinusA => l.front,
            Way::PlusB => l.right(),
            Way::MinusB => l.right().opposite(),
        }
    }
}

/// One floor block of the tunnel, in the stairwell's frame; `up` is the way a stair climbs.
#[derive(Clone, Copy, Debug)]
struct Step {
    a: i32,
    b: i32,
    h: i32,
    kind: Kind,
    up: Way,
}

/// The dart trap's launcher, in the stairwell wall beside the first landing.
const DART_LAUNCHER: [i32; 3] = [-3, 5, 1];
/// The pit's ladder, in the stairwell's frame.
const PIT_LADDER: [i32; 3] = [-1, -4, -9];
const PIT_DEPTH: i32 = 4;
/// The stairwell's solid block: |a|, |b| up to this, from `WELL_BOTTOM` up to the crater floor.
const WELL_HALF: i32 = PLINTH_HALF;
const WELL_BOTTOM: i32 = -15;
const PILLAR_RADIUS: f64 = 12.0;
const COFFER_OUT: i32 = 13;
const HOLLOW: i32 = 5;

/// The tunnel's centre line (a, b, h, width) and its floor blocks, from the door down: the same for every lair.
static TUNNEL: LazyLock<(Vec<[i32; 4]>, Vec<Step>)> = LazyLock::new(plan_tunnel);

fn corner(a: i32, b: i32) -> bool {
    a.abs() == 3 && b.abs() == 3
}

/// Which corner landing (3x3) a centre-line point is on, or 0 for none.
fn square(a: i32, b: i32) -> i32 {
    if a.abs() >= 2 && b.abs() >= 2 {
        1 + i32::from(a > 0) + if b > 0 { 2 } else { 0 }
    } else {
        0
    }
}

fn plan_tunnel() -> (Vec<[i32; 4]>, Vec<Step>) {
    let mut line: Vec<[i32; 4]> = vec![[-3, -1, 0, 3], [-3, 0, 0, 3], [-3, 1, 0, 3]];
    let legs = [[0, 1, 3], [1, 0, 3], [0, -1, -3], [-1, 0, -3], [0, 1, 0]];
    // The far side's first three steps stay level for the pit, and the landing after it too.
    let level = [[1, -3], [0, -3], [-1, -3], [-2, -3]];
    let (mut a, mut b, mut h) = (-3, 1, 0);
    for leg in legs {
        while (if leg[0] != 0 { a } else { b }) != leg[2] {
            let na = a + leg[0];
            let nb = b + leg[1];
            let flat = level.iter().any(|l| l[0] == na && l[1] == nb);
            let was = square(a, b);
            if !flat && (square(na, nb) == 0 || square(na, nb) != was) {
                h -= 1;
            }
            a = na;
            b = nb;
            line.push([a, b, h, 3]);
        }
    }
    // Out through the front of the stairwell and down into the hall.
    line.push([-4, 0, h, 1]);
    a = -5;
    while h > -HALL_DEPTH {
        h -= 1;
        line.push([a, 0, h, 3]);
        a -= 1;
    }
    line.push([a, 0, h, 3]);
    line.push([a - 1, 0, h, 3]);

    // Floor cells keyed like the Java's LinkedHashMap: insertion order kept, a re-put replaces in place.
    let mut order: Vec<i64> = Vec::new();
    let mut cells: HashMap<i64, Step> = HashMap::new();
    let mut put = |key: i64, step: Step| {
        if cells.insert(key, step).is_none() {
            order.push(key);
        }
    };
    for (i, p) in line.iter().enumerate() {
        let prev = if i > 0 {
            line[i - 1]
        } else {
            [p[0], p[1] - 1, p[2], 3]
        };
        let next = line.get(i + 1);
        let along = Way::of(p[0] - prev[0], p[1] - prev[1]);
        let kind = if next.is_some_and(|n| n[2] < p[2]) {
            Kind::Stair
        } else {
            Kind::Full
        };
        let up = next.map_or(along, |n| Way::of(p[0] - n[0], p[1] - n[1]));
        let mut cross = Vec::new();
        if p[3] == 1 {
            cross.push([p[0], p[1]]);
        } else if corner(p[0], p[1]) {
            for da in -1..=1 {
                for db in -1..=1 {
                    cross.push([p[0] + da, p[1] + db]);
                }
            }
        } else {
            let (da, db) = along.delta();
            for s in -1..=1 {
                cross.push([p[0] + db * s, p[1] + da * s]);
            }
        }
        for c in cross {
            put(
                as_long(c[0], p[2], c[1]),
                Step {
                    a: c[0],
                    b: c[1],
                    h: p[2],
                    kind,
                    up,
                },
            );
        }
    }
    // The traps: a dart plate on the first landing, a pit across the level stretch on the far side.
    put(
        as_long(-3, -1, 3),
        Step {
            a: -3,
            b: 3,
            h: -1,
            kind: Kind::Dart,
            up: Way::PlusB,
        },
    );
    put(
        as_long(1, -9, -3),
        Step {
            a: 1,
            b: -3,
            h: -9,
            kind: Kind::Pit,
            up: Way::PlusB,
        },
    );
    for ca in -1..=0 {
        for cb in -4..=-2 {
            put(
                as_long(ca, -9, cb),
                Step {
                    a: ca,
                    b: cb,
                    h: -9,
                    kind: Kind::Crumble,
                    up: Way::PlusB,
                },
            );
        }
    }
    let steps = order.iter().map(|k| cells[k]).collect();
    (line, steps)
}

/// `Direction.getFacing(x, y, z)` on the horizontal plane: the direction closest to (x, 0, z).
fn facing_towards(x: i32, z: i32) -> Dir {
    let mut best = Dir::North;
    let mut f = f32::from_bits(1); // Float.MIN_VALUE
    for d in [
        Dir::Down,
        Dir::Up,
        Dir::North,
        Dir::South,
        Dir::West,
        Dir::East,
    ] {
        let dot = (x * d.dx() + z * d.dz()) as f32;
        if dot > f {
            f = dot;
            best = d;
        }
    }
    best
}

/// `RotationPropertyHelper.fromYaw`.
fn rotation_from_yaw(yaw: f32) -> i32 {
    ((f64::from(yaw * 16.0 / 360.0)) + 0.5).floor() as i32 & 15
}

fn coins(layers: i32) -> BlockSpec {
    BlockSpec::new("dndclasses:treasury_coin_pile").int("layers", layers.clamp(1, 8))
}

#[derive(Debug, Clone, PartialEq)]
pub struct HoardHallPiece {
    pub layout: Layout,
}

impl HoardHallPiece {
    /// The hall's floor, at `ha` along the mouth's axis from its middle and `hs` to the right.
    fn hall(&self, ha: i32, hs: i32, dy: i32) -> Pos {
        self.layout.at(HALL_OUT + ha, hs, self.layout.hall_y() + dy)
    }

    /// The four hoard chests.
    pub fn hoard_chests(&self) -> Vec<Pos> {
        (0..4)
            .map(|i| {
                let angle = f64::from(45 + 90 * i).to_radians();
                self.hall(
                    (angle.cos() * 8.0).round() as i32,
                    (angle.sin() * 8.0).round() as i32,
                    1,
                )
            })
            .collect()
    }

    pub fn coffer(&self) -> Pos {
        self.hall(COFFER_OUT, 0, 2)
    }

    pub fn workshop_chest(&self) -> Pos {
        self.layout.stair(5, -13, -8)
    }

    fn brick(&self, at: Pos) -> BlockSpec {
        let n = self.layout.hash(at[0], at[1], at[2], 61);
        BlockSpec::new(if n < 0.15 {
            "minecraft:cracked_polished_blackstone_bricks"
        } else if n < 0.3 {
            "minecraft:blackstone"
        } else {
            "minecraft:polished_blackstone_bricks"
        })
    }

    /// Solid blocks round the stairwell, the stair down into the hall and the two rooms, carved out after.
    fn shells(&self, c: &mut dyn Canvas) {
        self.solid(
            c,
            -WELL_HALF,
            WELL_HALF,
            -WELL_HALF,
            WELL_HALF,
            WELL_BOTTOM,
            0,
        );
        self.solid(
            c,
            -WELL_HALF - 12,
            -WELL_HALF - 1,
            -2,
            2,
            -HALL_DEPTH - 1,
            -7,
        );
        self.solid(c, -1, 7, WELL_HALF + 1, WELL_HALF + 10, -6, -1);
        self.solid(c, 0, 6, -WELL_HALF - 8, -WELL_HALF - 1, -10, -4);
    }

    fn solid(&self, c: &mut dyn Canvas, a0: i32, a1: i32, b0: i32, b1: i32, h0: i32, h1: i32) {
        for a in a0..=a1 {
            for b in b0..=b1 {
                for h in h0..=h1 {
                    let at = self.layout.stair(a, b, h);
                    if c.contains(at) {
                        c.set(at, self.brick(at));
                    }
                }
            }
        }
    }

    /// The dome: air inside, a shell of blackstone round it, a polished floor.
    fn dome(&self, c: &mut dyn Canvas) {
        let l = &self.layout;
        let ctr = l.hall_center();
        let reach = HALL_RADIUS + 3;
        let chunk = c.chunk_box();
        let rr = f64::from(HALL_RADIUS * HALL_RADIUS);
        let hh = f64::from(HALL_HEIGHT * HALL_HEIGHT);
        for x in (ctr[0] - reach).max(chunk.min[0])..=(ctr[0] + reach).min(chunk.max[0]) {
            for z in (ctr[2] - reach).max(chunk.min[2])..=(ctr[2] + reach).min(chunk.max[2]) {
                let r2 = f64::from((x - ctr[0]) * (x - ctr[0]) + (z - ctr[2]) * (z - ctr[2]));
                for dy in -2..=HALL_HEIGHT + 4 {
                    let e = r2 / rr + if dy > 0 { f64::from(dy * dy) / hh } else { 0.0 };
                    let pos = [x, ctr[1] + dy, z];
                    if dy >= 1 && e <= 1.0 {
                        c.set(pos, AIR);
                    } else if dy == 0 && e <= 1.0 {
                        let n = l.hash(x, pos[1], z, 63);
                        c.set(
                            pos,
                            BlockSpec::new(if n < 0.12 {
                                "minecraft:gilded_blackstone"
                            } else if n < 0.3 {
                                "minecraft:polished_blackstone_bricks"
                            } else {
                                "minecraft:polished_blackstone"
                            }),
                        );
                    } else if e <= 1.32 {
                        c.set(pos, self.brick(pos));
                    }
                }
            }
        }
    }

    /// The way in: from the stair's foot to the hollow, kept clear of gold.
    fn in_lane(ha: i32, hs: i32) -> bool {
        hs.abs() <= 2 && ha < -HOLLOW
    }

    /// Within `margin` of a pillar, a hoard chest or the coffer's dais.
    fn blocked(ha: i32, hs: i32, margin: i32) -> bool {
        let (fa, fs) = (f64::from(ha), f64::from(hs));
        for i in 0..6 {
            let angle = f64::from(30 + 60 * i).to_radians();
            if (fa - angle.cos() * PILLAR_RADIUS).hypot(fs - angle.sin() * PILLAR_RADIUS)
                <= f64::from(2 + margin)
            {
                return true;
            }
        }
        for i in 0..4 {
            let angle = f64::from(45 + 90 * i).to_radians();
            if (fa - (angle.cos() * 8.0).round()).hypot(fs - (angle.sin() * 8.0).round())
                <= f64::from(1 + margin)
            {
                return true;
            }
        }
        (ha - COFFER_OUT).abs() <= 1 + margin && hs.abs() <= 1 + margin
    }

    /// The hoard: the hollow, the pillars, the coffer's dais, chests, heaps, coins, fallen heroes and lanterns.
    fn furnish_hall(&self, c: &mut dyn Canvas) {
        let l = &self.layout;
        let mut random = JavaRandom::new(l.seed ^ 0x4_0A2D_4A11);
        // Heaps of gold, set with gems, clear of the chests, pillars, dais and the way in.
        let mut heaps: Vec<[i32; 3]> = Vec::new();
        let heap_count = 6 + random.next_int_bound(5) as usize;
        let mut tries = 0;
        while tries < 300 && heaps.len() < heap_count {
            tries += 1;
            let ha = -15 + random.next_int_bound(31);
            let hs = -15 + random.next_int_bound(31);
            let radius = 2 + random.next_int_bound(2);
            let d = f64::from(ha * ha + hs * hs).sqrt();
            if d < f64::from(HOLLOW + 3)
                || d + f64::from(radius) > f64::from(HALL_RADIUS - 2)
                || Self::blocked(ha, hs, radius + 2)
            {
                continue;
            }
            let clear = heaps.iter().all(|o| {
                f64::from(ha - o[0]).hypot(f64::from(hs - o[1])) >= f64::from(radius + o[2] + 1)
            });
            if clear {
                heaps.push([ha, hs, radius]);
            }
        }
        let mut gems = 2 + random.next_int_bound(3);
        // The floor: coins (or the hollow) everywhere else.
        let reach = HALL_RADIUS;
        for ha in -reach..=reach {
            for hs in -reach..=reach {
                let d = f64::from(ha * ha + hs * hs).sqrt();
                if d > f64::from(reach) - 0.5 {
                    continue;
                }
                let floor = self.hall(ha, hs, 0);
                if !c.contains(floor) {
                    continue;
                }
                if d <= f64::from(HOLLOW) + 0.5 {
                    // The sleeping hollow: scooped out, scorched, bare of gold.
                    let n = l.hash(floor[0], 0, floor[2], 65);
                    c.set(floor, AIR);
                    c.set(
                        [floor[0], floor[1] - 1, floor[2]],
                        BlockSpec::new(if n < 0.3 {
                            "minecraft:magma_block"
                        } else if n < 0.6 {
                            "minecraft:blackstone"
                        } else {
                            "minecraft:smooth_basalt"
                        }),
                    );
                    continue;
                }
                if Self::blocked(ha, hs, 0) || Self::in_lane(ha, hs) {
                    continue;
                }
                let cover = l.smooth(floor[0], floor[2], 5, 67);
                if cover < 0.7 {
                    let layers = 1 + (l.smooth(floor[0], floor[2], 4, 69) * 7.99) as i32;
                    c.set([floor[0], floor[1] + 1, floor[2]], coins(layers));
                }
            }
        }
        for heap in &heaps {
            let gem = if gems > 0 {
                Some(random.next_boolean())
            } else {
                None
            };
            gems -= 1;
            self.heap(c, *heap, gem);
        }
        self.pillars(c);
        // The coffer's dais, behind the hollow, opposite the way in.
        for da in -1..=1 {
            for ds in -1..=1 {
                let state = if da == 0 && ds == 0 {
                    "minecraft:gilded_blackstone"
                } else {
                    "minecraft:gold_block"
                };
                c.set(self.hall(COFFER_OUT + da, ds, 1), BlockSpec::new(state));
            }
        }
        let coffer_seed = random.next_long();
        self.chest(
            c,
            self.coffer(),
            l.back(),
            &format!("dndclasses:chests/ancient_{}_hoard_coffer", l.color),
            coffer_seed,
            Some("container.dndclasses.hoard_coffer"),
        );
        let ctr = l.hall_center();
        for chest in self.hoard_chests() {
            let seed = random.next_long();
            let facing = facing_towards(ctr[0] - chest[0], ctr[2] - chest[2]);
            c.set(
                [chest[0], chest[1] - 1, chest[2]],
                BlockSpec::new("minecraft:gold_block"),
            );
            self.chest(
                c,
                chest,
                facing,
                &format!("dndclasses:chests/ancient_{}_hoard", l.color),
                seed,
                None,
            );
        }
        // Fallen heroes among the coins, each with a skull or bones beside them.
        let heroes = 4 + random.next_int_bound(3) as usize;
        let mut placed: Vec<[i32; 2]> = Vec::new();
        let mut tries = 0;
        while tries < 200 && placed.len() < heroes {
            tries += 1;
            let ha = -14 + random.next_int_bound(29);
            let hs = -14 + random.next_int_bound(29);
            let yaw = random.next_float() * 360.0;
            let gold = random.next_boolean();
            let armour = random.next_int_bound(16);
            let d = f64::from(ha * ha + hs * hs).sqrt();
            if d < f64::from(HOLLOW + 2)
                || d > f64::from(HALL_RADIUS - 3)
                || Self::blocked(ha, hs, 1)
                || Self::in_lane(ha, hs)
            {
                continue;
            }
            let clear = heaps
                .iter()
                .all(|o| f64::from(ha - o[0]).hypot(f64::from(hs - o[1])) > f64::from(o[2] + 1))
                && placed
                    .iter()
                    .all(|o| f64::from(ha - o[0]).hypot(f64::from(hs - o[1])) >= 4.0);
            if !clear {
                continue;
            }
            placed.push([ha, hs]);
            c.set(self.hall(ha, hs, 1), coins(1));
            hero(c, self.hall(ha, hs, 1), yaw, gold, armour);
            let beside = self.hall(ha + 1, hs, 1);
            let state = if armour & 1 == 0 {
                BlockSpec::new("minecraft:skeleton_skull")
                    .int("rotation", rotation_from_yaw(yaw + 40.0))
            } else {
                BlockSpec::new("minecraft:bone_block").axis(Axis::X)
            };
            c.set(beside, state);
        }
        // Lanterns on chains from the dome.
        for i in 0..8 {
            let radius = if i < 4 { 6.0 } else { 14.0 };
            let angle = f64::from(i * 90 + if i < 4 { 0 } else { 45 }).to_radians();
            let ha = (angle.cos() * radius).round() as i32;
            let hs = (angle.sin() * radius).round() as i32;
            let r = f64::from(ha * ha + hs * hs).sqrt() / f64::from(HALL_RADIUS);
            let ceiling = (f64::from(HALL_HEIGHT) * (1.0 - r * r).max(0.0).sqrt()).floor() as i32;
            for dy in (ceiling - 2..=ceiling).rev() {
                c.set(
                    self.hall(ha, hs, dy),
                    BlockSpec::new("minecraft:iron_chain"),
                );
            }
            c.set(self.hall(ha, hs, ceiling - 3), lantern(true));
        }
        // Guard posts at the foot of the stair.
        for s in [-1, 1] {
            let at = self.hall(-8, 3 * s, 1);
            guard_post(
                c,
                at,
                if s < 0 { "warrior" } else { "trapmaker" },
                l.lair_centre(),
            );
        }
    }

    /// Six basalt pillars, fluted between a square foot and head, with amethyst growing on their sides.
    fn pillars(&self, c: &mut dyn Canvas) {
        let l = &self.layout;
        let head = HALL_HEIGHT - 4;
        for i in 0..6 {
            let angle = f64::from(30 + 60 * i).to_radians();
            let pa = (angle.cos() * PILLAR_RADIUS).round() as i32;
            let ps = (angle.sin() * PILLAR_RADIUS).round() as i32;
            for dy in 1..=HALL_HEIGHT {
                for da in -1..=1 {
                    for ds in -1..=1 {
                        let core = da == 0 || ds == 0;
                        if !core && dy > 2 && dy < head {
                            continue;
                        }
                        let at = self.hall(pa + da, ps + ds, dy);
                        // Up to the dome; the shell takes over above.
                        if c.probe(at)
                            .is_some_and(|p| p.air || p.name == "dndclasses:treasury_coin_pile")
                        {
                            let name = if dy == 1 || dy == head {
                                "minecraft:polished_basalt"
                            } else {
                                "minecraft:basalt"
                            };
                            c.set(at, BlockSpec::new(name).axis(Axis::Y));
                        }
                    }
                }
                if dy <= 2 || dy >= head - 1 {
                    continue;
                }
                // Amethyst on the arms of the fluting.
                let arms = [[2, 0], [-2, 0], [0, 2], [0, -2]];
                let out = [l.front, l.back(), l.right(), l.right().opposite()];
                for k in 0..4 {
                    let at = self.hall(pa + arms[k][0], ps + arms[k][1], dy);
                    if l.hash(at[0], at[1], at[2], 71) < 0.18 && c.probe(at).is_some_and(|p| p.air)
                    {
                        c.set(
                            at,
                            BlockSpec::new("minecraft:amethyst_cluster").facing(out[k]),
                        );
                    }
                }
            }
        }
    }

    /// A heap of gold and raw gold blocks; `gem` sets an emerald (true) or diamond in it.
    fn heap(&self, c: &mut dyn Canvas, heap: [i32; 3], gem: Option<bool>) {
        let l = &self.layout;
        let radius = heap[2];
        for da in -radius..=radius {
            for ds in -radius..=radius {
                let d = f64::from(da * da + ds * ds).sqrt();
                if d > f64::from(radius) + 0.3 {
                    continue;
                }
                let height = ((3.0 * (1.0 - d / (f64::from(radius) + 0.8))).round() as i32).max(1);
                for dy in 1..=height {
                    let at = self.hall(heap[0] + da, heap[1] + ds, dy);
                    let n = l.hash(at[0], at[1], at[2], 73);
                    let mut state = BlockSpec::new(if n < 0.3 {
                        "minecraft:raw_gold_block"
                    } else {
                        "minecraft:gold_block"
                    });
                    if let Some(g) = gem
                        && da == 0
                        && ds == 0
                        && dy == height
                    {
                        state = BlockSpec::new(if g {
                            "minecraft:emerald_block"
                        } else {
                            "minecraft:diamond_block"
                        });
                    }
                    c.set(at, state);
                }
                c.set(
                    self.hall(heap[0] + da, heap[1] + ds, height + 1),
                    coins(1 + (d * 2.0) as i32),
                );
            }
        }
    }

    fn chest(
        &self,
        c: &mut dyn Canvas,
        pos: Pos,
        facing: Dir,
        loot: &str,
        seed: i64,
        name: Option<&str>,
    ) {
        if !c.contains(pos) {
            return;
        }
        c.set(pos, BlockSpec::new("minecraft:chest").facing(facing));
        let mut nbt = Nbt::compound()
            .with("id", Nbt::str("minecraft:chest"))
            .with("LootTable", Nbt::str(loot))
            .with("LootTableSeed", Nbt::Long(seed));
        if let Some(key) = name {
            nbt.put(
                "CustomName",
                Nbt::compound().with("translate", Nbt::str(key)),
            );
        }
        c.block_entity(pos, nbt);
    }

    /// Carves the stair: its air, then its floor, the traps and the door.
    fn tunnel(&self, c: &mut dyn Canvas) {
        let l = &self.layout;
        let steps = &TUNNEL.1;
        for step in steps {
            for dy in 1..=3 {
                c.set(l.stair(step.a, step.b, step.h + dy), AIR);
            }
        }
        // The door in the plinth.
        for a in -WELL_HALF..=-WELL_HALF + 1 {
            for b in -1..=1 {
                for h in 1..=3 {
                    c.set(l.stair(a, b, h), AIR);
                }
                c.set(
                    l.stair(a, b, 0),
                    BlockSpec::new("minecraft:polished_blackstone_bricks"),
                );
            }
        }
        c.set(
            l.stair(-WELL_HALF, -2, 3),
            BlockSpec::new("minecraft:chiseled_polished_blackstone"),
        );
        c.set(
            l.stair(-WELL_HALF, 2, 3),
            BlockSpec::new("minecraft:chiseled_polished_blackstone"),
        );
        for step in steps {
            let at = l.stair(step.a, step.b, step.h);
            match step.kind {
                Kind::Full => c.set(at, BlockSpec::new("minecraft:polished_blackstone")),
                Kind::Stair => c.set(
                    at,
                    stairs(
                        "minecraft:polished_blackstone_brick_stairs",
                        step.up.world(l),
                        false,
                    ),
                ),
                Kind::Crumble => c.set(at, BlockSpec::new("dndclasses:crumbling_floor")),
                Kind::Dart => self.dart_trap(c, at),
                Kind::Pit => self.pit_trap(c, at),
            }
            // Down in the hall the stair stands on a solid ramp.
            if step.h <= -12 {
                let mut h = step.h - 1;
                while h > -HALL_DEPTH {
                    let below = l.stair(step.a, step.b, h);
                    if c.probe(below).is_some_and(|p| !p.solid) {
                        c.set(below, self.brick(below));
                    }
                    h -= 1;
                }
            }
        }
        // Lanterns on two landings.
        c.set(l.stair(4, 4, -4), lantern(false));
        c.set(l.stair(-4, -4, -8), lantern(false));
        c.set(l.stair(4, -4, -8), lantern(false));
    }

    fn dart_trap(&self, c: &mut dyn Canvas, plate: Pos) {
        let l = &self.layout;
        let launcher = l.stair(DART_LAUNCHER[0], DART_LAUNCHER[1], DART_LAUNCHER[2]);
        c.set(
            launcher,
            BlockSpec::new("dndclasses:dart_launcher").facing(Way::MinusB.world(l)),
        );
        let linked = [launcher];
        let trap = Trap {
            linked: &linked,
            ..Trap::new(TrapKind::Dart, TRAP_TIER)
        };
        traps::setup(c, plate, &trap);
    }

    fn pit_trap(&self, c: &mut dyn Canvas, plate: Pos) {
        let l = &self.layout;
        let ladder_facing = Way::PlusB.world(l);
        let spike = BlockSpec::new("minecraft:pointed_dripstone")
            .with("vertical_direction", "up")
            .with("thickness", "tip");
        for a in -1..=0 {
            for b in -4..=-2 {
                let ladder = a == PIT_LADDER[0] && b == PIT_LADDER[1];
                for d in 1..=PIT_DEPTH {
                    let state = if ladder {
                        BlockSpec::new("minecraft:ladder").facing(ladder_facing)
                    } else if d == PIT_DEPTH {
                        spike
                    } else {
                        AIR
                    };
                    c.set(l.stair(a, b, -9 - d), state);
                }
                c.set(
                    l.stair(a, b, -9 - PIT_DEPTH - 1),
                    BlockSpec::new("minecraft:polished_blackstone"),
                );
            }
        }
        let crumbles: Vec<Pos> = (-1..=0)
            .flat_map(|a| (-4..=-2).map(move |b| l.stair(a, b, -9)))
            .collect();
        let trap = Trap {
            crumbles: &crumbles,
            ladder: Some(l.stair(PIT_LADDER[0], PIT_LADDER[1], PIT_LADDER[2])),
            ladder_facing,
            ..Trap::new(TrapKind::Pit, TRAP_TIER)
        };
        traps::setup(c, plate, &trap);
    }

    /// The kobolds' barracks, 9x7x4, off the second landing: hay beds along the walls and a weapon rack.
    fn barracks_room(&self, c: &mut dyn Canvas) {
        let l = &self.layout;
        let b0 = WELL_HALF + 1;
        for a in 0..=6 {
            for b in b0..=b0 + 8 {
                for h in -4..=-1 {
                    c.set(l.stair(a, b, h), AIR);
                }
                let floor = if (a + b) % 5 == 0 {
                    "minecraft:smooth_basalt"
                } else {
                    "minecraft:polished_blackstone"
                };
                c.set(l.stair(a, b, -5), BlockSpec::new(floor));
            }
        }
        for a in 2..=4 {
            for b in WELL_HALF - 1..b0 {
                for h in -4..=-2 {
                    c.set(l.stair(a, b, h), AIR);
                }
                c.set(
                    l.stair(a, b, -5),
                    BlockSpec::new("minecraft:polished_blackstone"),
                );
            }
        }
        // Hay beds, two by two along both long walls.
        let mut b = b0 + 1;
        while b <= b0 + 7 {
            for a in [0, 6] {
                c.set(
                    l.stair(a, b, -4),
                    BlockSpec::new("minecraft:hay_block").axis(l.back().axis()),
                );
            }
            b += 2;
        }
        // The weapon rack at the end wall: posts with swords and a bow hung between them.
        let to_room = Way::MinusB.world(l);
        for a in 1..=5 {
            let at = l.stair(a, b0 + 8, -4);
            let state = if a % 2 == 1 {
                BlockSpec::new("minecraft:polished_blackstone_wall")
            } else {
                AIR
            };
            c.set(at, state);
            if a % 2 == 0 && c.contains(at) {
                let item = if a == 2 {
                    "minecraft:stone_sword"
                } else {
                    "minecraft:bow"
                };
                let frame = l.stair(a, b0 + 8, -3);
                let mut world = Builder::new(c, 0, Frame::World { origin: [0, 0, 0] });
                world.item_frame(frame[0], frame[1], frame[2], to_room, item_stack(item, 1));
            }
        }
        c.set(l.stair(3, b0 + 4, -1), lantern(true));
        let posts = [[1, b0 + 2], [1, b0 + 6], [5, b0 + 2], [5, b0 + 6]];
        let roles = ["warrior", "warrior", "slinger", "leader"];
        for (post, role) in posts.iter().zip(roles) {
            guard_post(c, l.stair(post[0], post[1], -4), role, l.lair_centre());
        }
    }

    /// The trap workshop, 7x5x4, off the third landing: benches, barrels, cobwebs and the workshop chest.
    fn workshop_room(&self, c: &mut dyn Canvas) {
        let l = &self.layout;
        let b0 = -WELL_HALF - 1;
        for a in 1..=5 {
            for b in (b0 - 6..=b0).rev() {
                for h in -8..=-5 {
                    c.set(l.stair(a, b, h), AIR);
                }
                c.set(
                    l.stair(a, b, -9),
                    BlockSpec::new("minecraft:polished_blackstone"),
                );
            }
        }
        for a in 2..=4 {
            for b in (b0 + 1..=-WELL_HALF + 1).rev() {
                for h in -8..=-6 {
                    c.set(l.stair(a, b, h), AIR);
                }
                c.set(
                    l.stair(a, b, -9),
                    BlockSpec::new("minecraft:polished_blackstone"),
                );
            }
        }
        let to_door = Way::PlusB.world(l);
        c.set(
            l.stair(1, b0 - 6, -8),
            BlockSpec::new("minecraft:crafting_table"),
        );
        c.set(
            l.stair(1, b0 - 5, -8),
            BlockSpec::new("minecraft:fletching_table"),
        );
        c.set(
            l.stair(1, b0 - 4, -8),
            BlockSpec::new("minecraft:stonecutter").facing(Way::PlusA.world(l)),
        );
        c.set(l.stair(5, b0, -8), BlockSpec::new("minecraft:barrel"));
        c.set(l.stair(5, b0 - 1, -8), BlockSpec::new("minecraft:barrel"));
        c.set(l.stair(1, b0 - 6, -5), BlockSpec::new("minecraft:cobweb"));
        c.set(l.stair(5, b0 - 6, -5), BlockSpec::new("minecraft:cobweb"));
        c.set(
            l.stair(3, b0 - 6, -8),
            BlockSpec::new("minecraft:dispenser").facing(to_door),
        );
        c.set(l.stair(3, b0 - 3, -5), lantern(true));
        let chest = self.workshop_chest();
        if c.contains(chest) {
            place::container(
                c,
                chest,
                BlockSpec::new("minecraft:chest").facing(Way::MinusA.world(l)),
                "dndclasses:chests/kobold_workshop",
                l.seed ^ as_long(chest[0], chest[1], chest[2]),
            );
        }
    }
}

/// A fallen hero: an armour stand slumped among the coins in gold or chain.
fn hero(c: &mut dyn Canvas, pos: Pos, yaw: f32, gold: bool, pieces: i32) {
    if !c.contains(pos) {
        return;
    }
    let armour = if gold {
        [
            "minecraft:golden_helmet",
            "minecraft:golden_chestplate",
            "minecraft:golden_leggings",
            "minecraft:golden_boots",
        ]
    } else {
        [
            "minecraft:chainmail_helmet",
            "minecraft:chainmail_chestplate",
            "minecraft:chainmail_leggings",
            "minecraft:chainmail_boots",
        ]
    };
    let slots = ["head", "chest", "legs", "feet"];
    let mut equipment = Nbt::compound();
    for i in 0..4 {
        // The chestplate always; the rest now and then.
        if i == 1 || (pieces >> i) & 1 == 1 {
            equipment.put(slots[i], item_stack(armour[i], 1));
        }
    }
    if pieces & 4 != 0 {
        equipment.put(
            "mainhand",
            item_stack(
                if gold {
                    "minecraft:golden_sword"
                } else {
                    "minecraft:iron_sword"
                },
                1,
            ),
        );
    }
    let angle =
        |x: f32, y: f32, z: f32| Nbt::List(vec![Nbt::Float(x), Nbt::Float(y), Nbt::Float(z)]);
    let pose = Nbt::compound()
        .with("Head", angle(45.0, 15.0, 0.0))
        .with("Body", angle(20.0, 0.0, 0.0))
        .with("LeftArm", angle(-10.0, 0.0, -12.0))
        .with("RightArm", angle(-25.0, 0.0, 15.0))
        .with("LeftLeg", angle(-90.0, -10.0, 0.0))
        .with("RightLeg", angle(-90.0, 10.0, 0.0));
    let nbt = Nbt::compound()
        .with("id", Nbt::str("minecraft:armor_stand"))
        .with(
            "Pos",
            Nbt::List(vec![
                Nbt::Double(f64::from(pos[0]) + 0.5),
                Nbt::Double(f64::from(pos[1])),
                Nbt::Double(f64::from(pos[2]) + 0.5),
            ]),
        )
        .with(
            "Rotation",
            Nbt::List(vec![Nbt::Float(yaw), Nbt::Float(0.0)]),
        )
        .with("ShowArms", Nbt::Byte(1))
        .with("NoBasePlate", Nbt::Byte(1))
        .with("Pose", pose)
        .with("equipment", equipment);
    c.entity(nbt);
}

impl Piece for HoardHallPiece {
    fn kind(&self) -> &'static str {
        "hoard_hall"
    }

    fn bbox(&self) -> BBox {
        let l = &self.layout;
        let reach = HALL_RADIUS + 3;
        let h = l.hall_center();
        let mut b = BBox::corners(
            [h[0] - reach, h[1] - 3, h[2] - reach],
            [h[0] + reach, h[1] + HALL_HEIGHT + 4, h[2] + reach],
        );
        b.encapsulate(&BBox::corners(
            l.stair(-WELL_HALF - 12, -WELL_HALF - 9, WELL_BOTTOM - 6),
            l.stair(WELL_HALF + 2, WELL_HALF + 11, PLINTH_HEIGHT),
        ));
        b
    }

    fn save(&self, out: &mut PieceData) {
        self.layout.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        if !self.bbox().intersects(&c.chunk_box()) {
            return;
        }
        self.shells(c);
        self.dome(c);
        self.furnish_hall(c);
        self.tunnel(c);
        self.barracks_room(c);
        self.workshop_room(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_reaches_the_hall() {
        let (line, steps) = &*TUNNEL;
        assert_eq!(line.last().map(|p| p[2]), Some(-HALL_DEPTH));
        assert!(steps.iter().any(|s| s.kind == Kind::Dart));
        assert_eq!(steps.iter().filter(|s| s.kind == Kind::Crumble).count(), 6);
        // A step is a stair exactly where the next one down is lower.
        assert!(steps.iter().filter(|s| s.kind == Kind::Stair).count() >= HALL_DEPTH as usize - 2);
    }

    #[test]
    fn facing_breaks_ties_like_java() {
        assert_eq!(facing_towards(6, 6), Dir::South);
        assert_eq!(facing_towards(-6, -6), Dir::North);
        assert_eq!(facing_towards(6, 0), Dir::East);
    }
}
