//! Dragon Temples (Java `world/gen/temple`): the Shrine of the Three Breaths, a terrace cut into a mountain
//! slope near a dragon or frost lair, reached by a grand stair, with a courtyard of three dragon statues, the
//! sanctum of the three breath altars, the monks' cells and library, and a training yard. The Dragonborn home.
//! Also the Gorgon's Temple add-ons to vanilla temples ([`gorgon`]), petrified statues ([`petrified`]) and the
//! shrines' rules ([`shrine`]).
//!
//! Every piece is a vanilla-style facing piece (Java `TemplePiece extends FacingPiece`): x across the front,
//! z from the front edge (towards the stair) to the back (into the mountain), y = 0 the floor, states written
//! facing north.

mod cloister;
pub mod gorgon;
mod grounds;
pub use super::petrified;
mod sanctum;
pub mod shrine;
mod slope;
mod statue;
mod terrain;

use super::block::{BlockSpec, Family};
use super::builder::{Builder, Frame, box_from};
use super::canvas::{BBox, Canvas, Nbt, Pos, add};
use super::dir::Dir;
use super::families;
use super::site::Site;
use super::{Piece, PieceData, Start, StructureDef};
use std::sync::Arc;

pub const DRAGON_TEMPLE: StructureDef = StructureDef {
    name: "dragon_temple",
    blocks: BLOCKS,
    locate,
    load,
};

pub const RELIQUARY: &str = "dndclasses:chests/dragon_temple_reliquary";
pub const CELL: &str = "dndclasses:chests/dragon_temple_cell";

/// Planner sizes (Java `DragonTemplePlanner`).
pub const MIN_RISE: i32 = 8;
pub const MAX_RISE: i32 = 12;
pub const WIDTH: i32 = 39;
pub const HALF_WIDTH: i32 = WIDTH / 2;
pub const DEPTH: i32 = 30;
const SIDE_WIDTH: i32 = 9;
const COURT_WIDTH: i32 = 21;
const COURT_DEPTH: i32 = 15;
const SANCTUM_DEPTH: i32 = DEPTH - COURT_DEPTH;

/// A lair must start within this many chunks; no dwarven fortress within this many.
pub const LAIR_RADIUS: i32 = 10;
pub const FORTRESS_CLEARANCE: i32 = 4;

/// "Towards the back" and "towards the stair" in local terms.
const BACK: Dir = Dir::North;
const FRONT: Dir = Dir::South;

/// How far down a floor is propped up over drops and cliffs.
const MAX_FOUNDATION: i32 = 32;

/// The three breaths (Java `DragonAncestry`, its saved values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ancestry {
    Ember = 1,
    Frost = 2,
    Storm = 3,
}

impl Ancestry {
    pub const ALL: [Ancestry; 3] = [Ancestry::Frost, Ancestry::Ember, Ancestry::Storm];

    pub fn from_value(v: i32) -> Ancestry {
        match v {
            2 => Ancestry::Frost,
            3 => Ancestry::Storm,
            _ => Ancestry::Ember,
        }
    }

    pub fn dragonscale(self) -> Family {
        match self {
            Ancestry::Frost => families::FROST_DRAGONSCALE_TILES,
            Ancestry::Storm => families::STORM_DRAGONSCALE_TILES,
            Ancestry::Ember => families::EMBER_DRAGONSCALE_TILES,
        }
    }
    pub fn scorched(self) -> Family {
        match self {
            Ancestry::Frost => families::FROST_SCORCHED_STONE,
            Ancestry::Storm => families::STORM_SCORCHED_STONE,
            Ancestry::Ember => families::EMBER_SCORCHED_STONE,
        }
    }
    pub fn dragonstone(self) -> Family {
        match self {
            Ancestry::Frost => families::FROST_DRAGONSTONE,
            Ancestry::Storm => families::STORM_DRAGONSTONE,
            Ancestry::Ember => families::EMBER_DRAGONSTONE,
        }
    }
    pub fn belly(self) -> Family {
        match self {
            Ancestry::Frost => families::FROST_DRAGON_BELLY,
            Ancestry::Storm => families::STORM_DRAGON_BELLY,
            Ancestry::Ember => families::EMBER_DRAGON_BELLY,
        }
    }
    pub fn brazier(self) -> BlockSpec {
        BlockSpec::new(match self {
            Ancestry::Frost => FROST_BRAZIER,
            Ancestry::Storm => STORM_BRAZIER,
            Ancestry::Ember => EMBER_BRAZIER,
        })
    }
    pub fn eye(self) -> &'static str {
        match self {
            Ancestry::Frost => "dndclasses:frost_dragonstone_eye",
            Ancestry::Storm => "dndclasses:storm_dragonstone_eye",
            Ancestry::Ember => "dndclasses:ember_dragonstone_eye",
        }
    }
}

