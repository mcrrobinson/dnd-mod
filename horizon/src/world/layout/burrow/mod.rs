//! Cogsdeep, the gnomes' burrow and the Gnome home (Java `world/gen/burrow`). On the surface a round observatory
//! with a weathering copper dome, a telescope and a lightning rod; inside it a spiral stair down a sealed shaft to
//! the burrow at y 11-16: the Commons round the foot of the stair, two workshop halls, the clocktower room, the
//! gem-polishing room and a lush grotto beyond the east workshop.
//!
//! Local layout (observatory door to the south, b grows towards it):
//! ```text
//!                     clocktower  a -7..7, b -26..-8 (14 high)
//!   west workshop a -26..-8   Commons a -8..8, b -8..8   east workshop a 8..26   grotto a 27..47
//!                     gem room    a -7..7, b 8..22
//! ```

mod clocktower;
mod commons;
mod gem_room;
mod grotto;
mod observatory;
mod shaft;
mod workshop;

use super::block::{AIR, BlockSpec, lantern};
use super::builder::{Builder, Frame};
use super::canvas::{BBox, Canvas, Pos};
use super::desolation::{self, Level, NoEntities};
use super::dir::Dir;
use super::families::GNOMISH_BRICKS;
use super::place;
use super::random::{JavaRandom, java_round};
use super::site::{Heightmap, Site};
use super::spread::{self, RandomSpread, SpreadType};
use super::{Piece, PieceData, Start, StructureDef};
use std::sync::Arc;

pub const COGSDEEP: StructureDef = StructureDef {
    name: "cogsdeep",
    blocks: BLOCKS,
    locate,
    load,
};

/// The chests and barrels of the two workshops. Not locked.
pub const WORKSHOP_LOOT: &str = "dndclasses:chests/cogsdeep_workshop";
/// The gem-polishing room's chest (DC 10).
pub const GEM_LOOT: &str = "dndclasses:chests/cogsdeep_gems";
/// The strongbox on the clocktower gallery (DC 15).
pub const VAULT_LOOT: &str = "dndclasses:chests/cogsdeep_vault";
/// The chest in the Commons and the observatory's. Not locked.
pub const COMMONS_LOOT: &str = "dndclasses:chests/cogsdeep_commons";
// TODO(merge): d20 — the Java locks the gem chest (DC 10) and the strongbox (DC 15) elsewhere (`CogsdeepLocks`);
// the lock data isn't placed here.

/// The burrow's floor (where you stand) lies between these heights.
pub const MIN_FLOOR: i32 = 11;
pub const MAX_FLOOR: i32 = 16;
/// The ground round the observatory may rise or fall this much from the middle.
pub const MAX_RISE: i32 = 3;
pub const MIN_SURFACE: i32 = 58;
pub const MAX_SURFACE: i32 = 150;
/// The share of sampled burrow blocks that may be open (cave air or aquifer water) in the noise.
pub const MAX_OPEN: f64 = 0.3;
pub const CLEARANCE: i32 = 5;
/// Burrow sample columns (a, b) for the rock check: the middle of each room.
const ROCK_SAMPLES: [[i32; 2]; 8] = [[0, 0], [17, 0], [-17, 0], [0, -17], [0, 15], [37, 0], [12, 12], [-12, -12]];

const fn set(spacing: i32, separation: i32, salt: i32) -> RandomSpread {
    RandomSpread {
        spacing,
        separation,
        salt,
        spread: SpreadType::Linear,
        exclusion: None,
    }
}
// TODO(merge): world — these restate structure sets from their JSON; fold them into `spread.rs` with the other
// packages' copies when the structure forks merge.
pub const CRYPTS: RandomSpread = set(28, 10, 1_742_093_318);
pub const GOBLIN_WARRENS: RandomSpread = set(32, 12, 1_286_094_417);
pub const DWARVEN_RUINS: RandomSpread = set(36, 14, 1_398_270_461);
pub const DWARVEN_FORTRESSES: RandomSpread = set(16, 6, 1_630_284_471);
pub const BEHOLDER_LAIRS: RandomSpread = set(40, 16, 593_017_264);
pub const ORC_STRONGHOLDS: RandomSpread = set(28, 10, 1_736_250_913);
pub const ANCIENT_LAIRS: RandomSpread = set(32, 12, 1_609_283_741);
pub const DRAGON_LAIRS: RandomSpread = RandomSpread {
    exclusion: Some((&DWARVEN_FORTRESSES, 6)),
    ..set(12, 4, 1_847_203_916)
};
pub const COGSDEEPS: RandomSpread = RandomSpread {
    exclusion: Some((&spread::VILLAGES, 5)),
    ..set(28, 10, 1_593_827_461)
};

