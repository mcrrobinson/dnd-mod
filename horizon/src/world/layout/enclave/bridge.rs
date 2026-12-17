//! A rope bridge between two platforms (Java `BridgePiece`): a one-wide deck of Woven Rope Planks with fence
//! handrails on stripped Heartwood stringers, sagging one block in the middle in half-block steps. The walkway
//! runs along a 4-connected line of world x/z cells at the deck's height; the platform rails are cut where it lands.
//! In a desolate enclave a bridge may have fallen ([`Bridge::fall`]).

use super::base::Eb;
use crate::world::layout::block::{BlockSpec, lantern, pillar};
use crate::world::layout::canvas::{BBox, Canvas, Probe};
use crate::world::layout::desolation;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::STRIPPED_HEARTWOOD_LOG;
use crate::world::layout::{Piece, PieceData};
use std::collections::{HashMap, HashSet};

const STRINGER: &str = STRIPPED_HEARTWOOD_LOG.base;
const PLANK: &str = "dndclasses:woven_rope_plank";
const HANGING_PLANK: &str = "dndclasses:hanging_rope_plank";
const FENCE: &str = "minecraft:birch_fence";
const CHAIN: &str = "minecraft:iron_chain";
const SIDES: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bridge {
    /// World x, z of each walkway cell, in order.
    pub cells: Vec<i32>,
    /// World x, z of the platform cells the bridge lands on, whose rail is cut away.
    pub landings: Vec<i32>,
    pub deck: i32,
    pub seed: i64,
}

#[derive(Clone, Copy, Debug)]
struct Rail {
    y: i32,
    index: usize,
    axis: Axis,
}

/// How many half-blocks cell `i` of `count` sags below the deck (0-2).
pub fn sag(i: usize, count: usize) -> i32 {
    let most = if count >= 6 {
        2.0
    } else if count >= 3 {
        1.0
    } else {
        0.0
    };
    (most * (std::f64::consts::PI * (i as f64 + 0.5) / count as f64).sin()).round() as i32
}

/// An insertion-ordered map of rail cells (Java `LinkedHashMap`).
#[derive(Default)]
struct Rails {
    order: Vec<(i32, i32)>,
    map: HashMap<(i32, i32), Rail>,
}

impl Rails {
    fn get(&self, k: (i32, i32)) -> Option<Rail> {
        self.map.get(&k).copied()
    }
    fn put(&mut self, k: (i32, i32), r: Rail) {
        if self.map.insert(k, r).is_none() {
            self.order.push(k);
        }
    }
    fn iter(&self) -> impl Iterator<Item = ((i32, i32), Rail)> + '_ {
        self.order.iter().map(|k| (*k, self.map[k]))
    }
}

impl Bridge {
    pub const KIND: &'static str = "elven_bridge";

    pub fn bounds(cells: &[i32], landings: &[i32], deck: i32) -> BBox {
        let (mut min_x, mut min_z, mut max_x, mut max_z) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for list in [cells, landings] {
            for c in list.chunks(2) {
                min_x = min_x.min(c[0]);
                max_x = max_x.max(c[0]);
                min_z = min_z.min(c[1]);
                max_z = max_z.max(c[1]);
            }
        }
        BBox::new(
            [min_x - 1, deck - 2, min_z - 1],
            [max_x + 1, deck + 4, max_z + 1],
        )
    }

    fn count(&self) -> usize {
        self.cells.len() / 2
    }

    /// The deck plank for cell `i`, in the top or bottom half, lying along the walkway.
    fn plank(&self, i: usize, top: bool) -> BlockSpec {
        BlockSpec::new(PLANK)
            .with("half", if top { "top" } else { "bottom" })
            .axis(self.axis(i))
    }

    /// The way the walkway runs at cell `i`: towards the next cell (the last cell, from the one before).
    fn axis(&self, i: usize) -> Axis {
        let count = self.count();
        let j = if i + 1 < count {
            Some(i + 1)
        } else {
            i.checked_sub(1)
        };
        let along_x = j.is_some_and(|j| self.cells[2 * j] != self.cells[2 * i]);
        if along_x { Axis::X } else { Axis::Z }
    }
}

fn fence(fences: &HashSet<[i32; 3]>, x: i32, y: i32, z: i32) -> BlockSpec {
    BlockSpec::new(FENCE)
        .flag("north", fences.contains(&[x, y, z - 1]))
        .flag("south", fences.contains(&[x, y, z + 1]))
        .flag("west", fences.contains(&[x - 1, y, z]))
        .flag("east", fences.contains(&[x + 1, y, z]))
}