const EMBER_BRAZIER: &str = "dndclasses:ember_incense_brazier";
const FROST_BRAZIER: &str = "dndclasses:frost_incense_brazier";
const STORM_BRAZIER: &str = "dndclasses:storm_incense_brazier";
const PAPER_LANTERN: &str = "dndclasses:paper_lantern";
const ANCESTOR_RELIEF: &str = "dndclasses:ancestor_relief";
const PRAYER_WHEEL: &str = "dndclasses:prayer_wheel";
const SPARRING_POST: &str = "dndclasses:sparring_post";
const DRAGON_HORN: &str = "dndclasses:dragon_horn";

/// Where a temple goes: its stair foot (on the ground), the direction it climbs, how high the terrace is above
/// the foot, and how much cut and fill it needs (Java `DragonTemplePlanner.Site`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TempleSite {
    pub foot: Pos,
    pub facing: Dir,
    pub rise: i32,
    pub score: i32,
}

impl TempleSite {
    /// The world position `sx` to the right of the centre line, `sy` up and `sz` in from the foot.
    pub fn at(&self, sx: i32, sy: i32, sz: i32) -> Pos {
        let right = lateral(self.facing);
        add(
            self.foot,
            [
                right.dx() * sx + self.facing.dx() * sz,
                sy,
                right.dz() * sx + self.facing.dz() * sz,
            ],
        )
    }
}

/// The direction "to the right" of a piece facing `facing`, as vanilla lays out local x.
pub fn lateral(facing: Dir) -> Dir {
    if matches!(facing, Dir::North | Dir::South) {
        Dir::East
    } else {
        Dir::South
    }
}

/// The site check (Java `DragonTempleStructure.getStructurePosition`).
pub(crate) fn locate(site: &mut dyn Site) -> Option<Start> {
    locate_near(site, terrain::lair_generating_near)
}

/// [`locate`], with the "a lair really generates near" test given (tests stand in the grid check).
fn locate_near(
    site: &mut dyn Site,
    lair_generating_near: fn(&mut dyn Site) -> bool,
) -> Option<Start> {
    let [cx, cz] = site.chunk();
    let seed = site.seed();
    let [x, z] = site.center();
    let mut t = terrain::TempleTerrain::new(site);
    // Cheapest first: the biome, then whether any lair grid slot is near at all.
    if !t.biome_allowed(x, z) || !terrain::lair_near(seed, cx, cz) {
        return None;
    }
    let s = t.find_site(x, z)?;
    if !lair_generating_near(t.site()) || terrain::fortress_generating_near(t.site()) {
        return None;
    }
    Some(Start {
        pos: s.foot,
        pieces: plan(t.site(), &s),
    })
}