/// Other structure sets that must not generate within `CLEARANCE` chunks.
const KEEP_CLEAR_OF: [&RandomSpread; 8] = [
    &spread::HOBBIT_VILLAGES,
    &spread::ELVEN_ENCLAVES,
    &spread::GOBLIN_CAMPS,
    &CRYPTS,
    &GOBLIN_WARRENS,
    &DWARVEN_RUINS,
    &DWARVEN_FORTRESSES,
    &BEHOLDER_LAIRS,
];

pub const GLOWCRYSTALS: [&str; 4] = [
    "dndclasses:glowcrystal_red",
    "dndclasses:glowcrystal_blue",
    "dndclasses:glowcrystal_green",
    "dndclasses:glowcrystal_amber",
];
pub const COGWORK_PANEL: &str = "dndclasses:cogwork_panel";
pub const GEARWALL: &str = "dndclasses:gearwall";
pub const CLOCKFACE: &str = "dndclasses:clockface";
pub const PIPEWORK: &str = "dndclasses:pipework";
pub const TELESCOPE_LENS: &str = "dndclasses:telescope_lens";
pub const BLUEPRINT_TABLE: &str = "dndclasses:blueprint_table";

const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:mossy_stone_bricks",
    "minecraft:tuff",
    "minecraft:cut_copper",
    "minecraft:exposed_cut_copper",
    "minecraft:weathered_cut_copper",
    "minecraft:oxidized_cut_copper",
    "minecraft:cut_copper_slab",
    "minecraft:exposed_cut_copper_slab",
    "minecraft:weathered_cut_copper_slab",
    "minecraft:oxidized_cut_copper_slab",
    "minecraft:cut_copper_stairs",
    "minecraft:exposed_cut_copper_stairs",
    "minecraft:weathered_cut_copper_stairs",
    "minecraft:oxidized_cut_copper_stairs",
    "minecraft:iron_chain",
    "minecraft:lantern",
    "minecraft:spruce_planks",
    "minecraft:bricks",
    "minecraft:brick_slab",
    "minecraft:campfire",
    "minecraft:brown_bed",
    "minecraft:bookshelf",
    "minecraft:spruce_slab",
    "minecraft:spruce_stairs",
    "minecraft:flower_pot",
    "minecraft:barrel",
    "minecraft:lectern",
    "minecraft:crafting_table",
    "minecraft:smithing_table",
    "minecraft:chest",
    "minecraft:stone",
    "minecraft:smooth_stone",
    "minecraft:furnace",
    "minecraft:blast_furnace",
    "minecraft:cauldron",
    "minecraft:anvil",
    "minecraft:piston",
    "minecraft:sticky_piston",
    "minecraft:dropper",
    "minecraft:hopper",
    "minecraft:repeater",
    "minecraft:redstone_wire",
    "minecraft:comparator",
    "minecraft:slime_block",
    "minecraft:note_block",
    "minecraft:lightning_rod",
    "minecraft:stonecutter",
    "minecraft:fletching_table",
    "minecraft:dispenser",
    "minecraft:rail",
    "minecraft:deepslate_tiles",
    "minecraft:calcite",
    "minecraft:glowstone",
    "minecraft:polished_blackstone",
    "minecraft:bell",
    "minecraft:spruce_fence",
    "minecraft:ladder",
    "minecraft:smooth_basalt",
    "minecraft:grindstone",
    "minecraft:smooth_stone_slab",
    "minecraft:end_rod",
    "minecraft:amethyst_cluster",
    "minecraft:large_amethyst_bud",
    "minecraft:medium_amethyst_bud",
    "minecraft:tinted_glass",
    "minecraft:rooted_dirt",
    "minecraft:moss_block",
    "minecraft:clay",
    "minecraft:water",
    "minecraft:big_dripleaf_stem",
    "minecraft:big_dripleaf",
    "minecraft:moss_carpet",
    "minecraft:azalea",
    "minecraft:flowering_azalea",
    "minecraft:short_grass",
    "minecraft:small_dripleaf",
    "minecraft:cave_vines",
    "minecraft:cave_vines_plant",
    "minecraft:spore_blossom",
    "minecraft:hanging_roots",
    "minecraft:glow_lichen",
    "minecraft:oak_log",
    "minecraft:flowering_azalea_leaves",
    "minecraft:azalea_leaves",
    "minecraft:copper_block",
    "minecraft:glass_pane",
    "minecraft:spruce_door",
    "minecraft:cobblestone",
    "minecraft:dirt_path",
    "minecraft:coarse_dirt",
    "minecraft:blue_wall_banner",
    "minecraft:spruce_log",
    "minecraft:cartography_table",
    "dndclasses:collapsed_rubble",
    "dndclasses:riveted_brass",
    "dndclasses:cut_riveted_brass",
    "dndclasses:cut_riveted_brass_slab",
    "dndclasses:gnomish_bricks",
    "dndclasses:gnomish_brick_stairs",
    "dndclasses:gnomish_brick_wall",
    "dndclasses:glowcrystal_red",
    "dndclasses:glowcrystal_blue",
    "dndclasses:glowcrystal_green",
    "dndclasses:glowcrystal_amber",
    COGWORK_PANEL,
    GEARWALL,
    CLOCKFACE,
    PIPEWORK,
    TELESCOPE_LENS,
    BLUEPRINT_TABLE,
];

