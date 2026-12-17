//! Dwarven fortresses (Java `world/gen/fortress`): a great gate on a mountainside opening onto a pillared hall
//! carved into the rock, with a throne room and treasury at its end and forges, barracks, mead halls and mines
//! off its sides, laid out afresh for every fortress (Java `FortressPlanner`), then clad in rock where the
//! mountain is too thin to cover them (`CladdingPiece`).
//!
//! The rooms are `FacingPiece`s: local x across the front, z from the front edge (z = 0, where you come in) to
//! the back, y = 0 the floor, states written as if the piece faced north.

mod cladding;
mod rooms;

use super::block::{BlockSpec, lantern};
use super::builder::{Builder, Frame, box_from, item_stack};
use super::canvas::{BBox, Canvas, Nbt, Pos, up};
use super::desolation::NoEntities;
use super::dir::{Axis, Dir};
use super::families::{
    CHISELED_RUNIC_DEEPSLATE_BRICKS, GOLD_VEINED_PILLAR, RUNIC_DEEPSLATE_BRICKS,
};
use super::place;
use super::site::{Columns, Site};
use super::withering::{OwnRuin, Ruin};
use super::{Piece, PieceData, Start, StructureDef};
use cladding::CladdingPiece;
use std::sync::Arc;

pub const DWARVEN_FORTRESS: StructureDef = StructureDef {
    name: "dwarven_fortress",
    blocks: BLOCKS,
    locate,
    load,
};

const RUNIC: super::block::Family = RUNIC_DEEPSLATE_BRICKS;
const OUT: Dir = Dir::South;
const IN: Dir = Dir::North;
/// Chance that a chest in a fortress is really a mimic.
const MIMIC_CHANCE: f32 = 0.1;
/// How far down a floor gets propped up over caves and cliffs.
const MAX_FOUNDATION: i32 = 24;

const TREASURY: &str = "dndclasses:chests/dwarven_fortress_treasury";
const FORGE: &str = "dndclasses:chests/dwarven_fortress_forge";
const BARRACKS: &str = "dndclasses:chests/dwarven_fortress_barracks";
const BREWHALL: &str = "dndclasses:chests/dwarven_fortress_brewhall";
const MINE: &str = "dndclasses:chests/dwarven_fortress_mine";
const REAGENTS: &str = "dndclasses:chests/dwarven_fortress_reagents";

const RUNIC_COLUMN: &str = "dndclasses:runic_column";
const RUNIC_CORBEL: &str = "dndclasses:runic_corbel";
const CLAN_CREST: &str = "dndclasses:clan_crest";
const ANCESTOR_STATUE: &str = "dndclasses:ancestor_statue";
const ALE_KEG_WALL: &str = "dndclasses:ale_keg_wall";
const COIN_PILE: &str = "dndclasses:treasury_coin_pile";
const MITHRAL_LATTICE: &str = "dndclasses:mithral_lattice";
const WAYSTONE: &str = "dndclasses:waystone";
const VERTICAL_SLAB: &str = "dndclasses:runic_deepslate_brick_vertical_slab";
const WANTED_POSTER: &str = "dndclasses:wanted_poster";
const TAVERN_TABLE: &str = "dndclasses:dark_oak_tavern_table";
const TAVERN_BENCH: &str = "dndclasses:dark_oak_tavern_bench";

