//! The temple site search (Java `TempleTerrain`) and its neighbour rules (Java `DragonTempleStructure`).

use super::{DEPTH, HALF_WIDTH, LAIR_RADIUS, FORTRESS_CLEARANCE, MAX_RISE, MIN_RISE, TempleSite};
use crate::world::layout::dir::Dir;
use crate::world::layout::site::{Columns, Site};
use crate::world::layout::spread::{RandomSpread, SpreadType};

/// How far apart candidate stair feet are tried, round the middle of the chunk.
const SITE_STEP: i32 = 8;
/// The terrace may sit this much above or below the median ground under it, at most.
const MAX_CUT: i32 = 12;
const MAX_FILL: i32 = 14;
/// How far the ground under the terrace may rise above the stair foot.
const MIN_CLIMB: i32 = 6;
const MAX_CLIMB: i32 = 18;

// TODO(merge): lairs, fortress — move these beside the other sets in `spread.rs` when those structures merge.
/// `dndclasses:dwarven_fortresses`.
pub const DWARVEN_FORTRESSES: RandomSpread = RandomSpread {
    spacing: 16,
    separation: 6,
    salt: 1_630_284_471,
    spread: SpreadType::Linear,
    exclusion: None,
};
/// `dndclasses:dragon_lairs`.
pub const DRAGON_LAIRS: RandomSpread = RandomSpread {
    spacing: 12,
    separation: 4,
    salt: 1_847_203_916,
    spread: SpreadType::Linear,
    exclusion: Some((&DWARVEN_FORTRESSES, 6)),
};
/// `dndclasses:frost_lairs`.
pub const FROST_LAIRS: RandomSpread = RandomSpread {
    spacing: 12,
    separation: 4,
    salt: 1_239_847_611,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// Whether any dragon or frost lair grid slot lies within `LAIR_RADIUS` chunks (the cheap first test).
pub fn lair_near(seed: i64, cx: i32, cz: i32) -> bool {
    DRAGON_LAIRS.near(seed, cx, cz, LAIR_RADIUS) || FROST_LAIRS.near(seed, cx, cz, LAIR_RADIUS)
}

/// Java `nearLair`: a dragon or frost lair really generates within `LAIR_RADIUS` chunks.
pub fn lair_generating_near(seed: i64, cx: i32, cz: i32) -> bool {
    // TODO(merge): lairs — the Java runs each nearby lair start's own site check
    // (`StructureProximity.nearGenerating`); until the lair layouts merge only the grid starts are counted.
    lair_near(seed, cx, cz)
}

/// Java `nearGenerating(DWARVEN_FORTRESSES, FORTRESS_CLEARANCE)`.
pub fn fortress_generating_near(seed: i64, cx: i32, cz: i32) -> bool {
    // TODO(merge): fortress — run the fortress's own site check on each start found, as the Java does.
    DWARVEN_FORTRESSES.near(seed, cx, cz, FORTRESS_CLEARANCE)
}

pub struct TempleTerrain<'a> {
    columns: Columns<'a>,
}

impl<'a> TempleTerrain<'a> {
    pub fn new(site: &'a mut dyn Site) -> Self {
        Self {
            columns: Columns::new(site),
        }
    }

    pub fn site(&mut self) -> &mut dyn Site {
        self.columns.site()
    }

    pub fn biome_allowed(&mut self, x: i32, z: i32) -> bool {
        self.columns.biome_allowed(x, z)
    }

    /// The best site near the middle of the chunk.
    pub fn find_site(&mut self, cx: i32, cz: i32) -> Option<TempleSite> {
        let mut best: Option<TempleSite> = None;
        let mut best_score = i32::MAX;
        for dx in [-SITE_STEP, 0, SITE_STEP] {
            for dz in [-SITE_STEP, 0, SITE_STEP] {
                let (x, z) = (cx + dx, cz + dz);
                if self.columns.water(x, z) {
                    continue;
                }
                // Direction.Type.HORIZONTAL order.
                for facing in [Dir::North, Dir::East, Dir::South, Dir::West] {
                    if let Some(site) = self.score(x, z, facing)
                        && site.score < best_score
                    {
                        best_score = site.score;
                        best = Some(site);
                    }
                }
            }
        }
        let best = best?;
        let middle = best.at(0, 0, best.rise + 1 + DEPTH / 2);
        if !self.biome_allowed(best.foot[0], best.foot[2]) || !self.biome_allowed(middle[0], middle[2]) {
            return None;
        }
        Some(best)
    }

    /// A site with its stair foot at x/z climbing `facing`, or `None` if the slope won't do.
    fn score(&mut self, x: i32, z: i32, facing: Dir) -> Option<TempleSite> {
        let y0 = self.columns.ground(x, z);
        let probe = TempleSite {
            foot: [x, y0, z],
            facing,
            rise: MAX_RISE,
            score: 0,
        };
        // Open ground in front of the foot.
        for d in [3, 6, 9] {
            let p = probe.at(0, 0, -d);
            if self.columns.ground(p[0], p[2]) > y0 + 2 || self.columns.water(p[0], p[2]) {
                return None;
            }
        }
        // The ground the terrace will stand on, over its whole footprint.
        let half = HALF_WIDTH;
        let mut heights: Vec<i32> = Vec::with_capacity(35);
        let mut sx = -half;
        while sx <= half {
            for sz in 0..5 {
                let p = probe.at(sx, 0, 10 + sz * 7);
                if self.columns.water(p[0], p[2]) {
                    return None;
                }
                if heights.len() < 35 {
                    heights.push(self.columns.ground(p[0], p[2]));
                }
            }
            sx += half / 3 + 1;
        }
        let mut sorted = heights.clone();
        sorted.sort_unstable();
        let median = sorted[sorted.len() / 2];
        let climb = median - y0;
        if !(MIN_CLIMB..=MAX_CLIMB).contains(&climb) {
            return None;
        }
        let rise = climb.clamp(MIN_RISE, MAX_RISE);
        let floor = y0 + rise;
        let mut score = 0;
        for &h in &heights {
            if h > floor + MAX_CUT || h < floor - MAX_FILL {
                return None;
            }
            score += (h - floor).abs();
        }
        // The stair mustn't tunnel through a ridge.
        let mut sz = 2;
        while sz <= rise {
            let p = probe.at(0, 0, sz);
            if self.columns.ground(p[0], p[2]) > y0 + sz + 4 {
                return None;
            }
            sz += 2;
        }
        Some(TempleSite {
            foot: [x, y0, z],
            facing,
            rise,
            score,
        })
    }
}
