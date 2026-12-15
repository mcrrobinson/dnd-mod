//! What every enclave piece shares (Java `EnclavePiece`): built round an origin in world directions (nothing
//! is rotated), a position hash for shapes that need no random draw, and the helpers that clear the forest's
//! own trees, anchor things to the ground and place elves at home.

use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::builder::{Builder, Frame};
use crate::world::layout::canvas::{Canvas, Nbt, Pos, Probe};

pub const TALAN_LOOT: &str = "dndclasses:chests/elven_enclave_talan";
pub const HEART_LOOT: &str = "dndclasses:chests/elven_enclave_heart";

/// How far above its spot an elf may be moved to stand on higher ground.
pub const MAX_STEP_UP: i32 = 8;

pub const FLOWERS: [&str; 9] = [
    "minecraft:lily_of_the_valley",
    "minecraft:oxeye_daisy",
    "minecraft:azure_bluet",
    "minecraft:cornflower",
    "minecraft:allium",
    "minecraft:white_tulip",
    "minecraft:pink_tulip",
    "minecraft:blue_orchid",
    "minecraft:dandelion",
];

/// A repeatable 0-1 value for a local position of the piece with this seed (the same in every chunk).
pub fn noise(seed: i64, x: i32, y: i32, z: i32) -> f32 {
    let mut h = (seed as u64)
        ^ (i64::from(x) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (i64::from(y) as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (i64::from(z) as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h = (h ^ (h >> 31)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 29;
    (h >> 40) as f32 / (1_u64 << 24) as f32
}

/// Logs (`minecraft:logs` whose id ends in `_log`, not stripped), non-persistent leaves, vines and bee nests: the
/// forest's own trees, which ours replace. Our trees are built from wood (bark all round), never logs.
pub fn is_forest(p: &Probe) -> bool {
    if p.leaves {
        return !p.persistent;
    }
    let path = p.name.rsplit(':').next().unwrap_or("");
    if path.ends_with("_log") && !path.starts_with("stripped_") {
        return true;
    }
    p.name == "minecraft:vine" || p.name == "minecraft:bee_nest"
}

/// In `minecraft:logs` (by id: logs, wood, stems, hyphae).
pub fn is_log(name: &str) -> bool {
    name.ends_with("_log")
        || name.ends_with("_wood")
        || name.ends_with("_stem")
        || name.ends_with("_hyphae")
}

/// In `minecraft:dirt`.
pub fn is_dirt(name: &str) -> bool {
    matches!(
        name,
        "minecraft:dirt"
            | "minecraft:grass_block"
            | "minecraft:podzol"
            | "minecraft:coarse_dirt"
            | "minecraft:mycelium"
            | "minecraft:rooted_dirt"
            | "minecraft:moss_block"
            | "minecraft:pale_moss_block"
            | "minecraft:mud"
            | "minecraft:muddy_mangrove_roots"
    )
}

/// Whether an entity can stand in this block: nothing to collide with.
// TODO(horizon-api): no collision-shape read in PieceContext; open = air, liquids, replaceable plants, small
// flowers and torches.
pub fn is_open(p: &Probe) -> bool {
    if p.soft() {
        return true;
    }
    let n = p.name.as_str();
    FLOWERS.contains(&n)
        || n.ends_with("_sapling")
        || n.ends_with("_tulip")
        || n.ends_with("torch")
        || n.ends_with("_mushroom")
        || n.starts_with("minecraft:cave_vines")
        || matches!(
            n,
            "minecraft:sweet_berry_bush"
                | "minecraft:poppy"
                | "minecraft:rose_bush"
                | "minecraft:lilac"
                | "minecraft:peony"
                | "minecraft:sunflower"
                | "dndclasses:glimmercap"
                | "dndclasses:moonpetal"
        )
}

/// The enclave builder: a [`Builder`] round the piece's origin, plus the enclave helpers.
pub struct Eb<'a> {
    pub b: Builder<'a>,
    pub origin: Pos,
    pub seed: i64,
}

impl<'a> Eb<'a> {
    pub fn new(canvas: &'a mut dyn Canvas, origin: Pos, seed: i64) -> Self {
        Self {
            b: Builder::new(canvas, seed, Frame::World { origin }),
            origin,
            seed,
        }
    }

    pub fn noise(&self, x: i32, y: i32, z: i32) -> f32 {
        noise(self.seed, x, y, z)
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, state: BlockSpec) {
        self.b.set(x, y, z, state);
    }

    pub fn id(&mut self, x: i32, y: i32, z: i32, name: &'static str) {
        self.b.set(x, y, z, BlockSpec::new(name));
    }

    pub fn fill(&mut self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32, state: BlockSpec) {
        self.b.fill(x1, y1, z1, x2, y2, z2, state);
    }

    pub fn air(&mut self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32) {
        self.b.air(x1, y1, z1, x2, y2, z2);
    }

    /// The block id at local x/y/z, air outside this chunk.
    pub fn name(&mut self, x: i32, y: i32, z: i32) -> String {
        self.b
            .get(x, y, z)
            .map(|p| p.name)
            .unwrap_or_else(|| AIR.name.to_string())
    }

    /// Clears the forest's own trees (see [`is_forest`]) out of a local box.
    pub fn clear_forest(&mut self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32) {
        let cb = self.b.canvas.chunk_box();
        let [ox, oy, oz] = self.origin;
        for x in (ox + x1).max(cb.min[0])..=(ox + x2).min(cb.max[0]) {
            for z in (oz + z1).max(cb.min[2])..=(oz + z2).min(cb.max[2]) {
                for y in oy + y1..=oy + y2 {
                    if let Some(p) = self.b.canvas.probe([x, y, z])
                        && is_forest(&p)
                    {
                        self.b.canvas.set([x, y, z], AIR);
                    }
                }
            }
        }
    }

    /// Fills the gap under local x/y/z with `fill` down to solid ground (at most 24 blocks).
    pub fn anchor(&mut self, x: i32, y: i32, z: i32, fill: BlockSpec) {
        let bottom = self.b.canvas.min_y();
        for dy in (y - 24..y).rev() {
            let pos = self.b.pos(x, dy, z);
            if !self.b.canvas.contains(pos) || pos[1] <= bottom {
                return;
            }
            match self.b.canvas.probe(pos) {
                Some(p) if p.soft() || is_forest(&p) => {}
                _ => return,
            }
            self.b.canvas.set(pos, fill);
        }
    }

    /// Sets the ground block at y = 0 and fills any gap beneath it with dirt.
    pub fn ground(&mut self, x: i32, z: i32, top: BlockSpec) {
        self.set(x, 0, z, top);
        self.anchor(x, 0, z, BlockSpec::new("minecraft:dirt"));
    }

    /// A level patch of forest floor: grass on dirt, anything above it up to `clear` cleared away.
    pub fn lawn(&mut self, x1: i32, z1: i32, x2: i32, z2: i32, clear: i32) {
        for x in x1..=x2 {
            for z in z1..=z2 {
                self.ground(x, z, BlockSpec::new("minecraft:grass_block"));
                self.air(x, 1, z, x, clear, z);
            }
        }
    }

    pub fn flower(&mut self, x: i32, y: i32, z: i32) {
        let f = self.b.pick(&FLOWERS);
        self.id(x, y, z, f);
    }

    /// An elf of `id` standing at local x/y/z (or on higher ground just above it), at home there.
    pub fn elf(&mut self, x: i32, y: i32, z: i32, id: &str) {
        let stand = self.stand_y(x, y, z);
        let home = self.b.pos(x, stand, z);
        self.b
            .npc(x, stand, z, id, |nbt| home_attachment(nbt, home, None));
    }

    /// The lowest local y from `y` up (at most [`MAX_STEP_UP`] up) with room to stand; `y` if none.
    pub fn stand_y(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if !self.b.in_chunk(x, y, z) {
            return y;
        }
        for dy in 0..=MAX_STEP_UP {
            if self.open(x, y + dy, z) && self.open(x, y + dy + 1, z) {
                return y + dy;
            }
        }
        y
    }

    fn open(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.b.get(x, y, z).is_none_or(|p| is_open(&p))
    }
}

/// The `dndclasses:home` attachment settlement NPCs read (Java `SettlementNpcEntity.setHome(home[, range])`).
// TODO(merge): entities — SettlementNpcEntity (elves, tieflings) reads `home` {pos, range?}.
pub fn home_attachment(nbt: &mut Nbt, home: Pos, range: Option<i32>) {
    let mut value = Nbt::compound().with("pos", Nbt::pos(home));
    if let Some(range) = range {
        value.put("range", Nbt::Int(range));
    }
    crate::world::layout::place::attach(nbt, "home", value);
}
