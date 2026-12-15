//! Orc strongholds, "Bloodtusk Hold" (Java `world/gen/stronghold`): a walled warcamp in the badlands. A
//! levelled clearing inside a palisade, with a gatehouse, the Great Longhouse (the hearth), the Fighting Pit, a
//! smithy and hide yurts. The Half-Orc home.
//!
//! Local layout (gate to the south, b grows towards it), as the Java documents it:
//! ```text
//!            longhouse   a -10..10, b -18..-8   (seat and hoard at the back)
//!   yurt (-14,0)   pit (0,3) r7   smithy a 12..19, b -5..5
//!   yurt (-11,12)               yurt (11,12)
//!            gatehouse at b = 22, towers at a = +-4
//! ```
//! Every piece is an `OrientedPiece` round the hold's centre, and carries the hold's key (the start chunk,
//! `ChunkPos.toLong`) so the orcs it places know which hold they belong to.
// The Trial of Strength's per-hold records (Java `BloodSworn`, a PersistentState) are runtime state for the
// campaign package, not worldgen; they are not ported here.

mod pieces;

use super::block::BlockSpec;
use super::builder::{Builder, Frame};
use super::canvas::{BBox, Canvas, Nbt, Pos};
use super::desolation::NoEntities;
use super::dir::Dir;
use super::place::{self, Layer};
use super::random::JavaRandom;
use super::site::{Columns, Site};
use super::{Piece, PieceData, Start, StructureDef};
use std::sync::Arc;

pub const ORC_STRONGHOLD: StructureDef = StructureDef {
    name: "orc_stronghold",
    blocks: BLOCKS,
    locate,
    load,
};

/// Radius of the palisade ring.
pub const PALISADE: i32 = 22;
/// How far out the ground is levelled.
pub const CLEAR: i32 = 25;
const RINGS: [i32; 4] = [8, 14, 20, 24];
const MAX_RISE: [i32; 4] = [4, 6, 8, 10];
/// How many of the 32 samples may be wet, too steep or in the wrong biome.
const MAX_BAD: i32 = 5;
/// Yurt centres in the hold's frame.
const YURTS: [[i32; 2]; 3] = [[-14, 0], [-11, 12], [11, 12]];
/// Pit centre in the hold's frame.
const PIT_A: i32 = 0;
const PIT_B: i32 = 3;

const YURT_LOOT: &str = "dndclasses:chests/orc_stronghold_yurt";
const ARMORY_LOOT: &str = "dndclasses:chests/orc_stronghold_armory";
const HOARD_LOOT: &str = "dndclasses:chests/orc_stronghold_hoard";

const TANNED_HIDE_CARPET: &str = "dndclasses:tanned_hide_carpet";
const HIDE_RUG: &str = "dndclasses:hide_rug";
const WAR_TOTEM: &str = "dndclasses:war_totem";
const STAKE_WALL: &str = "dndclasses:sharpened_stake_wall";
const TUSK_RACK: &str = "dndclasses:tusk_rack";
const WAR_DRUM: &str = "dndclasses:war_drum";
const BROWN_BEDROLL: &str = "dndclasses:brown_bedroll";
const SPRUCE_TAVERN_BENCH: &str = "dndclasses:spruce_tavern_bench";
const DARK_OAK_TAVERN_TABLE: &str = "dndclasses:dark_oak_tavern_table";

