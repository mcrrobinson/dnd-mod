//! Wears one chunk's slice of a desolate settlement down to its [`Level`] after its pieces are placed (Java
//! `Withering`, run from `Desolation.end`). Every decision comes from [`roll`] on the block position and the start,
//! so chunks agree where they meet. In order:
//!
//! 1. Fallen doorways: the door and the lintel over it come down in a heap on the threshold.
//! 2. Every block, top down: gold looted, then the level's changes (ground, plants, leaves, lights, glass, carpets,
//!    doors, cracked and mossy bricks, cobwebs). Snow on a block that's gone goes with it. (Containers are emptied
//!    as the pieces write them: [`super::desolation::strip_contents`].)
//! 3. Collapses, planned per piece from the start alone so they carry across chunk borders: breaches through its
//!    walls and roof, holes down through its roof and floors, some of what they knock out lying below.
//! 4. Support: what the breaches leave without support comes down ([`Withering::supports`]), and fragments left
//!    floating in this chunk fall ([`Withering::fragments`]).
//! 5. Overgrowth: flowers and tall grass, vines down the walls, moss on floors, moss and soil on the roofs.
//!
//! It covers the structure's box and [`ABOVE`] blocks above it, fading out over the outer [`FADE`].
//!
//! Horizon runs it as a last piece appended to every desolate start ([`WitheringPiece`]), which carries the start's
//! chunk, box and pieces.

use super::canvas::{BBox, Pos};
use super::desolation::{Level, Params, patches, roll};
use super::dir::Dir;

pub const FADE: i32 = 6;
/// Blocks above the structure's box that are withered too (pieces build above their own boxes).
pub const ABOVE: i32 = 24;
pub const DEAD_BUSH: f32 = 0.3;
/// How far a breach looks down for the ground its rubble falls on.
pub const RUBBLE_FALL: i32 = 24;
/// A piece this many blocks square gets the level's number of breaches and holes; others by their area.
pub const PIECE_SIZE: i32 = 12;
pub const MAX_PIECE_FACTOR: f32 = 12.0;
pub const MIN_PIECE_FACTOR: f32 = 0.4;
/// A piece this many times `PIECE_SIZE`'s area or more has half its breaches anywhere inside it.
pub const BIG_PIECE: f32 = 2.0;
pub const LINTEL_FALLS: f32 = 0.8;
pub const LINTEL_TOP_FALLS: f32 = 0.5;
/// How many floors (and roofs) a hole goes down through.
pub const HOLE_FLOORS: i32 = 3;
pub const CAVE_DAMAGE: f32 = 0.25;
pub const HEAP_DAMAGE: f32 = 0.55;
pub const WALL_BAND: i32 = 2;
pub const SAG_REACH: f32 = 1.0;
pub const HEAP_RUBBLE: f32 = 0.7;
pub const ROOF_SCAN: i32 = 3;
/// The least share of the blocks a piece with its own ruin knocks out that are thrown onto the ground.
pub const THROWN_RUBBLE: f32 = 0.5;
/// How far a thrown block can fall to the ground (down a slope from the top of a wall).
pub const THROWN_FALL: i32 = 40;
/// How far round a piece's own breach its bricks are cracked, and how many of them.
pub const RIM: f32 = 1.5;
pub const RIM_CRACKED: f32 = 0.6;
pub const COLLAPSED_RUBBLE: &str = "dndclasses:collapsed_rubble";
pub const MAX_LAYERS: i32 = 8;

const FLOWERS: [&str; 10] = [
    "minecraft:short_grass",
    "minecraft:short_grass",
    "minecraft:short_grass",
    "minecraft:fern",
    "minecraft:dandelion",
    "minecraft:poppy",
    "minecraft:oxeye_daisy",
    "minecraft:cornflower",
    "minecraft:azure_bluet",
    "minecraft:allium",
];

/// Every block the withering may set that a structure might not place itself (for the startup palette).
pub const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:water",
    "minecraft:cobweb",
    "minecraft:dirt",
    "minecraft:coarse_dirt",
    "minecraft:dirt_path",
    "minecraft:grass_block",
    "minecraft:dead_bush",
    "minecraft:short_grass",
    "minecraft:fern",
    "minecraft:dandelion",
    "minecraft:poppy",
    "minecraft:oxeye_daisy",
    "minecraft:cornflower",
    "minecraft:azure_bluet",
    "minecraft:allium",
    "minecraft:flower_pot",
    "minecraft:potted_dead_bush",
    "minecraft:carved_pumpkin",
    "minecraft:cracked_stone_bricks",
    "minecraft:cracked_deepslate_bricks",
    "minecraft:cracked_deepslate_tiles",
    "minecraft:cracked_polished_blackstone_bricks",
    "minecraft:cracked_nether_bricks",
    "minecraft:mossy_stone_bricks",
    "minecraft:mossy_cobblestone",
    "minecraft:moss_carpet",
    "minecraft:vine",
    "dndclasses:cracked_runic_deepslate_bricks",
    "dndclasses:mossy_runic_deepslate_bricks",
    "dndclasses:mossy_thatch",
    COLLAPSED_RUBBLE,
    "dndclasses:tattered_white_carpet",
    "dndclasses:tattered_orange_carpet",
    "dndclasses:tattered_magenta_carpet",
    "dndclasses:tattered_light_blue_carpet",
    "dndclasses:tattered_yellow_carpet",
    "dndclasses:tattered_lime_carpet",
    "dndclasses:tattered_pink_carpet",
    "dndclasses:tattered_gray_carpet",
    "dndclasses:tattered_light_gray_carpet",
    "dndclasses:tattered_cyan_carpet",
    "dndclasses:tattered_purple_carpet",
    "dndclasses:tattered_blue_carpet",
    "dndclasses:tattered_brown_carpet",
    "dndclasses:tattered_green_carpet",
    "dndclasses:tattered_red_carpet",
    "dndclasses:tattered_black_carpet",
];

const DYES: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// `minecraft:replaceable` (26.3) minus air and the liquids.
pub const REPLACEABLE: &[&str] = &[
    "minecraft:short_grass",
    "minecraft:tall_grass",
    "minecraft:fern",
    "minecraft:large_fern",
    "minecraft:dead_bush",
    "minecraft:bush",
    "minecraft:short_dry_grass",
    "minecraft:tall_dry_grass",
    "minecraft:seagrass",
    "minecraft:tall_seagrass",
    "minecraft:vine",
    "minecraft:glow_lichen",
    "minecraft:snow",
    "minecraft:fire",
    "minecraft:soul_fire",
    "minecraft:light",
    "minecraft:structure_void",
    "minecraft:crimson_roots",
    "minecraft:warped_roots",
    "minecraft:nether_sprouts",
    "minecraft:hanging_roots",
    "minecraft:leaf_litter",
    "minecraft:resin_clump",
];

/// The blocks of one chunk, read and written by name and property.
pub trait Region {
    fn chunk_box(&self) -> BBox;
    /// The block's id; air outside the chunk.
    fn name(&mut self, pos: Pos) -> String;
    fn prop(&mut self, pos: Pos, key: &str) -> Option<String>;
    /// Draws as a full solid block (stands in for opaque full cube, full cube and solid top face).
    fn solid(&mut self, pos: Pos) -> bool;
    /// Sets `name` with `props` (the rest default); false if the block wasn't requested at startup.
    fn put(&mut self, pos: Pos, name: &str, props: &[(&str, &str)]) -> bool;
    /// Changes one property of the block there.
    fn put_prop(&mut self, pos: Pos, key: &str, value: &str);
    /// Whether `name` can be set.
    fn known(&self, name: &str) -> bool;
}

// ---- what blocks are, by name --------------------------------------------------------------------------------
// TODO(horizon-api): PieceContext has no block-tag, block-entity, hardness, material or face-shape read; these name
// tests stand in for the Java's `isIn(BlockTags...)`, `getBlockEntity`, `getHardness`, `getMaterial` and
// `isSideSolidFullSquare`.

fn path(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, p)| p)
}

pub fn is_air(name: &str) -> bool {
    matches!(
        name,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    )
}

fn liquid(name: &str) -> bool {
    matches!(
        name,
        "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
    )
}

fn replaceable(name: &str) -> bool {
    liquid(name) || REPLACEABLE.contains(&name)
}

fn leaves(name: &str) -> bool {
    name.ends_with("_leaves")
}

fn log(name: &str) -> bool {
    let p = path(name);
    (p.ends_with("_log") || p.ends_with("_wood") || p.ends_with("_hyphae") || p.ends_with("_stem"))
        && !p.contains("mushroom")
        && !p.ends_with("melon_stem")
        && !p.ends_with("pumpkin_stem")
}

fn natural_log(name: &str) -> bool {
    log(name) && !path(name).starts_with("stripped_")
}

/// Ground and stone the land is made of (`built`'s tag list).
fn natural(name: &str) -> bool {
    const NATURAL: &[&str] = &[
        "stone",
        "granite",
        "diorite",
        "andesite",
        "tuff",
        "deepslate",
        "dirt",
        "grass_block",
        "podzol",
        "coarse_dirt",
        "mycelium",
        "rooted_dirt",
        "moss_block",
        "pale_moss_block",
        "mud",
        "muddy_mangrove_roots",
        "sand",
        "red_sand",
        "suspicious_sand",
        "terracotta",
        "snow",
        "snow_block",
        "powder_snow",
        "ice",
        "packed_ice",
        "blue_ice",
        "frosted_ice",
        "gravel",
        "bedrock",
        "sandstone",
        "red_sandstone",
        "clay",
        "calcite",
        "dripstone_block",
        "pointed_dripstone",
        "amethyst_block",
        "budding_amethyst",
        "obsidian",
    ];
    if !name.starts_with("minecraft:") {
        return false;
    }
    let p = path(name);
    NATURAL.contains(&p)
        || leaves(name)
        || log(name)
        || p.ends_with("_ore")
        || (p.ends_with("_terracotta") && !p.ends_with("glazed_terracotta"))
}