/// Every block a fortress places.
const BLOCKS: &[&str] = &[
    "dndclasses:clockwork_door",
    "dndclasses:alchemical_seal",
    "dndclasses:collapsed_passage",
    "minecraft:air",
    "minecraft:polished_deepslate",
    "minecraft:cobbled_deepslate",
    "minecraft:cracked_deepslate_bricks",
    "minecraft:deepslate_tiles",
    "minecraft:deepslate_bricks",
    "minecraft:deepslate_tile_stairs",
    "minecraft:deepslate",
    "minecraft:tuff",
    "minecraft:gold_block",
    "minecraft:gilded_blackstone",
    "minecraft:campfire",
    "minecraft:iron_chain",
    "minecraft:lantern",
    "minecraft:yellow_candle",
    "minecraft:red_carpet",
    "minecraft:iron_bars",
    "minecraft:ochre_froglight",
    "minecraft:dark_oak_slab",
    "minecraft:dark_oak_stairs",
    "minecraft:dark_oak_planks",
    "minecraft:dark_oak_log",
    "minecraft:flower_pot",
    "minecraft:chest",
    "minecraft:barrel",
    "minecraft:emerald_block",
    "minecraft:diamond_block",
    "minecraft:amethyst_block",
    "minecraft:amethyst_cluster",
    "minecraft:lava",
    "minecraft:magma_block",
    "minecraft:blast_furnace",
    "minecraft:smoker",
    "minecraft:anvil",
    "minecraft:chipped_anvil",
    "minecraft:damaged_anvil",
    "minecraft:smithing_table",
    "minecraft:stonecutter",
    "minecraft:grindstone",
    "minecraft:lava_cauldron",
    "minecraft:spruce_planks",
    "minecraft:spruce_fence",
    "minecraft:polished_blackstone_bricks",
    "minecraft:white_bed",
    "minecraft:red_bed",
    "minecraft:blue_bed",
    "minecraft:gray_bed",
    "minecraft:brown_bed",
    "minecraft:black_bed",
    "minecraft:red_wall_banner",
    "minecraft:blue_wall_banner",
    "minecraft:black_wall_banner",
    "minecraft:purple_wall_banner",
    "minecraft:yellow_wall_banner",
    "minecraft:orange_wall_banner",
    "minecraft:rail",
    "minecraft:crafting_table",
    "minecraft:deepslate_iron_ore",
    "minecraft:deepslate_gold_ore",
    "minecraft:deepslate_copper_ore",
    "minecraft:deepslate_coal_ore",
    "minecraft:deepslate_lapis_ore",
    "minecraft:deepslate_redstone_ore",
    "minecraft:deepslate_emerald_ore",
    "minecraft:deepslate_diamond_ore",
    // Cladding.
    "minecraft:grass_block",
    "minecraft:dirt",
    "minecraft:snow_block",
    "minecraft:gravel",
    "minecraft:calcite",
    "minecraft:andesite",
    "minecraft:stone",
    "minecraft:granite",
    "minecraft:diorite",
    // The mod's own.
    "dndclasses:runic_deepslate_bricks",
    "dndclasses:runic_deepslate_brick_stairs",
    "dndclasses:runic_deepslate_brick_slab",
    "dndclasses:runic_deepslate_brick_wall",
    "dndclasses:chiseled_runic_deepslate_bricks",
    "dndclasses:gold_veined_pillar",
    "dndclasses:forge_bricks",
    "dndclasses:forge_brick_stairs",
    "dndclasses:forge_brick_slab",
    RUNIC_COLUMN,
    RUNIC_CORBEL,
    CLAN_CREST,
    ANCESTOR_STATUE,
    ALE_KEG_WALL,
    COIN_PILE,
    MITHRAL_LATTICE,
    WAYSTONE,
    VERTICAL_SLAB,
    WANTED_POSTER,
    TAVERN_TABLE,
    TAVERN_BENCH,
];

/// The rooms of a fortress, each one `FacingPiece` (Java piece types `dwarven_<kind>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Gate,
    Hall,
    ThroneRoom,
    Treasury,
    Corridor,
    Forge,
    Barracks,
    Brewhall,
    Mine,
}

impl Room {
    const ALL: [Room; 9] = [
        Room::Gate,
        Room::Hall,
        Room::ThroneRoom,
        Room::Treasury,
        Room::Corridor,
        Room::Forge,
        Room::Barracks,
        Room::Brewhall,
        Room::Mine,
    ];