/// The site check (Java `CogsdeepStructure.getStructurePosition`).
fn locate(site: &mut dyn Site) -> Option<Start> {
    let [cx, cz] = site.chunk();
    let [x, z] = site.center();
    let surface = ground(site, x, z)?;
    let door = Dir::from_horizontal(site.next_int_bound(4));
    let floor = MIN_FLOOR + site.next_int_bound(MAX_FLOOR - MIN_FLOOR + 1);
    if !solid_rock(site, x, z, floor, door) {
        return None;
    }
    let seed = site.seed();
    // TODO(horizon-api): the Java only counts other sets' starts that really generate (it runs their site
    // checks: `StructureProximity.nearGenerating`); a Horizon structure can't run another's, so any grid start
    // counts here, which keeps burrows clear of a few more places than the Java did.
    if KEEP_CLEAR_OF.iter().any(|set| set.near(seed, cx, cz, CLEARANCE)) {
        return None;
    }
    let burrow = desolation::chunk_key(cx, cz);
    let piece_seed = site.next_long();
    let desolate = site.flag("desolate");
    Some(Start {
        pos: [x, surface, z],
        pieces: plan(JavaRandom::new(piece_seed), x, z, surface, floor, door, burrow, desolate),
    })
}

/// The height you stand at on the ground in the middle, if the ground out to 7 blocks is dry, within
/// `MAX_RISE` of it and between `MIN_SURFACE` and `MAX_SURFACE`.
fn ground(site: &mut dyn Site, x: i32, z: i32) -> Option<i32> {
    let middle = surface(site, x, z);
    if !(MIN_SURFACE..=MAX_SURFACE).contains(&middle) {
        return None;
    }
    for radius in [3, 7] {
        for i in 0..8 {
            let angle = (f64::from(i) + f64::from(radius) * 0.5) * std::f64::consts::PI / 4.0;
            let sx = x + java_round(angle.cos() * f64::from(radius));
            let sz = z + java_round(angle.sin() * f64::from(radius));
            let y = surface(site, sx, sz);
            if y < 0 || (y - middle).abs() > MAX_RISE {
                return None;
            }
        }
    }
    Some(middle)
}

/// The first air above dry ground at x/z, or -1 where water lies on top.
fn surface(site: &mut dyn Site, x: i32, z: i32) -> i32 {
    let surface = site.height(x, z, Heightmap::WorldSurfaceWg);
    let floor = site.height(x, z, Heightmap::OceanFloorWg);
    if floor < surface { -1 } else { surface }
}

/// Whether the rock where the burrow goes is mostly solid in the noise columns at the middle of each room.
fn solid_rock(site: &mut dyn Site, x: i32, z: i32, floor: i32, door: Dir) -> bool {
    let frame = Frame::oriented([x, floor, z], door);
    let min_y = site.min_y();
    let (mut open, mut total) = (0, 0);
    for [a, b] in ROCK_SAMPLES {
        let [px, _, pz] = frame.pos(a, 0, b);
        let column = site.solid_column(px, pz);
        for y in floor - 1..=floor + 6 {
            total += 1;
            let solid = usize::try_from(y - min_y).ok().and_then(|i| column.get(i).copied()).unwrap_or(false);
            if !solid {
                open += 1;
            }
        }
    }
    f64::from(open) <= f64::from(total) * MAX_OPEN
}