/// Holds a block entity (`getBlockEntity(pos) != null`).
pub fn has_block_entity(name: &str) -> bool {
    const PARTS: &[&str] = &[
        "chest",
        "barrel",
        "shulker_box",
        "furnace",
        "smoker",
        "hopper",
        "dispenser",
        "dropper",
        "sign",
        "_bed",
        "banner",
        "skull",
        "_head",
        "campfire",
        "beehive",
        "bee_nest",
        "spawner",
        "brewing_stand",
        "enchanting_table",
        "jukebox",
        "bell",
        "lectern",
        "decorated_pot",
        "chiseled_bookshelf",
        "shelf",
        "conduit",
        "beacon",
        "comparator",
        "daylight_detector",
        "crafter",
        "vault",
        "sculk_sensor",
        "sculk_shrieker",
        "sculk_catalyst",
        "end_portal",
        "end_gateway",
        "creaking_heart",
        "trap_trigger",
        "obstacle",
        "strongbox",
    ];
    let p = path(name);
    PARTS.iter().any(|part| p.contains(part))
}

fn banner_or_head(name: &str) -> bool {
    let p = path(name);
    p.contains("banner") || p.contains("skull") || p.ends_with("_head")
}

/// `getHardness < 0`.
fn unbreakable(name: &str) -> bool {
    matches!(
        path(name),
        "bedrock"
            | "barrier"
            | "command_block"
            | "chain_command_block"
            | "repeating_command_block"
            | "structure_block"
            | "jigsaw"
            | "end_portal"
            | "end_portal_frame"
            | "end_gateway"
            | "nether_portal"
            | "light"
            | "moving_piston"
            | "test_block"
            | "test_instance_block"
    )
}

/// `Material.STONE`, near enough: masonry, stone and terracotta.
fn stony(name: &str) -> bool {
    const PARTS: &[&str] = &[
        "stone",
        "brick",
        "deepslate",
        "blackstone",
        "andesite",
        "diorite",
        "granite",
        "tuff",
        "basalt",
        "prismarine",
        "quartz",
        "terracotta",
        "concrete",
        "purpur",
        "obsidian",
        "calcite",
        "_ore",
        "tiles",
        "drowstone",
        "faerzress",
    ];
    let p = path(name);
    PARTS.iter().any(|part| p.contains(part)) && !p.contains("wood") && !p.contains("mud_brick")
}

fn tall_plant(name: &str) -> bool {
    matches!(
        path(name),
        "tall_grass"
            | "large_fern"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "tall_seagrass"
            | "pitcher_plant"
            | "tall_dry_grass"
    )
}

fn crop(name: &str) -> bool {
    let p = path(name);
    matches!(
        p,
        "wheat"
            | "carrots"
            | "potatoes"
            | "beetroots"
            | "torchflower_crop"
            | "pitcher_crop"
            | "sweet_berry_bush"
    ) || p.ends_with("_stem") && !log(name)
        || p.ends_with("_crop")
        || p.ends_with("_crops")
}

/// `PlantBlock`, not a dead bush or mushroom.
fn plant(name: &str) -> bool {
    const PLANTS: &[&str] = &[
        "short_grass",
        "fern",
        "bush",
        "dandelion",
        "poppy",
        "blue_orchid",
        "allium",
        "azure_bluet",
        "red_tulip",
        "orange_tulip",
        "white_tulip",
        "pink_tulip",
        "oxeye_daisy",
        "cornflower",
        "lily_of_the_valley",
        "torchflower",
        "wither_rose",
        "open_eyeblossom",
        "closed_eyeblossom",
        "azalea",
        "flowering_azalea",
        "lily_pad",
        "seagrass",
        "crimson_roots",
        "warped_roots",
        "nether_sprouts",
        "crimson_fungus",
        "warped_fungus",
        "pink_petals",
        "wildflowers",
        "short_dry_grass",
    ];
    let p = path(name);
    tall_plant(name) || PLANTS.contains(&p) || p.ends_with("_sapling") || p == "mangrove_propagule"
}

fn lantern(name: &str) -> bool {
    let p = path(name);
    p.ends_with("lantern") && p != "jack_o_lantern" && p != "sea_lantern"
}

fn glass(name: &str) -> bool {
    let p = path(name);
    name.starts_with("minecraft:")
        && (p == "glass" || p.ends_with("stained_glass") || p.ends_with("glass_pane"))
}

fn door(name: &str) -> bool {
    path(name).ends_with("_door")
}

fn cracked(name: &str) -> Option<&'static str> {
    Some(match name {
        "minecraft:stone_bricks" => "minecraft:cracked_stone_bricks",
        "minecraft:deepslate_bricks" => "minecraft:cracked_deepslate_bricks",
        "minecraft:deepslate_tiles" => "minecraft:cracked_deepslate_tiles",
        "minecraft:polished_blackstone_bricks" => "minecraft:cracked_polished_blackstone_bricks",
        "minecraft:nether_bricks" => "minecraft:cracked_nether_bricks",
        "dndclasses:runic_deepslate_bricks" => "dndclasses:cracked_runic_deepslate_bricks",
        _ => return None,
    })
}

fn mossy(name: &str) -> Option<&'static str> {
    Some(match name {
        "minecraft:stone_bricks" => "minecraft:mossy_stone_bricks",
        "minecraft:cobblestone" => "minecraft:mossy_cobblestone",
        "dndclasses:runic_deepslate_bricks" => "dndclasses:mossy_runic_deepslate_bricks",
        "dndclasses:thatch" => "dndclasses:mossy_thatch",
        _ => return None,
    })
}

/// The slab of `name`'s family, from its base block, stairs, wall or itself, by the families' naming.
pub fn slab_candidates(name: &str) -> Vec<String> {
    let (ns, p) = name.split_once(':').unwrap_or(("minecraft", name));
    let mut out = Vec::new();
    if p.ends_with("_slab") {
        out.push(name.to_string());
        return out;
    }
    let base = p
        .strip_suffix("_stairs")
        .or_else(|| p.strip_suffix("_wall"))
        .or_else(|| p.strip_suffix("_planks"))
        .or_else(|| p.strip_suffix("_vertical_slab"));
    if let Some(b) = base {
        out.push(format!("{ns}:{b}_slab"));
    }
    if let Some(b) = p.strip_suffix("bricks").or_else(|| p.strip_suffix("tiles")) {
        let tail = if p.ends_with("bricks") {
            "brick"
        } else {
            "tile"
        };
        out.push(format!("{ns}:{b}{tail}_slab"));
    }
    out.push(format!("{ns}:{p}_slab"));
    out
}

/// A fallen or knocked-out block, as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub name: String,
    pub solid: bool,
}

/// A block to lay down: a name and properties.
pub type Laid = (String, Vec<(&'static str, String)>);

pub fn laid(name: &str) -> Laid {
    (name.to_string(), Vec::new())
}

/// A breach planned for piece `piece` (counted from 1): centre, radius and face (0-3 walls, 4 roof, 5 inside).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Breach {
    piece: usize,
    x: i32,
    y: i32,
    z: i32,
    radius: f32,
    face: i32,
}

impl Breach {
    fn distance(&self, px: i32, pz: i32) -> f64 {
        (f64::from(px - self.x).powi(2) + f64::from(pz - self.z).powi(2)).sqrt()
    }
}

/// A piece that plans its own collapse instead of the breaches and holes aimed at its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OwnRuin {
    #[default]
    None,
    /// The Cogsdeep observatory: its dome caves in on its own plan as it's built, and a hole or breach would leave
    /// bits of the rim floating.
    Observatory,
    /// The dwarven fortress gate facing this way (Java `GatePiece`, a `Ruinable`): its siege.
    FortressGate(Dir),
}

impl OwnRuin {
    fn code(self) -> i32 {
        match self {
            OwnRuin::None => 0,
            OwnRuin::Observatory => 1,
            OwnRuin::FortressGate(d) => 2 + d.horizontal(),
        }
    }

    fn of_code(code: i32) -> OwnRuin {
        match code {
            0 => OwnRuin::None,
            1 => OwnRuin::Observatory,
            n => OwnRuin::FortressGate(Dir::from_horizontal(n - 2)),
        }
    }
}

/// One of the start's pieces, as the withering sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PieceBox {
    pub bbox: BBox,
    pub ruin: OwnRuin,
}

/// What a piece with its own ruin knocks its collapse out with (Java `Ruinable.Ruin`). Positions are world
/// positions. The piece plans the same collapse in every chunk from its own data and [`Ruin::roll`]; the ruin
/// carves only the part in this chunk. Nothing a piece plans may depend on the blocks in another chunk.
pub trait Ruin {
    fn level(&self) -> Level;
    /// A number in [0, 1) fixed by the start, the piece and the arguments, the same in every chunk.
    fn roll(&self, a: i32, b: i32, c: i32, k: i32) -> f32;
    /// Smooth noise in [0, 1) over a/b, in blobs about `size` across.
    fn patches(&self, a: i32, b: i32, size: i32, k: i32) -> f32;
    /// Whether anything within `r` blocks of column x/z is in this chunk.
    fn near(&self, x: i32, z: i32, r: i32) -> bool;
    /// A ragged hole of about `radius` round the line from `from` to `to`, through every built block on the way.
    /// Some of what it knocks out is thrown `out` up to `reach` blocks and lies on the ground.
    fn breach(&mut self, from: Pos, to: Pos, radius: f32, out: Dir, reach: i32);
    /// Knocks column x/z down from `top` to `bottom`: the built blocks, and anything at all above `cover` (rock
    /// heaped on top of a wall). Left alone if anything but air stands on `top`, so the mountain over a wall never
    /// floats. Some of it is thrown `out` up to `reach` blocks.
    #[allow(clippy::too_many_arguments)]
    fn crumble(&mut self, x: i32, z: i32, top: i32, bottom: i32, cover: i32, out: Dir, reach: i32);
    /// A pillar that broke and fell `out`: `fallen` (its blocks from the break up) lie end to end on the ground
    /// from `foot` outwards, laid on their side, some of them smashed to rubble.
    fn topple(&mut self, foot: Pos, out: Dir, fallen: &[Laid]);
    /// Debris on the ground in column x/z, looking down from `y`: rubble, slabs or whole blocks of `materials`,
    /// more and bigger the higher `amount` (0 for none, 1 for a lot).
    fn scree(&mut self, x: i32, y: i32, z: i32, amount: f32, materials: &[&str]);
    /// Takes away the hanging and attached blocks in `area` (banners, lanterns, torches) left with nothing to hold
    /// them.
    fn tidy(&mut self, area: BBox);
}

fn count(mean: f32, roll: f32) -> i32 {
    mean as i32 + i32::from(roll < mean - (mean as i32) as f32)
}