    fn name(self) -> &'static str {
        match self {
            Room::Gate => "gate",
            Room::Hall => "great_hall",
            Room::ThroneRoom => "throne_room",
            Room::Treasury => "treasury",
            Room::Corridor => "corridor",
            Room::Forge => "forge",
            Room::Barracks => "barracks",
            Room::Brewhall => "brewhall",
            Room::Mine => "mine",
        }
    }

    /// Local width, height and depth (the hall's depth depends on its bays).
    fn size(self) -> (i32, i32, i32) {
        match self {
            Room::Gate => (rooms::GATE_WIDTH, rooms::GATE_HEIGHT, rooms::GATE_DEPTH),
            Room::Hall => (rooms::HALL_WIDTH, rooms::HALL_HEIGHT, 0),
            Room::ThroneRoom => (19, 15, 17),
            Room::Treasury => (13, 7, 11),
            Room::Corridor => (5, 6, 5),
            Room::Forge => (13, 9, 13),
            Room::Barracks => (13, 8, 13),
            Room::Brewhall => (13, 9, 13),
            Room::Mine => (13, 10, 13),
        }
    }
}

/// One room of a fortress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FortressPiece {
    pub room: Room,
    pub bbox: BBox,
    pub facing: Dir,
    pub seed: i64,
    pub desolate: bool,
}

impl FortressPiece {
    /// `Room.create(random, front, facing)`: a box of the room's size with its front edge centred on `front`.
    fn create(
        site: &mut dyn Site,
        room: Room,
        front: Pos,
        facing: Dir,
        depth: i32,
        desolate: bool,
    ) -> Self {
        let (w, h, d) = room.size();
        let d = if room == Room::Hall { depth } else { d };
        FortressPiece {
            room,
            bbox: box_from(front, facing, w, h, d),
            facing,
            seed: site.next_long(),
            desolate,
        }
    }

    fn frame(&self) -> Frame {
        Frame::Facing {
            bbox: self.bbox,
            facing: self.facing,
        }
    }

    fn along_z(&self) -> bool {
        matches!(self.facing, Dir::North | Dir::South)
    }

    /// Local size across the front.
    pub fn width(&self) -> i32 {
        if self.along_z() {
            self.bbox.max[0] - self.bbox.min[0] + 1
        } else {
            self.bbox.max[2] - self.bbox.min[2] + 1
        }
    }

    /// Local size from front to back.
    pub fn depth(&self) -> i32 {
        if self.along_z() {
            self.bbox.max[2] - self.bbox.min[2] + 1
        } else {
            self.bbox.max[0] - self.bbox.min[0] + 1
        }
    }

    pub fn world_pos(&self, x: i32, y: i32, z: i32) -> Pos {
        self.frame().pos(x, y, z)
    }

    /// Where the next piece back starts: the floor block just behind the middle of the back wall.
    pub fn back_center(&self) -> Pos {
        self.world_pos(self.width() / 2, 0, self.depth())
    }

    /// The real direction of a step from local (x, z) to (x + dx, z + dz).
    pub fn world_direction(&self, dx: i32, dz: i32) -> Dir {
        let a = self.world_pos(0, 0, 0);
        let b = self.world_pos(dx, 0, dz);
        match (b[0] - a[0], b[2] - a[2]) {
            (x, _) if x > 0 => Dir::East,
            (x, _) if x < 0 => Dir::West,
            (_, z) if z > 0 => Dir::South,
            _ => Dir::North,
        }
    }
}

/// The whole fortress builder: the shared `Builder` plus the fortress helpers (Java `FortressPiece.Builder`).
pub(crate) struct Fb<'a> {
    pub b: Builder<'a>,
    desolate: bool,
}

impl<'a> std::ops::Deref for Fb<'a> {
    type Target = Builder<'a>;
    fn deref(&self) -> &Builder<'a> {
        &self.b
    }
}

impl std::ops::DerefMut for Fb<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.b
    }
}

/// The fortress stonework: mostly Runic Deepslate Bricks, with plain, cracked and tiled deepslate among them.
fn masonry(b: &mut Builder) -> BlockSpec {
    let r = b.next_float();
    BlockSpec::new(if r < 0.08 {
        "minecraft:cracked_deepslate_bricks"
    } else if r < 0.16 {
        "minecraft:deepslate_tiles"
    } else if r < 0.36 {
        "minecraft:deepslate_bricks"
    } else {
        RUNIC.base
    })
}

