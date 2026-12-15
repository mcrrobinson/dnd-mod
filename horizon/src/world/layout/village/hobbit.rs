//! The hobbit village pieces' shared base (Java `HobbitPiece`): a facing piece whose ground layer (local
//! y = 0) sits one below its box, plus the builder helpers every village piece uses.

use super::{garden, green, inn, market, orchard, pond, smial};
use crate::world::layout::block::Family;
use crate::world::layout::block::{AIR, BlockSpec, door, lantern, stairs};
use crate::world::layout::builder::{Builder, Frame, item_stack};
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::desolation::NoEntities;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{
    MOSSY_THATCH, ROUND_DOOR_FRAME_STONE, ROUND_DOOR_KEYSTONE, THATCH,
};
use crate::world::layout::place;
use crate::world::layout::{Piece, PieceData};

/// "Out of the front" in local terms (states are written as if the piece faced north).
pub const OUT: Dir = Dir::South;
pub const IN: Dir = Dir::North;

pub const PANTRY: &str = "dndclasses:chests/hobbit_pantry";
pub const LARDER: &str = "dndclasses:chests/hobbit_larder";
pub const HARVEST: &str = "dndclasses:chests/hobbit_harvest";
pub const ALE: &str = "dndclasses:chests/hobbit_ale";

pub const HOBBIT: &str = "dndclasses:hobbit";
/// Scoreboard tag the village elder carries (Java `HobbitEntity.ELDER_TAG`).
pub const ELDER_TAG: &str = "dndclasses.role.hobbit_elder";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Green,
    Smial,
    Garden,
    Orchard,
    Market,
    Pond,
    Inn,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Green,
        Kind::Smial,
        Kind::Garden,
        Kind::Orchard,
        Kind::Market,
        Kind::Pond,
        Kind::Inn,
    ];

    /// The saved discriminator (the Java piece type's name).
    pub fn id(self) -> &'static str {
        match self {
            Kind::Green => "hobbit_village_green",
            Kind::Smial => "hobbit_smial",
            Kind::Garden => "hobbit_garden",
            Kind::Orchard => "hobbit_orchard",
            Kind::Market => "hobbit_market_stall",
            Kind::Pond => "hobbit_pond",
            Kind::Inn => "hobbit_inn",
        }
    }
}

/// One building or plot of a village.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HobbitPiece {
    pub kind: Kind,
    pub bbox: BBox,
    pub facing: Dir,
    pub seed: i64,
    /// Smials only: `Size` ordinal and door style.
    pub size: i32,
    pub door: i32,
    /// A desolate village: built the same, with no one in it.
    pub desolate: bool,
}

impl HobbitPiece {
    pub fn new(kind: Kind, bbox: BBox, facing: Dir, seed: i64) -> Self {
        Self {
            kind,
            bbox,
            facing,
            seed,
            size: 0,
            door: 0,
            desolate: false,
        }
    }

    /// The local frame: vanilla facing, with the ground layer one below the box.
    pub fn frame(&self) -> Frame {
        let mut bbox = self.bbox;
        bbox.min[1] -= 1;
        Frame::Facing {
            bbox,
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

    /// Local x of the entrance on the front edge.
    pub fn entrance_x(&self) -> i32 {
        match self.kind {
            Kind::Smial => smial::door_x(self),
            _ => self.width() / 2,
        }
    }

    /// The block just in front of the entrance, where lanes lead.
    pub fn entrance(&self) -> Pos {
        self.frame().pos(self.entrance_x(), 0, -1)
    }

    /// Thatch for local x/y/z: plain, or Mossy Thatch for about one block in five, hashed from the position
    /// and the seed.
    pub fn thatch(&self, x: i32, y: i32, z: i32) -> Family {
        let h = (mc_hash(x, y, z) ^ self.seed).wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64);
        if ((h as u64) >> 33).rem_euclid(5) == 0 {
            MOSSY_THATCH
        } else {
            THATCH
        }
    }

    pub fn translate_y(&mut self, dy: i32) {
        self.bbox.min[1] += dy;
        self.bbox.max[1] += dy;
    }

    fn generate(&self, c: &mut dyn Canvas) {
        let mut b = Builder::new(c, self.seed, self.frame());
        match self.kind {
            Kind::Green => green::build(self, &mut b),
            Kind::Smial => smial::build(self, &mut b),
            Kind::Garden => garden::build(self, &mut b),
            Kind::Orchard => orchard::build(self, &mut b),
            Kind::Market => market::build(self, &mut b),
            Kind::Pond => pond::build(self, &mut b),
            Kind::Inn => inn::build(self, &mut b),
        }
    }
}

impl Piece for HobbitPiece {
    fn kind(&self) -> &'static str {
        self.kind.id()
    }

