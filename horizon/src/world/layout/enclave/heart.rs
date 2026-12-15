//! The Heart Tree (Java `HeartTreePiece`) and the Speaker's Hall up in it (Java `SpeakersHallPiece`).

use super::base::{Eb, HEART_LOOT, is_dirt};
use super::planner::DECK;
use crate::world::layout::block::{AIR, BlockSpec, lantern, leaves};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{
    HEARTWOOD_PLANKS, HEARTWOOD_WOOD, LIVING_WOOD, MOONSTONE_BRICKS, POLISHED_MOONSTONE,
    STRIPPED_HEARTWOOD_LOG,
};
use crate::world::layout::{Piece, PieceData};

pub const HEIGHT: i32 = 34;
pub const HALL: i32 = 22;
/// Half the trunk's width (5x5).
pub const TRUNK: i32 = 2;
/// The bridge deck round the trunk: Chebyshev distance DECK_IN to DECK_OUT from the middle.
pub const DECK_IN: i32 = 4;
pub const DECK_OUT: i32 = 6;
pub const CANOPY_RADIUS: i32 = 9;
const CANOPY_Y: i32 = 31;
const CANOPY_HALF_HEIGHT: i32 = 5;
/// Box half-size: the canopy plus a little.
pub const REACH: i32 = CANOPY_RADIUS + 1;
/// The ground the trunk, roots and stair take up, which the ground pieces keep off.
pub const FOOTPRINT: i32 = DECK_OUT + 1;
/// The shaft kept clear of the forest's trees round the stair.
const STAIR_SHAFT: i32 = DECK_OUT;
const STAIR_SHAFT_TOP: i32 = HALL + 3;

const WOOD: &str = HEARTWOOD_WOOD.base;
const STRIPPED: &str = STRIPPED_HEARTWOOD_LOG.base;

/// The cells of the square ring at Chebyshev distance `r`, walking clockwise from (r, -r).
pub fn ring(r: i32) -> Vec<[i32; 2]> {
    let mut cells = Vec::with_capacity((8 * r) as usize);
    for z in -r..r {
        cells.push([r, z]);
    }
    for x in ((-r + 1)..=r).rev() {
        cells.push([x, r]);
    }
    for z in ((-r + 1)..=r).rev() {
        cells.push([-r, z]);
    }
    for x in -r..r {
        cells.push([x, -r]);
    }
    cells
}

fn stair_ring() -> Vec<[i32; 2]> {
    ring(TRUNK + 1)
}

/// Which way the stair climbs out of ring cell `i` (towards cell i + 1).
fn climb(ring: &[[i32; 2]], i: usize) -> Dir {
    let a = ring[i % ring.len()];
    let b = ring[(i + 1) % ring.len()];
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    if dx > 0 {
        Dir::East
    } else if dx < 0 {
        Dir::West
    } else if dz > 0 {
        Dir::South
    } else {
        Dir::North
    }
}

/// Which way the step in ring cell `i` faces: the way you come in going up.
fn facing(ring: &[[i32; 2]], i: usize) -> Dir {
    if i == 0 {
        climb(ring, 0)
    } else {
        climb(ring, i - 1)
    }
}

/// Local y of the stair block in ring cell `i`, or -1 where the stair doesn't pass.
pub fn stair_y(i: i32) -> i32 {
    if i < HALL { i + 1 } else { -1 }
}

pub fn ring_index(x: i32, z: i32) -> i32 {
    stair_ring()
        .iter()
        .position(|c| c[0] == x && c[1] == z)
        .map_or(-1, |i| i as i32)
}

/// Whether local x/z is on the bridge deck round the trunk.
pub fn is_deck(x: i32, z: i32) -> bool {
    let c = x.abs().max(z.abs());
    (DECK_IN..=DECK_OUT).contains(&c)
        && f64::from(x * x + z * z) <= (f64::from(DECK_OUT) + 1.6).powi(2)
}