fn chiseled_runic() -> BlockSpec {
    CHISELED_RUNIC_DEEPSLATE_BRICKS.base()
}

fn bs(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

impl Fb<'_> {
    /// The usual room: the whole box walled in fortress masonry, a floor at y = 0 propped up from below, and
    /// the inside hollowed out.
    fn shell(&mut self, width: i32, height: i32, depth: i32, floor: BlockSpec) {
        for x in 0..width {
            for z in 0..depth {
                self.foundation(x, z);
                let edge = x == 0 || z == 0 || x == width - 1 || z == depth - 1;
                self.set(
                    x,
                    0,
                    z,
                    if edge {
                        bs("minecraft:polished_deepslate")
                    } else {
                        floor
                    },
                );
                for y in 1..height {
                    if edge || y == height - 1 {
                        let s = if y == 1 && edge {
                            RUNIC.base()
                        } else {
                            masonry(&mut self.b)
                        };
                        self.set(x, y, z, s);
                    } else {
                        self.set(x, y, z, super::block::AIR);
                    }
                }
            }
        }
    }

    /// Props the floor up with cobbled deepslate wherever there's air or liquid under it.
    fn foundation(&mut self, x: i32, z: i32) {
        self.prop_up(
            x,
            0,
            z,
            bs("minecraft:cobbled_deepslate"),
            MAX_FOUNDATION,
            false,
        );
    }

    /// A doorway through a wall at z, centred on x, framed in chiseled runic brick.
    fn doorway(&mut self, cx: i32, z: i32, width: i32, height: i32) {
        let x1 = cx - width / 2;
        let x2 = x1 + width - 1;
        self.air(x1, 1, z, x2, height, z);
        self.fill(x1 - 1, 1, z, x1 - 1, height, z, chiseled_runic());
        self.fill(x2 + 1, 1, z, x2 + 1, height, z, chiseled_runic());
        self.fill(
            x1 - 1,
            height + 1,
            z,
            x2 + 1,
            height + 1,
            z,
            chiseled_runic(),
        );
        self.arch_top(x1, x2, height, z);
    }

    /// Steps the top corners of an opening in towards the middle with upside-down stairs.
    fn arch_top(&mut self, x1: i32, x2: i32, height: i32, z: i32) {
        if x2 - x1 >= 4 {
            self.set(x1, height, z, RUNIC.base());
            self.set(x2, height, z, RUNIC.base());
            self.set(x1 + 1, height, z, RUNIC.stairs(Dir::West, true));
            self.set(x2 - 1, height, z, RUNIC.stairs(Dir::East, true));
            self.set(x1, height - 1, z, RUNIC.stairs(Dir::West, true));
            self.set(x2, height - 1, z, RUNIC.stairs(Dir::East, true));
        } else if x2 - x1 >= 2 {
            self.set(x1, height, z, RUNIC.stairs(Dir::West, true));
            self.set(x2, height, z, RUNIC.stairs(Dir::East, true));
        }
    }

    /// Fills a local box with one sealed obstacle group. The group seed is drawn either way.
    fn obstacle(&mut self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32, kind: Obstacle) {
        let group_seed = self.next_long();
        let (id, tier) = match kind {
            Obstacle::ClockworkDoor => (
                crate::obstacles::craft::CLOCKWORK_DOOR_ID,
                crate::obstacles::Tier::Hard,
            ),
            Obstacle::AlchemicalSeal => (
                crate::obstacles::craft::ALCHEMICAL_SEAL_ID,
                crate::obstacles::Tier::Medium,
            ),
            Obstacle::CollapsedPassage => (
                crate::obstacles::physical::COLLAPSED_PASSAGE_ID,
                crate::obstacles::Tier::Medium,
            ),
        };
        for y in y1.min(y2)..=y1.max(y2) {
            for x in x1.min(x2)..=x1.max(x2) {
                for z in z1.min(z2)..=z1.max(z2) {
                    let pos = self.pos(x, y, z);
                    crate::obstacles::placer::place(
                        self.b.canvas,
                        pos,
                        id,
                        tier,
                        false,
                        group_seed,
                    );
                }
            }
        }
    }

    /// A gold-veined pillar on a chiseled runic base, with a gold capital under a chiseled runic cap, and
    /// stairs stepping it out on every side except those in `skip` (local directions).
    fn column(&mut self, x: i32, z: i32, top: i32, skip: &[Dir]) {
        self.set(x, 1, z, chiseled_runic());
        self.fill(x, 2, z, x, top - 2, z, GOLD_VEINED_PILLAR.pillar(Axis::Y));
        self.set(x, top - 1, z, bs("minecraft:gold_block"));
        self.set(x, top, z, chiseled_runic());
        for d in HORIZONTAL {
            if skip.contains(&d) {
                continue;
            }
            let sx = x + d.dx();
            // Local z runs the other way to the direction's z: local NORTH is +z.
            let sz = z - d.dz();
            self.set(sx, 1, sz, RUNIC.stairs(d.opposite(), false));
            self.set(sx, top - 1, sz, RUNIC.stairs(d.opposite(), true));
        }
    }

    /// Runic Columns from y1 to y2 at x/z: a base, shaft and capital.
    fn runic_column(&mut self, x: i32, y1: i32, y2: i32, z: i32) {
        for y in y1..=y2 {
            let (above, below) = (y < y2, y > y1);
            let part = match (above, below) {
                (true, true) => "shaft",
                (true, false) => "base",
                (false, true) => "capital",
                (false, false) => "single",
            };
            self.set(x, y, z, bs(RUNIC_COLUMN).with("part", part));
        }
    }

    fn corbel(&mut self, x: i32, y: i32, z: i32, facing: Dir) {
        self.set(x, y, z, bs(RUNIC_CORBEL).facing(facing));
    }

    fn crest(&mut self, x: i32, y: i32, z: i32, facing: Dir) {
        self.set(x, y, z, bs(CLAN_CREST).facing(facing));
    }

    fn ancestor(&mut self, x: i32, y: i32, z: i32, facing: Dir) {
        self.set(x, y, z, bs(ANCESTOR_STATUE).facing(facing));
    }

    /// A chandelier hanging from the ceiling at y = top: a chain, a gold boss and four arms with candles on
    /// top and lanterns beneath.
    fn chandelier(&mut self, x: i32, top: i32, z: i32, drop: i32) {
        let mut y = top - 1;
        while y > top - drop {
            self.set(x, y, z, bs("minecraft:iron_chain"));
            y -= 1;
        }
        let y = top - drop;
        self.set(x, y, z, bs("minecraft:gold_block"));
        self.set(x, y - 1, z, lantern(true));
        for d in HORIZONTAL {
            let (ax, az) = (x + d.dx(), z + d.dz());
            self.set(ax, y, az, RUNIC.slab(false));
            let candle = self.candle();
            self.set(ax, y + 1, az, candle);
            let (ox, oz) = (x + d.dx() * 2, z + d.dz() * 2);
            self.set(ox, y, oz, RUNIC.slab(false));
            self.set(ox, y - 1, oz, lantern(true));
        }
    }

    fn candle(&mut self) -> BlockSpec {
        let n = 1 + self.next_int(3);
        bs("minecraft:yellow_candle")
            .int("candles", n)
            .flag("lit", true)
    }

    /// A brazier: a lit campfire on a gilded plinth.
    fn brazier(&mut self, x: i32, y: i32, z: i32) {
        self.set(x, y, z, bs("minecraft:gilded_blackstone"));
        self.set(x, y + 1, z, bs("minecraft:campfire"));
    }

    /// A chest that is a mimic one time in ten.
    fn chest(&mut self, x: i32, y: i32, z: i32, facing: Dir, table: &str) {
        if self.chance(MIMIC_CHANCE) {
            if self.desolate {
                // No mimic in an abandoned settlement, just the chest it would have sat in.
                self.set(x, y, z, bs("minecraft:chest").facing(facing));
            } else {
                self.b.mimic(x, y, z, facing, table);
            }
            return;
        }
        self.b
            .container(x, y, z, bs("minecraft:chest").facing(facing), table);
    }

    /// A chest minecart on the rail at x/y/z, filled from a loot table.
    fn chest_cart(&mut self, x: i32, y: i32, z: i32, table: &str) {
        let seed = self.next_long();
        let pos = self.pos(x, y, z);
        if !self.canvas.contains(pos) {
            return;
        }
        let nbt = Nbt::compound()
            .with("id", Nbt::str("minecraft:chest_minecart"))
            .with(
                "Pos",
                Nbt::List(vec![
                    Nbt::Double(f64::from(pos[0]) + 0.5),
                    Nbt::Double(f64::from(pos[1]) + 0.0625),
                    Nbt::Double(f64::from(pos[2]) + 0.5),
                ]),
            )
            .with("LootTable", Nbt::str(table))
            .with("LootTableSeed", Nbt::Long(seed));
        self.canvas.entity(nbt);
    }

    /// A mountain dwarf living here.
    fn dwarf(&mut self, x: i32, y: i32, z: i32) {
        self.dwarf_with(x, y, z, |_| {});
    }

    fn dwarf_with(&mut self, x: i32, y: i32, z: i32, setup: impl FnOnce(&mut Nbt)) {
        let home = self.pos(x, y, z);
        self.npc(x, y, z, "dndclasses:mountain_dwarf", |nbt| {
            // Read by `entities::settlement::dwarves` (Java MountainDwarfEntity.setHome).
            place::attach(
                nbt,
                "dwarf_home",
                Nbt::compound().with("pos", Nbt::pos(home)),
            );
            setup(nbt);
        });
    }

    fn item_frame_item(&mut self, x: i32, y: i32, z: i32, facing: Dir, item: &str) {
        self.item_frame(x, y, z, facing, item_stack(item, 1));
    }
}