/// Lays out a temple from its stair foot (Java `DragonTemplePlanner.plan`).
fn plan(site: &mut dyn Site, s: &TempleSite) -> Vec<Arc<dyn Piece>> {
    let facing = s.facing;
    let rise = s.rise;
    let terrace_z = rise + 1;
    let side = HALF_WIDTH - SIDE_WIDTH / 2;
    let mut pieces: Vec<Arc<dyn Piece>> = Vec::new();
    let mut add = |kind: Kind, front: Pos, extra: i32, seed: i64| {
        pieces.push(Arc::new(TemplePart::new(kind, front, facing, extra, seed)));
    };
    // The ground first, so the rest builds on the reshaped slope.
    add(
        Kind::Slope,
        s.at(0, rise - slope::DOWN, terrace_z - slope::FRONT_MARGIN),
        0,
        site.next_long(),
    );
    add(Kind::Terrace, s.at(0, rise, terrace_z), 0, site.next_long());
    add(Kind::Stair, s.at(0, 0, 0), rise, site.next_long());
    add(
        Kind::Courtyard,
        s.at(0, rise, terrace_z),
        0,
        site.next_long(),
    );
    for kind in Ancestry::ALL {
        let [sx, sz] = grounds::statue_spot(kind);
        add(
            Kind::Statue,
            s.at(sx, rise + 1, terrace_z + sz),
            kind as i32,
            site.next_long(),
        );
    }
    add(
        Kind::Sanctum,
        s.at(0, rise, terrace_z + COURT_DEPTH),
        0,
        site.next_long(),
    );
    add(
        Kind::Cloister,
        s.at(side, rise, terrace_z),
        0,
        site.next_long(),
    );
    add(
        Kind::Yard,
        s.at(-side, rise, terrace_z),
        0,
        site.next_long(),
    );
    pieces
}

/// The temple's piece kinds (the Java `StructurePieceType`s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Slope,
    Terrace,
    Stair,
    Courtyard,
    Statue,
    Sanctum,
    Cloister,
    Yard,
}

impl Kind {
    const ALL: [Kind; 8] = [
        Kind::Slope,
        Kind::Terrace,
        Kind::Stair,
        Kind::Courtyard,
        Kind::Statue,
        Kind::Sanctum,
        Kind::Cloister,
        Kind::Yard,
    ];

    fn id(self) -> &'static str {
        match self {
            Kind::Slope => "dragon_temple_slope",
            Kind::Terrace => "dragon_temple_terrace",
            Kind::Stair => "dragon_temple_stair",
            Kind::Courtyard => "dragon_temple_courtyard",
            Kind::Statue => "dragon_temple_statue",
            Kind::Sanctum => "dragon_temple_sanctum",
            Kind::Cloister => "dragon_temple_cloister",
            Kind::Yard => "dragon_temple_yard",
        }
    }
}

/// One temple piece: its box, facing, seed and the one extra its kind needs (the stair's rise, a statue's
/// ancestry).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplePart {
    pub kind: Kind,
    pub bbox: BBox,
    pub facing: Dir,
    pub seed: i64,
    pub extra: i32,
}

impl TemplePart {
    fn new(kind: Kind, front: Pos, facing: Dir, extra: i32, seed: i64) -> Self {
        let [w, h, d] = match kind {
            Kind::Slope => [slope::WIDTH, slope::DOWN + slope::UP + 1, slope::DEPTH],
            Kind::Terrace => [WIDTH, grounds::TERRACE_CLEAR + 1, DEPTH],
            Kind::Stair => [
                grounds::STAIR_WIDTH,
                extra + grounds::STAIR_HEADROOM + 1,
                extra + 1,
            ],
            Kind::Courtyard => [COURT_WIDTH, 5, COURT_DEPTH],
            Kind::Statue => {
                let m = statue::model(Ancestry::from_value(extra));
                [m.width, m.height(), m.depth]
            }
            Kind::Sanctum => [COURT_WIDTH, sanctum::HEIGHT, SANCTUM_DEPTH],
            Kind::Cloister => [cloister::WIDTH, cloister::HEIGHT, DEPTH],
            Kind::Yard => [SIDE_WIDTH, 4, DEPTH],
        };
        Self {
            kind,
            bbox: box_from(front, facing, w, h, d),
            facing,
            seed,
            extra,
        }
    }

    fn frame(&self) -> Frame {
        Frame::Facing {
            bbox: self.bbox,
            facing: self.facing,
        }
    }