fn size(b: &BBox, axis: usize) -> i32 {
    b.max[axis] - b.min[axis] + 1
}

/// One chunk's withering.
pub struct Withering<'a> {
    r: &'a mut dyn Region,
    pieces: &'a [PieceBox],
    bbox: BBox,
    chunk: BBox,
    level: Level,
    p: Params,
    salt: i64,
    min: Pos,
    max: Pos,
    planned: Vec<Breach>,
    /// Blocks changed, collapses, blocks fallen for want of support.
    pub counts: [u32; 3],
}

impl<'a> Withering<'a> {
    /// `start` is the start's chunk (its `ChunkPos.toLong` salts every roll); `bbox` the start's box.
    pub fn new(
        r: &'a mut dyn Region,
        start: [i32; 2],
        bbox: BBox,
        pieces: &'a [PieceBox],
        level: Level,
    ) -> Self {
        let chunk = r.chunk_box();
        let min = [
            bbox.min[0].max(chunk.min[0]),
            bbox.min[1].max(chunk.min[1]),
            bbox.min[2].max(chunk.min[2]),
        ];
        let max = [
            bbox.max[0].min(chunk.max[0]),
            (bbox.max[1] + ABOVE).min(chunk.max[1]),
            bbox.max[2].min(chunk.max[2]),
        ];
        Withering {
            r,
            pieces,
            bbox,
            chunk,
            level,
            p: level.params(),
            salt: super::desolation::chunk_key(start[0], start[1]),
            min,
            max,
            planned: Vec::new(),
            counts: [0; 3],
        }
    }

    pub fn run(&mut self) {
        self.doorways();
        for x in self.min[0]..=self.max[0] {
            for z in self.min[2]..=self.max[2] {
                if self.faded(x, z) {
                    continue;
                }
                // Top down, so a cobweb sees the ceiling above it as it ends up.
                for y in (self.min[1]..=self.max[1]).rev() {
                    self.wither_block([x, y, z]);
                }
            }
        }
        self.collapses();
        self.supports();
        self.fragments();
        let p = self.p;
        if p.flowers > 0.0 || p.vines > 0.0 || p.roofs > 0.0 || p.floor_moss > 0.0 {
            self.overgrow();
        }
        // TODO(horizon-api): no configured-feature placement from a structure piece, so an overgrown settlement's
        // trees grown up inside (`Withering.trees`, `level.trees` a chunk: oak, birch, oak) aren't planted.
    }

    fn roll(&self, x: i32, y: i32, z: i32, k: i32) -> f32 {
        roll(self.salt, x, y, z, k)
    }

    /// Whether column x/z is left alone, near the edge of the structure's box.
    fn faded(&self, x: i32, z: i32) -> bool {
        let b = &self.bbox;
        let edge = (x - b.min[0])
            .min(b.max[0] - x)
            .min((z - b.min[2]).min(b.max[2] - z));
        self.roll(x, 0, z, 0) >= (edge + 1) as f32 / (FADE + 1) as f32
    }

    // ---- reads

    fn name(&mut self, pos: Pos) -> String {
        if self.chunk.contains(pos) {
            self.r.name(pos)
        } else {
            "minecraft:air".into()
        }
    }

    fn fluid(&mut self, pos: Pos, name: &str) -> bool {
        liquid(name) || self.r.prop(pos, "waterlogged").as_deref() == Some("true")
    }

    fn still_fluid(&mut self, pos: Pos, name: &str) -> bool {
        if liquid(name) {
            return name != "minecraft:bubble_column"
                && self.r.prop(pos, "level").as_deref() == Some("0");
        }
        self.r.prop(pos, "waterlogged").as_deref() == Some("true")
    }

    /// Air or replaceable, without a liquid.
    fn open(&mut self, pos: Pos) -> bool {
        let name = self.name(pos);
        is_air(&name) || replaceable(&name) && !self.fluid(pos, &name)
    }

    /// Part of a building rather than the land: what a breach knocks out.
    fn built(&mut self, pos: Pos, name: &str) -> bool {
        if is_air(name) || replaceable(name) || self.fluid(pos, name) {
            return false;
        }
        !natural(name)
    }

    fn knockable(&mut self, pos: Pos, name: &str) -> bool {
        self.built(pos, name) && !has_block_entity(name) && !unbreakable(name)
    }

    /// Can come down for want of support: built (or a log, if `logs`), breakable, holding no block entity but a
    /// banner or a head.
    fn loose(&mut self, pos: Pos, name: &str, logs: bool) -> bool {
        let built = self.built(pos, name);
        if !(built && !natural_log(name) || logs && log(name)) || unbreakable(name) {
            return false;
        }
        !has_block_entity(name) || banner_or_head(name)
    }

    /// `isSideSolidFullSquare(UP)`, near enough.
    fn solid_top(&mut self, pos: Pos) -> bool {
        if !self.chunk.contains(pos) {
            return false;
        }
        if self.r.solid(pos) {
            return true;
        }
        let name = self.r.name(pos);
        let p = path(&name);
        if p.ends_with("_slab") {
            return matches!(self.r.prop(pos, "type").as_deref(), Some("top" | "double"));
        }
        if p.ends_with("_stairs") {
            return self.r.prop(pos, "half").as_deref() == Some("top");
        }
        glass(&name) && !p.ends_with("pane")
            || leaves(&name)
            || name == COLLAPSED_RUBBLE && self.layers(pos) >= MAX_LAYERS
    }

    fn layers(&mut self, pos: Pos) -> i32 {
        self.r
            .prop(pos, "layers")
            .and_then(|l| l.parse().ok())
            .unwrap_or(1)
    }

    fn cell(&mut self, pos: Pos, name: String) -> Cell {
        let solid = self.r.solid(pos);
        Cell { name, solid }
    }

    // ---- writes

    fn set(&mut self, pos: Pos, name: &str, props: &[(&str, &str)]) {
        if !self.chunk.contains(pos) {
            return;
        }
        self.r.put(pos, name, props);
        self.counts[0] += 1;
        self.clear_snow(pos);
    }

    fn set_laid(&mut self, pos: Pos, piece: &Laid) {
        let props: Vec<(&str, &str)> = piece.1.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.set(pos, &piece.0, &props);
    }

    /// Snow that lay on leaves or a roof that's gone.
    fn clear_snow(&mut self, pos: Pos) {
        let up = [pos[0], pos[1] + 1, pos[2]];
        if self.chunk.contains(up) && self.r.name(up) == "minecraft:snow" && !self.solid_top(pos) {
            self.r.put(up, "minecraft:air", &[]);
        }
    }

    fn air(&mut self, pos: Pos) {
        self.set(pos, "minecraft:air", &[]);
    }

    // ---- every block

    fn wither_block(&mut self, pos: Pos) {
        let name = self.r.name(pos);
        if matches!(path(&name), "beehive" | "bee_nest")
            && self.r.prop(pos, "honey_level").as_deref() != Some("0")
        {
            // A fresh hive: no honey (its bees went as the pieces wrote it).
            self.r.put_prop(pos, "honey_level", "0");
            return;
        }
        match self.withered(pos, &name) {
            Change::Keep => {}
            Change::Set(laid) => self.set_laid(pos, &laid),
            Change::Prop(key, value) => {
                self.r.put_prop(pos, key, value);
                self.counts[0] += 1;
            }
        }
        // TODO(horizon-api): panes beside a broken one keep their arm towards it (no `markBlockForPostProcessing`).
    }

    /// What the block at `pos` becomes.
    fn withered(&mut self, pos: Pos, name: &str) -> Change {
        let [x, y, z] = pos;
        let l = self.p;
        let level = self.level;
        let roll = self.roll(x, y, z, 1);
        let empty = if self.still_fluid(pos, name) {
            "minecraft:water"
        } else {
            "minecraft:air"
        };
        let set = |n: &str| Change::Set(laid(n));
        if is_air(name) {
            let up = [x, y + 1, z];
            return if roll < l.cobwebs && self.chunk.contains(up) && self.r.solid(up) {
                set("minecraft:cobweb")
            } else {
                Change::Keep
            };
        }
        let p = path(name).to_string();
        // Looted.
        if matches!(
            name,
            "minecraft:gold_block" | "minecraft:cake" | "dndclasses:treasury_coin_pile"
        ) || p.ends_with("candle_cake")
        {
            return set("minecraft:air");
        }
        // The ground.
        if name == "minecraft:grass_block" {
            if patches(self.salt, x, z, 6, 2) < l.bare_ground {
                return set(if level == Level::Raided && roll < 0.2 {
                    "minecraft:dirt_path"
                } else if roll < 0.55 {
                    "minecraft:coarse_dirt"
                } else {
                    "minecraft:dirt"
                });
            }
            return Change::Keep;
        }
        if matches!(
            name,
            "minecraft:dirt"
                | "minecraft:coarse_dirt"
                | "minecraft:dirt_path"
                | "minecraft:farmland"
        ) {
            let open = self.open([x, y + 1, z]);
            if open && l.regrowth > 0.0 && patches(self.salt, x, z, 5, 3) < l.regrowth {
                return set("minecraft:grass_block");
            }
            if name == "minecraft:farmland" {
                return set(if level == Level::Abandoned {
                    "minecraft:dirt"
                } else {
                    "minecraft:coarse_dirt"
                });
            }
            return Change::Keep;
        }
        if name == "minecraft:moss_block" && level == Level::Forsaken {
            return set("minecraft:coarse_dirt");
        }
        // Plants.
        if crop(name) {
            if level == Level::Overgrown {
                return if roll < 0.7 {
                    set("minecraft:short_grass")
                } else {
                    set(self.flower(x, y, z))
                };
            }
            return set(if roll < DEAD_BUSH {
                "minecraft:dead_bush"
            } else {
                "minecraft:air"
            });
        }
        if plant(name) {
            // A tall plant decides by its lower half, so both halves agree.
            let lower = !tall_plant(name) || self.r.prop(pos, "half").as_deref() != Some("upper");
            let base = if lower { y } else { y - 1 };
            if self.roll(x, base, z, 4) >= l.wild_die {
                return Change::Keep;
            }
            let dry = !self.fluid(pos, name);
            return set(if lower && roll < DEAD_BUSH && dry {
                "minecraft:dead_bush"
            } else {
                empty
            });
        }
        if leaves(name) {
            return if roll < l.leaves_kept {
                Change::Keep
            } else {
                set(empty)
            };
        }
        if matches!(name, "minecraft:fire" | "minecraft:soul_fire") {
            return set("minecraft:air");
        }
        if level == Level::Forsaken
            && matches!(
                name,
                "minecraft:vine"
                    | "minecraft:glow_lichen"
                    | "minecraft:moss_carpet"
                    | "minecraft:sugar_cane"
                    | "minecraft:hanging_roots"
                    | "minecraft:spore_blossom"
            )
        {
            return set(empty);
        }
        if name.starts_with("minecraft:potted_") && level != Level::Overgrown {
            return set(if roll < 0.5 {
                "minecraft:potted_dead_bush"
            } else {
                "minecraft:flower_pot"
            });
        }
        // Lights.
        if matches!(
            p.as_str(),
            "torch" | "wall_torch" | "soul_torch" | "soul_wall_torch"
        ) && name.starts_with("minecraft:")
        {
            return if roll < l.torches_kept {
                Change::Keep
            } else {
                set("minecraft:air")
            };
        }
        if lantern(name) {
            return if roll < l.lanterns_kept {
                Change::Keep
            } else {
                set(empty)
            };
        }
        if name == "minecraft:jack_o_lantern" {
            let facing = self.r.prop(pos, "facing").unwrap_or_else(|| "north".into());
            return Change::Set(("minecraft:carved_pumpkin".into(), vec![("facing", facing)]));
        }
        if self.r.prop(pos, "lit").as_deref() == Some("true") {
            // Campfires may still smoulder after a raid; candles, furnaces and lamps are out.
            return if p.ends_with("campfire") && roll < l.fires_lit {
                Change::Keep
            } else {
                Change::Prop("lit", "false")
            };
        }
        if glass(name) {
            return if roll < l.glass_broken {
                set(empty)
            } else {
                Change::Keep
            };
        }
        if p.ends_with("_carpet") && !p.contains("moss_carpet") {
            if roll < l.carpets_gone {
                return set("minecraft:air");
            }
            let dye = DYES
                .iter()
                .find(|d| name == format!("minecraft:{d}_carpet"));
            if let Some(dye) = dye
                && roll < l.carpets_gone + l.carpets_tattered
            {
                return Change::Set(laid(&format!("dndclasses:tattered_{dye}_carpet")));
            }
            return Change::Keep;
        }
        if door(name) {
            let base = if self.r.prop(pos, "half").as_deref() == Some("upper") {
                y - 1
            } else {
                y
            };
            return if self.roll(x, base, z, 9) < l.doors_broken {
                set(empty)
            } else {
                Change::Keep
            };
        }
        let wear = self.roll(x, y, z, 10);
        if wear < l.cracked + l.mossy {
            let worn = if wear < l.cracked {
                cracked(name)
            } else {
                mossy(name)
            };
            if let Some(worn) = worn {
                return set(worn);
            }
        }
        Change::Keep
    }

