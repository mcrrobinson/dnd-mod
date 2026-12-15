//! The caldera (Java `CalderaPiece`): a volcanic cone of blackstone, basalt and tuff in bands, veined with magma,
//! built up from the terrain, with an open crater floor (lava pools, obsidian spires), the Perch where the dragon
//! rests and the Mouth, a gash through the rim on the downhill side with a stair down the cone.
//! Built a chunk at a time: every choice comes from the layout's seed and the position, never the chunk.

use super::layout::*;
use super::{guard_post, is_terrain};
use crate::world::layout::Piece;
use crate::world::layout::PieceData;
use crate::world::layout::block::{AIR, BlockSpec, stairs};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Axis;
use crate::world::layout::place;
use crate::world::layout::random::JavaRandom;

/// A lava pool, in the lair's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pool {
    pub along: i32,
    pub side: i32,
    pub radius: i32,
}

/// An obsidian spire (2x2), in the lair's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spire {
    pub along: i32,
    pub side: i32,
    pub height: i32,
}

/// A kobold guard post on the crater floor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Post {
    pub along: i32,
    pub side: i32,
    pub role: &'static str,
}

/// How far above the crater floor the column scan starts.
const SCAN_UP: i32 = 100;
/// The fill under the cone stops this far down, whatever is below.
const MAX_FILL: i32 = 90;
const CRATER_ROLES: [&str; 6] = [
    "warrior",
    "warrior",
    "slinger",
    "slinger",
    "trapmaker",
    "warrior",
];

#[derive(Debug, Clone, PartialEq)]
pub struct CalderaPiece {
    pub layout: Layout,
    pub pools: Vec<Pool>,
    pub spires: Vec<Spire>,
    pub posts: Vec<Post>,
}

fn dist(a1: i32, s1: i32, a2: i32, s2: i32) -> f64 {
    f64::from((a1 - a2) * (a1 - a2) + (s1 - s2) * (s1 - s2)).sqrt()
}

fn in_mouth_lane(along: i32, side: i32, margin: i32) -> bool {
    along >= 8 && side.abs() <= MOUTH_HALF + margin
}

/// Within `margin` of the perch's plinth.
fn near_perch(along: i32, side: i32, margin: i32) -> bool {
    let half = PLINTH_HALF + margin;
    (along + PERCH_OUT).abs() <= half && side.abs() <= half
}

/// Whether along/side is in the mouth.
pub fn in_mouth(along: i32, side: i32) -> bool {
    side.abs() <= MOUTH_HALF && (FLOOR_RADIUS - 4..=MOUTH_REACH).contains(&along)
}

fn basalt() -> BlockSpec {
    BlockSpec::new("minecraft:basalt").axis(Axis::Y)
}

pub fn red_scales(layers: i32) -> BlockSpec {
    BlockSpec::new("dndclasses:red_scale_pile").int("layers", layers.clamp(1, 8))
}

impl CalderaPiece {
    pub fn new(layout: Layout) -> Self {
        let mut piece = Self {
            layout,
            pools: Vec::new(),
            spires: Vec::new(),
            posts: Vec::new(),
        };
        piece.plan();
        piece
    }