    /// The world position of a local spot (Java `FacingPiece.worldPos`).
    pub fn world_pos(&self, x: i32, y: i32, z: i32) -> Pos {
        self.frame().pos(x, y, z)
    }
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    let k = Kind::ALL
        .into_iter()
        .find(|k| k.id() == kind)
        .ok_or_else(|| format!("unknown dragon temple piece {kind}"))?;
    let min = f.get_pos("Min")?;
    let max = f.get_pos("Max")?;
    Ok(Arc::new(TemplePart {
        kind: k,
        bbox: BBox::new(min, max),
        facing: Dir::from_horizontal(f.get_int("Facing")?),
        seed: f.get_long("Seed")?,
        extra: f.get_int("Extra").unwrap_or(0),
    }))
}

impl Piece for TemplePart {
    fn kind(&self) -> &'static str {
        self.kind.id()
    }

    fn bbox(&self) -> BBox {
        self.bbox
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Min", self.bbox.min)
            .pos("Max", self.bbox.max)
            .int("Facing", self.facing.horizontal())
            .long("Seed", self.seed)
            .int("Extra", self.extra);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = Builder::new(c, self.seed, self.frame());
        match self.kind {
            Kind::Slope => slope::build(&mut b, self.seed),
            Kind::Terrace => grounds::terrace(&mut b),
            Kind::Stair => grounds::stair(&mut b, self.extra),
            Kind::Courtyard => grounds::courtyard(&mut b),
            Kind::Statue => statue::build(&mut b, Ancestry::from_value(self.extra)),
            Kind::Sanctum => sanctum::build(&mut b),
            Kind::Cloister => cloister::build(&mut b),
            Kind::Yard => grounds::yard(&mut b),
        }
    }
}

// --- What every temple piece shares (Java `TemplePiece`) ------------------------------------------------------

/// Props local x/z up with `fill` from below y down to solid ground (at most 32 blocks).
fn foundation(b: &mut Builder, x: i32, y: i32, z: i32, fill: BlockSpec) {
    b.prop_up(x, y, z, fill, MAX_FOUNDATION, true);
}

/// A lit candle of 1 to 4.
fn candle(b: &mut Builder, name: &'static str) -> BlockSpec {
    let n = 1 + b.next_int(4);
    BlockSpec::new(name).int("candles", n).flag("lit", true)
}

/// A Dragonborn of `id` living here, at home on this spot.
fn dragonborn(b: &mut Builder, x: i32, y: i32, z: i32, id: &str) {
    let home = b.pos(x, y, z);
    b.npc(x, y, z, id, |nbt| {
        // `DragonbornEntity.setHome`: read by `entities::settlement::folk`.
        super::place::attach(nbt, "home", Nbt::compound().with("pos", Nbt::pos(home)));
    });
}

const TEMPLAR: &str = "dndclasses:dragonborn_templar";
const ELDER: &str = "dndclasses:dragonborn_elder";

/// The temple stonework: deepslate tiles, a few cracked, and the odd polished blackstone brick.
fn masonry(b: &mut Builder) -> BlockSpec {
    let r = b.next_float();
    BlockSpec::new(if r < 0.06 {
        "minecraft:cracked_deepslate_tiles"
    } else if r < 0.18 {
        "minecraft:polished_blackstone_bricks"
    } else {
        "minecraft:deepslate_tiles"
    })
}

