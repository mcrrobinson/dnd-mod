//! What the drow and duergar settlements share: the `UnderdarkPiece` fields (centre, front, seed) and how they're
//! saved, the structure sets they keep clear of, the Java `StructureProximity.nearGenerating` check, and the
//! obstacle and trap stand-ins until the d20 package merges.

use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::{Builder, Frame};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::{Dir, Rotation};
use crate::world::layout::obstacles::Tier;
use crate::world::layout::site::{Cell, Heightmap, Site};
use crate::world::layout::spread::{RandomSpread, SpreadType};
use crate::world::layout::PieceData;

/// `dndclasses:rift_landings`.
// TODO(merge): rift — the rift package owns this set; move it there when it merges.
pub const RIFT_LANDINGS: RandomSpread = RandomSpread {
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

/// The Underdark's generator reaches down to y -256; anything that doesn't isn't it.
pub fn underdark_generator(site: &dyn Site) -> bool {
    site.min_y() <= super::super::BOTTOM_Y + 16
}

/// `StructureProximity.nearGenerating` for the rift landings: a landing always generates where its set starts
/// (it carves its own floor if it finds none), so its starts are enough.
pub fn near_rift_landing(site: &dyn Site, radius: i32) -> bool {
    let [cx, cz] = site.chunk();
    RIFT_LANDINGS.near(site.seed(), cx, cz, radius)
}

/// `StructureProximity.nearGenerating`: whether `set` starts within `radius` chunks (square) of this chunk at a
/// chunk where `generates` (the other structure's own site check, run on that chunk) passes.
pub fn near_generating(
    site: &mut dyn Site,
    set: &RandomSpread,
    radius: i32,
    generates: fn(&mut dyn Site) -> bool,
) -> bool {
    let [cx, cz] = site.chunk();
    let seed = site.seed();
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            if !set.starts_at(seed, cx + dx, cz + dz) {
                continue;
            }
            // TODO(merge): the Java also asked whether the other structure's biomes allow it there; a site only
            // answers for its own structure's biomes.
            let mut there = ChunkSite {
                inner: &mut *site,
                chunk: [cx + dx, cz + dz],
            };
            if generates(&mut there) {
                return true;
            }
        }
    }
    false
}

/// A site seen from another chunk, for running another structure's site check there.
struct ChunkSite<'a> {
    inner: &'a mut dyn Site,
    chunk: [i32; 2],
}

impl Site for ChunkSite<'_> {
    fn chunk(&self) -> [i32; 2] {
        self.chunk
    }
    fn seed(&self) -> i64 {
        self.inner.seed()
    }
    fn sea_level(&self) -> i32 {
        self.inner.sea_level()
    }
    fn min_y(&self) -> i32 {
        self.inner.min_y()
    }
    fn max_y(&self) -> i32 {
        self.inner.max_y()
    }
    fn height(&mut self, x: i32, z: i32, kind: Heightmap) -> i32 {
        self.inner.height(x, z, kind)
    }
    fn biome_ok(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.inner.biome_ok(x, y, z)
    }
    fn solid_column(&mut self, x: i32, z: i32) -> Vec<bool> {
        self.inner.solid_column(x, z)
    }
    fn column(&mut self, x: i32, z: i32) -> Vec<Cell> {
        self.inner.column(x, z)
    }
    fn flag(&self, key: &str) -> bool {
        self.inner.flag(key)
    }
    // The other check gets its own chunk random in the Java; these checks draw none.
    fn next_long(&mut self) -> i64 {
        0
    }
    fn next_int_bound(&mut self, _bound: i32) -> i32 {
        0
    }
    fn next_float(&mut self) -> f32 {
        0.0
    }
    fn next_double(&mut self) -> f64 {
        0.0
    }
    fn next_boolean(&mut self) -> bool {
        false
    }
}

/// The fields of a Java `UnderdarkPiece` (an `OrientedPiece`): built round `center`, written facing south and
/// turned to face `front`, from its own seed. Saved as `Center`, `Front` and `Seed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Oriented {
    pub center: Pos,
    pub front: Dir,
    pub seed: i64,
}

impl Oriented {
    pub fn new(center: Pos, front: Dir, seed: i64) -> Self {
        Self { center, front, seed }
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        Ok(Self {
            center: f.get_pos("Center")?,
            front: Dir::from_horizontal(f.get_int("Front")?),
            seed: f.get_long("Seed")?,
        })
    }

    pub fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center)
            .int("Front", self.front.horizontal())
            .long("Seed", self.seed);
    }

    pub fn frame(&self) -> Frame {
        Frame::oriented(self.center, self.front)
    }

    /// The world position of local (a, y, b) (`OrientedPiece.at`).
    pub fn at(&self, a: i32, y: i32, b: i32) -> Pos {
        self.frame().pos(a, y, b)
    }

    /// The box between two local corners (`OrientedPiece.box`).
    pub fn bbox(&self, a1: i32, y1: i32, b1: i32, a2: i32, y2: i32, b2: i32) -> BBox {
        self.frame().bbox([a1, y1, b1], [a2, y2, b2])
    }

    /// A builder for one chunk's slice, on the piece's seed.
    pub fn builder<'a>(&self, c: &'a mut dyn Canvas) -> Builder<'a> {
        Builder::new(c, self.seed, self.frame())
    }
}

/// `OrientedPiece.rotation(front)`.
pub fn rotation(front: Dir) -> Rotation {
    Rotation::from_south(front)
}

/// `ObstaclePlacer.place`: one sealed obstacle block (its id is the obstacle type's) at local a/y/b, written
/// unturned like the Java's.
pub fn obstacle(b: &mut Builder<'_>, a: i32, y: i32, c: i32, block: &'static str, tier: Tier, critical: bool, group: i64) {
    let pos = b.pos(a, y, c);
    if !b.canvas.contains(pos) {
        return;
    }
    b.set_world(pos, BlockSpec::new(block));
    // TODO(merge): d20 — configure the obstacle's block entity: ObstacleBlockEntity.configure(tier, critical,
    // groupSeed).
    let _ = (tier, critical, group);
}

/// The obstacle blocks the settlements place.
pub const DREAD_WARD: &str = "dndclasses:dread_ward";
pub const LESSER_ARCANE_SEAL: &str = "dndclasses:lesser_arcane_seal";
pub const LOCKED_DOOR: &str = "dndclasses:locked_door";

/// Java `Math.round(double)` to an int.
pub fn round(x: f64) -> i32 {
    (x + 0.5).floor() as i32
}

/// Java `MathHelper.wrapDegrees(double)`.
pub fn wrap_degrees(d: f64) -> f64 {
    let mut d = d % 360.0;
    if d >= 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

/// `Direction.Type.HORIZONTAL` order (north, east, south, west), and `.random(random)`.
pub const HORIZONTAL_NESW: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];

/// `Direction.fromVector(dx, 0, dz)`: the unit direction, or `None`.
pub fn from_vector(dx: i32, dz: i32) -> Option<Dir> {
    match (dx, dz) {
        (1, 0) => Some(Dir::East),
        (-1, 0) => Some(Dir::West),
        (0, 1) => Some(Dir::South),
        (0, -1) => Some(Dir::North),
        _ => None,
    }
}

/// A barrel standing upright (`PieceBlocks.facing(Blocks.BARREL, Direction.UP)`).
pub const BARREL_UP: BlockSpec = BlockSpec::new("minecraft:barrel").with("facing", "up");