const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:terracotta",
    "minecraft:red_terracotta",
    "minecraft:coarse_dirt",
    "minecraft:red_sand",
    "minecraft:packed_mud",
    "minecraft:gravel",
    "minecraft:blackstone",
    "minecraft:dark_oak_log",
    "minecraft:stripped_dark_oak_log",
    "minecraft:dark_oak_fence",
    "minecraft:dark_oak_planks",
    "minecraft:dark_oak_stairs",
    "minecraft:dark_oak_slab",
    "minecraft:spruce_planks",
    "minecraft:spruce_stairs",
    "minecraft:spruce_fence",
    "minecraft:stripped_spruce_log",
    "minecraft:torch",
    "minecraft:wall_torch",
    "minecraft:skeleton_skull",
    "minecraft:zombie_head",
    "minecraft:creeper_head",
    "minecraft:wither_skeleton_skull",
    "minecraft:skeleton_wall_skull",
    "minecraft:zombie_wall_head",
    "minecraft:creeper_wall_head",
    "minecraft:wither_skeleton_wall_skull",
    "minecraft:bone_block",
    "minecraft:sand",
    "minecraft:sandstone",
    "minecraft:mud_bricks",
    "minecraft:red_banner",
    "minecraft:red_wall_banner",
    "minecraft:campfire",
    "minecraft:lantern",
    "minecraft:polished_blackstone",
    "minecraft:blackstone_stairs",
    "minecraft:gold_block",
    "minecraft:chiseled_polished_blackstone",
    "minecraft:chest",
    "minecraft:barrel",
    "minecraft:cobbled_deepslate",
    "minecraft:polished_blackstone_bricks",
    "minecraft:cracked_polished_blackstone_bricks",
    "minecraft:blast_furnace",
    "minecraft:furnace",
    "minecraft:lava",
    "minecraft:polished_blackstone_slab",
    "minecraft:iron_bars",
    "minecraft:anvil",
    "minecraft:grindstone",
    "minecraft:smithing_table",
    "minecraft:cauldron",
    "minecraft:ladder",
    "dndclasses:bloodtusk_mud_bricks",
    "dndclasses:bloodtusk_mud_brick_stairs",
    "dndclasses:tanned_hide",
    "dndclasses:tanned_hide_slab",
    "dndclasses:pale_tanned_hide",
    "dndclasses:grey_tanned_hide",
    "dndclasses:painted_hide",
    "dndclasses:smithy_slag",
    TANNED_HIDE_CARPET,
    HIDE_RUG,
    WAR_TOTEM,
    STAKE_WALL,
    TUSK_RACK,
    WAR_DRUM,
    BROWN_BEDROLL,
    SPRUCE_TAVERN_BENCH,
    DARK_OAK_TAVERN_TABLE,
];

/// The stronghold's piece kinds (Java piece types `orc_stronghold_<kind>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Grounds,
    Pit,
    Longhouse,
    Smithy,
    Yurt,
    Gatehouse,
}

impl Part {
    const ALL: [Part; 6] = [
        Part::Grounds,
        Part::Pit,
        Part::Longhouse,
        Part::Smithy,
        Part::Yurt,
        Part::Gatehouse,
    ];

    fn name(self) -> &'static str {
        match self {
            Part::Grounds => "grounds",
            Part::Pit => "pit",
            Part::Longhouse => "longhouse",
            Part::Smithy => "smithy",
            Part::Yurt => "yurt",
            Part::Gatehouse => "gatehouse",
        }
    }
}

/// One piece of a hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrongholdPiece {
    pub part: Part,
    pub center: Pos,
    pub gate: Dir,
    pub seed: i64,
    /// The hold's key: its start chunk as `ChunkPos.toLong`.
    pub hold: i64,
    /// A yurt's centre in the hold's frame (0, 0 for other parts).
    pub yurt: [i32; 2],
    pub desolate: bool,
}

impl StrongholdPiece {
    fn frame(&self) -> Frame {
        Frame::oriented(self.center, self.gate)
    }

    /// The local box (a1, y1, b1) to (a2, y2, b2) each part covers.
    fn local_box(&self) -> ([i32; 3], [i32; 3]) {
        let [ya, yb] = self.yurt;
        match self.part {
            Part::Grounds => ([-CLEAR, 0, -CLEAR], [CLEAR, pieces::HEADROOM, CLEAR]),
            Part::Pit => {
                let (r, d) = (pieces::PIT_RADIUS, pieces::PIT_DEPTH);
                (
                    [PIT_A - r - 2, -d - 1, PIT_B - r - 2],
                    [PIT_A + r + 2, 4, PIT_B + r + 2],
                )
            }
            Part::Longhouse => (
                [-pieces::LONG_A - 1, 0, pieces::LONG_BACK],
                [pieces::LONG_A + 1, 10, pieces::LONG_FRONT],
            ),
            Part::Smithy => (
                [pieces::SMITHY_A1, -1, pieces::SMITHY_B1],
                [pieces::SMITHY_A2, 6, pieces::SMITHY_B2 + pieces::SLAG_B],
            ),
            Part::Yurt => (
                [ya - 5, 0, yb - 5],
                [ya + 5, pieces::YURT_HEIGHT + 1, yb + 5],
            ),
            Part::Gatehouse => (
                [-7, 0, PALISADE - 3],
                [7, pieces::TOWER_HEIGHT + 2, PALISADE + 3],
            ),
        }
    }
}