impl Piece for Bridge {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        Self::bounds(&self.cells, &self.landings, self.deck)
    }
    fn save(&self, out: &mut PieceData) {
        out.int("Deck", self.deck).long("Seed", self.seed);
        out.str("Cells", &join(&self.cells))
            .str("Landings", &join(&self.landings));
    }
    fn build(&self, c: &mut dyn Canvas) {
        // Cells are world x/z: the origin is (0, deck, 0).
        let mut b = Eb::new(c, [0, self.deck, 0], self.seed);
        let count = self.count();
        let walkway: HashSet<(i32, i32)> = self.cells.chunks(2).map(|c| (c[0], c[1])).collect();
        let mut landing = HashSet::new();
        for l in self.landings.chunks(2) {
            landing.insert((l[0], l[1]));
            // Cut the platform's rail.
            b.air(l[0], 1, l[1], l[0], 3, l[1]);
        }
        // The deck, and the rail cells either side of it: each at the height of the highest deck cell beside it.
        let mut rails = Rails::default();
        for i in 0..count {
            let (x, z) = (self.cells[2 * i], self.cells[2 * i + 1]);
            let sag = sag(i, count);
            let slab_y = if sag == 2 { -1 } else { 0 };
            let rail_y = if sag == 2 { 0 } else { 1 };
            b.air(x, slab_y + 1, z, x, slab_y + 3, z);
            b.set(x, slab_y, z, self.plank(i, sag != 1));
            for d in SIDES {
                let key = (x + d.dx(), z + d.dz());
                if walkway.contains(&key) || landing.contains(&key) {
                    continue;
                }
                if rails.get(key).is_none_or(|r| r.y < rail_y) {
                    rails.put(
                        key,
                        Rail {
                            y: rail_y,
                            index: i,
                            axis: self.axis(i),
                        },
                    );
                }
            }
        }
        // Where the walkway steps sideways, fill the outside corner so the rail turns with it.
        let mut corners: Vec<((i32, i32), Rail)> = Vec::new();
        for ((x, z), rail) in rails.iter() {
            for dx in [-1, 1] {
                for dz in [-1, 1] {
                    let Some(other) = rails.get((x + dx, z + dz)) else {
                        continue;
                    };
                    let (a, c) = ((x + dx, z), (x, z + dz));
                    let free = if walkway.contains(&a) {
                        Some(c)
                    } else if walkway.contains(&c) {
                        Some(a)
                    } else {
                        None
                    };
                    if let Some(free) = free
                        && !walkway.contains(&free)
                        && !landing.contains(&free)
                        && rails.get(free).is_none()
                    {
                        let new = Rail {
                            y: rail.y.max(other.y),
                            index: rail.index,
                            axis: Axis::Y,
                        };
                        match corners.iter_mut().find(|(k, _)| *k == free) {
                            Some((_, old)) => {
                                if new.y > old.y {
                                    *old = new;
                                }
                            }
                            None => corners.push((free, new)),
                        }
                    }
                }
            }
        }
        for (k, r) in corners {
            rails.put(k, r);
        }
        // Every fence post: one on each rail cell, and a second on the lower one where the rail drops a level.
        let mut fences = HashSet::new();
        for ((x, z), rail) in rails.iter() {
            fences.insert([x, rail.y, z]);
            for d in SIDES {
                if let Some(next) = rails.get((x + d.dx(), z + d.dz()))
                    && next.y > rail.y
                {
                    fences.insert([x, next.y, z]);
                }
            }
        }
        for ((x, z), rail) in rails.iter() {
            let top = if fences.contains(&[x, rail.y + 1, z]) {
                rail.y + 1
            } else {
                rail.y
            };
            b.set(x, rail.y - 1, z, pillar(STRINGER, rail.axis));
            b.air(x, rail.y, z, x, top + 2, z);
            for y in rail.y..=top {
                b.set(x, y, z, fence(&fences, x, y, z));
            }
            // Lamps every few cells, and chains hanging under the stringer like ropes.
            if rail.index % 6 == 3 {
                b.set(x, top + 1, z, lantern(false));
            } else if rail.index % 3 == 1 {
                b.id(x, rail.y - 2, z, CHAIN);
            }
        }
        if let Some(level) = desolation::level()
            && self.roll(0, 0, 0, 40) < level.params().bridges_fallen
        {
            self.fall(&mut b, &walkway, &landing, &rails);
        }
    }
}