    fn bbox(&self) -> BBox {
        self.bbox
    }

    fn build(&self, c: &mut dyn Canvas) {
        if self.desolate {
            self.generate(&mut NoEntities(c));
        } else {
            self.generate(c);
        }
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Min", self.bbox.min)
            .pos("Max", self.bbox.max)
            .int("Facing", self.facing.horizontal())
            .long("Seed", self.seed);
        if self.kind == Kind::Smial {
            out.int("Size", self.size).int("Door", self.door);
        }
        if self.desolate {
            out.int("Desolate", 1);
        }
    }
}

pub fn load(kind: Kind, f: &PieceData) -> Result<HobbitPiece, String> {
    let mut piece = HobbitPiece::new(
        kind,
        BBox::new(f.get_pos("Min")?, f.get_pos("Max")?),
        Dir::from_horizontal(f.get_int("Facing")?),
        f.get_long("Seed")?,
    );
    if kind == Kind::Smial {
        piece.size = f.get_int("Size")?;
        piece.door = f.get_int("Door")?;
    }
    piece.desolate = f.get_bool("Desolate");
    Ok(piece)
}

/// `MathHelper.hashCode(x, y, z)` (1.19.4).
pub fn mc_hash(x: i32, y: i32, z: i32) -> i64 {
    let mut l = i64::from(x.wrapping_mul(3_129_871))
        ^ i64::from(z).wrapping_mul(116_129_781)
        ^ i64::from(y);
    l = l
        .wrapping_mul(l)
        .wrapping_mul(42_317_861)
        .wrapping_add(l.wrapping_mul(11));
    l >> 16
}

/// Java `Math.round(double)`: halves round up (towards positive infinity).
pub fn jround(x: f64) -> i32 {
    (x + 0.5).floor() as i32
}

/// A box of the given local size (width across the front, depth front to back), centred on x/z.
pub fn centered_box(
    x: i32,
    y: i32,
    z: i32,
    facing: Dir,
    width: i32,
    height: i32,
    depth: i32,
) -> BBox {
    let along_z = matches!(facing, Dir::North | Dir::South);
    let size_x = if along_z { width } else { depth };
    let size_z = if along_z { depth } else { width };
    let min_x = x - size_x / 2;
    let min_z = z - size_z / 2;
    BBox::new(
        [min_x, y, min_z],
        [min_x + size_x - 1, y + height - 1, min_z + size_z - 1],
    )
}

/// A crop at its last age.
pub fn ripe(crop: &'static str) -> BlockSpec {
    let age = if crop == "minecraft:beetroots" { 3 } else { 7 };
    BlockSpec::new(crop).int("age", age)
}

pub const FLOWERS: &[&str] = &[
    "minecraft:poppy",
    "minecraft:dandelion",
    "minecraft:cornflower",
    "minecraft:allium",
    "minecraft:oxeye_daisy",
    "minecraft:azure_bluet",
    "minecraft:red_tulip",
    "minecraft:orange_tulip",
    "minecraft:pink_tulip",
    "minecraft:white_tulip",
    "minecraft:lily_of_the_valley",
];
pub const TALL_FLOWERS: &[&str] = &[
    "minecraft:rose_bush",
    "minecraft:peony",
    "minecraft:lilac",
    "minecraft:sunflower",
];
pub const POTTED: &[&str] = &[
    "minecraft:potted_red_tulip",
    "minecraft:potted_fern",
    "minecraft:potted_flowering_azalea_bush",
    "minecraft:potted_azalea_bush",
    "minecraft:potted_poppy",
    "minecraft:potted_cornflower",
    "minecraft:potted_lily_of_the_valley",
    "minecraft:potted_dandelion",
];
pub const CANDLES: &[&str] = &[
    "minecraft:candle",
    "minecraft:white_candle",
    "minecraft:yellow_candle",
    "minecraft:orange_candle",
];
const CANDLE_CAKES: &[&str] = &[
    "minecraft:candle_cake",
    "minecraft:red_candle_cake",
    "minecraft:yellow_candle_cake",
];

/// `StructurePiece.fillDownwards`: `state` from local x/y/z down through air, liquids, glow lichen and
/// seagrass.
pub fn fill_downwards(b: &mut Builder, state: BlockSpec, x: i32, y: i32, z: i32) {
    let mut pos = b.pos(x, y, z);
    if !b.canvas.contains(pos) {
        return;
    }
    let bottom = b.canvas.min_y();
    loop {
        let soft = match b.canvas.probe(pos) {
            Some(p) => {
                p.air
                    || p.fluid
                    || matches!(
                        p.name.as_str(),
                        "minecraft:glow_lichen" | "minecraft:seagrass" | "minecraft:tall_seagrass"
                    )
            }
            None => false,
        };
        if !soft || pos[1] <= bottom + 1 {
            return;
        }
        b.canvas.set(pos, state);
        pos[1] -= 1;
    }
}