/// `Direction.Type.HORIZONTAL` order.
const HORIZONTAL: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];

/// The obstacles fortress rooms seal (owned by the d20 package).
#[derive(Clone, Copy, Debug)]
enum Obstacle {
    /// `CraftElementObstacles.CLOCKWORK_DOOR`, Hard.
    ClockworkDoor,
    /// `CraftElementObstacles.ALCHEMICAL_SEAL`, Medium.
    AlchemicalSeal,
    /// `ObstacleTypes.COLLAPSED_PASSAGE`, Medium.
    CollapsedPassage,
}

impl Piece for FortressPiece {
    fn kind(&self) -> &'static str {
        self.room.name()
    }

    fn bbox(&self) -> BBox {
        self.bbox
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Min", self.bbox.min)
            .pos("Max", self.bbox.max)
            .int("Facing", self.facing.horizontal())
            .long("Seed", self.seed);
        if self.desolate {
            out.int("Desolate", 1);
        }
    }

    fn own_ruin(&self) -> OwnRuin {
        if self.room == Room::Gate {
            OwnRuin::FortressGate(self.facing)
        } else {
            OwnRuin::None
        }
    }

    fn build(&self, c: &mut dyn Canvas) {
        if self.desolate {
            self.generate(&mut NoEntities(c));
        } else {
            self.generate(c);
        }
    }
}

