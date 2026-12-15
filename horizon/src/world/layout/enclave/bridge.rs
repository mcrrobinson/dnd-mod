//! A rope bridge between two platforms (Java `BridgePiece`): a one-wide deck of Woven Rope Planks with fence
//! handrails on stripped Heartwood stringers, sagging one block in the middle in half-block steps. The walkway
//! runs along a 4-connected line of world x/z cells at the deck's height; the platform rails are cut where it lands.

use super::base::Eb;
use crate::world::layout::block::{BlockSpec, lantern, pillar};
use crate::world::layout::canvas::{BBox, Canvas};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::STRIPPED_HEARTWOOD_LOG;
use crate::world::layout::{Piece, PieceData};
use std::collections::{HashMap, HashSet};

const STRINGER: &str = STRIPPED_HEARTWOOD_LOG.base;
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
        BlockSpec::new("dndclasses:woven_rope_plank")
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
    BlockSpec::new("minecraft:birch_fence")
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
                b.id(x, rail.y - 2, z, "minecraft:iron_chain");
            }
        }
        // TODO(port): in a desolate enclave a bridge may have fallen (Java `BridgePiece.fall`, by
        // `DesolationLevel.bridgesFallen` and `Desolation.roll`); waits on the desolation port.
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

    #[test]
    fn sag_peaks_in_the_middle() {
        assert_eq!(sag(0, 2), 0);
        assert_eq!(sag(4, 9), 2);
        assert_eq!(sag(0, 9), 0);
        assert_eq!(split(&join(&[1, -2, 3])).unwrap(), vec![1, -2, 3]);
    }
}