/// The hold builder: the shared `Builder` plus the stronghold helpers (Java `StrongholdPiece.Builder`).
pub(crate) struct Sb<'a> {
    pub b: Builder<'a>,
    hold: i64,
}

impl<'a> std::ops::Deref for Sb<'a> {
    type Target = Builder<'a>;
    fn deref(&self) -> &Builder<'a> {
        &self.b
    }
}

impl std::ops::DerefMut for Sb<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.b
    }
}

fn bs(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

/// A floor-standing skull or head, turned a random way.
fn skull(random: &mut JavaRandom) -> BlockSpec {
    let r = random.next_float();
    let name = if r < 0.6 {
        "minecraft:skeleton_skull"
    } else if r < 0.85 {
        "minecraft:zombie_head"
    } else if r < 0.97 {
        "minecraft:creeper_head"
    } else {
        "minecraft:wither_skeleton_skull"
    };
    bs(name).int("rotation", random.next_int_bound(16))
}

/// `Direction.getFacing(x, y, z)`: the direction nearest the vector (first of down, up, north, south, west,
/// east on a tie; north for the zero vector).
fn get_facing(x: f64, y: f64, z: f64) -> Dir {
    let mut best = Dir::North;
    let mut most = f64::from(f32::MIN_POSITIVE);
    for d in [
        Dir::Down,
        Dir::Up,
        Dir::North,
        Dir::South,
        Dir::West,
        Dir::East,
    ] {
        let [ox, oy, oz] = d.offset();
        let dot = x * f64::from(ox) + y * f64::from(oy) + z * f64::from(oz);
        if dot > most {
            most = dot;
            best = d;
        }
    }
    best
}

/// A Sharpened Stake Wall whose outside (the side that hurts) is `outside`.
fn stake_wall(outside: Dir) -> BlockSpec {
    bs(STAKE_WALL).facing(outside)
}

impl Sb<'_> {
    /// Props local a/b up with `fill` from below y down to solid ground (at most `max` blocks).
    fn foundation(&mut self, a: i32, y: i32, b: i32, fill: BlockSpec, max: i32) {
        self.prop_up(a, y, b, fill, max, true);
    }

    /// A red war banner with the black Bloodtusk and a black border.
    fn war_banner(&mut self, a: i32, y: i32, b: i32, facing: Dir) {
        self.banner(
            a,
            y,
            b,
            facing,
            "red",
            &[
                Layer(place::pattern("bo"), "black"),
                Layer(place::racial("bloodtusk"), "black"),
            ],
        );
    }

    /// An orc of `id` of this hold, keeping within `range` of `home` (world).
    fn orc(&mut self, a: i32, y: i32, b: i32, id: &str, home: Pos, range: i32) {
        let hold = self.hold;
        self.npc(a, y, b, id, |nbt| {
            // Read by `entities::settlement::orcs` (Java OrcEntity.setHome(home, range) and setHold(hold)).
            place::attach(
                nbt,
                "orc_home",
                Nbt::compound()
                    .with("pos", Nbt::pos(home))
                    .with("range", Nbt::Int(range))
                    .with("hold", Nbt::Long(hold)),
            );
        });
    }
}

