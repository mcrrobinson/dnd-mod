//! Desolate settlements (Java `world/gen/Desolation`): abandoned copies of the settlements, built by the same
//! pieces with no one living in them. A desolate structure JSON sets `"desolate": true`; its pieces build
//! through [`NoEntities`], which drops every entity (residents, guards, mimics, frames, stands).
//! Afterwards [`super::withering`] wears the place down to its [`Level`]; the containers are emptied as the pieces
//! write them ([`strip_contents`]).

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

/// A level's chances (Java `DesolationLevel`'s fields): per block unless they say otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Grass blocks that are bare dirt, in patches.
    pub bare_ground: f32,
    /// Dirt, coarse dirt and paths that have grassed over, in patches.
    pub regrowth: f32,
    /// Wild plants that are dead. Crops always are.
    pub wild_die: f32,
    pub leaves_kept: f32,
    pub torches_kept: f32,
    pub lanterns_kept: f32,
    /// Campfires still burning. Candles and furnaces are always out.
    pub fires_lit: f32,
    pub glass_broken: f32,
    pub cracked: f32,
    pub mossy: f32,
    /// Air under a solid ceiling with a cobweb.
    pub cobwebs: f32,
    /// Holes knocked in a piece's walls and roof, on average for a piece `PIECE_SIZE` across, and their radius.
    pub breaches: f32,
    pub breach_min: f32,
    pub breach_max: f32,
    /// Holes through a piece's roof and floors, on average for a piece `PIECE_SIZE` across.
    pub floor_holes: f32,
    /// Doorways that have fallen in.
    pub doorways: f32,
    /// Blocks knocked out of a breach that lie on the ground below it.
    pub rubble: f32,
    pub carpets_tattered: f32,
    pub carpets_gone: f32,
    pub doors_broken: f32,
    /// Elven rope bridges that have fallen, each.
    pub bridges_fallen: f32,
    /// Grass blocks in the open with a flower or tall grass on them.
    pub flowers: f32,
    /// Air beside a wall with vines on it.
    pub vines: f32,
    /// Roof blocks in the open with moss or soil on them.
    pub roofs: f32,
    /// Floors with moss carpet on them.
    pub floor_moss: f32,
    /// Trees grown up inside, per chunk on average.
    pub trees: f32,
    /// How battered a settlement's outside is, 0 to 1 (a `Ruinable` piece's siege).
    pub siege: f32,
}

const NONE: Params = Params {
    bare_ground: 0.0,
    regrowth: 0.0,
    wild_die: 0.0,
    leaves_kept: 1.0,
    torches_kept: 1.0,
    lanterns_kept: 1.0,
    fires_lit: 0.0,
    glass_broken: 0.0,
    cracked: 0.0,
    mossy: 0.0,
    cobwebs: 0.0,
    breaches: 0.0,
    breach_min: 0.0,
    breach_max: 0.0,
    floor_holes: 0.0,
    doorways: 0.0,
    rubble: 0.0,
    carpets_tattered: 0.0,
    carpets_gone: 0.0,
    doors_broken: 0.0,
    bridges_fallen: 0.0,
    flowers: 0.0,
    vines: 0.0,
    roofs: 0.0,
    floor_moss: 0.0,
    trees: 0.0,
    siege: 0.0,
};

impl Level {
    /// The level's chances, as the Java's enum constants set them.
    pub fn params(self) -> Params {
        match self {
            Level::Raided => Params {
                bare_ground: 0.25,
                wild_die: 0.35,
                torches_kept: 0.35,
                lanterns_kept: 0.5,
                fires_lit: 0.35,
                glass_broken: 0.6,
                cracked: 0.15,
                breaches: 2.5,
                breach_min: 1.8,
                breach_max: 3.5,
                floor_holes: 0.8,
                doorways: 0.5,
                rubble: 0.6,
                carpets_tattered: 0.5,
                carpets_gone: 0.1,
                doors_broken: 0.5,
                bridges_fallen: 0.35,
                siege: 1.0,
                ..NONE
            },
            Level::Abandoned => Params {
                bare_ground: 0.08,
                wild_die: 0.05,
                torches_kept: 0.3,
                lanterns_kept: 0.6,
                glass_broken: 0.15,
                cracked: 0.08,
                mossy: 0.04,
                cobwebs: 0.03,
                breaches: 0.6,
                breach_min: 1.2,
                breach_max: 2.2,
                floor_holes: 0.2,
                doorways: 0.1,
                rubble: 0.3,
                carpets_tattered: 0.3,
                doors_broken: 0.1,
                bridges_fallen: 0.1,
                flowers: 0.04,
                siege: 0.2,
                ..NONE
            },
            Level::Forsaken => Params {
                bare_ground: 0.6,
                wild_die: 0.6,
                leaves_kept: 0.4,
                torches_kept: 0.15,
                lanterns_kept: 0.4,
                glass_broken: 0.35,
                cracked: 0.2,
                mossy: 0.05,
                cobwebs: 0.05,
                breaches: 1.5,
                breach_min: 1.5,
                breach_max: 3.0,
                floor_holes: 0.6,
                doorways: 0.35,
                rubble: 0.45,
                carpets_tattered: 0.7,
                carpets_gone: 0.15,
                doors_broken: 0.3,
                bridges_fallen: 0.3,
                siege: 0.55,
                ..NONE
            },
            Level::Overgrown => Params {
                regrowth: 0.5,
                torches_kept: 0.0,
                lanterns_kept: 0.2,
                glass_broken: 0.7,
                cracked: 0.25,
                mossy: 0.4,
                cobwebs: 0.1,
                breaches: 2.2,
                breach_min: 1.8,
                breach_max: 3.5,
                floor_holes: 1.0,
                doorways: 0.6,
                rubble: 0.5,
                carpets_tattered: 0.6,
                carpets_gone: 0.4,
                doors_broken: 0.6,
                bridges_fallen: 0.6,
                flowers: 0.2,
                vines: 0.15,
                roofs: 0.3,
                floor_moss: 0.08,
                trees: 0.35,
                siege: 0.7,
                ..NONE
            },
        }
    }
}