impl FortressPiece {
    fn generate(&self, c: &mut dyn Canvas) {
        let mut fb = Fb {
            b: Builder::new(c, self.seed, self.frame()),
            desolate: self.desolate,
        };
        match self.room {
            Room::Gate => rooms::gate(&mut fb),
            Room::Hall => rooms::hall(&mut fb, self),
            Room::ThroneRoom => rooms::throne_room(&mut fb),
            Room::Treasury => rooms::treasury(&mut fb),
            Room::Corridor => rooms::corridor(&mut fb),
            Room::Forge => rooms::forge(&mut fb),
            Room::Barracks => rooms::barracks(&mut fb),
            Room::Brewhall => rooms::brewhall(&mut fb),
            Room::Mine => rooms::mine(&mut fb),
        }
    }
}

/// The siege of a desolate fortress's gate with this box, facing this way (Java `GatePiece.ruin`).
pub fn ruin_gate(ruin: &mut dyn Ruin, bbox: BBox, facing: Dir) -> bool {
    let gate = FortressPiece {
        room: Room::Gate,
        bbox,
        facing,
        seed: 0,
        desolate: true,
    };
    rooms::gate_ruin(ruin, &gate)
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    if kind == "cladding" {
        return Ok(Arc::new(CladdingPiece::load(f)?));
    }
    let room = Room::ALL
        .into_iter()
        .find(|r| r.name() == kind)
        .ok_or_else(|| format!("unknown dwarven fortress piece {kind}"))?;
    Ok(Arc::new(FortressPiece {
        room,
        bbox: BBox::new(f.get_pos("Min")?, f.get_pos("Max")?),
        facing: Dir::from_horizontal(f.get_int("Facing")?),
        seed: f.get_long("Seed")?,
        desolate: f.get_bool("Desolate"),
    }))
}