fn in_trunk(x: i32, y: i32, z: i32) -> bool {
    if x.abs() > TRUNK || z.abs() > TRUNK || !(0..HEIGHT).contains(&y) {
        return false;
    }
    // Rounded corners above the flared base.
    y < 3 || x.abs() != TRUNK || z.abs() != TRUNK
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeartTree {
    pub origin: Pos,
    pub seed: i64,
}

impl HeartTree {
    pub const KIND: &'static str = "elven_heart_tree";

    pub fn bounds(o: Pos) -> BBox {
        BBox::new(
            [o[0] - REACH, o[1] - 4, o[2] - REACH],
            [
                o[0] + REACH,
                o[1] + CANOPY_Y + CANOPY_HALF_HEIGHT + 2,
                o[2] + REACH,
            ],
        )
    }

    fn trunk(&self, b: &mut Eb) {
        for y in 0..HEIGHT {
            for x in -TRUNK..=TRUNK {
                for z in -TRUNK..=TRUNK {
                    if !in_trunk(x, y, z) {
                        continue;
                    }
                    let face = x.abs() == TRUNK || z.abs() == TRUNK;
                    // Pale stripped inlays climbing the middle of each face.
                    let inlay = face && (x == 0 || z == 0) && (3..=4).contains(&(y % 6));
                    b.id(x, y, z, if inlay || !face { STRIPPED } else { WOOD });
                }
            }
        }
        for x in -TRUNK..=TRUNK {
            for z in -TRUNK..=TRUNK {
                b.anchor(x, 0, z, BlockSpec::new("minecraft:rooted_dirt"));
            }
        }
    }

    /// Roots flaring out 3 blocks from each face and corner, sinking into the ground.
    fn roots(&self, b: &mut Eb) {
        let dirs = [
            [1, 0],
            [-1, 0],
            [0, 1],
            [0, -1],
            [1, 1],
            [1, -1],
            [-1, 1],
            [-1, -1],
        ];
        for d in dirs {
            let diagonal = d[0] != 0 && d[1] != 0;
            for step in (if diagonal { 2 } else { 1 })..=3 {
                let reach = if diagonal {
                    TRUNK + step - 1
                } else {
                    TRUNK + step
                };
                let (x, z) = (d[0] * reach, d[1] * reach);
                let height = 3 - step;
                for y in 0..=height {
                    // Keep out of the stair's way where it's still low.
                    let i = ring_index(x, z);
                    if i >= 0 && stair_y(i) >= 0 && stair_y(i) <= y + 2 {
                        continue;
                    }
                    b.id(x, y, z, WOOD);
                }
                b.anchor(x, 0, z, BlockSpec::new("minecraft:rooted_dirt"));
            }
        }
    }

    /// The spiral stair: Heartwood stairs on the ring round the trunk, a fence rail on the outside.
    fn stair(&self, b: &mut Eb) {
        let ring = stair_ring();
        for i in 0..ring.len() {
            let y = stair_y(i as i32);
            if y < 0 {
                continue;
            }
            let [x, z] = ring[i];
            b.air(x, y + 1, z, x, y + 3, z);
            b.set(x, y, z, HEARTWOOD_PLANKS.stairs(facing(&ring, i), false));
            // Hold each step up with an upside-down stair under it (the first steps sit on the ground).
            if y > 1 {
                b.set(
                    x,
                    y - 1,
                    z,
                    HEARTWOOD_PLANKS.stairs(facing(&ring, i).opposite(), true),
                );
            } else {
                b.anchor(x, y, z, BlockSpec::new("minecraft:dirt"));
            }
            // Rail on the outside, except where the stair passes the bridge deck.
            if !(DECK - 1..=DECK + 3).contains(&y) {
                let ox = if x.abs() == TRUNK + 1 { x.signum() } else { 0 };
                let oz = if z.abs() == TRUNK + 1 { z.signum() } else { 0 };
                rail_post(b, x + ox, y, z + oz);
                if ox != 0 && oz != 0 {
                    rail_post(b, x + ox, y, z);
                    rail_post(b, x, y, z + oz);
                }
                // Now and then a lantern on the rail.
                if i % 6 == 3 {
                    b.set(x + ox, y + 2, z + oz, lantern(false));
                }
            }
        }
    }

    /// The bridge deck round the trunk, Heartwood planks edged with Polished Moonstone and railed.
    fn deck(&self, b: &mut Eb) {
        let y = DECK;
        for x in -DECK_OUT..=DECK_OUT {
            for z in -DECK_OUT..=DECK_OUT {
                if !is_deck(x, z) {
                    continue;
                }
                b.set(x, y, z, HEARTWOOD_PLANKS.base());
                b.air(x, y + 1, z, x, y + 3, z);
                // Beams underneath along the axes and diagonals.
                if x == 0 || z == 0 || x.abs() == z.abs() {
                    b.id(x, y - 1, z, STRIPPED);
                }
                let edge = [Dir::North, Dir::East, Dir::South, Dir::West]
                    .iter()
                    .any(|d| {
                        let (nx, nz) = (x + d.dx(), z + d.dz());
                        !is_deck(nx, nz) && nx.abs().max(nz.abs()) > DECK_IN
                    });
                if edge {
                    b.set(x, y, z, POLISHED_MOONSTONE.base());
                    b.set(x, y + 1, z, HEARTWOOD_PLANKS.fence());
                }
            }
        }
        // Lanterns on the corners of the rail.
        for c in [[1, 1], [1, -1], [-1, 1], [-1, -1]] {
            b.set(
                c[0] * (DECK_OUT - 1),
                y + 1,
                c[1] * (DECK_OUT - 1),
                lantern(false),
            );
        }
        // Struts from the trunk to under the deck's corners.
        for c in [[1, 1], [1, -1], [-1, 1], [-1, -1]] {
            for s in 1..3 {
                b.id(
                    c[0] * (TRUNK + 1 + s),
                    y - 3 + s,
                    c[1] * (TRUNK + 1 + s),
                    STRIPPED,
                );
            }
        }
    }

    /// Eight boughs reaching out from the top of the trunk into the canopy.
    fn branches(&self, b: &mut Eb) {
        for k in 0..8 {
            let angle = f64::from(k) * std::f64::consts::PI / 4.0 + 0.3;
            let start = 25 + (k % 3);
            for s in 2..=7 {
                let x = (angle.cos() * f64::from(s)).round() as i32;
                let z = (angle.sin() * f64::from(s)).round() as i32;
                b.id(x, start + s / 2, z, WOOD);
            }
        }
    }

    fn canopy(&self, b: &mut Eb) {
        let r = CANOPY_RADIUS;
        for x in -r..=r {
            for z in -r..=r {
                let mut lowest = i32::MAX;
                for y in CANOPY_Y - CANOPY_HALF_HEIGHT..=CANOPY_Y + CANOPY_HALF_HEIGHT {
                    let dy = f64::from(y - CANOPY_Y) / f64::from(CANOPY_HALF_HEIGHT);
                    let d = f64::from(x * x + z * z) / f64::from(r * r) + dy * dy;
                    let n = b.noise(x, y, z);
                    if d > 1.0 - 0.25 * f64::from(n) || in_trunk(x, y, z) || b.name(x, y, z) == WOOD
                    {
                        continue;
                    }
                    b.set(x, y, z, leaves("dndclasses:silverleaf"));
                    lowest = lowest.min(y);
                }
                // Nothing hangs over the hall and its stair.
                if lowest == i32::MAX || x.abs().max(z.abs()) <= SpeakersHall::RADIUS + 2 {
                    continue;
                }
                // Under the canopy: glow berries and the odd lantern.
                let hang = b.noise(x, -7, z);
                if hang < 0.12 {
                    let length = 1 + (b.noise(x, -8, z) * 4.0) as i32;
                    for s in 1..=length {
                        let name = if s == length {
                            "minecraft:cave_vines"
                        } else {
                            "minecraft:cave_vines_plant"
                        };
                        let berries = b.noise(x, -9 - s, z) < 0.6;
                        b.set(
                            x,
                            lowest - s,
                            z,
                            BlockSpec::new(name).flag("berries", berries),
                        );
                    }
                } else if hang > 0.95 {
                    b.id(x, lowest - 1, z, "minecraft:iron_chain");
                    b.set(x, lowest - 2, z, lantern(true));
                }
            }
        }
    }

    /// Glimmercaps round the roots, on about a fifth of the forest floor 4-7 blocks out.
    fn glimmercaps(&self, b: &mut Eb) {
        for x in -FOOTPRINT..=FOOTPRINT {
            for z in -FOOTPRINT..=FOOTPRINT {
                let c = x.abs().max(z.abs());
                if c < TRUNK + 2 || b.noise(x, -11, z) > 0.2 {
                    continue;
                }
                for y in 1..=4 {
                    if b.name(x, y, z) == AIR.name && is_dirt(&b.name(x, y - 1, z)) {
                        b.id(x, y, z, "dndclasses:glimmercap");
                        break;
                    }
                }
            }
        }
    }
}

/// A rail post: a Heartwood fence on a stripped Heartwood stringer level with the step.
fn rail_post(b: &mut Eb, x: i32, y: i32, z: i32) {
    b.id(x, y, z, STRIPPED);
    b.set(x, y + 1, z, HEARTWOOD_PLANKS.fence());
    if y <= 1 {
        b.anchor(x, y, z, BlockSpec::new("minecraft:dirt"));
    }
}

impl Piece for HeartTree {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        Self::bounds(self.origin)
    }
    fn save(&self, out: &mut PieceData) {
        out.pos("O", self.origin).long("Seed", self.seed);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = Eb::new(c, self.origin, self.seed);
        // The forest's own trees are left to mingle with ours, except round the stair, which they'd bury.
        // TODO(horizon-api): EnclaveRegrowth cleared forest regrown into the stair shaft and deck headroom on chunk
        // load (ServerChunkEvents.CHUNK_LOAD + the chunk's structure starts); no hook gives those yet.
        b.clear_forest(
            -STAIR_SHAFT,
            1,
            -STAIR_SHAFT,
            STAIR_SHAFT,
            STAIR_SHAFT_TOP,
            STAIR_SHAFT,
        );
        self.trunk(&mut b);
        self.roots(&mut b);
        self.stair(&mut b);
        self.deck(&mut b);
        self.branches(&mut b);
        self.canopy(&mut b);
        self.glimmercaps(&mut b);
        // A warden and a wood elf at the foot of the tree.
        b.elf(5, 1, 0, "dndclasses:elf_warden");
        b.elf(-5, 1, 2, "dndclasses:wood_elf");
    }
}