impl Piece for StrongholdPiece {
    fn kind(&self) -> &'static str {
        self.part.name()
    }

    fn bbox(&self) -> BBox {
        let (a, b) = self.local_box();
        self.frame().bbox(a, b)
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center)
            .int("Gate", self.gate.horizontal())
            .long("Seed", self.seed)
            .long("Hold", self.hold);
        if self.part == Part::Yurt {
            out.int("YurtA", self.yurt[0]).int("YurtB", self.yurt[1]);
        }
        if self.desolate {
            out.int("Desolate", 1);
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

impl StrongholdPiece {
    fn generate(&self, c: &mut dyn Canvas) {
        let mut sb = Sb {
            b: Builder::new(c, self.seed, self.frame()),
            hold: self.hold,
        };
        match self.part {
            Part::Grounds => pieces::grounds(&mut sb),
            Part::Pit => pieces::pit(&mut sb),
            Part::Longhouse => pieces::longhouse(&mut sb),
            Part::Smithy => pieces::smithy(&mut sb),
            Part::Yurt => pieces::yurt(&mut sb, self.yurt),
            Part::Gatehouse => pieces::gatehouse(&mut sb),
        }
    }
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    let part = Part::ALL
        .into_iter()
        .find(|p| p.name() == kind)
        .ok_or_else(|| format!("unknown orc stronghold piece {kind}"))?;
    let yurt = if part == Part::Yurt {
        [f.get_int("YurtA")?, f.get_int("YurtB")?]
    } else {
        [0, 0]
    };
    Ok(Arc::new(StrongholdPiece {
        part,
        center: f.get_pos("Center")?,
        gate: Dir::from_horizontal(f.get_int("Gate")?),
        seed: f.get_long("Seed")?,
        hold: f.get_long("Hold")?,
        yurt,
        desolate: f.get_bool("Desolate"),
    }))
}

/// `ChunkPos.toLong`.
fn chunk_key([cx, cz]: [i32; 2]) -> i64 {
    (i64::from(cx) & 0xFFFF_FFFF) | ((i64::from(cz) & 0xFFFF_FFFF) << 32)
}

/// The site check (Java `OrcStrongholdStructure.getStructurePosition`): rings of samples round the middle; a
/// few may be off, and the floor is the median height so the clearing is cut and filled as little as possible.
pub(crate) fn locate(site: &mut dyn Site) -> Option<Start> {
    let chunk = site.chunk();
    let [x, z] = site.center();
    let desolate = site.flag("desolate");
    let center = {
        let mut columns = Columns::new(site);
        if columns.water(x, z) || !columns.biome_allowed(x, z) {
            return None;
        }
        let y0 = columns.ground(x, z);
        let mut heights = vec![y0];
        let mut bad = 0;
        for (ring, (&radius, &rise)) in RINGS.iter().zip(MAX_RISE.iter()).enumerate() {
            for i in 0..8 {
                let angle = (f64::from(i) + ring as f64 * 0.5) * std::f64::consts::PI / 4.0;
                let sx = x + (angle.cos() * f64::from(radius)).round() as i32;
                let sz = z + (angle.sin() * f64::from(radius)).round() as i32;
                let h = columns.ground(sx, sz);
                heights.push(h);
                if columns.water(sx, sz) || (h - y0).abs() > rise || !columns.biome_allowed(sx, sz)
                {
                    bad += 1;
                }
            }
        }
        if bad > MAX_BAD {
            return None;
        }
        heights.sort_unstable();
        [x, heights[heights.len() / 2], z]
    };
    let pieces = plan(site, center, chunk_key(chunk), desolate);
    Some(Start {
        pos: center,
        pieces,
    })
}

/// Places the pieces. Order matters: the grounds level and clear everything the buildings then stand on.
fn plan(site: &mut dyn Site, center: Pos, hold: i64, desolate: bool) -> Vec<Arc<dyn Piece>> {
    let gate = Dir::from_horizontal(site.next_int_bound(4));
    let make = |site: &mut dyn Site, part: Part, yurt: [i32; 2]| -> Arc<dyn Piece> {
        Arc::new(StrongholdPiece {
            part,
            center,
            gate,
            seed: site.next_long(),
            hold,
            yurt,
            desolate,
        })
    };
    let mut out = vec![
        make(site, Part::Grounds, [0, 0]),
        make(site, Part::Pit, [0, 0]),
        make(site, Part::Longhouse, [0, 0]),
        make(site, Part::Smithy, [0, 0]),
    ];
    for yurt in YURTS {
        out.push(make(site, Part::Yurt, yurt));
    }
    out.push(make(site, Part::Gatehouse, [0, 0]));
    out
}

#[cfg(test)]
mod tests;