    /// Places the pools, spires and guard posts from the layout's seed: the same every time.
    fn plan(&mut self) {
        let mut random = JavaRandom::new(self.layout.seed ^ 0xCA1_DE7A);
        let mut tries = 0;
        while tries < 200 && self.pools.len() < 3 {
            tries += 1;
            let radius = 2 + random.next_int_bound(3);
            let along = -4 + random.next_int_bound(25);
            let side = -20 + random.next_int_bound(41);
            let d = f64::from(along * along + side * side).sqrt();
            if d < 8.0
                || d + f64::from(radius) + 2.0 > f64::from(FLOOR_RADIUS - 1)
                || in_mouth_lane(along, side, radius + 4)
            {
                continue;
            }
            let clear = self
                .pools
                .iter()
                .all(|o| dist(along, side, o.along, o.side) >= f64::from(radius + o.radius + 4));
            if clear {
                self.pools.push(Pool {
                    along,
                    side,
                    radius,
                });
            }
        }
        let spire_count = 4 + random.next_int_bound(3) as usize;
        let mut tries = 0;
        while tries < 300 && self.spires.len() < spire_count {
            tries += 1;
            let along = -23 + random.next_int_bound(47);
            let side = -23 + random.next_int_bound(47);
            let height = 6 + random.next_int_bound(7);
            let d = dist(along, side, 0, 0);
            if d < 8.0
                || d > f64::from(FLOOR_RADIUS - 3)
                || near_perch(along, side, 3)
                || in_mouth_lane(along, side, 5)
                || self.near_pool(along, side, 4)
            {
                continue;
            }
            let clear = self
                .spires
                .iter()
                .all(|o| dist(along, side, o.along, o.side) >= 6.0);
            if clear {
                self.spires.push(Spire {
                    along,
                    side,
                    height,
                });
            }
        }
        let mut tries = 0;
        while tries < 300 && self.posts.len() < CRATER_ROLES.len() {
            tries += 1;
            let along = -22 + random.next_int_bound(45);
            let side = -22 + random.next_int_bound(45);
            let d = dist(along, side, 0, 0);
            if d < 10.0
                || d > f64::from(FLOOR_RADIUS - 4)
                || near_perch(along, side, 2)
                || self.near_pool(along, side, 3)
                || self.near_spire(along, side, 3)
            {
                continue;
            }
            self.posts.push(Post {
                along,
                side,
                role: CRATER_ROLES[self.posts.len()],
            });
        }
    }

    fn near_pool(&self, along: i32, side: i32, margin: i32) -> bool {
        self.pools
            .iter()
            .any(|p| dist(along, side, p.along, p.side) <= f64::from(p.radius + margin))
    }

    fn near_spire(&self, along: i32, side: i32, margin: i32) -> bool {
        self.spires
            .iter()
            .any(|s| dist(along, side, s.along, s.side) <= f64::from(1 + margin))
    }

    /// The stair of the mouth: level with the crater floor to the rim, then down a block a block.
    pub fn mouth_path(&self, along: i32) -> i32 {
        if along <= RIM_RADIUS {
            self.layout.floor_y()
        } else {
            self.layout.floor_y() - (along - RIM_RADIUS)
        }
    }

    /// The cone's surface at distance `d` from the middle, or `None` beyond its foot.
    fn cone_top(&self, d: f64, x: i32, z: i32) -> Option<i32> {
        let l = &self.layout;
        let floor = f64::from(l.floor_y());
        let rim = f64::from(l.rim_y());
        if d <= f64::from(FLOOR_RADIUS) {
            return Some(l.floor_y());
        }
        let rough = f64::from(l.smooth(x, z, 5, 1)) * 3.0 - 1.0;
        if d <= f64::from(RIM_RADIUS) {
            let t = (d - f64::from(FLOOR_RADIUS)) / f64::from(RIM_RADIUS - FLOOR_RADIUS);
            return Some(
                (floor + t * (rim - floor) + if t > 0.3 { rough } else { 0.0 }).round() as i32,
            );
        }
        let foot = f64::from(BASE_RADIUS) + f64::from(l.smooth(x, z, 7, 2)) * 4.0 - 2.0;
        if d > foot {
            return None;
        }
        // A volcano's profile: steep under the rim, spreading out at the foot.
        let t = (d - f64::from(RIM_RADIUS)) / (foot - f64::from(RIM_RADIUS));
        let base = f64::from(l.base);
        Some((base + (rim - base) * (1.0 - t).powf(1.4) + rough).round() as i32)
    }