/// A hip roof over x0..x1 by z0..z1, eaves at `y`: rings of stairs rising towards the middle, ring k
/// `rise[k]` above the eaves; rings past the end of `rise` left open; a ridge of double slabs where front and
/// back meet in one row; with `upturned`, the eave corners sweep up a block.
fn hip_roof(
    b: &mut Builder,
    x0: i32,
    z0: i32,
    x1: i32,
    z1: i32,
    y: i32,
    rise: &[i32],
    tiles_at: impl Fn(i32) -> Family,
    upturned: bool,
) {
    let mid_z = (z1 - z0) / 2;
    let mid_x = (x1 - x0) / 2;
    for x in x0..=x1 {
        for z in z0..=z1 {
            let kx = (x - x0).min(x1 - x);
            let kz = (z - z0).min(z1 - z);
            let k = kx.min(kz);
            if k >= rise.len() as i32 {
                continue;
            }
            let yy = y + rise[k as usize];
            let tiles = tiles_at(x);
            let ridge = BlockSpec::new(tiles.slab).with("type", "double");
            let ridge_row = ((z1 - z0) % 2 == 0 && k == kz && kz == mid_z)
                || ((x1 - x0) % 2 == 0 && k == kx && kx == mid_x);
            if ridge_row {
                b.set(x, yy, z, ridge);
                continue;
            }
            let up = if k == kz {
                if z - z0 <= z1 - z { BACK } else { FRONT }
            } else if x - x0 <= x1 - x {
                Dir::East
            } else {
                Dir::West
            };
            if upturned && kx == 0 && kz == 0 {
                // The corner sweeps up: a tile slab under a raised stair.
                b.set(x, yy, z, tiles.slab(true));
                b.set(x, yy + 1, z, tiles.stairs(up, false));
            } else {
                b.set(x, yy, z, tiles.stairs(up, false));
            }
        }
    }
}

/// A rough natural-stone block for retaining walls, picked by position so every chunk agrees.
fn rubble(hash: i64) -> BlockSpec {
    let r = hash.rem_euclid(100);
    BlockSpec::new(if r < 30 {
        "minecraft:cobblestone"
    } else if r < 55 {
        "minecraft:stone_bricks"
    } else if r < 70 {
        "minecraft:andesite"
    } else if r < 82 {
        "minecraft:cracked_stone_bricks"
    } else if r < 92 {
        "minecraft:mossy_cobblestone"
    } else {
        "minecraft:stone"
    })
}

/// A well-mixed hash of a world position and a seed (Java `TemplePiece.hash`).
fn hash(x: i32, y: i32, z: i32, seed: i64) -> i64 {
    let mut h = seed
        ^ i64::from(x).wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64)
        ^ i64::from(y).wrapping_mul(0xC2B2_AE3D_27D4_EB4F_u64 as i64)
        ^ i64::from(z).wrapping_mul(0x1656_67B1_9E37_79F9_u64 as i64);
    h = (h ^ ((h as u64) >> 33) as i64).wrapping_mul(0xFF51_AFD7_ED55_8CCD_u64 as i64);
    h = (h ^ ((h as u64) >> 33) as i64).wrapping_mul(0xC4CE_B9FE_1A85_EC53_u64 as i64);
    h ^ ((h as u64) >> 33) as i64
}

fn horn(facing: Dir) -> BlockSpec {
    BlockSpec::new(DRAGON_HORN).facing(facing)
}

fn relief(facing: Dir) -> BlockSpec {
    BlockSpec::new(ANCESTOR_RELIEF).facing(facing)
}

fn paper_lantern(hanging: bool) -> BlockSpec {
    BlockSpec::new(PAPER_LANTERN).flag("hanging", hanging)
}