    fn flower(&self, x: i32, y: i32, z: i32) -> &'static str {
        FLOWERS[((self.roll(x, y, z, 5) * FLOWERS.len() as f32) as usize).min(FLOWERS.len() - 1)]
    }

    // ---- fallen doorways

    fn doorways(&mut self) {
        if self.p.doorways <= 0.0 {
            return;
        }
        let mut doors = Vec::new();
        for x in self.min[0]..=self.max[0] {
            for z in self.min[2]..=self.max[2] {
                if self.faded(x, z) {
                    continue;
                }
                for y in self.min[1]..=self.max[1] {
                    let pos = [x, y, z];
                    let name = self.r.name(pos);
                    if door(&name)
                        && self.r.prop(pos, "half").as_deref() == Some("lower")
                        && self.roll(x, y, z, 70) < self.p.doorways
                    {
                        doors.push(pos);
                    }
                }
            }
        }
        for d in doors {
            self.counts[1] += 1;
            let along = match self.r.prop(d, "facing").as_deref() {
                Some("east") => [0, 1],
                Some("south") => [-1, 0],
                Some("west") => [0, -1],
                _ => [1, 0],
            };
            let mut lintel: Option<Cell> = None;
            self.air(d);
            let up = [d[0], d[1] + 1, d[2]];
            if door(&self.name(up)) {
                self.air(up);
            }
            for dy in 2..=3 {
                for side in -1..=1 {
                    let at = [d[0] + along[0] * side, d[1] + dy, d[2] + along[1] * side];
                    if !self.chunk.contains(at) {
                        continue;
                    }
                    let name = self.r.name(at);
                    let chance = if dy == 2 {
                        LINTEL_FALLS
                    } else {
                        LINTEL_TOP_FALLS
                    };
                    if self.knockable(at, &name) && self.roll(at[0], at[1], at[2], 71) < chance {
                        let cell = self.cell(at, name);
                        self.air(at);
                        if side != 0 {
                            self.fall(at, &cell);
                        }
                        lintel.get_or_insert(cell);
                    }
                }
            }
            // The heap where the door was.
            let heap = lintel.and_then(|l| self.debris(&l, self.roll(d[0], d[1], d[2], 72), true));
            if let Some(heap) = heap
                && self.solid_top([d[0], d[1] - 1, d[2]])
            {
                self.set_laid(d, &heap);
            }
        }
    }

    // ---- collapses

    fn collapses(&mut self) {
        let pieces = self.pieces;
        for (i, piece) in pieces.iter().enumerate() {
            let index = (i + 1) as i32;
            let b = piece.bbox;
            match piece.ruin {
                OwnRuin::None => {}
                OwnRuin::Observatory => continue,
                OwnRuin::FortressGate(facing) => {
                    let mut ruin = PieceRuin::new(self, index);
                    if super::fortress::ruin_gate(&mut ruin, b, facing) {
                        continue;
                    }
                }
            }
            let area = (size(&b, 0) * size(&b, 2)) as f32 / (PIECE_SIZE * PIECE_SIZE) as f32;
            let factor = area.clamp(MIN_PIECE_FACTOR, MAX_PIECE_FACTOR);
            let breaches = count(self.p.breaches * factor, self.roll(index, 0, 0, 60));
            for j in 0..breaches {
                let inside = factor >= BIG_PIECE && self.roll(index, j, 0, 69) < 0.5;
                self.planned_breach(&b, index, j, inside);
            }
            let holes = count(self.p.floor_holes * factor, self.roll(index, 0, 0, 65));
            for j in 0..holes {
                self.hole(&b, index, j);
            }
        }
    }

    fn near_chunk(&self, x: i32, z: i32, r: i32) -> bool {
        let c = &self.chunk;
        !(x + r < c.min[0] || x - r > c.max[0] || z + r < c.min[2] || z - r > c.max[2])
    }

    fn planned_breach(&mut self, b: &BBox, index: i32, j: i32, inside: bool) {
        let face = if inside {
            5
        } else {
            (self.roll(index, j, 1, 61) * 5.0) as i32
        };
        let t = self.roll(index, j, 2, 62);
        let h = self.roll(index, j, 3, 63);
        let mut x = b.min[0] + (t * size(b, 0) as f32) as i32;
        let mut z = b.min[2] + (t * size(b, 2) as f32) as i32;
        let mut y = b.min[1] + 1 + (h * (size(b, 1) - 2).max(1) as f32) as i32;
        match face {
            0 => z = b.min[2] + 1,
            1 => z = b.max[2] - 1,
            2 => x = b.min[0] + 1,
            3 => x = b.max[0] - 1,
            5 => z = b.min[2] + (self.roll(index, j, 4, 62) * size(b, 2) as f32) as i32,
            _ => {
                x = b.min[0] + (t * size(b, 0) as f32) as i32;
                z = b.min[2] + (self.roll(index, j, 4, 62) * size(b, 2) as f32) as i32;
                y = b.max[1] - (h * 3.0) as i32;
            }
        }
        let radius = self.p.breach_min
            + (self.p.breach_max - self.p.breach_min) * self.roll(index, j, 5, 64);
        self.planned.push(Breach {
            piece: index as usize,
            x,
            y,
            z,
            radius,
            face,
        });
        if self.near_chunk(x, z, radius.ceil() as i32 + 1) {
            self.breach([x, y, z], radius);
        }
    }

    /// A ragged hole of about `radius` through the built blocks round `centre` (this chunk's part), and rubble.
    fn breach(&mut self, centre: Pos, radius: f32) {
        self.counts[1] += 1;
        let mut knocked = Vec::new();
        let r = (radius * 1.25).ceil() as i32;
        for dy in (-r..=r).rev() {
            for dx in -r..=r {
                for dz in -r..=r {
                    let pos = [centre[0] + dx, centre[1] + dy, centre[2] + dz];
                    if !self.chunk.contains(pos) {
                        continue;
                    }
                    // Ragged: each block's own reach, between 0.75 and 1.25 of the radius.
                    let d = f64::from(dx * dx + dy * dy + dz * dz).sqrt();
                    if d > f64::from(radius * (0.75 + 0.5 * self.roll(pos[0], pos[1], pos[2], 13)))
                    {
                        continue;
                    }
                    let name = self.r.name(pos);
                    if !self.knockable(pos, &name) {
                        continue;
                    }
                    let cell = self.cell(pos, name);
                    self.air(pos);
                    knocked.push((pos, cell));
                }
            }
        }
        self.rubble(&knocked);
    }

    /// Hole `j` of piece `index`: a ragged shaft down through its roof and floors, taking the top block of each of
    /// the first `HOLE_FLOORS` floors in each column, and half the time the one under it too.
    fn hole(&mut self, b: &BBox, index: i32, j: i32) {
        let cx =
            b.min[0] + 1 + (self.roll(index, j, 6, 66) * (size(b, 0) - 2).max(1) as f32) as i32;
        let cz =
            b.min[2] + 1 + (self.roll(index, j, 7, 66) * (size(b, 2) - 2).max(1) as f32) as i32;
        let radius = 1.0 + 1.5 * self.roll(index, j, 8, 66);
        let r = (radius * 1.3).ceil() as i32;
        if !self.near_chunk(cx, cz, r) {
            return;
        }
        self.counts[1] += 1;
        let mut knocked = Vec::new();
        let top = (b.max[1] + 2).min(self.chunk.max[1] - 1);
        for x in cx - r..=cx + r {
            for z in cz - r..=cz + r {
                let d = f64::from((x - cx) * (x - cx) + (z - cz) * (z - cz)).sqrt();
                if !self.chunk.contains([x, top, z])
                    || d > f64::from(radius * (0.7 + 0.6 * self.roll(x, 0, z, 67)))
                {
                    continue;
                }
                let mut floors = 0;
                let mut y = top;
                while y >= b.min[1] && floors < HOLE_FLOORS {
                    let pos = [x, y, z];
                    let name = self.r.name(pos);
                    let above = self.name([x, y + 1, z]);
                    if !is_air(&above) || !self.knockable(pos, &name) {
                        y -= 1;
                        continue;
                    }
                    floors += 1;
                    let cell = self.cell(pos, name);
                    self.air(pos);
                    knocked.push((pos, cell));
                    let under = [x, y - 1, z];
                    let under_name = self.name(under);
                    if self.roll(x, y, z, 68) < 0.5 && self.knockable(under, &under_name) {
                        let cell = self.cell(under, under_name);
                        self.air(under);
                        knocked.push((under, cell));
                    }
                    // The Java's loop steps down from the block under it.
                    y -= 2;
                }
            }
        }
        self.rubble(&knocked);
    }

    /// Some of the knocked-out blocks (the level's rubble chance) lie on the ground below where they were.
    fn rubble(&mut self, knocked: &[(Pos, Cell)]) {
        for (from, cell) in knocked {
            if self.roll(from[0], from[1], from[2], 15) < self.p.rubble {
                self.fall(*from, cell);
            }
        }
    }

    /// Drops a piece of `cell` from `from` onto the ground below it, scattered up to a block sideways.
    fn fall(&mut self, from: Pos, cell: &Cell) {
        let [x, y, z] = from;
        let dx = (self.roll(x, y, z, 16) * 3.0) as i32 - 1;
        let dz = (self.roll(x, y, z, 17) * 3.0) as i32 - 1;
        if let Some(pos) = self.ground(x + dx, y, z + dz, RUBBLE_FALL) {
            let piece = self.debris(cell, self.roll(x, y, z, 18), false);
            self.land(pos, piece, 1);
        }
    }

    /// Throws a block knocked out at `from` (the level's rubble chance, at least [`THROWN_RUBBLE`]) `out`, 1 to
    /// `reach` blocks and up to a block sideways, onto the ground there.
    fn thrown(&mut self, from: Pos, cell: &Cell, out: Dir, reach: i32) {
        let [x, y, z] = from;
        if self.roll(x, y, z, 15) >= self.p.rubble.max(THROWN_RUBBLE) {
            return;
        }
        let dist = 1 + (self.roll(x, y, z, 16) * reach as f32) as i32;
        let side = (self.roll(x, y, z, 17) * 3.0) as i32 - 1;
        let across = out.cw();
        let gx = x + out.dx() * dist + across.dx() * side;
        let gz = z + out.dz() * dist + across.dz() * side;
        if let Some(pos) = self.ground(gx, y, gz, THROWN_FALL) {
            let piece = self.debris(cell, self.roll(x, y, z, 18), false);
            self.land(pos, piece, 1);
        }
    }

    /// Where something dropped in column x/z at height y comes to rest, at most `fall` down; None if that's
    /// outside this chunk or y itself isn't open.
    fn ground(&mut self, x: i32, y: i32, z: i32, fall: i32) -> Option<Pos> {
        let mut pos = [x, y, z];
        if !self.chunk.contains(pos) || !self.open(pos) {
            return None;
        }
        let mut i = 0;
        while i < fall && pos[1] > self.chunk.min[1] + 1 {
            let below = self.name([x, pos[1] - 1, z]);
            if !is_air(&below) && !replaceable(&below) {
                break;
            }
            pos[1] -= 1;
            i += 1;
        }
        Some(pos)
    }

    /// Lays `piece` at `pos` if it has firm ground under it (not leaves); on a heap of rubble adds `layers` to it.
    fn land(&mut self, pos: Pos, piece: Option<Laid>, layers: i32) -> bool {
        let Some(piece) = piece else { return false };
        let here = self.name(pos);
        if here == COLLAPSED_RUBBLE {
            let have = self.layers(pos);
            if have >= MAX_LAYERS {
                return false;
            }
            let n = (have + layers).min(MAX_LAYERS).to_string();
            self.set(pos, COLLAPSED_RUBBLE, &[("layers", &n)]);
            return true;
        }
        let down = [pos[0], pos[1] - 1, pos[2]];
        let below = self.name(down);
        if !self.open(pos) || leaves(&below) || !self.solid_top(down) {
            return false;
        }
        let up = [pos[0], pos[1] + 1, pos[2]];
        if tall_plant(&here) && self.chunk.contains(up) && tall_plant(&self.r.name(up)) {
            self.r.put(up, "minecraft:air", &[]);
        }
        self.set_laid(pos, &piece);
        true
    }

    fn slab(&self, name: &str) -> Option<String> {
        slab_candidates(name).into_iter().find(|s| self.r.known(s))
    }

    /// What a fallen block lies on the ground as: a slab of its material, a few layers of rubble for stone, or the
    /// block itself; None for nothing. `heap` piles the rubble higher.
    fn debris(&self, cell: &Cell, roll: f32, heap: bool) -> Option<Laid> {
        if let Some(slab) = self.slab(&cell.name)
            && roll < 0.6
        {
            return Some((slab, vec![("type", "bottom".into())]));
        }
        if stony(&cell.name) && roll < 0.85 {
            let layers = 1 + (roll * 10.0) as i32 % 3 + if heap { 2 } else { 0 };
            return Some((
                COLLAPSED_RUBBLE.into(),
                vec![("layers", layers.to_string())],
            ));
        }
        cell.solid.then(|| laid(&cell.name))
    }

    // ---- support

    /// Each piece in this chunk with wall breaches: how much of its wall band they cover sets its fate (only what's
    /// over and next to each breach; its roof falling in in patches; a heap).
    fn supports(&mut self) {
        let pieces = self.pieces;
        for (i, piece) in pieces.iter().enumerate() {
            let index = i + 1;
            let b = piece.bbox;
            let c = self.chunk;
            if b.max[0] < c.min[0]
                || b.min[0] > c.max[0]
                || b.max[2] < c.min[2]
                || b.min[2] > c.max[2]
            {
                continue;
            }
            let breaches: Vec<Breach> = self
                .planned
                .iter()
                .copied()
                .filter(|br| br.face != 4 && (br.piece == index || reaches(br, &b)))
                .collect();
            if breaches.is_empty() {
                continue;
            }
            let area = (size(&b, 0) * size(&b, 2)) as f32 / (PIECE_SIZE * PIECE_SIZE) as f32;
            let damage = if area >= BIG_PIECE {
                0.0
            } else {
                wall_damage(&b, &breaches)
            };
            let heap = damage >= HEAP_DAMAGE;
            let caved = ((damage - CAVE_DAMAGE) / (HEAP_DAMAGE - CAVE_DAMAGE)).clamp(0.0, 1.0);
            let mut fallen = Vec::new();
            for x in b.min[0].max(c.min[0])..=b.max[0].min(c.max[0]) {
                for z in b.min[2].max(c.min[2])..=b.max[2].min(c.max[2]) {
                    self.unsupported(&b, &breaches, x, z, caved, heap, &mut fallen);
                }
            }
            if !fallen.is_empty() {
                log::debug!(
                    "[Desolation] piece {index} {:?}: wall damage {damage:.2}, {}, {} blocks fell",
                    b.min,
                    if heap {
                        "heaped".to_string()
                    } else if caved > 0.0 {
                        format!("caved {caved:.2}")
                    } else {
                        "local".into()
                    },
                    fallen.len()
                );
            }
            let chance = if heap {
                self.p.rubble.max(HEAP_RUBBLE)
            } else {
                self.p.rubble
            };
            for (from, cell) in fallen {
                if self.roll(from[0], from[1], from[2], 19) < chance {
                    self.settle(from, &cell, heap);
                }
            }
        }
    }

    /// Column x/z of piece `b`: its top run of built blocks comes down if it's over a breach, the piece is a heap,
    /// or it's a ceiling near a breach or in a patch that caves in.
    #[allow(clippy::too_many_arguments)]
    fn unsupported(
        &mut self,
        b: &BBox,
        breaches: &[Breach],
        x: i32,
        z: i32,
        caved: f32,
        heap: bool,
        fallen: &mut Vec<(Pos, Cell)>,
    ) {
        let bottom = b.min[1].max(self.chunk.min[1]);
        let mut hi = (b.max[1] + ROOF_SCAN).min(self.chunk.max[1]);
        let mut name = String::new();
        while hi >= bottom {
            name = self.r.name([x, hi, z]);
            if !clear(&name) && !leaves(&name) {
                break;
            }
            hi -= 1;
        }
        if hi < bottom || !self.loose([x, hi, z], &name, heap) {
            return;
        }
        let mut lo = hi;
        while lo > bottom {
            let below = self.r.name([x, lo - 1, z]);
            if !self.loose([x, lo - 1, z], &below, heap) {
                break;
            }
            lo -= 1;
        }
        let ceiling = lo > bottom && clear(&self.r.name([x, lo - 1, z]));
        let mut shadow = i32::MAX;
        let mut sag = 0.0f32;
        for br in breaches {
            let d = br.distance(x, z);
            let reach = br.radius * (0.75 + 0.5 * self.roll(x, br.y, z, 80));
            if d <= f64::from(reach) {
                shadow = shadow.min(br.y);
            } else {
                sag = sag.max(1.0 - (d - f64::from(reach)) as f32 / (br.radius * SAG_REACH));
            }
        }
        let from = if heap {
            lo.max(b.min[1] + 2 + i32::from(self.roll(x, 0, z, 81) < 0.5))
        } else if shadow != i32::MAX {
            lo.max(shadow + 1)
        } else if ceiling
            && (self.roll(x, 0, z, 82) < sag
                || caved > 0.0 && patches(self.salt, x, z, 4, 83) < caved)
        {
            lo
        } else {
            return;
        };
        for y in from..=hi {
            let pos = [x, y, z];
            let name = self.r.name(pos);
            if self.loose(pos, &name, heap) {
                let cell = self.cell(pos, name);
                self.air(pos);
                fallen.push((pos, cell));
                self.counts[2] += 1;
            }
        }
    }

    /// Built blocks (and logs) in this chunk touching nothing that holds them up fall. A group of touching blocks
    /// (edges and corners count) is held up if any of it is ground, stone, a block entity, or on the edge of this
    /// chunk's slice of the structure.
    fn fragments(&mut self) {
        let (min, max) = (self.min, self.max);
        let sx = max[0] - min[0] + 1;
        let sy = max[1] - min[1] + 1;
        let sz = max[2] - min[2] + 1;
        if sx <= 0 || sy <= 0 || sz <= 0 {
            return;
        }
        let at = |i: usize| -> Pos {
            let i = i as i32;
            [
                min[0] + i % sx,
                min[1] + i / (sx * sz),
                min[2] + i / sx % sz,
            ]
        };
        let idx = |p: Pos| -> usize {
            (((p[1] - min[1]) * sz + (p[2] - min[2])) * sx + (p[0] - min[0])) as usize
        };
        let mut seen = vec![false; (sx * sy * sz) as usize];
        let mut fallen = Vec::new();
        let mut queue = Vec::new();
        let mut group = Vec::new();
        for i in 0..seen.len() {
            if seen[i] {
                continue;
            }
            seen[i] = true;
            if !self.member(at(i)) {
                continue;
            }
            let mut held = false;
            queue.clear();
            group.clear();
            queue.push(i);
            while let Some(c) = queue.pop() {
                group.push(c);
                let p = at(c);
                if !held {
                    let edge = p[0] == min[0]
                        || p[0] == max[0]
                        || p[1] == min[1]
                        || p[1] == max[1]
                        || p[2] == min[2]
                        || p[2] == max[2];
                    let name = self.r.name(p);
                    if edge || !self.loose(p, &name, true) {
                        held = true;
                    }
                }
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let n = [p[0] + dx, p[1] + dy, p[2] + dz];
                            if (0..3).any(|a| n[a] < min[a] || n[a] > max[a]) {
                                continue;
                            }
                            let k = idx(n);
                            if seen[k] {
                                continue;
                            }
                            seen[k] = true;
                            if self.member(n) {
                                queue.push(k);
                            }
                        }
                    }
                }
            }
            if held {
                continue;
            }
            for &k in &group {
                let p = at(k);
                let name = self.r.name(p);
                let cell = self.cell(p, name);
                self.air(p);
                fallen.push((p, cell));
                self.counts[2] += 1;
            }
        }
        for (from, cell) in fallen {
            if self.roll(from[0], from[1], from[2], 87) < self.p.rubble {
                self.settle(from, &cell, false);
            }
        }
    }

    /// Solid enough to hold up or be held up: not air, plants, fluids or leaves.
    fn member(&mut self, pos: Pos) -> bool {
        let name = self.r.name(pos);
        !clear(&name) && !leaves(&name)
    }

    /// Lays a fallen block on what's under `from`, scattered up to a block sideways. A `heap` piles up: rubble on
    /// rubble, and slabs on slabs of the same kind into double slabs.
    fn settle(&mut self, from: Pos, cell: &Cell, heap: bool) {
        let [x, y, z] = from;
        let dx = (self.roll(x, y, z, 84) * 3.0) as i32 - 1;
        let dz = (self.roll(x, y, z, 85) * 3.0) as i32 - 1;
        let mut pos = [x + dx, y, z + dz];
        if !self.chunk.contains(pos) || !clear(&self.r.name(pos)) {
            return;
        }
        let mut i = 0;
        while i < RUBBLE_FALL
            && pos[1] > self.chunk.min[1]
            && clear(&self.r.name([pos[0], pos[1] - 1, pos[2]]))
        {
            pos[1] -= 1;
            i += 1;
        }
        let down = [pos[0], pos[1] - 1, pos[2]];
        let below = self.name(down);
        if below == COLLAPSED_RUBBLE && self.layers(down) < MAX_LAYERS {
            let n = (self.layers(down) + if heap { 2 } else { 1 })
                .min(MAX_LAYERS)
                .to_string();
            self.set(down, COLLAPSED_RUBBLE, &[("layers", &n)]);
            return;
        }
        let slab = self.slab(&cell.name);
        if heap
            && slab.as_deref() == Some(below.as_str())
            && self.r.prop(down, "type").as_deref() == Some("bottom")
        {
            self.r.put_prop(down, "type", "double");
            self.counts[0] += 1;
            return;
        }
        if below != COLLAPSED_RUBBLE && !self.solid_top(down) {
            return;
        }
        if let Some(piece) = self.debris(cell, self.roll(x, y, z, 86), heap) {
            self.set_laid(pos, &piece);
        }
    }

    // ---- overgrowth

    fn overgrow(&mut self) {
        for x in self.min[0]..=self.max[0] {
            for z in self.min[2]..=self.max[2] {
                if self.faded(x, z) {
                    continue;
                }
                let mut top = true;
                for y in (self.min[1]..=self.max[1]).rev() {
                    let pos = [x, y, z];
                    let name = self.r.name(pos);
                    if is_air(&name) {
                        self.overgrow_air(pos);
                        continue;
                    }
                    if top {
                        top = false;
                        self.overgrow_top(pos, &name);
                    }
                }
            }
        }
    }

    /// The highest block of a column: flowers on grass, moss or soil on a roof.
    fn overgrow_top(&mut self, pos: Pos, name: &str) {
        let up = [pos[0], pos[1] + 1, pos[2]];
        if !self.chunk.contains(up) || !is_air(&self.r.name(up)) {
            return;
        }
        let [x, y, z] = pos;
        let roll = self.roll(x, y, z, 20);
        if name == "minecraft:grass_block" {
            if roll < self.p.flowers {
                let f = self.flower(x, y, z);
                self.set(up, f, &[]);
            }
            return;
        }
        if !self.built(pos, name) || roll >= self.p.roofs {
            return;
        }
        let kind = self.roll(x, y, z, 21);
        if kind < 0.35 && self.r.solid(pos) {
            // Soil blown up onto the roof, grassed over.
            self.set(pos, "minecraft:grass_block", &[]);
            if kind < 0.12 {
                let f = self.flower(x, y, z);
                self.set(up, f, &[]);
            }
        } else if self.solid_top(pos) {
            self.set(up, "minecraft:moss_carpet", &[]);
        }
    }

    /// Vines down the walls beside it, or moss carpet on the floor under it.
    fn overgrow_air(&mut self, pos: Pos) {
        let [x, y, z] = pos;
        let up = [x, y + 1, z];
        let above_vine = self.chunk.contains(up) && self.r.name(up) == "minecraft:vine";
        let mut faces: Vec<(&'static str, &'static str)> = Vec::new();
        // `Direction.Type.HORIZONTAL` order, with each side's `getHorizontal`.
        for (side, dx, dz, horizontal) in [
            ("north", 0, -1, 2),
            ("east", 1, 0, 3),
            ("south", 0, 1, 0),
            ("west", -1, 0, 1),
        ] {
            let wall = [x + dx, y, z + dz];
            if !self.chunk.contains(wall) {
                continue;
            }
            let wall_name = self.r.name(wall);
            if !self.built(wall, &wall_name) || !self.r.solid(wall) {
                continue;
            }
            let hanging = above_vine && self.r.prop(up, side).as_deref() == Some("true");
            let roll = self.roll(x, y, z, 22 + horizontal);
            if if hanging {
                roll < 0.75
            } else {
                roll < self.p.vines
            } {
                faces.push((side, "true"));
            }
        }
        if !faces.is_empty() {
            self.set(pos, "minecraft:vine", &faces);
            return;
        }
        let down = [x, y - 1, z];
        if self.p.floor_moss > 0.0
            && self.chunk.contains(down)
            && self.roll(x, y, z, 26) < self.p.floor_moss
        {
            let floor = self.r.name(down);
            if self.built(down, &floor) && self.solid_top(down) {
                self.set(pos, "minecraft:moss_carpet", &[]);
            }
        }
    }
}

