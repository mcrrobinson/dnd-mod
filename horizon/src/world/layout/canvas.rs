//! What a piece builds into: the Java `StructureWorldAccess` + chunk box, cut down to what the pieces use.
//! The Horizon side implements [`Canvas`] over a `PieceContext`; tests use [`Recorder`].

use super::block::BlockSpec;
use std::collections::HashMap;

pub type Pos = [i32; 3];

pub fn add(a: Pos, b: Pos) -> Pos {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `BlockPos.asLong`: x in the top 26 bits, z in the next 26, y in the low 12.
pub fn as_long(x: i32, y: i32, z: i32) -> i64 {
    ((i64::from(x) & 0x3FF_FFFF) << 38)
        | (i64::from(y) & 0xFFF)
        | ((i64::from(z) & 0x3FF_FFFF) << 12)
}

pub fn up(p: Pos, n: i32) -> Pos {
    [p[0], p[1] + n, p[2]]
}

/// An inclusive block box (vanilla `BlockBox`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BBox {
    pub min: Pos,
    pub max: Pos,
}

impl BBox {
    pub fn new(min: Pos, max: Pos) -> Self {
        Self { min, max }
    }

    /// The box spanning two corners in any order (`BlockBox.create`).
    pub fn corners(a: Pos, b: Pos) -> Self {
        Self {
            min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
            max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
        }
    }

    pub fn contains(&self, p: Pos) -> bool {
        (0..3).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i])
    }

    pub fn intersects(&self, o: &BBox) -> bool {
        (0..3).all(|i| self.max[i] >= o.min[i] && self.min[i] <= o.max[i])
    }

    pub fn encapsulate(&mut self, o: &BBox) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(o.min[i]);
            self.max[i] = self.max[i].max(o.max[i]);
        }
    }
}

/// A small NBT tree for the entities and block entities a piece places; the Horizon side turns it into a
/// `Compound`.
#[derive(Clone, Debug, PartialEq)]
pub enum Nbt {
    Byte(i8),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Str(String),
    List(Vec<Nbt>),
    IntArray(Vec<i32>),
    Compound(Vec<(String, Nbt)>),
}

impl Nbt {
    pub fn compound() -> Self {
        Nbt::Compound(Vec::new())
    }

    /// This compound with `key` set (appended; a compound only).
    pub fn with(mut self, key: &str, value: Nbt) -> Self {
        self.put(key, value);
        self
    }

    pub fn put(&mut self, key: &str, value: Nbt) {
        if let Nbt::Compound(entries) = self {
            entries.retain(|(k, _)| k != key);
            entries.push((key.to_string(), value));
        }
    }

    pub fn get(&self, key: &str) -> Option<&Nbt> {
        match self {
            Nbt::Compound(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn str(s: &str) -> Self {
        Nbt::Str(s.to_string())
    }

    pub fn pos(p: Pos) -> Self {
        Nbt::IntArray(p.to_vec())
    }
}

/// What a read of the world found at a position, enough for the pieces' "build down to the ground" loops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub name: String,
    pub air: bool,
    /// Holds a liquid (a liquid block, or a waterlogged one).
    pub fluid: bool,
    /// In `minecraft:replaceable` (grass, flowers, snow layers, vines...).
    pub replaceable: bool,
    pub leaves: bool,
    /// Leaves with `persistent=true` (placed by a structure or a player, not grown).
    pub persistent: bool,
    /// Renders as a full solid block (stands in for "solid top face" and "has a collision shape" tests).
    pub solid: bool,
}

impl Probe {
    /// Air, liquid or replaceable: the Java `!isAir && fluid.isEmpty && !isReplaceable` test negated.
    pub fn soft(&self) -> bool {
        self.air || self.fluid || self.replaceable
    }
}

/// One chunk's slice of the world, as a piece sees it. Writes outside [`Canvas::chunk_box`] are skipped.
pub trait Canvas {
    fn chunk_box(&self) -> BBox;
    fn min_y(&self) -> i32;
    /// Writes `block` at `pos` (in this chunk; otherwise nothing).
    fn set(&mut self, pos: Pos, block: BlockSpec);
    /// What's at `pos`, or `None` outside this chunk.
    fn probe(&mut self, pos: Pos) -> Option<Probe>;
    /// Heightmap read: the first free y above the `WORLD_SURFACE_WG`/`OCEAN_FLOOR_WG`-like surface at x/z.
    fn surface(&mut self, x: i32, z: i32, ocean_floor: bool) -> Option<i32>;
    /// Heightmap read: the first free y above the `MOTION_BLOCKING_NO_LEAVES` surface at x/z.
    fn surface_no_leaves(&mut self, x: i32, z: i32) -> Option<i32> {
        self.surface(x, z, false)
    }
    /// Puts block entity data (merged over the block entity the block made) at `pos`.
    fn block_entity(&mut self, pos: Pos, nbt: Nbt);
    /// Queues an entity (`id`, `Pos` and the rest of its saved NBT).
    fn entity(&mut self, nbt: Nbt);

    fn contains(&self, pos: Pos) -> bool {
        self.chunk_box().contains(pos)
    }
}

/// A canvas that records everything (tests, and site previews): one big "chunk".
#[derive(Debug)]
pub struct Recorder {
    pub area: BBox,
    pub blocks: HashMap<Pos, BlockSpec>,
    pub block_entities: HashMap<Pos, Nbt>,
    pub entities: Vec<Nbt>,
    /// The ground: everything at or below this y is stone unless written.
    pub ground: i32,
}

impl Recorder {
    pub fn new(area: BBox, ground: i32) -> Self {
        Self {
            area,
            blocks: HashMap::new(),
            block_entities: HashMap::new(),
            entities: Vec::new(),
            ground,
        }
    }

    /// Every distinct block id written.
    pub fn names(&self) -> std::collections::BTreeSet<&'static str> {
        self.blocks.values().map(|b| b.name).collect()
    }
}

impl Canvas for Recorder {
    fn chunk_box(&self) -> BBox {
        self.area
    }
    fn min_y(&self) -> i32 {
        -64
    }
    fn set(&mut self, pos: Pos, block: BlockSpec) {
        if self.area.contains(pos) {
            self.blocks.insert(pos, block);
            self.block_entities.remove(&pos);
        }
    }
    fn probe(&mut self, pos: Pos) -> Option<Probe> {
        if !self.area.contains(pos) {
            return None;
        }
        let block = self
            .blocks
            .get(&pos)
            .copied()
            .unwrap_or(if pos[1] <= self.ground {
                BlockSpec::new("minecraft:stone")
            } else {
                super::block::AIR
            });
        Some(Probe {
            name: block.name.to_string(),
            air: block.name == "minecraft:air",
            fluid: block.name == "minecraft:water",
            replaceable: false,
            leaves: block.name.ends_with("_leaves"),
            persistent: block.prop("persistent") == Some("true"),
            solid: block.name != "minecraft:air" && block.name != "minecraft:water",
        })
    }
    fn surface(&mut self, _x: i32, _z: i32, _ocean_floor: bool) -> Option<i32> {
        Some(self.ground + 1)
    }
    fn block_entity(&mut self, pos: Pos, nbt: Nbt) {
        if self.area.contains(pos) {
            self.block_entities.insert(pos, nbt);
        }
    }
    fn entity(&mut self, nbt: Nbt) {
        self.entities.push(nbt);
    }
}