    /// One column of the cone, crater or mouth.
    fn column(&self, c: &mut dyn Canvas, x: i32, z: i32) {
        let l = &self.layout;
        let along = l.along(x, z);
        let side = l.side(x, z);
        let d = f64::from(along * along + side * side).sqrt();
        let mut top = self.cone_top(d, x, z);
        let mouth = in_mouth(along, side);
        let scan_top = l.floor_y() + SCAN_UP;
        // Below this nothing the column does depends on what's there (the fill stops MAX_FILL down).
        let scan_bottom = (l.base - 3)
            .min(l.floor_y() - MOUTH_REACH)
            .saturating_sub(MAX_FILL + 1)
            .max(c.min_y());
        // Scan down once: the first thing in the column, and the solid ground under trees and water.
        let mut first_solid = None;
        let mut ground = scan_bottom;
        let mut y = scan_top;
        while y > scan_bottom {
            if let Some(p) = c.probe([x, y, z])
                && !p.air
            {
                if first_solid.is_none() {
                    first_solid = Some(y);
                }
                if is_terrain(&p) {
                    ground = y;
                    break;
                }
            }
            y -= 1;
        }
        if mouth {
            let path = self.mouth_path(along);
            top = match top {
                None if path <= ground => return,
                None => Some(path),
                Some(t) => Some(t.min(path)),
            };
        }
        let Some(top) = top else { return };
        let open = d <= f64::from(RIM_RADIUS) + 0.5 || mouth;
        // Clear above the surface: everything inside the rim and in the mouth, only plants and water on the slopes.
        if let Some(first) = first_solid {
            let mut y = first;
            while y > top {
                if let Some(p) = c.probe([x, y, z])
                    && !p.air
                {
                    if !open && is_terrain(&p) {
                        // A hill higher than the cone here: leave it be.
                        return;
                    }
                    c.set([x, y, z], AIR);
                }
                y -= 1;
            }
        }
        // Then the cone, down until it meets the hill (the top few blocks of a hill are dressed too).
        let mut y = top;
        let mut depth = 0;
        while depth < MAX_FILL && y > c.min_y() {
            if depth > 3 && y <= ground && c.probe([x, y, z]).is_some_and(|p| is_terrain(&p)) {
                break;
            }
            c.set([x, y, z], self.material(x, y, z, depth, d, along, mouth));
            y -= 1;
            depth += 1;
        }
        if d <= f64::from(FLOOR_RADIUS) - 0.5
            && top == l.floor_y()
            && let Some(dressing) = self.dressing(x, z, along, side)
        {
            c.set([x, top + 1, z], dressing);
        }
    }

    /// What the cone is made of at depth `depth` below its surface.
    fn material(
        &self,
        x: i32,
        y: i32,
        z: i32,
        depth: i32,
        d: f64,
        along: i32,
        mouth: bool,
    ) -> BlockSpec {
        let l = &self.layout;
        let h = l.hash(x, y, z, 11);
        if depth == 0 {
            if mouth && along >= RIM_RADIUS {
                // The mouth's stair: each step's top block a stair up towards the crater.
                return if self.mouth_path(along + 1) < self.mouth_path(along) {
                    stairs(
                        "minecraft:polished_blackstone_brick_stairs",
                        l.back(),
                        false,
                    )
                } else {
                    BlockSpec::new("minecraft:polished_blackstone_bricks")
                };
            }
            if d <= f64::from(FLOOR_RADIUS) + 0.5 && y == l.floor_y() {
                // The crater floor: basalt and smooth basalt, with patches of magma.
                if l.smooth(x, z, 3, 3) > 0.78 && h < 0.8 {
                    return BlockSpec::new("minecraft:magma_block");
                }
                return if h < 0.55 {
                    BlockSpec::new("minecraft:smooth_basalt")
                } else {
                    basalt()
                };
            }
            return if h < 0.4 {
                BlockSpec::new("minecraft:blackstone")
            } else if h < 0.75 {
                basalt()
            } else if h < 0.88 {
                BlockSpec::new("minecraft:tuff")
            } else {
                BlockSpec::new("minecraft:smooth_basalt")
            };
        }
        if h < 0.035 {
            return BlockSpec::new("minecraft:magma_block");
        }
        // Bands of rock that wander up and down the cone. (Java `/` truncates towards zero, as Rust's does.)
        let band = ((y + (l.smooth(x, z, 9, 4) * 6.0) as i32) / 3).rem_euclid(5);
        match band {
            0 | 3 => BlockSpec::new("minecraft:blackstone"),
            1 => basalt(),
            2 => BlockSpec::new("minecraft:tuff"),
            _ => BlockSpec::new(if h < 0.5 {
                "minecraft:smooth_basalt"
            } else {
                "minecraft:blackstone"
            }),
        }
    }