// --- The planner (Java `FortressPlanner`) -------------------------------------------------------------------

/// How far apart candidate gate sites are tried, around the middle of the chunk.
const SITE_STEP: i32 = 8;
/// Depths into the mountain (from the gate) at which the rock has to rise above the halls.
const DEPTHS: [i32; 4] = [16, 30, 44, 58];
/// Distances out in front of the gate where the ground mustn't rise.
const FRONT: [i32; 3] = [8, 14, 20];
/// How far above the gate floor the mountain must stand there: enough to bury the hall.
const COVER: i32 = 12;

/// Rooms that can open off the great hall.
const SIDE_ROOMS: [Room; 4] = [Room::Forge, Room::Barracks, Room::Brewhall, Room::Mine];

pub(crate) fn locate(site: &mut dyn Site) -> Option<Start> {
    let [cx, cz] = site.center();
    let desolate = site.flag("desolate");
    let (pos, facing) = {
        let mut columns = Columns::new(site);
        find_site(&mut columns, cx, cz)?
    };
    let pieces = plan(site, pos, facing, desolate);
    Some(Start { pos, pieces })
}

/// The best gate site near the middle of the chunk: dry, fairly level ground for the terrace, with a
/// mountain rising steeply behind it, high enough to carve the halls into.
fn find_site(t: &mut Columns, cx: i32, cz: i32) -> Option<(Pos, Dir)> {
    // Cheap check first: most chunks aren't in the mountains at all.
    if !t.biome_allowed(cx, cz) {
        return None;
    }
    let mut best: Option<(Pos, Dir)> = None;
    let mut best_score = 0;
    for dx in [-SITE_STEP, 0, SITE_STEP] {
        for dz in [-SITE_STEP, 0, SITE_STEP] {
            let (x, z) = (cx + dx, cz + dz);
            if t.water(x, z) {
                continue;
            }
            let y = t.ground(x, z);
            for d in HORIZONTAL {
                let score = score(t, x, y, z, d);
                if score > best_score {
                    best_score = score;
                    best = Some(([x, y, z], d));
                }
            }
        }
    }
    let (pos, d) = best?;
    if !t.biome_allowed(pos[0], pos[2]) {
        return None;
    }
    Some((pos, d))
}

/// How well the mountain buries a fortress whose gate is at x/y/z looking `d`; 0 if it won't do.
fn score(t: &mut Columns, x: i32, y: i32, z: i32, d: Dir) -> i32 {
    let (ox, oz) = (d.dx(), d.dz());
    // The terrace in front of the gate: not a cliff edge, not a wall.
    for dist in [1, 4] {
        let g = t.ground(x - ox * dist, z - oz * dist);
        if g < y - 5 || g > y + 3 || t.water(x - ox * dist, z - oz * dist) {
            return 0;
        }
    }
    // And open country beyond it.
    for dist in FRONT {
        if t.ground(x - ox * dist, z - oz * dist) > y + 4 {
            return 0;
        }
    }
    let mut score = 0;
    let mut buried = 0;
    for depth in DEPTHS {
        let rise = t.ground(x + ox * depth, z + oz * depth) - y;
        if rise >= COVER {
            buried += 1;
        }
        score += rise.min(COVER + 10);
    }
    // The first sample has to clear the hall; one of the deeper ones may dip.
    if buried < DEPTHS.len() as i32 - 1
        || t.ground(x + ox * DEPTHS[0], z + oz * DEPTHS[0]) - y < COVER / 2
    {
        return 0;
    }
    score
}