/// Air or a plant, not liquid: something can hang through it. Outside this chunk it can't.
fn open(p: &Option<Probe>) -> bool {
    p.as_ref()
        .is_some_and(|p| (p.air || p.replaceable) && !p.fluid)
}

/// The ground, leaves, a roof: anything but air, plants and liquid, that a fallen plank can lie on.
fn surface(p: &Option<Probe>) -> bool {
    p.as_ref()
        .is_some_and(|p| !(p.air || p.replaceable) && !p.fluid)
}

fn is_water(p: &Option<Probe>) -> bool {
    p.as_ref().is_some_and(|p| p.name == "minecraft:water")
}

fn chain(axis: Axis) -> BlockSpec {
    BlockSpec::new(CHAIN).axis(axis)
}

/// The height (at or below the deck) a plank lies at on the first thing under column x/z (floating on water).
fn surface_y(b: &mut Eb, x: i32, z: i32) -> Option<i32> {
    // From the deck's own height down, so a crown that reached right up under the bridge still catches it.
    for y in (-63..=0).rev() {
        let at = b.b.get(x, y, z);
        let below = b.b.get(x, y - 1, z);
        if !open(&at) || below.is_none() {
            return None;
        }
        // On water it floats.
        if surface(&below) || is_water(&below) {
            return Some(y);
        }
    }
    None
}

impl Bridge {
    fn roll(&self, x: i32, y: i32, z: i32, k: i32) -> f32 {
        desolation::roll(self.seed, x, y, z, k)
    }

    /// A desolate enclave's bridge that has fallen (Java `BridgePiece.fall`): it snapped somewhere along its span
    /// and each half swung down and hangs from its platform on edge (Hanging Rope Planks), with its two rails
    /// hanging beside it as chains from the end posts. A plank or two by the snap broke off; the rest of each half
    /// hangs as long as it was. Under the whole old span lies a trail of what fell, on the first thing below it:
    /// planks, and beside them lengths of rope, broken posts and the odd lamp. One bridge in 4 snapped at one end
    /// only and hangs whole from the other. Only the bridge's own blocks are taken out, never the tree or platform.
    ///
    /// Every column is decided from the piece's seed, its cells and the blocks in that column, so each chunk places
    /// its part of the same fall.
    fn fall(
        &self,
        b: &mut Eb,
        walkway: &HashSet<(i32, i32)>,
        landing: &HashSet<(i32, i32)>,
        rails: &Rails,
    ) {
        let count = self.count();
        for i in 0..count {
            self.clear_bridge(b, self.cells[2 * i], self.cells[2 * i + 1]);
        }
        // Every rail column, the corner posts where the walkway steps sideways included.
        for ((x, z), _) in rails.iter() {
            self.clear_bridge(b, x, z);
        }
        // Where it snapped: cells below `snap` hang from the first end, the rest from the last.
        let end = self.roll(3, 0, 0, 41);
        let snap = if end < 0.25 || count < 4 {
            if end < 0.125 { 0 } else { count }
        } else {
            let at = 0.2 + 0.6 * self.roll(1, 0, 0, 41);
            ((at * count as f32 + 0.5).floor() as usize).clamp(1, count - 1)
        };
        if b.b.in_chunk(self.cells[0], 0, self.cells[1]) {
            log::debug!(
                "[Desolation] bridge of {count} fell, snapped at {snap}: hangs from {:?} and {:?}",
                b.b.pos(self.cells[0], 0, self.cells[1]),
                b.b.pos(self.cells[2 * count - 2], 0, self.cells[2 * count - 1])
            );
        }
        // A plank or two by the snap broke off rather than hang.
        let mut first = snap as i32;
        let mut last = (count - snap) as i32;
        if snap > 0 && snap < count {
            first = 1.max(snap as i32 - 1 - (self.roll(4, 0, 0, 41) * 2.0) as i32);
            last = 1.max((count - snap) as i32 - 1 - (self.roll(5, 0, 0, 41) * 2.0) as i32);
        }
        self.hang(b, 0, 1, first, walkway, landing);
        self.hang(b, count - 1, -1, last, walkway, landing);
        // The rest lies under the old span on the first thing below it: a trail of planks, most lying where they
        // were, more where a hanging half reached the ground and lies on along it. How far a half reaches is taken
        // from each column's own drop, so no chunk needs another's blocks.
        for i in 0..count {
            let m = if i < snap { i } else { count - 1 - i } as i32;
            let hung = if i < snap { first } else { last };
            let (x, z) = (self.cells[2 * i], self.cells[2 * i + 1]);
            if m == 0 && hung > 0 || !b.b.in_chunk(x, 0, z) {
                continue;
            }
            let Some(y) = surface_y(b, x, z) else {
                continue;
            };
            let draped = 1 - y + m <= hung;
            if self.roll(x, y, z, 42) < if draped { 0.9 } else { 0.75 } {
                let plank = self.debris_plank(b, i, x, y, z);
                b.set(x, y, z, plank);
            }
            // A few bits were flung a little wider, onto the crowns or ground beside the old path.
            let axis = self.axis(i);
            for s in [-2, 2] {
                let wx = x + if axis == Axis::Z { s } else { 0 };
                let wz = z + if axis == Axis::X { s } else { 0 };
                let key = (wx, wz);
                if walkway.contains(&key)
                    || landing.contains(&key)
                    || rails.get(key).is_some()
                    || !b.b.in_chunk(wx, 0, wz)
                {
                    continue;
                }
                let Some(wy) = surface_y(b, wx, wz) else {
                    continue;
                };
                let roll = self.roll(wx, wy, wz, 44);
                let water = is_water(&b.b.get(wx, wy - 1, wz));
                if roll >= if water { 0.2 } else { 0.3 } {
                    continue;
                }
                let piece = if roll < 0.2 {
                    self.debris_plank(b, i, wx, wy, wz)
                } else {
                    chain(axis)
                };
                b.set(wx, wy, wz, piece);
            }
        }
        // And bits of the rails beside it: lengths of rope, broken posts, now and then a lamp.
        for ((x, z), rail) in rails.iter() {
            if !b.b.in_chunk(x, 0, z) {
                continue;
            }
            let Some(y) = surface_y(b, x, z) else {
                continue;
            };
            if is_water(&b.b.get(x, y - 1, z)) {
                continue;
            }
            let roll = self.roll(x, y, z, 43);
            let axis = if rail.axis == Axis::Y {
                self.axis(rail.index)
            } else {
                rail.axis
            };
            if rail.index % 6 == 3 && roll < 0.35 {
                b.set(x, y, z, lantern(false));
            } else if roll < 0.3 {
                b.set(x, y, z, chain(axis));
            } else if roll < 0.45 {
                b.id(x, y, z, FENCE);
            }
        }
    }

