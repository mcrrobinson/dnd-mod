//! How much of a raided settlement is still standing (Java `SettlementHealth`). It starts at 100 and the raid
//! wears it down: settlement folk killed (10 each), buildings broken or burned (300 for all of them), and
//! raiders holding the rally point with no one contesting it (0.5 a second). At 0 the settlement has fallen and
//! the raid is lost; a raid won with less left pays out less.
//!
//! Buildings are tracked by sampling up to 512 building blocks when the raid starts. Every second each sampled
//! block that has become air, fire or another replaceable block counts as lost, except blocks a player broke by
//! hand.

use std::collections::BTreeSet;

use mod_api::{Compound, Tag};

use crate::core::nbt;

/// Health at the start of a raid.
pub const MAX: f32 = 100.0;
/// Lost for each member of the settlement's faction killed during the raid.
pub const FOLK_KILLED: f32 = 10.0;
/// Folk count if they die within this many blocks (horizontally) of the rally point.
pub const FOLK_RADIUS: f64 = 64.0;
/// Lost if every sampled building block is gone.
pub const BUILDINGS_WEIGHT: f32 = 300.0;
/// Building blocks sampled when the raid starts.
pub const SAMPLE_SIZE: usize = 512;
/// With fewer building blocks than this (open ground), buildings don't count.
pub const MIN_SAMPLE: usize = 32;
/// Ticks between building checks.
pub const CHECK_INTERVAL: i64 = 20;
/// Raiders within this many blocks (horizontally, 4 vertically) of the rally point hold it...
pub const HOLD_RADIUS: f64 = 8.0;
/// ...and wear the settlement down by this much a second, unless a defender or folk stands there too.
pub const HOLD_PER_SECOND: f32 = 0.5;
/// A won raid with at least this much health left pays out full loot; below it, a chance of health / this.
pub const FULL_LOOT_HEALTH: f32 = 50.0;

#[derive(Clone, Debug, PartialEq)]
pub struct SettlementHealth {
    health: f32,
    sampled: bool,
    sample: BTreeSet<[i32; 3]>,
    sample_size: usize,
    lost: usize,
    folk_killed: usize,
}

impl Default for SettlementHealth {
    fn default() -> Self {
        Self {
            health: MAX,
            sampled: false,
            sample: BTreeSet::new(),
            sample_size: 0,
            lost: 0,
            folk_killed: 0,
        }
    }
}

impl SettlementHealth {
    pub fn get(&self) -> f32 {
        self.health
    }

    /// Health shown to players: rounded up, so it only reads 0 once the settlement has fallen.
    pub fn shown(&self) -> i32 {
        self.health.ceil() as i32
    }

    pub fn has_fallen(&self) -> bool {
        self.health <= 0.0
    }

    pub fn set(&mut self, health: f32) {
        self.health = health.clamp(0.0, MAX);
    }

    pub fn damage(&mut self, amount: f32) {
        self.set(self.health - amount);
    }

    pub fn folk_killed(&self) -> usize {
        self.folk_killed
    }

    pub fn add_folk_killed(&mut self, count: usize) {
        self.folk_killed += count;
        self.damage(FOLK_KILLED * count as f32);
    }

    pub fn buildings_lost(&self) -> usize {
        self.lost
    }

    pub fn sample_size(&self) -> usize {
        self.sample_size
    }

    pub fn is_sampled(&self) -> bool {
        self.sampled
    }

    /// Share of the victory rewards a win pays out: the health left, as a fraction.
    pub fn reward_scale(&self) -> f32 {
        self.health / MAX
    }

    /// Chance of each victory loot roll paying out.
    pub fn loot_chance(&self) -> f32 {
        (self.health / FULL_LOOT_HEALTH).min(1.0)
    }

    /// Watches these building blocks (too few, and buildings don't count).
    pub fn take_sample(&mut self, blocks: impl IntoIterator<Item = [i32; 3]>) {
        self.sampled = true;
        self.sample = blocks.into_iter().take(SAMPLE_SIZE).collect();
        self.sample_size = if self.sample.len() >= MIN_SAMPLE {
            self.sample.len()
        } else {
            0
        };
        if self.sample_size == 0 {
            self.sample.clear();
        }
    }