/// Places the pieces: the rooms first, then the observatory, then the shaft cut through them all.
#[allow(clippy::too_many_arguments)]
fn plan(
    mut random: JavaRandom,
    x: i32,
    z: i32,
    surface: i32,
    floor: i32,
    door: Dir,
    burrow: i64,
    desolate: bool,
) -> Vec<Arc<dyn Piece>> {
    let below = [x, floor, z];
    let above = [x, surface, z];
    let mut piece = |room, center, side, top| -> Arc<dyn Piece> {
        Arc::new(CogsPiece {
            room,
            center,
            door,
            seed: random.next_long(),
            burrow,
            desolate,
            side,
            top,
        })
    };
    vec![
        piece(Room::Commons, below, 0, 0),
        piece(Room::Workshop, below, 1, 0),
        piece(Room::Workshop, below, -1, 0),
        piece(Room::Clocktower, below, 0, 0),
        piece(Room::GemRoom, below, 0, 0),
        piece(Room::Grotto, below, 0, 0),
        piece(Room::Observatory, above, 0, 0),
        piece(Room::Shaft, below, 0, surface - 1 - floor),
    ]
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    let room = Room::ALL
        .into_iter()
        .find(|r| r.kind() == kind)
        .ok_or_else(|| format!("unknown Cogsdeep piece {kind}"))?;
    Ok(Arc::new(CogsPiece {
        room,
        center: f.get_pos("Center")?,
        door: Dir::from_horizontal(f.get_int("Door")?),
        seed: f.get_long("Seed")?,
        burrow: f.get_long("Burrow")?,
        desolate: f.get_bool("Desolate"),
        side: if f.has("Side") { f.get_int("Side")? } else { 0 },
        top: if f.has("Top") { f.get_int("Top")? } else { 0 },
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Commons,
    Workshop,
    Clocktower,
    GemRoom,
    Grotto,
    Observatory,
    Shaft,
}

impl Room {
    const ALL: [Room; 7] = [
        Room::Commons,
        Room::Workshop,
        Room::Clocktower,
        Room::GemRoom,
        Room::Grotto,
        Room::Observatory,
        Room::Shaft,
    ];

    fn kind(self) -> &'static str {
        match self {
            Room::Commons => "cogsdeep_commons",
            Room::Workshop => "cogsdeep_workshop",
            Room::Clocktower => "cogsdeep_clocktower",
            Room::GemRoom => "cogsdeep_gem_room",
            Room::Grotto => "cogsdeep_grotto",
            Room::Observatory => "cogsdeep_observatory",
            Room::Shaft => "cogsdeep_shaft",
        }
    }
}

/// A Cogsdeep piece (Java `CogsdeepPiece` and subclasses): laid out round the stair's axis, door to the south.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CogsPiece {
    pub room: Room,
    /// The stair axis at the burrow floor (rooms) or at the ground (observatory).
    pub center: Pos,
    pub door: Dir,
    pub seed: i64,
    /// The burrow's key: its start chunk (`ChunkPos.toLong`).
    pub burrow: i64,
    pub desolate: bool,
    /// Workshops: +1 east, -1 west.
    pub side: i32,
    /// The shaft: the observatory floor's height above the burrow floor.
    pub top: i32,
}

impl Piece for CogsPiece {
    fn kind(&self) -> &'static str {
        self.room.kind()
    }

    fn bbox(&self) -> BBox {
        let f = Frame::oriented(self.center, self.door);
        let s = self.side;
        match self.room {
            Room::Commons => f.bbox([-8, -1, -8], [8, commons::TOP, 8]),
            Room::Workshop => f.bbox(
                [s * workshop::NEAR, -1, -workshop::HALF_WIDTH],
                [s * workshop::FAR, workshop::TOP, workshop::HALF_WIDTH],
            ),
            Room::Clocktower => f.bbox(
                [-clocktower::HALF, -1, clocktower::FAR],
                [clocktower::HALF, clocktower::TOP, clocktower::NEAR],
            ),
            Room::GemRoom => f.bbox([-7, -1, gem_room::NEAR], [7, gem_room::TOP, gem_room::FAR]),
            Room::Grotto => f.bbox([grotto::TUNNEL_FROM, -4, -14], [grotto::CENTER + 12, 11, 14]),
            Room::Observatory => f.bbox(
                [-observatory::CLEAR_RADIUS, -8, -observatory::CLEAR_RADIUS - 4],
                [observatory::CLEAR_RADIUS, observatory::CLEAR_HEIGHT, observatory::CLEAR_RADIUS + 4],
            ),
            Room::Shaft => f.bbox([-3, -1, -3], [3, self.top + 3, 3]),
        }
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center)
            .int("Door", self.door.horizontal())
            .long("Seed", self.seed)
            .long("Burrow", self.burrow);
        if self.desolate {
            out.int("Desolate", 1);
        }
        if self.room == Room::Workshop {
            out.int("Side", self.side);
        }
        if self.room == Room::Shaft {
            out.int("Top", self.top);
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

impl CogsPiece {
    fn generate(&self, c: &mut dyn Canvas) {
        let mut b = Builder::new(c, self.seed, Frame::oriented(self.center, self.door));
        match self.room {
            Room::Commons => commons::build(&mut b),
            Room::Workshop => workshop::build(&mut b, self.side),
            Room::Clocktower => clocktower::build(&mut b),
            Room::GemRoom => gem_room::build(&mut b),
            Room::Grotto => grotto::build(&mut b),
            Room::Observatory => {
                let level = self.desolate.then(|| {
                    let [cx, cz] = desolation::chunk_of(self.burrow);
                    Level::of_start(cx, cz)
                });
                observatory::build(&mut b, self.seed, level);
            }
            Room::Shaft => shaft::build(&mut b, self.top),
        }
    }
}

/// The burrow's stonework: Gnomish Bricks with a few tuff and mossy stone bricks.
fn masonry(b: &mut Builder) -> BlockSpec {
    let r = b.next_float();
    if r < 0.05 {
        BlockSpec::new("minecraft:mossy_stone_bricks")
    } else if r < 0.09 {
        BlockSpec::new("minecraft:tuff")
    } else {
        GNOMISH_BRICKS.base()
    }
}

/// A Glowcrystal of a random colour (light 12).
fn glowcrystal(b: &mut Builder) -> BlockSpec {
    BlockSpec::new(b.pick(&GLOWCRYSTALS))
}

/// Copper going green: mostly cut copper, some of it already exposed, weathered or oxidised.
fn cut_copper(b: &mut Builder) -> &'static str {
    let r = b.next_float();
    if r < 0.45 {
        "minecraft:cut_copper"
    } else if r < 0.7 {
        "minecraft:exposed_cut_copper"
    } else if r < 0.9 {
        "minecraft:weathered_cut_copper"
    } else {
        "minecraft:oxidized_cut_copper"
    }
}

/// A room's shell: masonry walls, floor and ceiling from (a1, -1, b1) to (a2, top, b2), air inside.
fn room(b: &mut Builder, a1: i32, b1: i32, a2: i32, b2: i32, top: i32, floor: BlockSpec) {
    for y in -1..=top {
        for a in a1..=a2 {
            for c in b1..=b2 {
                let shell = y == -1 || y == top || a == a1 || a == a2 || c == b1 || c == b2;
                if !shell {
                    b.set(a, y, c, AIR);
                } else if y == -1 && a != a1 && a != a2 && c != b1 && c != b2 {
                    b.set(a, y, c, floor);
                } else {
                    let m = masonry(b);
                    b.set(a, y, c, m);
                }
            }
        }
    }
}

/// Pipework from (a1, y, b1) to (a2, y, b2), a straight run.
fn pipes(b: &mut Builder, a1: i32, y: i32, b1: i32, a2: i32, b2: i32) {
    b.fill(a1, y, b1, a2, y, b2, BlockSpec::new(PIPEWORK));
}

/// A doorway `width` wide (odd) and `height` high through the wall at a/b, along the a or b axis.
fn doorway(b: &mut Builder, a: i32, c: i32, along_a: bool, width: i32, height: i32) {
    let half = width / 2;
    for i in -half..=half {
        for y in 0..height {
            let (x, z) = if along_a { (a + i, c) } else { (a, c + i) };
            b.set(x, y, z, AIR);
        }
    }
}

/// Props a/b up with `fill` from below y down to solid ground (at most `max` blocks).
fn foundation(b: &mut Builder, a: i32, y: i32, c: i32, fill: BlockSpec, max: i32) {
    b.prop_up(a, y, c, fill, max, false);
}

/// A lantern hanging on a chain `chain` long from the ceiling block above `top`.
fn hanging_lantern(b: &mut Builder, a: i32, top: i32, c: i32, chain: i32) {
    let mut y = top;
    while y > top - chain {
        b.set(a, y, c, BlockSpec::new("minecraft:iron_chain"));
        y -= 1;
    }
    b.set(a, top - chain, c, lantern(true));
}

/// A mob of `id` keeping within `range` of this spot.
fn homed(b: &mut Builder, a: i32, y: i32, c: i32, id: &str, range: i32) {
    let home = b.pos(a, y, c);
    b.npc(a, y, c, id, |nbt| place::home(nbt, home, range));
}

/// A Gnome Tinker keeping within `range` of this spot.
fn tinker(b: &mut Builder, a: i32, y: i32, c: i32, range: i32) {
    homed(b, a, y, c, "dndclasses:gnome_tinker", range);
}

/// A Clockwork Sentinel keeping within `range` of this spot.
fn sentinel(b: &mut Builder, a: i32, y: i32, c: i32, range: i32) {
    homed(b, a, y, c, "dndclasses:clockwork_sentinel", range);
}

/// `Direction.fromVector(x, 0, z)`: the direction of a unit step, or `None`.
fn from_vector(x: i32, z: i32) -> Option<Dir> {
    match (x, z) {
        (0, -1) => Some(Dir::North),
        (0, 1) => Some(Dir::South),
        (-1, 0) => Some(Dir::West),
        (1, 0) => Some(Dir::East),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::{Nbt, Recorder};
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;

    pub(super) fn start(seed: i64) -> Start {
        let mut site = FlatSite::new([0, 0], seed, 70);
        for cx in 0..200 {
            site.chunk = [cx * 3, 7];
            if let Some(start) = locate(&mut site) {
                return start;
            }
        }
        panic!("no Cogsdeep site found");
    }

    /// Builds every piece into each chunk it covers, one chunk at a time, as the engine does.
    pub(super) fn by_chunks(start: &Start) -> (std::collections::HashMap<Pos, BlockSpec>, usize) {
        let whole = testing::build_all(start);
        let mut merged = std::collections::HashMap::new();
        let mut entities = 0;
        let a = whole.area;
        for cx in a.min[0].div_euclid(16)..=a.max[0].div_euclid(16) {
            for cz in a.min[2].div_euclid(16)..=a.max[2].div_euclid(16) {
                let area = BBox::new([cx * 16, a.min[1], cz * 16], [cx * 16 + 15, a.max[1], cz * 16 + 15]);
                let mut rec = Recorder::new(area, start.pos[1]);
                for p in &start.pieces {
                    p.build(&mut rec);
                }
                entities += rec.entities.len();
                merged.extend(rec.blocks);
            }
        }
        (merged, entities)
    }

    #[test]
    fn builds_a_whole_burrow() {
        let start = start(5);
        assert_eq!(start.pieces.len(), 8);
        let rec = testing::build_all(&start);
        testing::assert_declared(&COGSDEEP, &rec);
        testing::assert_round_trip(&COGSDEEP, &start);
        let loot: Vec<_> = rec.block_entities.values().filter_map(|n| n.get("LootTable")).collect();
        assert!(loot.contains(&&Nbt::str(VAULT_LOOT)));
        assert!(loot.contains(&&Nbt::str(GEM_LOOT)));
        let tinkers = rec
            .entities
            .iter()
            .filter(|e| e.get("id") == Some(&Nbt::str("dndclasses:gnome_tinker")))
            .count();
        assert_eq!(tinkers, 4);
    }

    #[test]
    fn same_burrow_in_every_chunk() {
        let start = start(9);
        let whole = testing::build_all(&start);
        let (merged, entities) = by_chunks(&start);
        assert_eq!(merged, whole.blocks);
        assert_eq!(entities, whole.entities.len());
    }

    #[test]
    fn desolate_burrow_caves_in_and_is_empty() {
        let start = start(11);
        let pieces: Vec<Arc<dyn Piece>> = start
            .pieces
            .iter()
            .map(|p| {
                let mut f = PieceData::default();
                p.save(&mut f);
                f.int("Desolate", 1);
                load(p.kind(), &f).unwrap()
            })
            .collect();
        let desolate = Start { pos: start.pos, pieces };
        let rec = testing::build_all(&desolate);
        assert!(rec.entities.is_empty());
        testing::assert_declared(&COGSDEEP, &rec);
        let (merged, _) = by_chunks(&desolate);
        assert_eq!(merged, rec.blocks);
    }

    #[test]
    fn water_is_refused() {
        let mut site = FlatSite::new([0, 0], 1, 70);
        site.water = |_, _| true;
        assert!(locate(&mut site).is_none());
    }
}