/// Sets the ground block at y = 0 and fills any gap beneath it with dirt.
pub fn ground(b: &mut Builder, x: i32, z: i32, top: BlockSpec) {
    b.set(x, 0, z, top);
    fill_downwards(b, BlockSpec::new("minecraft:dirt"), x, -1, z);
}

pub fn ground_id(b: &mut Builder, x: i32, z: i32, top: &'static str) {
    ground(b, x, z, BlockSpec::new(top));
}

/// Grass and dirt ground over a whole rectangle, with the air above it cleared.
pub fn lawn(b: &mut Builder, x1: i32, z1: i32, x2: i32, z2: i32, clear_height: i32) {
    for x in x1..=x2 {
        for z in z1..=z2 {
            ground_id(b, x, z, "minecraft:grass_block");
            b.air(x, 1, z, x, clear_height, z);
        }
    }
}

pub fn flower(b: &mut Builder, x: i32, y: i32, z: i32) {
    if b.chance(0.15) {
        let f = b.pick(TALL_FLOWERS);
        tall(b, x, y, z, f);
    } else {
        let f = b.pick(FLOWERS);
        b.set(x, y, z, BlockSpec::new(f));
    }
}

pub fn tall(b: &mut Builder, x: i32, y: i32, z: i32, block: &'static str) {
    b.set(x, y, z, BlockSpec::new(block).with("half", "lower"));
    b.set(x, y + 1, z, BlockSpec::new(block).with("half", "upper"));
}

pub fn pot(b: &mut Builder, x: i32, y: i32, z: i32) {
    let p = b.pick(POTTED);
    b.set(x, y, z, BlockSpec::new(p));
}

pub fn candles(b: &mut Builder, x: i32, y: i32, z: i32) {
    let c = b.pick(CANDLES);
    let n = 1 + b.next_int(3);
    b.set(
        x,
        y,
        z,
        BlockSpec::new(c).int("candles", n).flag("lit", true),
    );
}

/// A round window centred on x/y/z: a plus of glass with its corners rounded off by stairs. `along_x` for a
/// wall running along x (constant z), otherwise along z.
pub fn round_window(b: &mut Builder, x: i32, y: i32, z: i32, along_x: bool) {
    let (dx, dz) = if along_x { (1, 0) } else { (0, 1) };
    let low = if along_x { Dir::West } else { Dir::South };
    let high = if along_x { Dir::East } else { Dir::North };
    let pane = BlockSpec::new("minecraft:glass_pane");
    b.set(x, y, z, pane);
    b.set(x - dx, y, z - dz, pane);
    b.set(x + dx, y, z + dz, pane);
    b.set(x, y - 1, z, pane);
    b.set(x, y + 1, z, pane);
    b.set(
        x - dx,
        y + 1,
        z - dz,
        stairs("minecraft:spruce_stairs", low, true),
    );
    b.set(
        x + dx,
        y + 1,
        z + dz,
        stairs("minecraft:spruce_stairs", high, true),
    );
    b.set(
        x - dx,
        y - 1,
        z - dz,
        stairs("minecraft:spruce_stairs", low, false),
    );
    b.set(
        x + dx,
        y - 1,
        z + dz,
        stairs("minecraft:spruce_stairs", high, false),
    );
}

/// A round door in the pale stone arch.
pub fn round_door(
    b: &mut Builder,
    x: i32,
    y: i32,
    z: i32,
    door_id: &'static str,
    planks: &'static str,
) {
    let frame = ROUND_DOOR_FRAME_STONE;
    round_door_with(
        b,
        x,
        y,
        z,
        door_id,
        planks,
        frame.base(),
        frame.base(),
        ROUND_DOOR_KEYSTONE.base(),
        frame.stairs(Dir::West, true),
        frame.stairs(Dir::East, true),
    );
}