    /// What lies on the crater floor: shed scales and charred bones, here and there.
    fn dressing(&self, x: i32, z: i32, along: i32, side: i32) -> Option<BlockSpec> {
        if near_perch(along, side, 1)
            || self.near_pool(along, side, 2)
            || self.near_spire(along, side, 1)
        {
            return None;
        }
        let n = self.layout.hash(x, 0, z, 21);
        if n < 0.05 {
            return Some(red_scales(1 + (n * 60.0) as i32));
        }
        if n < 0.065 {
            return Some(BlockSpec::new("minecraft:bone_block").axis(if n < 0.057 {
                Axis::X
            } else {
                Axis::Z
            }));
        }
        None
    }

    /// A lava pool sunk two deep into the floor, ringed by a raised basalt kerb.
    fn pool(&self, c: &mut dyn Canvas, pool: Pool) {
        let l = &self.layout;
        let reach = pool.radius + 2;
        for da in -reach..=reach {
            for ds in -reach..=reach {
                let d = f64::from(da * da + ds * ds).sqrt();
                let floor = l.at(pool.along + da, pool.side + ds, l.floor_y());
                let at = |dy: i32| [floor[0], floor[1] + dy, floor[2]];
                if d <= f64::from(pool.radius) + 0.4 {
                    c.set(at(1), AIR);
                    c.set(at(0), BlockSpec::new("minecraft:lava"));
                    c.set(at(-1), BlockSpec::new("minecraft:lava"));
                    c.set(at(-2), BlockSpec::new("minecraft:basalt"));
                } else if d <= f64::from(pool.radius) + 1.6 {
                    c.set(at(0), BlockSpec::new("minecraft:smooth_basalt"));
                    c.set(at(-1), BlockSpec::new("minecraft:blackstone"));
                    c.set(at(1), BlockSpec::new("minecraft:polished_basalt"));
                }
            }
        }
    }

    /// An obsidian spire, 2x2, its last two blocks a single point.
    fn spire(&self, c: &mut dyn Canvas, spire: Spire) {
        let l = &self.layout;
        for y in 1..=spire.height {
            for i in 0..4 {
                if y > spire.height - 2 && i > 0 {
                    continue;
                }
                let at = l.at(
                    spire.along + (i & 1),
                    spire.side + (i >> 1),
                    l.floor_y() + y,
                );
                let n = l.hash(at[0], at[1], at[2], 31);
                c.set(
                    at,
                    BlockSpec::new(if n < 0.15 {
                        "minecraft:crying_obsidian"
                    } else {
                        "minecraft:obsidian"
                    }),
                );
            }
        }
    }

