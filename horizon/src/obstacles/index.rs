//! Every obstacle block in each dimension, open or sealed, by chunk (Java `ObstacleIndex`). Filled as obstacle
//! block entities tick (so worldgen placement needs no bookkeeping) and by the placer and commands; a block
//! found gone when it's read is dropped. Used by the auras, Holy Ward dousing, spawner suppression, Hidden Door
//! searches and `/dndobstacle list`.
//!
//! TODO(horizon-api): Java kept the index as level saved data, so `/dndobstacle list` also counted unloaded
//! chunks; here it holds the blocks whose block entities have ticked this session (loaded chunks), as a block
//! entity tick says neither its level nor offers a per-level saved-data store the obstacle code can reach.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use mod_api::{LevelRef, ServerHost};

use super::{At, ObstacleState, groups, state_at, type_at};

/// Chunk (x, z) to the obstacle blocks in it.
type Chunks = HashMap<(i32, i32), HashSet<[i32; 3]>>;

#[derive(Default)]
struct Index {
    /// Dimension id to chunk to positions.
    by_dim: HashMap<String, Chunks>,
    /// Positions whose block entities have ticked (any dimension), so each is resolved once.
    seen: HashSet<[i32; 3]>,
    /// Positions still to be matched to a dimension.
    queue: Vec<[i32; 3]>,
}

static INDEX: Mutex<Option<Index>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Index) -> R) -> R {
    let mut g = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Index::default))
}

fn chunk(pos: [i32; 3]) -> (i32, i32) {
    (pos[0] >> 4, pos[2] >> 4)
}

pub fn dimension(host: &dyn mod_api::Host, level: LevelRef) -> String {
    level.dimension().id(host).unwrap_or_default()
}

/// From the block entity tick: the obstacle at `pos` (in some dimension) is loaded.
pub(crate) fn note_ticking(pos: [i32; 3]) {
    with(|i| {
        if i.seen.insert(pos) {
            i.queue.push(pos);
        }
    });
}

pub fn add(host: &dyn mod_api::Host, at: At) {
    let dim = dimension(host, at.level);
    with(|i| {
        i.seen.insert(at.pos);
        i.by_dim
            .entry(dim)
            .or_default()
            .entry(chunk(at.pos))
            .or_default()
            .insert(at.pos);
    });
}

pub fn remove(host: &dyn mod_api::Host, at: At) {
    let dim = dimension(host, at.level);
    with(|i| {
        i.seen.remove(&at.pos);
        if let Some(chunks) = i.by_dim.get_mut(&dim)
            && let Some(set) = chunks.get_mut(&chunk(at.pos))
        {
            set.remove(&at.pos);
            if set.is_empty() {
                chunks.remove(&chunk(at.pos));
            }
        }
    });
}

/// Obstacle blocks within `radius` blocks of `centre` (by chunk, then exact distance from block corners).
pub fn within(
    host: &dyn mod_api::Host,
    level: LevelRef,
    centre: [i32; 3],
    radius: i32,
) -> Vec<[i32; 3]> {
    let dim = dimension(host, level);
    let max = f64::from(radius) * f64::from(radius);
    let found: Vec<[i32; 3]> = with(|i| {
        let Some(chunks) = i.by_dim.get(&dim) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for cx in (centre[0] - radius) >> 4..=(centre[0] + radius) >> 4 {
            for cz in (centre[2] - radius) >> 4..=(centre[2] + radius) >> 4 {
                if let Some(set) = chunks.get(&(cx, cz)) {
                    out.extend(
                        set.iter()
                            .copied()
                            .filter(|p| super::fx::block_dist_sq(*p, centre) <= max),
                    );
                }
            }
        }
        out
    });
    // Drop the ones that are gone (broken, blown up, replaced)
    let (live, gone): (Vec<_>, Vec<_>) = found
        .into_iter()
        .partition(|p| type_at(host, At { level, pos: *p }).is_some());
    for pos in gone {
        remove(host, At { level, pos });
    }
    live
}

/// How many blocks are indexed in the level.
pub fn size(host: &dyn mod_api::Host, level: LevelRef) -> usize {
    let dim = dimension(host, level);
    with(|i| {
        i.by_dim
            .get(&dim)
            .map_or(0, |c| c.values().map(HashSet::len).sum())
    })
}

/// Every indexed block in the level.
pub fn all_in(host: &dyn mod_api::Host, level: LevelRef) -> Vec<[i32; 3]> {
    let dim = dimension(host, level);
    with(|i| {
        i.by_dim
            .get(&dim)
            .map(|c| c.values().flatten().copied().collect())
            .unwrap_or_default()
    })
}

/// Matches newly ticking block entities to their level, and picks up the reseal timers of open groups (Java's
/// block entity ticker read them every tick, so they survived a restart).
pub(crate) fn tick(host: &mut dyn ServerHost) {
    let queue = with(|i| std::mem::take(&mut i.queue));
    if queue.is_empty() {
        return;
    }
    let levels = host.levels().list_levels();
    for pos in queue {
        for level in &levels {
            let at = At { level: *level, pos };
            if type_at(host, at).is_none() {
                continue;
            }
            add(host, at);
            if state_at(host, at) == Some(ObstacleState::Open)
                && let Some(f) = groups::fields(host, at)
                && f.reseal_ticks > 0
            {
                groups::schedule_reseal(at, f.opened_at + i64::from(f.reseal_ticks));
            }
            break;
        }
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut g) = INDEX.lock() {
        *g = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_floor_negative_coordinates() {
        assert_eq!(chunk([-1, 64, -17]), (-1, -2));
        assert_eq!(chunk([15, 0, 16]), (0, 1));
    }
}