enum Change {
    Keep,
    Set(Laid),
    Prop(&'static str, &'static str),
}

// ---- pieces with their own ruin

/// The [`Ruin`] for piece `index` of the start, carving in this chunk (Java `Withering.PieceRuin`).
pub struct PieceRuin<'w, 'a> {
    w: &'w mut Withering<'a>,
    salt: i64,
}

impl<'w, 'a> PieceRuin<'w, 'a> {
    fn new(w: &'w mut Withering<'a>, index: i32) -> Self {
        let salt = w
            .salt
            .wrapping_add(i64::from(index).wrapping_mul(0x632B_E59B_D9B4_E019_u64 as i64));
        PieceRuin { w, salt }
    }

    /// Whether something holds the block at `pos` up from side `d`.
    fn on(&mut self, pos: Pos, d: Dir) -> bool {
        let o = d.offset();
        let n = self.w.name([pos[0] + o[0], pos[1] + o[1], pos[2] + o[2]]);
        !clear(&n)
    }

    fn facing(&mut self, pos: Pos) -> Option<Dir> {
        match self.w.r.prop(pos, "facing").as_deref()? {
            "north" => Some(Dir::North),
            "south" => Some(Dir::South),
            "west" => Some(Dir::West),
            "east" => Some(Dir::East),
            _ => None,
        }
    }

