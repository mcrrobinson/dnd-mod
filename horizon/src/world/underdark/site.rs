//! Finding an open cavern floor for an Underdark settlement or lair (Java `UnderdarkSite`).
//!
//! It reads noise columns (before carvers and features) on a `grid` x `grid` grid `spacing` blocks apart round a
//! centre. A column's floors are its solid blocks with air (not water) above. The centre's floors between
//! `min_y` and `max_y` with `headroom` blocks of air are the candidate levels; a grid point matches a level when
//! it has a floor within `tolerance` of it with that much air too. The level with the most matches wins if it
//! has at least `min_matches`: the site's floor is the median of the matched floors.

use crate::world::layout::canvas::Pos;
use crate::world::layout::site::{Cell, Site};
use std::collections::HashMap;

/// What a site needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Lowest floor (the floor block's y).
    pub min_y: i32,
    /// Highest floor.
    pub max_y: i32,
    /// Grid points per side (odd).
    pub grid: i32,
    /// Blocks between grid points.
    pub spacing: i32,
    /// Grid points that must match the level (out of grid x grid).
    pub min_matches: usize,
    /// How far a point's floor may lie above or below the level.
    pub tolerance: i32,
    /// Air above a floor (not counting the floor block).
    pub headroom: i32,
}

impl Rules {
    /// A settlement's cavern: y -220 to -110, 16 of 25 points within 4 blocks, 12 blocks of air.
    pub const SETTLEMENT: Rules = Rules {
        min_y: -220,
        max_y: -110,
        grid: 5,
        spacing: 8,
        min_matches: 16,
        tolerance: 4,
        headroom: 12,
    };

    pub fn with_headroom(self, headroom: i32) -> Rules {
        Rules { headroom, ..self }
    }
}

/// A site found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// The centre column at standing height (one above the floor block).
    pub center: Pos,
    /// The floor block's y.
    pub floor_y: i32,
    /// Grid points that matched.
    pub matches: usize,
    /// The least air over a matched floor (capped at [`AIR_CAP`]).
    pub headroom: i32,
}

/// Air runs are counted up to this many blocks.
pub const AIR_CAP: i32 = 48;

/// Cached floors per column for one site check.
pub struct Floors<'a> {
    site: &'a mut dyn Site,
    cache: HashMap<(i32, i32), Vec<(i32, i32)>>,
}

impl<'a> Floors<'a> {
    pub fn new(site: &'a mut dyn Site) -> Self {
        Self {
            site,
            cache: HashMap::new(),
        }
    }

    pub fn site(&mut self) -> &mut dyn Site {
        self.site
    }

    /// The site nearest the centre of the chunk: the centre itself, else moved one grid spacing east, west,
    /// south or north.
    pub fn find(&mut self, rules: Rules) -> Option<Found> {
        let [x, z] = self.site.center();
        let s = rules.spacing;
        [[0, 0], [s, 0], [-s, 0], [0, s], [0, -s]]
            .into_iter()
            .find_map(|[dx, dz]| self.at(x + dx, z + dz, rules))
    }

    /// The site centred on column x, z, if it is one.
    pub fn at(&mut self, x: i32, z: i32, rules: Rules) -> Option<Found> {
        let half = rules.grid / 2;
        let mut best: Option<Found> = None;
        for (level, air_above) in self.floors(x, z) {
            if level < rules.min_y || level > rules.max_y || air_above < rules.headroom {
                continue;
            }
            let mut ys = Vec::new();
            let mut air = AIR_CAP;
            for gx in -half..=half {
                for gz in -half..=half {
                    if let Some((y, a)) =
                        self.matching(x + gx * rules.spacing, z + gz * rules.spacing, level, rules)
                    {
                        ys.push(y);
                        air = air.min(a);
                    }
                }
            }
            if ys.len() >= rules.min_matches && best.is_none_or(|b| ys.len() > b.matches) {
                ys.sort_unstable();
                let median = ys[ys.len() / 2];
                if median < rules.min_y || median > rules.max_y {
                    continue;
                }
                best = Some(Found {
                    center: [x, median + 1, z],
                    floor_y: median,
                    matches: ys.len(),
                    headroom: air,
                });
            }
        }
        best
    }

    /// The floor in column x, z nearest `level` (within the tolerance, with the headroom).
    fn matching(&mut self, x: i32, z: i32, level: i32, rules: Rules) -> Option<(i32, i32)> {
        let mut best: Option<(i32, i32)> = None;
        for (y, air) in self.floors(x, z) {
            let d = (y - level).abs();
            if d <= rules.tolerance
                && air >= rules.headroom
                && best.is_none_or(|(by, _)| d < (by - level).abs())
            {
                best = Some((y, air));
            }
        }
        best
    }

    /// Column x, z's floors as (y, air above, capped), from the top down.
    pub fn floors(&mut self, x: i32, z: i32) -> Vec<(i32, i32)> {
        if let Some(f) = self.cache.get(&(x, z)) {
            return f.clone();
        }
        let bottom = self.site.min_y();
        let column = self.site.column(x, z);
        let mut found = Vec::new();
        let mut air = 0;
        for (i, cell) in column.iter().enumerate().rev() {
            let y = bottom + i as i32;
            match cell {
                Cell::Air => air += 1,
                Cell::Water | Cell::Lava => air = 0,
                Cell::Solid => {
                    if air > 0 {
                        found.push((y, air.min(AIR_CAP)));
                    }
                    air = 0;
                }
            }
        }
        self.cache.insert((x, z), found.clone());
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::site::FlatSite;

    #[test]
    fn finds_a_flat_cavern_floor() {
        // FlatSite: solid up to its ground, air above to max_y: one floor with lots of air.
        let mut site = FlatSite::new([0, 0], 1, -150);
        (site.min_y, site.max_y) = (-256, -65);
        let found = Floors::new(&mut site)
            .find(Rules::SETTLEMENT)
            .expect("site");
        assert_eq!(found.floor_y, -150);
        assert_eq!(found.center, [8, -149, 8]);
        assert_eq!(found.matches, 25);
        let mut high = FlatSite::new([0, 0], 1, -90);
        (high.min_y, high.max_y) = (-256, -65);
        assert!(Floors::new(&mut high).find(Rules::SETTLEMENT).is_none());
    }
}
