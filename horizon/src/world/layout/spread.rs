//! Structure-set spacing, worked out in the mod (the Java `StructureProximity`): a structure that must keep
//! clear of another set asks which chunks that set would start in. Horizon gives a structure no view of other
//! sets' placements, so the `random_spread` sets the checks need are restated here from their JSON.

use super::random::JavaRandom;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpreadType {
    Linear,
    Triangular,
}

/// A `minecraft:random_spread` placement.
#[derive(Clone, Copy, Debug)]
pub struct RandomSpread {
    pub spacing: i32,
    pub separation: i32,
    pub salt: i32,
    pub spread: SpreadType,
    /// `exclusion_zone`: no start within `chunk_count` chunks of a grid start of the other set.
    pub exclusion: Option<(&'static RandomSpread, i32)>,
}

/// `minecraft:villages` (vanilla).
pub const VILLAGES: RandomSpread = RandomSpread {
    spacing: 34,
    separation: 8,
    salt: 10_387_312,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:hobbit_villages`.
pub const HOBBIT_VILLAGES: RandomSpread = RandomSpread {
    spacing: 24,
    separation: 8,
    salt: 1_940_215_617,
    spread: SpreadType::Linear,
    exclusion: Some((&VILLAGES, 6)),
};

/// `dndclasses:elven_enclaves`.
pub const ELVEN_ENCLAVES: RandomSpread = RandomSpread {
    spacing: 32,
    separation: 12,
    salt: 1_772_093_581,
    spread: SpreadType::Linear,
    exclusion: Some((&VILLAGES, 6)),
};

/// `dndclasses:goblin_camps`.
pub const GOBLIN_CAMPS: RandomSpread = RandomSpread {
    spacing: 28,
    separation: 10,
    salt: 1_583_920_471,
    spread: SpreadType::Linear,
    exclusion: Some((&VILLAGES, 4)),
};

/// `dndclasses:crypts`.
pub const CRYPTS: RandomSpread = RandomSpread {
    spacing: 28,
    separation: 10,
    salt: 1_742_093_318,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:goblin_warrens`.
pub const GOBLIN_WARRENS: RandomSpread = RandomSpread {
    spacing: 32,
    separation: 12,
    salt: 1_286_094_417,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:dwarven_ruins`.
pub const DWARVEN_RUINS: RandomSpread = RandomSpread {
    spacing: 36,
    separation: 14,
    salt: 1_398_270_461,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:dwarven_fortresses`.
pub const DWARVEN_FORTRESSES: RandomSpread = RandomSpread {
    spacing: 16,
    separation: 6,
    salt: 1_630_284_471,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:beholder_lairs`.
pub const BEHOLDER_LAIRS: RandomSpread = RandomSpread {
    spacing: 40,
    separation: 16,
    salt: 593_017_264,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:orc_strongholds`.
pub const ORC_STRONGHOLDS: RandomSpread = RandomSpread {
    spacing: 28,
    separation: 10,
    salt: 1_736_250_913,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:ancient_lairs`.
pub const ANCIENT_LAIRS: RandomSpread = RandomSpread {
    spacing: 32,
    separation: 12,
    salt: 1_609_283_741,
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

/// `dndclasses:dragon_temples`.
pub const DRAGON_TEMPLES: RandomSpread = RandomSpread {
    spacing: 20,
    separation: 7,
    salt: 1_907_316_423,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:cogsdeeps`.
pub const COGSDEEPS: RandomSpread = RandomSpread {
    spacing: 28,
    separation: 10,
    salt: 1_593_827_461,
    spread: SpreadType::Linear,
    exclusion: Some((&VILLAGES, 5)),
};

/// `dndclasses:underdark_rifts` and `dndclasses:rift_landings`.
pub const RIFTS: RandomSpread = RandomSpread {
    spacing: 28,
    separation: 10,
    salt: 731_900_412,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:drow_outposts`.
pub const DROW_OUTPOSTS: RandomSpread = RandomSpread {
    spacing: 20,
    separation: 8,
    salt: 731_900_537,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:drow_spires`.
pub const DROW_SPIRES: RandomSpread = RandomSpread {
    spacing: 48,
    separation: 20,
    salt: 1_482_093_611,
    spread: SpreadType::Linear,
    exclusion: None,
};

/// `dndclasses:duergar_holds`.
pub const DUERGAR_HOLDS: RandomSpread = RandomSpread {
    spacing: 24,
    separation: 10,
    salt: 482_915_003,
    spread: SpreadType::Linear,
    exclusion: None,
};

impl RandomSpread {
    /// `getPotentialStructureChunk`: the one chunk of the grid cell holding (cx, cz) a start may be tried in.
    pub fn potential_chunk(&self, seed: i64, cx: i32, cz: i32) -> [i32; 2] {
        let gx = cx.div_euclid(self.spacing);
        let gz = cz.div_euclid(self.spacing);
        let mut random = JavaRandom::new(0);
        // WorldgenRandom.setLargeFeatureWithSalt
        random.set_seed(
            i64::from(gx)
                .wrapping_mul(341_873_128_712)
                .wrapping_add(i64::from(gz).wrapping_mul(132_897_987_541))
                .wrapping_add(seed)
                .wrapping_add(i64::from(self.salt)),
        );
        let range = self.spacing - self.separation;
        let draw = |r: &mut JavaRandom| match self.spread {
            SpreadType::Linear => r.next_int_bound(range),
            SpreadType::Triangular => (r.next_int_bound(range) + r.next_int_bound(range)) / 2,
        };
        let ox = draw(&mut random);
        let oz = draw(&mut random);
        [gx * self.spacing + ox, gz * self.spacing + oz]
    }

    /// `isPlacementChunk`.
    pub fn is_grid_start(&self, seed: i64, cx: i32, cz: i32) -> bool {
        self.potential_chunk(seed, cx, cz) == [cx, cz]
    }

    /// `isStructureChunk`: a grid start not ruled out by the exclusion zone (frequency is always 1 here).
    pub fn starts_at(&self, seed: i64, cx: i32, cz: i32) -> bool {
        if !self.is_grid_start(seed, cx, cz) {
            return false;
        }
        match self.exclusion {
            Some((other, radius)) => !other.any_grid_start_within(seed, cx, cz, radius),
            None => true,
        }
    }

    fn any_grid_start_within(&self, seed: i64, cx: i32, cz: i32, radius: i32) -> bool {
        (-radius..=radius)
            .any(|dx| (-radius..=radius).any(|dz| self.starts_at(seed, cx + dx, cz + dz)))
    }

    /// `StructureProximity.near`: whether this set may start within `radius` chunks of (cx, cz).
    pub fn near(&self, seed: i64, cx: i32, cz: i32, radius: i32) -> bool {
        // Only grid cells that overlap the square can hold a start; checking each cell's one candidate is much
        // cheaper than asking every chunk.
        let (x0, x1) = (
            (cx - radius).div_euclid(self.spacing),
            (cx + radius).div_euclid(self.spacing),
        );
        let (z0, z1) = (
            (cz - radius).div_euclid(self.spacing),
            (cz + radius).div_euclid(self.spacing),
        );
        for gx in x0..=x1 {
            for gz in z0..=z1 {
                let [sx, sz] = self.potential_chunk(seed, gx * self.spacing, gz * self.spacing);
                if (sx - cx).abs() <= radius
                    && (sz - cz).abs() <= radius
                    && self.starts_at(seed, sx, sz)
                {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potential_chunk_stays_in_its_cell() {
        for seed in [0_i64, 12345, -987_654_321] {
            for (cx, cz) in [(0, 0), (-1, -1), (100, -77)] {
                let [sx, sz] = HOBBIT_VILLAGES.potential_chunk(seed, cx, cz);
                assert_eq!(sx.div_euclid(24), cx.div_euclid(24));
                assert_eq!(sz.div_euclid(24), cz.div_euclid(24));
                assert!(sx.rem_euclid(24) < 16 && sz.rem_euclid(24) < 16);
            }
        }
    }

    #[test]
    fn near_matches_brute_force() {
        let seed = 42;
        for (cx, cz) in [(0, 0), (30, -50), (-200, 13)] {
            let brute = (-8..=8)
                .any(|dx| (-8..=8).any(|dz| HOBBIT_VILLAGES.starts_at(seed, cx + dx, cz + dz)));
            assert_eq!(HOBBIT_VILLAGES.near(seed, cx, cz, 8), brute);
        }
    }
}