    /// `BlockState.canPlaceAt`, for the blocks that hang on or stand on another (Java's `tidy` asks the block).
    // TODO(horizon-api): PieceContext has no `canSurvive`; these name tests stand in for it.
    fn held(&mut self, pos: Pos, name: &str) -> bool {
        let p = path(name);
        if p.ends_with("wall_torch")
            || p.ends_with("wall_banner")
            || p.ends_with("wall_sign")
            || p == "ladder"
            || p == "tripwire_hook"
            || p == "wanted_poster"
        {
            return match self.facing(pos) {
                Some(f) => self.on(pos, f.opposite()),
                None => true,
            };
        }
        if p.ends_with("_button") || p == "lever" {
            let face = self.w.r.prop(pos, "face");
            return match (face.as_deref(), self.facing(pos)) {
                (Some("floor"), _) => self.on(pos, Dir::Down),
                (Some("ceiling"), _) => self.on(pos, Dir::Up),
                (_, Some(f)) => self.on(pos, f.opposite()),
                _ => true,
            };
        }
        if lantern(name) {
            let hanging = self.w.r.prop(pos, "hanging").as_deref() == Some("true");
            return self.on(pos, if hanging { Dir::Up } else { Dir::Down });
        }
        if p.ends_with("_hanging_sign") && !p.ends_with("wall_hanging_sign") {
            return self.on(pos, Dir::Up);
        }
        if p == "waystone" {
            let upper = self.w.r.prop(pos, "half").as_deref() == Some("upper");
            let other = [pos[0], pos[1] + if upper { -1 } else { 1 }, pos[2]];
            return self.w.name(other) == name;
        }
        if p.ends_with("torch")
            || p.ends_with("_banner")
            || p.ends_with("_sign")
            || p.ends_with("_carpet")
            || p.ends_with("_pressure_plate")
            || p.ends_with("candle")
            || p.ends_with("rail")
        {
            return self.on(pos, Dir::Down);
        }
        true
    }
}