const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:stone",
    "minecraft:cobblestone",
    "minecraft:stone_bricks",
    "minecraft:andesite",
    "minecraft:cracked_stone_bricks",
    "minecraft:mossy_cobblestone",
    "minecraft:cobbled_deepslate",
    "minecraft:deepslate_bricks",
    "minecraft:deepslate_tiles",
    "minecraft:cracked_deepslate_tiles",
    "minecraft:deepslate_tile_stairs",
    "minecraft:polished_deepslate",
    "minecraft:chiseled_deepslate",
    "minecraft:polished_blackstone",
    "minecraft:polished_blackstone_bricks",
    "minecraft:polished_blackstone_brick_stairs",
    "minecraft:polished_blackstone_brick_wall",
    "minecraft:polished_blackstone_wall",
    "minecraft:chiseled_polished_blackstone",
    "minecraft:gilded_blackstone",
    "minecraft:gold_block",
    "minecraft:lantern",
    "minecraft:soul_lantern",
    "minecraft:iron_chain",
    "minecraft:coarse_dirt",
    "minecraft:gravel",
    "minecraft:packed_mud",
    "minecraft:dirt_path",
    "minecraft:grindstone",
    "minecraft:chipped_anvil",
    "minecraft:barrel",
    "minecraft:chest",
    "minecraft:composter",
    "minecraft:red_bed",
    "minecraft:yellow_candle",
    "minecraft:red_candle",
    "minecraft:white_candle",
    "minecraft:calcite",
    "minecraft:enchanting_table",
    "minecraft:bookshelf",
    "minecraft:ladder",
    "minecraft:lectern",
    "minecraft:campfire",
    "minecraft:soul_campfire",
    "minecraft:lightning_rod",
    "minecraft:red_wall_banner",
    "minecraft:light_blue_wall_banner",
    "minecraft:blue_wall_banner",
    EMBER_BRAZIER,
    FROST_BRAZIER,
    STORM_BRAZIER,
    PAPER_LANTERN,
    ANCESTOR_RELIEF,
    PRAYER_WHEEL,
    SPARRING_POST,
    DRAGON_HORN,
    "dndclasses:ember_dragonstone_eye",
    "dndclasses:frost_dragonstone_eye",
    "dndclasses:storm_dragonstone_eye",
    "dndclasses:temple_lacquer_planks",
    "dndclasses:temple_lacquer_stairs",
    "dndclasses:temple_lacquer_slab",
    "dndclasses:temple_lacquer_fence",
    "dndclasses:ember_dragonscale_tiles",
    "dndclasses:ember_dragonscale_tile_stairs",
    "dndclasses:ember_dragonscale_tile_slab",
    "dndclasses:frost_dragonscale_tiles",
    "dndclasses:frost_dragonscale_tile_stairs",
    "dndclasses:frost_dragonscale_tile_slab",
    "dndclasses:storm_dragonscale_tiles",
    "dndclasses:storm_dragonscale_tile_stairs",
    "dndclasses:storm_dragonscale_tile_slab",
    "dndclasses:ember_scorched_stone",
    "dndclasses:frost_scorched_stone",
    "dndclasses:storm_scorched_stone",
    "dndclasses:ember_dragonstone",
    "dndclasses:ember_dragonstone_stairs",
    "dndclasses:ember_dragonstone_slab",
    "dndclasses:ember_dragonstone_wall",
    "dndclasses:frost_dragonstone",
    "dndclasses:frost_dragonstone_stairs",
    "dndclasses:frost_dragonstone_slab",
    "dndclasses:frost_dragonstone_wall",
    "dndclasses:storm_dragonstone",
    "dndclasses:storm_dragonstone_stairs",
    "dndclasses:storm_dragonstone_slab",
    "dndclasses:storm_dragonstone_wall",
    "dndclasses:ember_dragon_belly",
    "dndclasses:ember_dragon_belly_stairs",
    "dndclasses:ember_dragon_belly_slab",
    "dndclasses:frost_dragon_belly",
    "dndclasses:frost_dragon_belly_stairs",
    "dndclasses:frost_dragon_belly_slab",
    "dndclasses:storm_dragon_belly",
    "dndclasses:storm_dragon_belly_stairs",
    "dndclasses:storm_dragon_belly_slab",
    // Ground the slope copies from the columns it reshapes (see `slope::ground_block`).
    "minecraft:grass_block",
    "minecraft:dirt",
    "minecraft:coarse_dirt",
    "minecraft:podzol",
    "minecraft:rooted_dirt",
    "minecraft:mycelium",
    "minecraft:moss_block",
    "minecraft:snow_block",
    "minecraft:ice",
    "minecraft:packed_ice",
    "minecraft:blue_ice",
    "minecraft:granite",
    "minecraft:diorite",
    "minecraft:tuff",
    "minecraft:deepslate",
    "minecraft:sandstone",
    "minecraft:red_sandstone",
    "minecraft:terracotta",
    "minecraft:clay",
    "minecraft:mud",
    "minecraft:smooth_basalt",
    "minecraft:dripstone_block",
    "minecraft:sand",
    "minecraft:red_sand",
];

#[cfg(test)]
mod tests;