/// Lays out the fortress: gate, great hall, throne room and treasury in a line into the rock, a corridor and
/// a room off each side doorway of the hall, and the cladding last.
fn plan(site: &mut dyn Site, pos: Pos, facing: Dir, desolate: bool) -> Vec<Arc<dyn Piece>> {
    let gate = FortressPiece::create(site, Room::Gate, pos, facing, 0, desolate);
    let pairs = if site.next_boolean() { 2 } else { 3 };
    let length = 3 + 2 * rooms::BAY * pairs;
    let hall = FortressPiece::create(
        site,
        Room::Hall,
        gate.back_center(),
        facing,
        length,
        desolate,
    );
    let throne = FortressPiece::create(
        site,
        Room::ThroneRoom,
        hall.back_center(),
        facing,
        0,
        desolate,
    );
    // The treasury door is up on the throne dais, so its floor sits that much higher.
    let treasury = FortressPiece::create(
        site,
        Room::Treasury,
        up(throne.back_center(), rooms::DAIS_HEIGHT),
        facing,
        0,
        desolate,
    );

    let exits = rooms::hall_exits(&hall);
    let mut pieces = vec![hall, throne, treasury];
    let side_rooms = room_list(site, exits.len());
    for (i, (front, dir)) in exits.into_iter().enumerate() {
        let corridor = FortressPiece::create(site, Room::Corridor, front, dir, 0, desolate);
        let back = corridor.back_center();
        pieces.push(corridor);
        pieces.push(FortressPiece::create(
            site,
            side_rooms[i],
            back,
            dir,
            0,
            desolate,
        ));
    }

    // The gate is only banked up to its battlements, and nothing goes in front of its face.
    let mut covered: Vec<BBox> = pieces.iter().map(|p| p.bbox).collect();
    let g = gate.bbox;
    covered.push(BBox::new(
        g.min,
        [g.max[0], g.max[1] - cladding::COVER, g.max[2]],
    ));
    let clad = CladdingPiece::new(&covered, pos, facing, rooms::FACADE + 1);

    let mut out: Vec<Arc<dyn Piece>> = vec![Arc::new(gate)];
    out.extend(pieces.into_iter().map(|p| Arc::new(p) as Arc<dyn Piece>));
    out.push(Arc::new(clad));
    out
}

/// Every fortress has a forge and barracks; the other rooms are a mix.
fn room_list(site: &mut dyn Site, count: usize) -> Vec<Room> {
    let mut rooms = SIDE_ROOMS.to_vec();
    while rooms.len() < count {
        rooms.push(SIDE_ROOMS[site.next_int_bound(SIDE_ROOMS.len() as i32) as usize]);
    }
    for i in (1..rooms.len()).rev() {
        let j = site.next_int_bound(i as i32 + 1) as usize;
        rooms.swap(i, j);
    }
    rooms.truncate(count);
    rooms
}

/// Minecraft's `MathHelper.hashCode(x, y, z)`.
pub(crate) fn mc_hash(x: i32, y: i32, z: i32) -> i64 {
    let mut l = i64::from(x.wrapping_mul(3_129_871))
        ^ i64::from(z).wrapping_mul(116_129_781)
        ^ i64::from(y);
    l = l
        .wrapping_mul(l)
        .wrapping_mul(42_317_861)
        .wrapping_add(l.wrapping_mul(11));
    l >> 16
}

#[cfg(test)]
mod tests;