/// The Speaker's Hall: a round platform 11 across at [`HALL`] on the Heart Tree. Its box is the elves' hearth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakersHall {
    pub origin: Pos,
    pub seed: i64,
}

impl SpeakersHall {
    pub const KIND: &'static str = "elven_speakers_hall";
    pub const RADIUS: i32 = 5;
    const Y: i32 = HALL;

    fn is_floor(x: i32, z: i32) -> bool {
        let c = x.abs().max(z.abs());
        c > TRUNK && f64::from(x * x + z * z) <= (f64::from(Self::RADIUS) + 0.9).powi(2)
    }

    /// Where the stair comes up through the floor (left open for headroom over the top steps).
    fn is_stairwell(x: i32, z: i32) -> bool {
        let i = ring_index(x, z);
        let y = if i >= 0 { stair_y(i) } else { -1 };
        y >= Self::Y - 4
    }
}

impl Piece for SpeakersHall {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        let o = self.origin;
        let r = Self::RADIUS + 1;
        BBox::new(
            [o[0] - r, o[1] + Self::Y, o[2] - r],
            [o[0] + r, o[1] + Self::Y + 3, o[2] + r],
        )
    }
    fn save(&self, out: &mut PieceData) {
        out.pos("O", self.origin).long("Seed", self.seed);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = Eb::new(c, self.origin, self.seed);
        let y0 = Self::Y;
        let r = Self::RADIUS;
        for x in -r - 1..=r + 1 {
            for z in -r - 1..=r + 1 {
                if !Self::is_floor(x, z) || Self::is_stairwell(x, z) {
                    continue;
                }
                // A ring of moonstone inlaid in the floor, round the trunk.
                let inlay = (f64::from(x * x + z * z).sqrt() - 4.0).abs() < 0.5;
                b.set(
                    x,
                    y0,
                    z,
                    if inlay {
                        MOONSTONE_BRICKS.base()
                    } else {
                        HEARTWOOD_PLANKS.base()
                    },
                );
                b.air(x, y0 + 1, z, x, y0 + 3, z);
                b.id(x, y0 - 1, z, STRIPPED);
                let edge = [Dir::North, Dir::East, Dir::South, Dir::West]
                    .iter()
                    .any(|d| {
                        let (nx, nz) = (x + d.dx(), z + d.dz());
                        !Self::is_floor(nx, nz) && nx.abs().max(nz.abs()) > TRUNK
                    });
                if edge {
                    b.id(x, y0 + 1, z, "dndclasses:starglass_pane");
                } else if b.noise(x, y0, z) < 0.45 {
                    b.id(x, y0 + 1, z, "minecraft:moss_carpet");
                }
            }
        }
        // The trunk round the hall is grown over with living wood (its rounded corners stay out).
        for y in y0 + 1..=y0 + 3 {
            for s in -TRUNK + 1..TRUNK {
                b.set(s, y, -TRUNK, LIVING_WOOD.base());
                b.set(s, y, TRUNK, LIVING_WOOD.base());
                b.set(-TRUNK, y, s, LIVING_WOOD.base());
                b.set(TRUNK, y, s, LIVING_WOOD.base());
            }
        }
        // Twelve bookshelves set into the trunk's faces.
        for s in -1..=1 {
            b.id(s, y0 + 1, -TRUNK, "minecraft:bookshelf");
            b.id(s, y0 + 1, TRUNK, "minecraft:bookshelf");
            b.id(-TRUNK, y0 + 1, s, "minecraft:bookshelf");
            b.id(TRUNK, y0 + 1, s, "minecraft:bookshelf");
        }
        // Two blocks out from the south shelves, with air between, so they power it.
        b.set(0, y0 + 1, 3, AIR);
        b.set(-1, y0 + 1, 3, AIR);
        b.set(1, y0 + 1, 3, AIR);
        b.id(0, y0 + 1, 4, "minecraft:enchanting_table");
        b.set(
            0,
            y0 + 1,
            -4,
            BlockSpec::new("minecraft:lectern").facing(Dir::North),
        );
        b.set(
            4,
            y0 + 1,
            0,
            BlockSpec::new("minecraft:loom").facing(Dir::West),
        );
        b.b.container(
            -4,
            y0 + 1,
            0,
            BlockSpec::new("minecraft:chest").facing(Dir::East),
            HEART_LOOT,
        );
        b.id(-4, y0 + 1, 1, "minecraft:potted_flowering_azalea_bush");
        b.id(-4, y0 + 1, -1, "minecraft:potted_lily_of_the_valley");
        for c in [[1, 1], [1, -1], [-1, 1], [-1, -1]] {
            b.set(c[0] * 4, y0 + 1, c[1] * 4, lantern(false));
        }
        // A Wanted Poster pinned to the trunk over the lectern.
        b.set(
            0,
            y0 + 2,
            -TRUNK - 1,
            BlockSpec::new("dndclasses:wanted_poster")
                .facing(Dir::North)
                .int("sketch", 3),
        );
        b.elf(3, y0 + 1, 3, "dndclasses:elf_speaker");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_walks_clockwise() {
        let r = ring(3);
        assert_eq!(r.len(), 24);
        assert_eq!(r[0], [3, -3]);
        assert_eq!(r[6], [3, 3]);
        assert_eq!(climb(&r, 0), Dir::South);
        assert_eq!(ring_index(3, -3), 0);
    }
}