/// What a container's saved data loses in a desolate settlement (Java `Withering.witherBlock`: `setLootTable(null)`
/// and `Clearable.clear`; a hive keeps no bees). Returns whether anything was taken.
pub fn strip_contents(nbt: &mut Nbt) -> bool {
    const CONTENTS: [&str; 8] = [
        "LootTable",
        "LootTableSeed",
        "Items",
        "Book",
        "RecordItem",
        "item",
        "bees",
        "flower_pos",
    ];
    let Nbt::Compound(fields) = nbt else {
        return false;
    };
    let before = fields.len();
    fields.retain(|(k, _)| !CONTENTS.contains(&k.as_str()));
    fields.len() != before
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

thread_local! {
    /// The level of the desolate start placing a piece on this thread (Java `Desolation.LEVEL`).
    static PLACING: std::cell::Cell<Option<Level>> = const { std::cell::Cell::new(None) };
}

/// `Desolation.level()`: the level of the desolate start placing a piece on this thread, if any.
pub fn level() -> Option<Level> {
    PLACING.with(std::cell::Cell::get)
}

/// Runs `f` (a desolate piece placing itself) with [`level`] answering `level`.
pub fn placing<R>(level: Level, f: impl FnOnce() -> R) -> R {
    let before = PLACING.with(|p| p.replace(Some(level)));
    let r = f();
    PLACING.with(|p| p.set(before));
    r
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

/// `Desolation.patches`: smooth noise in [0, 1) over x/z, in blobs about `size` blocks across.
pub fn patches(salt: i64, x: i32, z: i32, size: i32, k: i32) -> f32 {
    let cx = x.div_euclid(size);
    let cz = z.div_euclid(size);
    let mut fx = (x - cx * size) as f32 / size as f32;
    let mut fz = (z - cz * size) as f32 / size as f32;
    fx = fx * fx * (3.0 - 2.0 * fx);
    fz = fz * fz * (3.0 - 2.0 * fz);
    let a = roll(salt, cx, 0, cz, k);
    let b = roll(salt, cx + 1, 0, cz, k);
    let c = roll(salt, cx, 0, cz + 1, k);
    let d = roll(salt, cx + 1, 0, cz + 1, k);
    let lerp = |t: f32, p: f32, q: f32| p + t * (q - p);
    let value = lerp(fz, lerp(fx, a, b), lerp(fx, c, d));
    // Interpolating flattens the spread towards 0.5: stretch it back out.
    ((value - 0.5) * 1.6 + 0.5).clamp(0.0, 0.999)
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

    #[test]
    fn patches_are_smooth_and_in_range() {
        for x in -20..20 {
            let p = patches(7, x, 3, 6, 2);
            assert!((0.0..1.0).contains(&p));
            assert!((p - patches(7, x + 1, 3, 6, 2)).abs() < 0.5);
        }
    }

    #[test]
    fn levels_keep_the_java_numbers() {
        assert_eq!(Level::Raided.params().breach_max, 3.5);
        assert_eq!(Level::Overgrown.params().torches_kept, 0.0);
        assert_eq!(Level::Abandoned.params().leaves_kept, 1.0);
        let mut chest = Nbt::compound()
            .with("id", Nbt::str("minecraft:chest"))
            .with("LootTable", Nbt::str("x"));
        assert!(strip_contents(&mut chest));
        assert!(chest.get("id").is_some() && chest.get("LootTable").is_none());
    }
}