    /// The Perch: a plinth of blackstone brick, a basalt pillar on it and the 9x9 plateau where the dragon rests.
    fn perch(&self, c: &mut dyn Canvas) {
        let l = &self.layout;
        let half = PERCH_HALF;
        for a in -PLINTH_HALF..=PLINTH_HALF {
            for b in -PLINTH_HALF..=PLINTH_HALF {
                let pillar = a.abs() <= half && b.abs() <= half;
                let top = if pillar { PERCH_HEIGHT } else { PLINTH_HEIGHT };
                for h in 1..=top {
                    let at = l.stair(a, b, h);
                    let n = l.hash(at[0], at[1], at[2], 41);
                    let state = if h <= PLINTH_HEIGHT {
                        if h == PLINTH_HEIGHT && !pillar {
                            BlockSpec::new("minecraft:polished_blackstone")
                        } else if n < 0.2 {
                            BlockSpec::new("minecraft:cracked_polished_blackstone_bricks")
                        } else {
                            BlockSpec::new("minecraft:polished_blackstone_bricks")
                        }
                    } else if h == top {
                        let edge = a.abs() == half || b.abs() == half;
                        BlockSpec::new(if edge {
                            "minecraft:smooth_basalt"
                        } else {
                            "minecraft:polished_blackstone"
                        })
                    } else if n < 0.06 {
                        BlockSpec::new("minecraft:magma_block")
                    } else if n < 0.4 {
                        BlockSpec::new("minecraft:polished_basalt").axis(Axis::Y)
                    } else {
                        basalt()
                    };
                    c.set(at, state);
                }
                // Shed scales round the plateau's edge, clear of the middle where the dragon lies.
                if pillar && (a.abs() == half || b.abs() == half) {
                    let above = l.stair(a, b, PERCH_HEIGHT + 1);
                    let n = l.hash(above[0], above[1], above[2], 43);
                    c.set(
                        above,
                        if n < 0.3 {
                            red_scales(1 + (n * 10.0) as i32)
                        } else {
                            AIR
                        },
                    );
                } else if !pillar {
                    c.set(l.stair(a, b, PLINTH_HEIGHT + 1), AIR);
                }
            }
        }
    }
}

/// The marker the Ancient dragon rises from (Java `StructureBosses.placeAncient`): always a marker, raised on the
/// server thread once its chunk loads unless the lair is slain.
// TODO(merge): entities/campaign — the pending-boss marker runtime (StructureBosses) raises the dragon.
fn ancient_marker(c: &mut dyn Canvas, perch: Pos, yaw: f32, color: &str, lair: Pos) {
    if !c.contains(perch) {
        return;
    }
    let mut nbt = place::mob_nbt("minecraft:marker", perch, yaw, false);
    if let crate::world::layout::canvas::Nbt::Compound(entries) = &mut nbt {
        entries.retain(|(k, _)| k != "horizon:finalize");
    }
    place::tag(&mut nbt, "dndclasses.pending_boss");
    place::tag(
        &mut nbt,
        &format!("dndclasses.pending_boss.ancient.{color}"),
    );
    place::tag(
        &mut nbt,
        &format!("dndclasses.lair={},{},{}", lair[0], lair[1], lair[2]),
    );
    c.entity(nbt);
}

impl Piece for CalderaPiece {
    fn kind(&self) -> &'static str {
        "caldera"
    }

    fn bbox(&self) -> BBox {
        let l = &self.layout;
        let [cx, _, cz] = l.center;
        let r = MOUTH_REACH;
        BBox::new(
            [cx - r, l.base - 20, cz - r],
            [
                cx + r,
                (l.rim_y() + 4).max(l.floor_y() + PERCH_HEIGHT + 12),
                cz + r,
            ],
        )
    }

    fn save(&self, out: &mut PieceData) {
        self.layout.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let l = self.layout;
        let bbox = self.bbox();
        let chunk = c.chunk_box();
        for x in bbox.min[0].max(chunk.min[0])..=bbox.max[0].min(chunk.max[0]) {
            for z in bbox.min[2].max(chunk.min[2])..=bbox.max[2].min(chunk.max[2]) {
                self.column(c, x, z);
            }
        }
        for &pool in &self.pools {
            self.pool(c, pool);
        }
        for &spire in &self.spires {
            self.spire(c, spire);
        }
        self.perch(c);
        for post in &self.posts {
            let at = l.at(post.along, post.side, l.floor_y() + 1);
            guard_post(c, at, post.role, l.lair_centre());
        }
        ancient_marker(c, l.perch_top(), l.front.yaw(), l.color, l.lair_centre());
    }
}