impl Ruin for PieceRuin<'_, '_> {
    fn level(&self) -> Level {
        self.w.level
    }

    fn roll(&self, a: i32, b: i32, c: i32, k: i32) -> f32 {
        roll(self.salt, a, b, c, k)
    }

    fn patches(&self, a: i32, b: i32, size: i32, k: i32) -> f32 {
        patches(self.salt, a, b, size, k)
    }

    fn near(&self, x: i32, z: i32, r: i32) -> bool {
        self.w.near_chunk(x, z, r)
    }

    fn breach(&mut self, from: Pos, to: Pos, radius: f32, out: Dir, reach: i32) {
        let w = &mut *self.w;
        let r = (radius * 1.25).ceil() as i32 + 2;
        let x1 = from[0].min(to[0]) - r;
        let x2 = from[0].max(to[0]) + r;
        let z1 = from[2].min(to[2]) - r;
        let z2 = from[2].max(to[2]) + r;
        let c = w.chunk;
        if x2 < c.min[0] || x1 > c.max[0] || z2 < c.min[2] || z1 > c.max[2] {
            return;
        }
        w.counts[1] += 1;
        let sx = f64::from(to[0] - from[0]);
        let sy = f64::from(to[1] - from[1]);
        let sz = f64::from(to[2] - from[2]);
        let length2 = sx * sx + sy * sy + sz * sz;
        // Top down, so what's thrown from high up lands on what's left below.
        for y in ((from[1].min(to[1]) - r)..=(from[1].max(to[1]) + r)).rev() {
            for x in x1.max(c.min[0])..=x2.min(c.max[0]) {
                for z in z1.max(c.min[2])..=z2.min(c.max[2]) {
                    let px = f64::from(x - from[0]);
                    let py = f64::from(y - from[1]);
                    let pz = f64::from(z - from[2]);
                    let t = if length2 == 0.0 {
                        0.0
                    } else {
                        ((px * sx + py * sy + pz * sz) / length2).clamp(0.0, 1.0)
                    };
                    let dx = px - t * sx;
                    let dy = py - t * sy;
                    let dz = pz - t * sz;
                    let d = (dx * dx + dy * dy + dz * dz).sqrt();
                    let edge = f64::from(radius * (0.75 + 0.5 * w.roll(x, y, z, 13)));
                    if d > edge + f64::from(RIM) {
                        continue;
                    }
                    let pos = [x, y, z];
                    let name = w.name(pos);
                    if !w.knockable(pos, &name) {
                        continue;
                    }
                    if d > edge {
                        // The rim round the hole, cracked by the blows.
                        if let Some(cracked) = cracked(&name)
                            && w.roll(x, y, z, 14) < RIM_CRACKED
                        {
                            w.set(pos, cracked, &[]);
                        }
                        continue;
                    }
                    let cell = w.cell(pos, name);
                    w.air(pos);
                    w.thrown(pos, &cell, out, reach);
                }
            }
        }
    }

    fn crumble(&mut self, x: i32, z: i32, top: i32, bottom: i32, cover: i32, out: Dir, reach: i32) {
        let w = &mut *self.w;
        if !w.chunk.contains([x, top, z]) || top < bottom {
            return;
        }
        let above = [x, top + 1, z];
        if !is_air(&w.name(above)) {
            if !w.open(above) {
                return;
            }
            w.air(above);
        }
        for y in (bottom..=top).rev() {
            let pos = [x, y, z];
            let name = w.name(pos);
            if is_air(&name) {
                continue;
            }
            let heaped = y > cover
                && !w.fluid(pos, &name)
                && !has_block_entity(&name)
                && !unbreakable(&name);
            if !heaped && !w.knockable(pos, &name) {
                continue;
            }
            let cell = w.cell(pos, name);
            w.air(pos);
            if !heaped {
                w.thrown(pos, &cell, out, reach);
            }
        }
    }

    fn topple(&mut self, foot: Pos, out: Dir, fallen: &[Laid]) {
        self.w.counts[1] += 1;
        for (i, block) in fallen.iter().enumerate() {
            let i = i as i32;
            let x = foot[0] + out.dx() * i;
            let z = foot[2] + out.dz() * i;
            let Some(pos) = self.w.ground(x, foot[1], z, THROWN_FALL) else {
                continue;
            };
            let roll = self.roll(x, i, z, 90);
            if roll < 0.15 {
                continue;
            }
            let piece = if roll < 0.4 {
                let layers = 2 + (roll * 10.0) as i32 % 3;
                (
                    COLLAPSED_RUBBLE.to_string(),
                    vec![("layers", layers.to_string())],
                )
            } else {
                let mut piece = block.clone();
                for (k, v) in &mut piece.1 {
                    if *k == "axis" {
                        *v = out.axis().name().to_string();
                    }
                }
                piece
            };
            self.w.land(pos, Some(piece), 2);
        }
    }

    fn scree(&mut self, x: i32, y: i32, z: i32, amount: f32, materials: &[&str]) {
        let b = self.w.bbox;
        if amount <= 0.0 || x < b.min[0] || x > b.max[0] || z < b.min[2] || z > b.max[2] {
            return;
        }
        let Some(pos) = self.w.ground(x, y, z, THROWN_FALL + 8) else {
            return;
        };
        let roll = self.roll(x, 0, z, 80);
        let material = materials
            [((self.roll(x, 1, z, 81) * materials.len() as f32) as usize).min(materials.len() - 1)];
        if roll < 0.22 * amount {
            if self.w.land(pos, Some(laid(material)), 2) && self.roll(x, 2, z, 82) < 0.35 * amount {
                // A second block, or a broken bit of one, on top.
                let top = if self.roll(x, 3, z, 82) < 0.5 {
                    Some(laid(material))
                } else {
                    let cell = Cell {
                        name: material.to_string(),
                        solid: true,
                    };
                    self.w.debris(&cell, self.roll(x, 4, z, 82), false)
                };
                self.w.land([pos[0], pos[1] + 1, pos[2]], top, 1);
            }
        } else if roll < 0.62 * amount {
            let layers =
                MAX_LAYERS.min(1 + (self.roll(x, 5, z, 83) * (1.0 + 5.0 * amount.min(1.2))) as i32);
            self.w.land(
                pos,
                Some((
                    COLLAPSED_RUBBLE.to_string(),
                    vec![("layers", layers.to_string())],
                )),
                layers,
            );
        } else if roll < 0.82 * amount
            && let Some(slab) = self.w.slab(material)
        {
            self.w
                .land(pos, Some((slab, vec![("type", "bottom".into())])), 1);
        }
    }

    fn tidy(&mut self, area: BBox) {
        let c = self.w.chunk;
        // One in from the chunk's edges, so every block a support check looks at is in this chunk.
        for x in area.min[0].max(c.min[0] + 1)..=area.max[0].min(c.max[0] - 1) {
            for z in area.min[2].max(c.min[2] + 1)..=area.max[2].min(c.max[2] - 1) {
                for y in (area.min[1]..=area.max[1]).rev() {
                    let pos = [x, y, z];
                    let name = self.w.name(pos);
                    if is_air(&name)
                        || self.w.fluid(pos, &name)
                        || self.w.r.solid(pos)
                        || self.held(pos, &name)
                    {
                        continue;
                    }
                    self.w.air(pos);
                }
            }
        }
    }
}

/// Open space a falling block passes through or lands in: air or replaceable, liquids included.
fn clear(name: &str) -> bool {
    is_air(name) || replaceable(name)
}

/// Whether `br` (another piece's) reaches into `b`, between its floor and its top.
fn reaches(br: &Breach, b: &BBox) -> bool {
    let r = br.radius.ceil() as i32;
    br.x + r >= b.min[0]
        && br.x - r <= b.max[0]
        && br.z + r >= b.min[2]
        && br.z - r <= b.max[2]
        && br.y + r >= b.min[1]
        && br.y - r <= b.max[1]
}