    /// Counts the sampled blocks that are gone (`gone` answers None for an unloaded one) and takes their
    /// health. Returns how many were lost this time.
    pub fn check_buildings(&mut self, mut gone: impl FnMut([i32; 3]) -> Option<bool>) -> usize {
        if self.sample_size == 0 {
            return 0;
        }
        let lost: Vec<[i32; 3]> = self
            .sample
            .iter()
            .copied()
            .filter(|p| gone(*p) == Some(true))
            .collect();
        for p in &lost {
            self.sample.remove(p);
        }
        if !lost.is_empty() {
            self.lost += lost.len();
            self.damage(BUILDINGS_WEIGHT * lost.len() as f32 / self.sample_size as f32);
        }
        lost.len()
    }

    /// A player broke the block at `pos` by hand: it no longer counts either way.
    pub fn player_broke(&mut self, pos: [i32; 3]) {
        if self.sample.remove(&pos) {
            // The weight of the blocks still watched stays the same.
            self.sample_size = self.sample_size.saturating_sub(1).max(1);
        }
    }

    pub fn encode(&self) -> Compound {
        let mut c = Compound::new();
        c.insert("Health".into(), Tag::Float(self.health.to_bits()));
        nbt::put_int(&mut c, "Sampled", i32::from(self.sampled));
        c.insert(
            "Sample".into(),
            Tag::LongArray(
                self.sample
                    .iter()
                    .map(|p| crate::dungeon::ward::pos_as_long(*p))
                    .collect(),
            ),
        );
        nbt::put_int(&mut c, "SampleSize", self.sample_size as i32);
        nbt::put_int(&mut c, "Lost", self.lost as i32);
        nbt::put_int(&mut c, "FolkKilled", self.folk_killed as i32);
        c
    }

    pub fn decode(c: &Compound) -> Self {
        let Some(Tag::Float(bits)) = c.get(&"Health".into()) else {
            return Self::default();
        };
        let mut h = Self::default();
        h.set(f32::from_bits(*bits));
        h.sampled = nbt::int_or(c, "Sampled", 0) != 0;
        if let Some(Tag::LongArray(v)) = c.get(&"Sample".into()) {
            h.sample = v
                .iter()
                .map(|l| crate::world::traps::pos_from_long(*l))
                .collect();
        }
        h.sample_size = nbt::int_or(c, "SampleSize", 0).max(0) as usize;
        h.lost = nbt::int_or(c, "Lost", 0).max(0) as usize;
        h.folk_killed = nbt::int_or(c, "FolkKilled", 0).max(0) as usize;
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folk_and_holding_wear_it_down() {
        let mut h = SettlementHealth::default();
        h.add_folk_killed(2);
        assert_eq!(h.shown(), 80);
        h.damage(HOLD_PER_SECOND);
        assert_eq!(h.shown(), 80);
        assert!((h.reward_scale() - 0.795).abs() < 1e-6);
        assert_eq!(h.loot_chance(), 1.0);
        h.set(25.0);
        assert_eq!(h.loot_chance(), 0.5);
        h.damage(100.0);
        assert!(h.has_fallen());
    }

    #[test]
    fn buildings_count_by_sample() {
        let mut h = SettlementHealth::default();
        h.take_sample((0..10).map(|i| [i, 0, 0]));
        assert_eq!(h.sample_size(), 0, "too few to count");
        h.take_sample((0..100).map(|i| [i, 64, 0]));
        assert_eq!(h.sample_size(), 100);
        h.player_broke([0, 64, 0]);
        assert_eq!(h.sample_size(), 99);
        let lost = h.check_buildings(|p| Some(p[0] < 10));
        assert_eq!(lost, 9);
        assert!((h.get() - (100.0 - 300.0 * 9.0 / 99.0)).abs() < 1e-3);
        let back = SettlementHealth::decode(&h.encode());
        assert_eq!(back, h);
    }
}