    /// Hangs `length` cells of the bridge from the cell at `anchor`, the others being `anchor + step`,
    /// `anchor + 2 * step` and so on.
    fn hang(
        &self,
        b: &mut Eb,
        anchor: usize,
        step: i32,
        length: i32,
        walkway: &HashSet<(i32, i32)>,
        landing: &HashSet<(i32, i32)>,
    ) {
        if length <= 0 {
            return;
        }
        let (ax, az) = (self.cells[2 * anchor], self.cells[2 * anchor + 1]);
        let out = self.outwards(anchor, step, landing);
        // The deck, hanging on edge against the platform's side, ropes up and down; where it reaches the ground
        // or something else under it (leaves, a roof), the next plank lies on top.
        for j in 0..length {
            let y = -j;
            if !open(&b.b.get(ax, y, az)) {
                break;
            }
            if j < length - 1 && surface(&b.b.get(ax, y - 1, az)) {
                b.set(ax, y, az, self.plank(anchor, false));
                break;
            }
            b.set(ax, y, az, BlockSpec::new(HANGING_PLANK).facing(out));
        }
        // The rails: the end posts are still standing, with the rails' ropes hanging from them.
        let side = out.cw();
        for d in [side, side.opposite()] {
            let (x, z) = (ax + d.dx(), az + d.dz());
            if walkway.contains(&(x, z)) || landing.contains(&(x, z)) || !b.b.in_chunk(x, 0, z) {
                continue;
            }
            if open(&b.b.get(x, 1, z)) {
                b.id(x, 1, z, FENCE);
            }
            let mut j = 0;
            while j < length && open(&b.b.get(x, -j, z)) {
                b.id(x, -j, z, CHAIN);
                j += 1;
            }
        }
    }