/// The share of `b`'s wall band (columns within `WALL_BAND` of its sides) under a wall breach.
fn wall_damage(b: &BBox, breaches: &[Breach]) -> f32 {
    let mut covered = 0;
    let mut total = 0;
    for x in b.min[0]..=b.max[0] {
        for z in b.min[2]..=b.max[2] {
            let edge = (x - b.min[0])
                .min(b.max[0] - x)
                .min((z - b.min[2]).min(b.max[2] - z));
            if edge >= WALL_BAND {
                continue;
            }
            total += 1;
            if breaches
                .iter()
                .any(|br| br.face != 4 && br.distance(x, z) <= f64::from(br.radius))
            {
                covered += 1;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        covered as f32 / total as f32
    }
}

// ---- the piece ------------------------------------------------------------------------------------------------

/// The last piece of a desolate start: withers each chunk once the start's other pieces are placed there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WitheringPiece {
    /// The start's chunk.
    pub start: [i32; 2],
    /// The start's box (its other pieces').
    pub bbox: BBox,
    pub pieces: Vec<PieceBox>,
}

impl WitheringPiece {
    pub const KIND: &'static str = "dnd_withering";

    /// The withering for `start` (chunk) with these pieces (kind, box and own ruin, in order).
    pub fn new(start: [i32; 2], pieces: &[(&str, BBox, OwnRuin)]) -> Option<WitheringPiece> {
        let mut bbox = pieces.first()?.1;
        for (_, b, _) in pieces {
            bbox.encapsulate(b);
        }
        Some(WitheringPiece {
            start,
            bbox,
            pieces: pieces
                .iter()
                .map(|(kind, b, ruin)| PieceBox {
                    bbox: *b,
                    ruin: if *kind == "cogsdeep_observatory" {
                        OwnRuin::Observatory
                    } else {
                        *ruin
                    },
                })
                .collect(),
        })
    }

    /// Withers this chunk of `r`; returns the counts for the log.
    pub fn wither(&self, r: &mut dyn Region) -> [u32; 3] {
        let level = Level::of_start(self.start[0], self.start[1]);
        let mut w = Withering::new(r, self.start, self.bbox, &self.pieces, level);
        w.run();
        w.counts
    }

    pub fn save(&self, out: &mut super::PieceData) {
        out.ints("Start", &self.start);
        out.pos("Min", self.bbox.min);
        out.pos("Max", self.bbox.max);
        let flat: Vec<i32> = self
            .pieces
            .iter()
            .flat_map(|p| {
                let (a, b) = (p.bbox.min, p.bbox.max);
                [a[0], a[1], a[2], b[0], b[1], b[2], p.ruin.code()]
            })
            .collect();
        out.ints("Pieces", &flat);
    }

    pub fn load(f: &super::PieceData) -> Result<WitheringPiece, String> {
        let start = f.get_ints("Start")?;
        let [cx, cz] = start[..] else {
            return Err("withering: bad Start".into());
        };
        let flat = f.get_ints("Pieces")?;
        if flat.len() % 7 != 0 {
            return Err("withering: bad Pieces".into());
        }
        let pieces = flat
            .chunks(7)
            .map(|c| PieceBox {
                bbox: BBox::new([c[0], c[1], c[2]], [c[3], c[4], c[5]]),
                ruin: OwnRuin::of_code(c[6]),
            })
            .collect();
        Ok(WitheringPiece {
            start: [cx, cz],
            bbox: BBox::new(f.get_pos("Min")?, f.get_pos("Max")?),
            pieces,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A chunk of blocks by name, with properties, as a test region.
    struct Grid {
        chunk: BBox,
        blocks: HashMap<Pos, (String, Vec<(String, String)>)>,
    }

    impl Grid {
        fn new() -> Grid {
            Grid {
                chunk: BBox::new([0, 0, 0], [15, 40, 15]),
                blocks: HashMap::new(),
            }
        }
        fn fill(&mut self, a: Pos, b: Pos, name: &str) {
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        self.blocks.insert([x, y, z], (name.into(), Vec::new()));
                    }
                }
            }
        }
        fn count(&self, name: &str) -> usize {
            self.blocks.values().filter(|(n, _)| n == name).count()
        }
    }

    impl Region for Grid {
        fn chunk_box(&self) -> BBox {
            self.chunk
        }
        fn name(&mut self, pos: Pos) -> String {
            self.blocks
                .get(&pos)
                .map_or("minecraft:air".into(), |b| b.0.clone())
        }
        fn prop(&mut self, pos: Pos, key: &str) -> Option<String> {
            self.blocks
                .get(&pos)?
                .1
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        }
        fn solid(&mut self, pos: Pos) -> bool {
            let n = self.name(pos);
            !is_air(&n)
                && !replaceable(&n)
                && !n.ends_with("_slab")
                && !n.ends_with("_door")
                && n != COLLAPSED_RUBBLE
        }
        fn put(&mut self, pos: Pos, name: &str, props: &[(&str, &str)]) -> bool {
            if is_air(name) {
                self.blocks.remove(&pos);
            } else {
                let props = props
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
                self.blocks.insert(pos, (name.into(), props));
            }
            true
        }
        fn put_prop(&mut self, pos: Pos, key: &str, value: &str) {
            if let Some(b) = self.blocks.get_mut(&pos) {
                b.1.retain(|(k, _)| k != key);
                b.1.push((key.into(), value.into()));
            }
        }
        fn known(&self, name: &str) -> bool {
            name == "minecraft:stone_brick_slab"
        }
    }

    /// A stone-brick hut with a roof on dirt, in the middle of the chunk.
    fn hut() -> Grid {
        let mut g = Grid::new();
        g.fill([0, 0, 0], [15, 4, 15], "minecraft:dirt");
        g.fill([3, 5, 3], [12, 10, 12], "minecraft:stone_bricks");
        g.fill([4, 5, 4], [11, 9, 11], "minecraft:air");
        g.blocks.retain(|_, b| b.0 != "minecraft:air");
        g.blocks
            .insert([7, 5, 7], ("minecraft:gold_block".into(), Vec::new()));
        g
    }

    fn wither(g: &mut Grid, level: Level) -> [u32; 3] {
        let pieces = [PieceBox {
            bbox: BBox::new([3, 5, 3], [12, 10, 12]),
            ruin: OwnRuin::None,
        }];
        let mut w = Withering::new(
            g,
            [0, 0],
            BBox::new([-20, 0, -20], [35, 12, 35]),
            &pieces,
            level,
        );
        w.run();
        w.counts
    }

    #[test]
    fn a_raided_hut_is_looted_and_broken() {
        let mut g = hut();
        let before = g.count("minecraft:stone_bricks");
        let counts = wither(&mut g, Level::Raided);
        assert_eq!(g.count("minecraft:gold_block"), 0, "the gold is looted");
        assert!(
            g.count("minecraft:stone_bricks") < before,
            "breaches and cracks take bricks"
        );
        assert!(counts[0] > 0);
        assert!(g.count("minecraft:dirt") > 0, "the ground stays");
    }

    #[test]
    fn withering_is_the_same_every_time() {
        let mut a = hut();
        let mut b = hut();
        wither(&mut a, Level::Forsaken);
        wither(&mut b, Level::Forsaken);
        assert_eq!(a.blocks, b.blocks);
    }

    #[test]
    fn nothing_floats() {
        let mut g = hut();
        g.fill([6, 20, 6], [8, 20, 8], "minecraft:oak_planks");
        wither(&mut g, Level::Abandoned);
        assert_eq!(
            (6..=8)
                .flat_map(|x| (6..=8).map(move |z| [x, 20, z]))
                .filter(|p| g.blocks.contains_key(p))
                .count(),
            0
        );
    }

    #[test]
    fn slab_names() {
        assert!(
            slab_candidates("minecraft:stone_bricks")
                .contains(&"minecraft:stone_brick_slab".to_string())
        );
        assert!(
            slab_candidates("minecraft:oak_planks").contains(&"minecraft:oak_slab".to_string())
        );
        assert!(
            slab_candidates("minecraft:cobblestone_stairs")
                .contains(&"minecraft:cobblestone_slab".to_string())
        );
        assert!(
            slab_candidates("dndclasses:thatch").contains(&"dndclasses:thatch_slab".to_string())
        );
    }

    #[test]
    fn piece_round_trips() {
        let piece = WitheringPiece::new(
            [2, -3],
            &[
                ("a", BBox::new([0, 60, 0], [10, 70, 10]), OwnRuin::None),
                (
                    "cogsdeep_observatory",
                    BBox::new([20, 60, 20], [30, 90, 30]),
                    OwnRuin::None,
                ),
                (
                    "gate",
                    BBox::new([0, 60, 20], [9, 77, 40]),
                    OwnRuin::FortressGate(Dir::West),
                ),
            ],
        )
        .unwrap();
        assert_eq!(piece.bbox, BBox::new([0, 60, 0], [30, 90, 40]));
        assert_eq!(piece.pieces[1].ruin, OwnRuin::Observatory);
        let mut data = super::super::PieceData::default();
        piece.save(&mut data);
        assert_eq!(WitheringPiece::load(&data).unwrap(), piece);
    }

    /// A desolate fortress gate facing north on stone, built into a big test chunk.
    fn gate() -> (Grid, BBox) {
        use crate::world::layout::Piece;
        use crate::world::layout::canvas::Recorder;
        use crate::world::layout::fortress::{FortressPiece, Room};
        let bbox = BBox::new([20, 10, 30], [40, 27, 39]);
        let piece = FortressPiece {
            room: Room::Gate,
            bbox,
            facing: Dir::North,
            seed: 7,
            desolate: true,
        };
        let mut rec = Recorder::new(BBox::new([0, 0, 0], [63, 60, 63]), 9);
        piece.build(&mut rec);
        let mut g = Grid::new();
        g.chunk = BBox::new([0, 0, 0], [63, 60, 63]);
        g.fill([0, 0, 0], [63, 9, 63], "minecraft:stone");
        for (pos, b) in rec.blocks {
            let props: Vec<(&str, &str)> = b.props().to_vec();
            g.put(pos, b.name, &props);
        }
        (g, bbox)
    }

    fn wither_gate(g: &mut Grid, bbox: BBox, ruin: OwnRuin) {
        let pieces = [PieceBox { bbox, ruin }];
        let mut w = Withering::new(
            g,
            [1, 2],
            BBox::new([4, 0, 4], [56, 40, 56]),
            &pieces,
            Level::Raided,
        );
        w.run();
    }

    #[test]
    fn a_raided_gate_is_besieged() {
        let (mut a, bbox) = gate();
        let (mut b, _) = gate();
        let before = a.blocks.len();
        wither_gate(&mut a, bbox, OwnRuin::FortressGate(Dir::North));
        wither_gate(&mut b, bbox, OwnRuin::FortressGate(Dir::North));
        assert_eq!(a.blocks, b.blocks, "the siege is the same every time");
        assert!(a.blocks.len() < before, "the siege knocks blocks out");
        // Rubble and masonry thrown out in front of the terrace (local -z: south here).
        let thrown = a
            .blocks
            .iter()
            .filter(|(p, _)| p[2] > bbox.max[2] && p[1] >= 10)
            .count();
        assert!(thrown > 0, "scree down the slope in front");
        // The battlements along the top are broken somewhere.
        let (fresh, _) = gate();
        let top = |g: &Grid| {
            (bbox.min[0]..=bbox.max[0])
                .filter(|x| g.blocks.contains_key(&[*x, 26, 35]))
                .count()
        };
        assert!(top(&a) < top(&fresh), "{} of {}", top(&a), top(&fresh));
    }

    #[test]
    fn names() {
        assert!(
            natural("minecraft:deepslate")
                && natural("minecraft:oak_log")
                && !natural("minecraft:stone_bricks")
        );
        assert!(has_block_entity("minecraft:chest") && has_block_entity("minecraft:oak_sign"));
        assert!(!has_block_entity("minecraft:stone_bricks"));
        assert!(crop("minecraft:wheat") && !crop("minecraft:crimson_stem"));
        assert!(plant("minecraft:oak_sapling") && plant("minecraft:tall_grass"));
        assert_eq!(count(2.5, 0.4), 3);
        assert_eq!(count(2.5, 0.6), 2);
    }
}
