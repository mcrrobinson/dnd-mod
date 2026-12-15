//! Desolate settlements (Java `world/gen/Desolation`): abandoned copies of the settlements, built by the same
//! pieces with no one living in them. A desolate structure JSON sets `"desolate": true`; its pieces build
//! through [`NoEntities`], which drops every entity (residents, guards, mimics, frames, stands).
// TODO(port): `Withering` (emptying containers, looting gold, wearing the place down to its DesolationLevel)
// is not ported yet; desolate settlements are currently intact but empty of mobs.

use std::sync::atomic::{AtomicU8, Ordering};

use super::block::BlockSpec;
use super::canvas::{BBox, Canvas, Nbt, Pos, Probe};

/// Forwards everything to the wrapped canvas except entities, which it drops.
pub struct NoEntities<'a>(pub &'a mut dyn Canvas);

impl Canvas for NoEntities<'_> {
    fn chunk_box(&self) -> BBox {
        self.0.chunk_box()
    }
    fn min_y(&self) -> i32 {
        self.0.min_y()
    }
    fn set(&mut self, pos: Pos, block: BlockSpec) {
        self.0.set(pos, block);
    }
    fn probe(&mut self, pos: Pos) -> Option<Probe> {
        self.0.probe(pos)
    }
    fn surface(&mut self, x: i32, z: i32, ocean_floor: bool) -> Option<i32> {
        self.0.surface(x, z, ocean_floor)
    }
    fn surface_no_leaves(&mut self, x: i32, z: i32) -> Option<i32> {
        self.0.surface_no_leaves(x, z)
    }
    fn block_entity(&mut self, pos: Pos, nbt: Nbt) {
        self.0.block_entity(pos, nbt);
    }
    fn entity(&mut self, _nbt: Nbt) {}
}

/// How far gone a desolate settlement is (Java `DesolationLevel`), rolled per start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Sacked not long ago: walls breached, rubble everywhere, doors smashed.
    Raided,
    /// Left in a hurry: tidy, empty and cold.
    Abandoned,
    Forsaken,
    Overgrown,
}

impl Level {
    pub const ALL: [Level; 4] = [
        Level::Raided,
        Level::Abandoned,
        Level::Forsaken,
        Level::Overgrown,
    ];

    /// `DesolationLevel.pick`.
    pub fn pick(roll: f32) -> Level {
        Self::ALL[((roll * 4.0) as usize).min(3)]
    }

    /// `Desolation.levelOf(start)`: the level a start at chunk (cx, cz) rolls, or the one `/dndhome desolation`
    /// forced.
    pub fn of_start(cx: i32, cz: i32) -> Level {
        forced().unwrap_or_else(|| Level::pick(roll(chunk_key(cx, cz), cx, 0, cz, 0x5EED)))
    }

    /// The lower-case name `/dndhome desolation` takes.
    pub fn id(self) -> &'static str {
        match self {
            Level::Raided => "raided",
            Level::Abandoned => "abandoned",
            Level::Forsaken => "forsaken",
            Level::Overgrown => "overgrown",
        }
    }

    pub fn by_id(id: &str) -> Option<Level> {
        Self::ALL
            .into_iter()
            .find(|l| l.id().eq_ignore_ascii_case(id))
    }
}

/// The level `/dndhome desolation <level>` forces on every desolate settlement generated from now on (0: none).
static FORCED: AtomicU8 = AtomicU8::new(0);

/// `Desolation.force`: `None` goes back to rolling.
pub fn force(level: Option<Level>) {
    let n = level.map_or(0, |l| {
        Level::ALL.iter().position(|x| *x == l).unwrap() as u8 + 1
    });
    FORCED.store(n, Ordering::Relaxed);
}

pub fn forced() -> Option<Level> {
    match FORCED.load(Ordering::Relaxed) {
        0 => None,
        n => Level::ALL.get(n as usize - 1).copied(),
    }
}

/// `ChunkPos.toLong`.
pub fn chunk_key(cx: i32, cz: i32) -> i64 {
    (i64::from(cx) & 0xFFFF_FFFF) | ((i64::from(cz) & 0xFFFF_FFFF) << 32)
}

/// The chunk of a `ChunkPos.toLong` key.
pub fn chunk_of(key: i64) -> [i32; 2] {
    [key as i32, (key >> 32) as i32]
}

/// `MathHelper.hashCode(x, y, z)`.
pub fn hash3(x: i32, y: i32, z: i32) -> i64 {
    let mut l = i64::from(x.wrapping_mul(3_129_871))
        ^ i64::from(z).wrapping_mul(116_129_781)
        ^ i64::from(y);
    l = l
        .wrapping_mul(l)
        .wrapping_mul(42_317_861)
        .wrapping_add(l.wrapping_mul(11));
    l >> 16
}

/// `Desolation.roll`: a number in [0, 1) fixed by `salt`, the position and `k`, the same in every chunk.
pub fn roll(salt: i64, x: i32, y: i32, z: i32, k: i32) -> f32 {
    let mut h = hash3(x, y, z)
        ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64)
        ^ i64::from(k).wrapping_mul(0xC2B2_AE3D_27D4_EB4F_u64 as i64);
    h = (h ^ ((h as u64) >> 33) as i64).wrapping_mul(0xFF51_AFD7_ED55_8CCD_u64 as i64);
    h = (h ^ ((h as u64) >> 33) as i64).wrapping_mul(0xC4CE_B9FE_1A85_EC53_u64 as i64);
    h ^= ((h as u64) >> 33) as i64;
    ((h as u64) >> 40) as f32 / (1 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roll_is_in_range_and_stable() {
        for i in 0..100 {
            let r = roll(12345, i, -i, i * 3, 7);
            assert!((0.0..1.0).contains(&r));
            assert_eq!(r, roll(12345, i, -i, i * 3, 7));
        }
        assert_eq!(chunk_of(chunk_key(-5, 9)), [-5, 9]);
    }
}