    /// The way from the platform out along the bridge at its end cell `anchor`.
    fn outwards(&self, anchor: usize, step: i32, landing: &HashSet<(i32, i32)>) -> Dir {
        let (ax, az) = (self.cells[2 * anchor], self.cells[2 * anchor + 1]);
        // `Direction.Type.HORIZONTAL` order.
        for d in [Dir::North, Dir::East, Dir::South, Dir::West] {
            if landing.contains(&(ax - d.dx(), az - d.dz())) {
                return d;
            }
        }
        let next = anchor as i32 + step;
        if next >= 0 && (next as usize) < self.count() {
            let next = next as usize;
            match (self.cells[2 * next] - ax, self.cells[2 * next + 1] - az) {
                (1, 0) => return Dir::East,
                (-1, 0) => return Dir::West,
                (0, 1) => return Dir::South,
                (0, -1) => return Dir::North,
                _ => {}
            }
        }
        Dir::South
    }

    /// A fallen deck plank at x/y/z for cell `i`: lying flat, or caught on edge in a crown, now and then where it
    /// came down on leaves and always where they reach right up under the old deck.
    fn debris_plank(&self, b: &mut Eb, i: usize, x: i32, y: i32, z: i32) -> BlockSpec {
        let leaves = b.b.get(x, y - 1, z).is_some_and(|p| p.leaves);
        if leaves && (y >= -1 || self.roll(x, y, z, 45) < 0.3) {
            let mut facing = if self.axis(i) == Axis::X {
                Dir::East
            } else {
                Dir::South
            };
            if self.roll(x, y, z, 46) < 0.5 {
                facing = facing.opposite();
            }
            return BlockSpec::new(HANGING_PLANK).facing(facing);
        }
        self.plank(i, false)
    }

    /// Takes the bridge's blocks out of column x/z.
    fn clear_bridge(&self, b: &mut Eb, x: i32, z: i32) {
        for y in -2..=3 {
            let Some(p) = b.b.get(x, y, z) else {
                continue;
            };
            if matches!(
                p.name.as_str(),
                PLANK | FENCE | STRINGER | CHAIN | "minecraft:lantern" | "minecraft:soul_lantern"
            ) {
                b.air(x, y, z, x, y, z);
            }
        }
    }
}

fn join(v: &[i32]) -> String {
    v.iter().map(i32::to_string).collect::<Vec<_>>().join(",")
}

/// Reads back a list saved by [`Piece::save`].
pub fn split(s: &str) -> Result<Vec<i32>, String> {
    if s.is_empty() {
        return Ok(Vec::new());
    }
    s.split(',')
        .map(|n| n.parse().map_err(|e| format!("bad bridge cell {n}: {e}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(
        seed: i64,
        level: Option<desolation::Level>,
    ) -> crate::world::layout::canvas::Recorder {
        let bridge = Bridge {
            cells: (0..10).flat_map(|x| [x, 0]).collect(),
            landings: vec![-1, 0, 10, 0],
            deck: 80,
            seed,
        };
        let mut rec = crate::world::layout::canvas::Recorder::new(
            BBox::new([-20, 0, -20], [40, 120, 20]),
            60,
        );
        match level {
            Some(l) => desolation::placing(l, || bridge.build(&mut rec)),
            None => bridge.build(&mut rec),
        }
        rec
    }

    #[test]
    fn a_desolate_bridge_may_fall() {
        let level = desolation::Level::Overgrown;
        let fell = |rec: &crate::world::layout::canvas::Recorder| {
            rec.blocks.values().any(|b| b.name == HANGING_PLANK)
        };
        assert!(!fell(&built(1, None)), "a living bridge stands");
        let seed = (0..200)
            .find(|s| desolation::roll(*s, 0, 0, 0, 40) < level.params().bridges_fallen)
            .unwrap();
        let rec = built(seed, Some(level));
        assert!(fell(&rec), "it hangs from its platforms");
        assert!(
            !rec.blocks
                .iter()
                .any(|(p, b)| b.name == PLANK && p[1] >= 79 && p[0] > 1 && p[0] < 8),
            "no deck left mid-span"
        );
        assert_eq!(rec.blocks, built(seed, Some(level)).blocks);
    }

    #[test]
    fn sag_peaks_in_the_middle() {
        assert_eq!(sag(0, 2), 0);
        assert_eq!(sag(4, 9), 2);
        assert_eq!(sag(0, 9), 0);
        assert_eq!(split(&join(&[1, -2, 3])).unwrap(), vec![1, -2, 3]);
    }
}