/// A round door in any frame: `post` up both sides, `lintel` over the door with `keystone` in the middle,
/// and `left`/`right` (upside-down stairs) rounding the top corners.
pub fn round_door_with(
    b: &mut Builder,
    x: i32,
    y: i32,
    z: i32,
    door_id: &'static str,
    planks: &'static str,
    post: BlockSpec,
    lintel: BlockSpec,
    keystone: BlockSpec,
    left: BlockSpec,
    right: BlockSpec,
) {
    b.fill(x - 1, y, z, x + 1, y + 2, z, BlockSpec::new(planks));
    hobbit_door(b, x, y, z, door_id, IN);
    b.fill(x - 2, y, z, x - 2, y + 2, z, post);
    b.fill(x + 2, y, z, x + 2, y + 2, z, post);
    b.set(x - 1, y + 3, z, lintel);
    b.set(x, y + 3, z, keystone);
    b.set(x + 1, y + 3, z, lintel);
    b.set(x - 2, y + 3, z, left);
    b.set(x + 2, y + 3, z, right);
    // A knob on the right-hand panel.
    b.set(
        x + 1,
        y + 1,
        z - 1,
        BlockSpec::new("minecraft:polished_blackstone_button").facing(OUT),
    );
}

/// A Larder Shelf facing `facing`, filled from `table` when first opened.
pub fn larder(b: &mut Builder, x: i32, y: i32, z: i32, facing: Dir, table: &str) {
    b.container(
        x,
        y,
        z,
        BlockSpec::new("dndclasses:larder_shelf").facing(facing),
        table,
    );
}

/// Hanging herbs or an onion string under the ceiling.
pub fn herbs(b: &mut Builder, x: i32, y: i32, z: i32, onions: bool) {
    let id = if onions {
        "dndclasses:onion_string"
    } else {
        "dndclasses:hanging_herbs"
    };
    b.set(x, y, z, BlockSpec::new(id));
}

pub fn hobbit_door(b: &mut Builder, x: i32, y: i32, z: i32, door_id: &'static str, facing: Dir) {
    b.set(x, y, z, door(door_id, facing, false).with("hinge", "left"));
    b.set(
        x,
        y + 1,
        z,
        door(door_id, facing, true).with("hinge", "left"),
    );
}

pub fn gate(b: &mut Builder, x: i32, y: i32, z: i32, gate_id: &'static str, facing: Dir) {
    b.set(x, y, z, BlockSpec::new(gate_id).facing(facing));
}

/// An item frame lying on the block below, holding `item`.
pub fn frame_item(b: &mut Builder, x: i32, y: i32, z: i32, facing: Dir, item: &str) {
    b.item_frame(x, y, z, facing, item_stack(item, 1));
}

/// A plate of food on the table top below.
pub fn plate(b: &mut Builder, x: i32, y: i32, z: i32) {
    let food = super::food::plate(&mut b.random);
    frame_item(b, x, y, z, Dir::Up, food);
}

/// Something tasty, or at least festive, for a table top.
pub fn table_food(b: &mut Builder, x: i32, y: i32, z: i32) {
    let roll = b.next_int(10);
    if roll < 5 {
        plate(b, x, y, z);
    } else if roll < 7 {
        b.set(x, y, z, BlockSpec::new("minecraft:cake"));
    } else if roll < 8 {
        let cake = b.pick(CANDLE_CAKES);
        b.set(x, y, z, BlockSpec::new(cake).flag("lit", true));
    } else if roll < 9 {
        candles(b, x, y, z);
    } else {
        pot(b, x, y, z);
    }
}

pub fn hobbit(b: &mut Builder, x: i32, y: i32, z: i32) {
    hobbit_with(b, x, y, z, HOBBIT, |_| {});
}

/// Places a hobbit (or another settlement NPC) living at x/y/z; `setup` edits it before it's queued.
pub fn hobbit_with(
    b: &mut Builder,
    x: i32,
    y: i32,
    z: i32,
    id: &str,
    setup: impl FnOnce(&mut Nbt),
) {
    let home = b.pos(x, y, z);
    b.npc(x, y, z, id, |nbt| {
        // TODO(merge): entities — SettlementNpcEntity.setHome reads this attachment.
        place::attach(
            nbt,
            "settlement_home",
            Nbt::compound().with("pos", Nbt::pos(home)),
        );
        setup(nbt);
    });
}

/// The village elder's setup (Java `HobbitEntity.makeElder`): tagged so the entity names itself the elder.
pub fn make_elder(nbt: &mut Nbt) {
    // TODO(merge): entities — the elder's "entity.dndclasses.hobbit.elder" name comes from its surname, which the
    // entity rolls on finalize; it applies the name when it sees this tag.
    place::tag(nbt, ELDER_TAG);
}

pub fn lantern_free(b: &mut Builder, x: i32, y: i32, z: i32) {
    b.set(x, y, z, lantern(false));
}

pub fn lantern_hung(b: &mut Builder, x: i32, y: i32, z: i32) {
    b.set(x, y, z, lantern(true));
}

pub fn pillar_y(name: &'static str) -> BlockSpec {
    crate::world::layout::block::pillar(name, Axis::Y)
}

pub fn air() -> BlockSpec {
    AIR
}

pub fn id(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}
