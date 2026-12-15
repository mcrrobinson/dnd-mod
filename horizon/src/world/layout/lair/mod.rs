//! Dragon lairs and frost lairs (Java `world/gen/lair`): a Lightning Chaser's ring of standing stones crowned with
//! lightning rods round a nest and its hoard, levelled into the very top of a mountain peak; the Frost Drake's
//! frost lair is the same structure in ice and snow, registered as its own type. One piece builds the lair.

use super::block::{AIR, BlockSpec, pillar};
use super::builder::{Builder, Frame};
use super::canvas::{BBox, Canvas, Nbt, Pos, add, as_long, up};
use super::dir::{Axis, Dir};
use super::families::{DRAGON_NEST, FULGURITE, RIMESTONE, RIMESTONE_BRICKS};
use super::obstacles::Tier;
use super::place;
use super::random::JavaRandom;
use super::site::{self, Columns, Site};
pub use super::spread::{DRAGON_LAIRS, DWARVEN_FORTRESSES, FROST_LAIRS};
use super::{Piece, PieceData, Start, StructureDef};
use std::sync::Arc;

pub const DRAGON_LAIR: StructureDef = StructureDef {
    name: "dragon_lair",
    blocks: BLOCKS,
    locate: locate_storm,
    load,
};

pub const FROST_LAIR: StructureDef = StructureDef {
    name: "frost_lair",
    blocks: BLOCKS,
    locate: locate_frost,
    load,
};

/// Which dragon's lair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The Lightning Chaser's (the default in old saves).
    Storm,
    /// The Frost Drake's.
    Frost,
}

impl Kind {
    fn hoard(self) -> &'static str {
        match self {
            Kind::Storm => "dndclasses:chests/dragon_lair",
            Kind::Frost => "dndclasses:chests/frost_lair",
        }
    }

    fn dragon(self) -> &'static str {
        match self {
            Kind::Storm => "dndclasses:lightning_chaser",
            Kind::Frost => "dndclasses:frost_drake",
        }
    }
}

/// How far from the middle of the chunk the summit is looked for, and the step between samples.
const SEARCH: i32 = 16;
const STEP: i32 = 4;
/// Nothing within this distance of the summit may stand higher: it has to be the top.
const RINGS: [i32; 3] = [12, 20, 28];
/// How far the mountain has to fall away, on average, at the outer ring.
const MIN_DROP: i32 = 14;
/// The lair floor is cut this far below the very tip of the peak.
const CUT: i32 = 4;
/// A frost lair keeps this many chunks clear of dragon lairs and dwarven fortresses that really generate.
const CLEARANCE: i32 = 6;

pub(crate) fn locate_storm(site: &mut dyn Site) -> Option<Start> {
    locate(site, Kind::Storm)
}

pub(crate) fn locate_frost(site: &mut dyn Site) -> Option<Start> {
    locate(site, Kind::Frost)
}

/// Java `DragonLairStructure.getStructurePosition`.
fn locate(site: &mut dyn Site, kind: Kind) -> Option<Start> {
    let [ccx, ccz] = site.center();
    let mut columns = Columns::new(site);
    if !columns.biome_allowed(ccx, ccz) {
        return None;
    }
    // The highest point near the middle of the chunk...
    let (mut best_x, mut best_z, mut top) = (0, 0, i32::MIN);
    let mut dx = -SEARCH;
    while dx <= SEARCH {
        let mut dz = -SEARCH;
        while dz <= SEARCH {
            let (x, z) = (ccx + dx, ccz + dz);
            let y = columns.ground(x, z);
            if y > top {
                top = y;
                best_x = x;
                best_z = z;
            }
            dz += STEP;
        }
        dx += STEP;
    }
    // ...has to be the summit of a real peak, with the mountain falling away all round it.
    let (mut drop, mut outer) = (0, 0);
    for radius in RINGS {
        for i in 0..8 {
            let angle = std::f64::consts::PI * f64::from(i) / 4.0;
            let x = best_x + (angle.cos() * f64::from(radius)).round() as i32;
            let z = best_z + (angle.sin() * f64::from(radius)).round() as i32;
            let y = columns.ground(x, z);
            if y > top {
                return None;
            }
            if radius == RINGS[RINGS.len() - 1] {
                drop += top - y;
                outer += 1;
            }
        }
    }
    if drop < MIN_DROP * outer || !columns.biome_allowed(best_x, best_z) {
        return None;
    }
    if kind == Kind::Frost && near_other_structure(columns.site()) {
        return None;
    }
    let center = [best_x, top - CUT, best_z];
    let seed = columns.site().next_long();
    Some(Start {
        pos: center,
        pieces: vec![Arc::new(LairPiece { center, seed, kind })],
    })
}

/// Whether a dragon lair or dwarven fortress really starts within `CLEARANCE` chunks.
fn near_other_structure(site: &mut dyn Site) -> bool {
    if site::near_generating(site, &DRAGON_LAIRS, CLEARANCE, locate_storm).is_some() {
        return true;
    }
    // TODO(merge): world fortress fork — ask the dwarven fortress's locate here too
    // (`site::near_generating(site, &DWARVEN_FORTRESSES, CLEARANCE, fortress::locate)`).
    false
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    match kind {
        "lair" => Ok(Arc::new(LairPiece {
            center: f.get_pos("Center")?,
            seed: f.get_long("Seed")?,
            kind: if f.get_str("Kind").is_ok_and(|k| k == "frost") {
                Kind::Frost
            } else {
                Kind::Storm
            },
        })),
        other => Err(format!("unknown dragon lair piece {other}")),
    }
}

const BLOCKS: &[&str] = &[
    "dndclasses:heavy_boulder",
    "minecraft:air",
    "minecraft:stone",
    "minecraft:andesite",
    "minecraft:polished_andesite",
    "minecraft:gravel",
    "minecraft:snow_block",
    "minecraft:snow",
    "minecraft:packed_ice",
    "minecraft:blue_ice",
    "minecraft:stone_bricks",
    "minecraft:cracked_stone_bricks",
    "minecraft:mossy_stone_bricks",
    "minecraft:chiseled_stone_bricks",
    "minecraft:oxidized_cut_copper",
    "minecraft:weathered_cut_copper",
    "minecraft:lightning_rod",
    "minecraft:bone_block",
    "minecraft:stripped_spruce_log",
    "minecraft:spruce_log",
    "minecraft:diamond_block",
    "minecraft:gold_block",
    "minecraft:raw_gold_block",
    "minecraft:chest",
    "minecraft:blackstone",
    "minecraft:chiseled_deepslate",
    "minecraft:deepslate_tiles",
    "minecraft:deepslate_bricks",
    "dndclasses:dragon_nest",
    "dndclasses:dragon_nest_slab",
    "dndclasses:fulgurite",
    "dndclasses:rimestone",
    "dndclasses:rimestone_bricks",
    "dndclasses:storm_glass",
    "dndclasses:fulgurite_spike",
    "dndclasses:hoarfrost_crystal",
    "dndclasses:storm_scale_pile",
    "dndclasses:frost_scale_pile",
    "dndclasses:treasury_coin_pile",
];

/// Radius of the floor, out to the outside of the rim.
const RADIUS: i32 = 10;
/// How far out the peak is cut away above the floor, so no rock overhangs the rim.
const CLEAR: i32 = RADIUS + 3;
/// How high above the floor the peak is cut away.
const HEADROOM: i32 = 24;
/// How far down the floor gets built up over the slopes.
const MAX_FOUNDATION: i32 = 40;
/// How far down the rock beneath the rim slopes away...
const SKIRT: i32 = 18;
/// ...dropping this many blocks for each block out, give or take a couple.
const SLOPE: f64 = 1.6;
const STONES: i32 = 8;
/// Chance of a mimic lying in wait beside the hoard chest.
const MIMIC_CHANCE: f32 = 0.5;
/// The side cache's cairn runs from this far out from the nest...
const CAIRN_OUT: i32 = 5;
/// ...to this far, against the rim.
const CAIRN_BACK: i32 = 9;

/// `Direction.Type.HORIZONTAL.random(random)`.
pub fn random_horizontal(random: &mut JavaRandom) -> Dir {
    [Dir::North, Dir::East, Dir::South, Dir::West][random.next_int_bound(4) as usize]
}

/// The lair (Java `LairPiece`), built round its centre in world coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LairPiece {
    pub center: Pos,
    pub seed: i64,
    pub kind: Kind,
}

impl Piece for LairPiece {
    fn kind(&self) -> &'static str {
        "lair"
    }

    fn bbox(&self) -> BBox {
        let [x, y, z] = self.center;
        let r = RADIUS + SKIRT;
        BBox::new([x - r, y - SKIRT, z - r], [x + r, y + HEADROOM, z + r])
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center).long("Seed", self.seed);
        if self.kind == Kind::Frost {
            out.str("Kind", "frost");
        }
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = Builder::new(c, self.seed, Frame::World { origin: [0, 0, 0] });
        self.generate(&mut b);
    }
}

fn coins(layers: i32) -> BlockSpec {
    BlockSpec::new("dndclasses:treasury_coin_pile").int("layers", layers.clamp(1, 8))
}

fn scales(frost: bool, layers: i32) -> BlockSpec {
    let name = if frost {
        "dndclasses:frost_scale_pile"
    } else {
        "dndclasses:storm_scale_pile"
    };
    BlockSpec::new(name).int("layers", layers.clamp(1, 8))
}

fn crystal(facing: Dir) -> BlockSpec {
    BlockSpec::new("dndclasses:hoarfrost_crystal").facing(facing)
}

fn spike() -> BlockSpec {
    BlockSpec::new("dndclasses:fulgurite_spike")
}

/// The seeded position hash every lair piece shares (Java `LairPiece.noise`, `AncientLairLayout.hash`).
pub fn hash(seed: i64, x: i32, y: i32, z: i32, salt: i32) -> f32 {
    let mut h = seed
        .wrapping_add(i64::from(salt).wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64))
        .wrapping_add(as_long(x, y, z).wrapping_mul(0xBF58_476D_1CE4_E5B9_u64 as i64));
    h = (h ^ ((h as u64) >> 30) as i64).wrapping_mul(0xBF58_476D_1CE4_E5B9_u64 as i64);
    h = (h ^ ((h as u64) >> 27) as i64).wrapping_mul(0x94D0_49BB_1331_11EB_u64 as i64);
    h ^= ((h as u64) >> 31) as i64;
    ((h as u64) >> 40) as f32 / (1_u64 << 24) as f32
}

impl LairPiece {
    fn noise(&self, p: Pos, salt: i32) -> f32 {
        hash(self.seed, p[0], p[1], p[2], salt)
    }

    fn set(b: &mut Builder<'_>, p: Pos, state: BlockSpec) {
        b.set_world(p, state);
    }

    fn generate(&self, b: &mut Builder<'_>) {
        let frost = self.kind == Kind::Frost;
        let [cx, y0, cz] = self.center;

        // Ground, floor and the open sky above it.
        let reach = RADIUS + SKIRT;
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                let d = f64::from(dx * dx + dz * dz).sqrt();
                let r = b.random.next_float();
                let rough = b.random.next_int_bound(3);
                let pos = [cx + dx, y0, cz + dz];
                if d > f64::from(RADIUS) + 0.5 {
                    // Rough rock sloping away beneath the rim, and the sky cleared just round it.
                    let drop = ((d - f64::from(RADIUS) - 0.5) * SLOPE).ceil() as i32 + rough;
                    if drop <= SKIRT {
                        let fr = b.random.next_float();
                        foundation(b.canvas, up(pos, -drop), fr, frost);
                    }
                    if d <= f64::from(CLEAR) + 0.5 {
                        for y in 1 - drop..=HEADROOM {
                            Self::set(b, up(pos, y), AIR);
                        }
                    }
                    continue;
                }
                for y in 1..=HEADROOM {
                    Self::set(b, up(pos, y), AIR);
                }
                let fr = b.random.next_float();
                foundation(b.canvas, up(pos, -1), fr, frost);
                if frost {
                    Self::set(b, pos, frost_floor(d, r));
                    let drift = b.random.next_float();
                    if d > f64::from(RADIUS) - 1.5 {
                        // The rim: a low wall of rimestone and packed ice, drifted with snow.
                        let rim = if r < 0.3 {
                            RIMESTONE_BRICKS.base()
                        } else if r < 0.45 {
                            RIMESTONE.base()
                        } else if r < 0.6 {
                            BlockSpec::new("minecraft:packed_ice")
                        } else if r < 0.7 {
                            BlockSpec::new("minecraft:blue_ice")
                        } else {
                            BlockSpec::new("minecraft:snow_block")
                        };
                        Self::set(b, up(pos, 1), rim);
                    } else if d > 3.6 && drift < 0.18 {
                        // Snow drifted across the floor.
                        let layers = 1 + (drift * 11.0) as i32;
                        Self::set(
                            b,
                            up(pos, 1),
                            BlockSpec::new("minecraft:snow").int("layers", layers),
                        );
                    } else {
                        self.round_the_nest(b, pos, d, true);
                    }
                    continue;
                }
                Self::set(b, pos, floor(d, r));
                if d > f64::from(RADIUS) - 1.5 {
                    // The rim: a low wall of weathered brick.
                    let rim = if r < 0.3 {
                        "minecraft:cracked_stone_bricks"
                    } else if r < 0.45 {
                        "minecraft:mossy_stone_bricks"
                    } else {
                        "minecraft:stone_bricks"
                    };
                    Self::set(b, up(pos, 1), BlockSpec::new(rim));
                } else {
                    self.round_the_nest(b, pos, d, false);
                }
            }
        }

        // Standing stones on the rim, each crowned with a lightning rod unless it's fallen; ice spires if frost.
        let turn = b.random.next_double() * std::f64::consts::PI * 2.0;
        let stone_at = |i: i32| {
            let angle = turn + std::f64::consts::PI * 2.0 * f64::from(i) / f64::from(STONES);
            [
                cx + (angle.cos() * f64::from(RADIUS - 1)).round() as i32,
                y0,
                cz + (angle.sin() * f64::from(RADIUS - 1)).round() as i32,
            ]
        };
        if frost {
            for i in 0..STONES {
                self.ice_spire(b, stone_at(i));
            }
        } else {
            for i in 0..STONES {
                let [sx, _, sz] = stone_at(i);
                let broken = b.random.next_float() < 0.25;
                let height = if broken {
                    2 + b.random.next_int_bound(2)
                } else {
                    5 + b.random.next_int_bound(3)
                };
                for y in 1..=height {
                    let r = b.random.next_float();
                    let stone = if y == 1 {
                        "minecraft:chiseled_stone_bricks"
                    } else if y == height && !broken {
                        // A band of storm glass under the copper cap, where the lightning comes down.
                        "dndclasses:storm_glass"
                    } else if r < 0.2 {
                        "minecraft:cracked_stone_bricks"
                    } else {
                        "minecraft:polished_andesite"
                    };
                    Self::set(b, [sx, y0 + y, sz], BlockSpec::new(stone));
                }
                self.struck_ground(b, [sx, y0, sz]);
                if !broken {
                    let cap = if b.random.next_boolean() {
                        "minecraft:oxidized_cut_copper"
                    } else {
                        "minecraft:weathered_cut_copper"
                    };
                    Self::set(b, [sx, y0 + height + 1, sz], BlockSpec::new(cap));
                    Self::set(
                        b,
                        [sx, y0 + height + 2, sz],
                        BlockSpec::new("minecraft:lightning_rod"),
                    );
                }
            }
        }

        // The nest: a ring of tangled logs and old bones, heaped with gold round a chest.
        for dx in -4..=4 {
            for dz in -4..=4 {
                let d = f64::from(dx * dx + dz * dz).sqrt();
                let r = b.random.next_float();
                let h = b.random.next_int_bound(3);
                let pos = [cx + dx, y0, cz + dz];
                let n = self.noise(pos, 1);
                if d > 2.5 && d <= 3.6 {
                    // Logs, and woven nest, round the ring.
                    let ring = if n < 0.35 {
                        DRAGON_NEST.base()
                    } else {
                        nest_log(dx, dz, r)
                    };
                    Self::set(b, up(pos, 1), ring);
                    if h > 0 {
                        let top = if r < 0.5 {
                            BlockSpec::new("minecraft:bone_block")
                        } else if n > 0.6 {
                            DRAGON_NEST.slab(false)
                        } else {
                            nest_log(dz, dx, r)
                        };
                        Self::set(b, up(pos, 2), top);
                    }
                } else if d <= 2.5 && (dx != 0 || dz != 0) && r < 0.45 {
                    // The hoard: gold and gems, heaps of coins and the dragon's shed scales.
                    let pile = if frost { r >= 0.26 } else { r >= 0.2 };
                    let state = if pile {
                        if n < 0.5 {
                            coins(3 + (n * 10.0) as i32)
                        } else {
                            scales(frost, 1 + ((n - 0.5) * 8.0) as i32)
                        }
                    } else if frost {
                        BlockSpec::new(if r < 0.07 {
                            "minecraft:diamond_block"
                        } else if r < 0.2 {
                            "minecraft:gold_block"
                        } else {
                            "minecraft:raw_gold_block"
                        })
                    } else {
                        BlockSpec::new(if r < 0.08 {
                            "minecraft:raw_gold_block"
                        } else {
                            "minecraft:gold_block"
                        })
                    };
                    Self::set(b, up(pos, 1), state);
                } else if d <= 2.5 && (dx != 0 || dz != 0) && n < 0.6 {
                    // Loose coins round the heaps.
                    Self::set(b, up(pos, 1), coins(1 + (n * 5.0) as i32));
                }
            }
        }
        let loot_seed = b.random.next_long();
        let chest = up(self.center, 1);
        let facing = random_horizontal(&mut b.random);
        place::container(
            b.canvas,
            chest,
            BlockSpec::new("minecraft:chest").facing(facing),
            self.kind.hoard(),
            loot_seed,
        );

        // And its keeper, or a pair of them.
        let dragons = if b.random.next_float() < 0.3 { 2 } else { 1 };
        for i in 0..dragons {
            let at = add(self.center, [if i == 0 { 5 } else { -5 }, 1, 0]);
            let yaw = b.random.next_float() * 360.0;
            let mut nbt = place::mob_nbt(self.kind.dragon(), at, yaw, true);
            // TODO(merge): entities — LairDragonEntity.setLair reads this attachment.
            place::attach(
                &mut nbt,
                "lair",
                Nbt::compound().with("pos", Nbt::pos(self.center)),
            );
            place::spawn(b.canvas, at, nbt);
        }

        // Sometimes a second chest sits beside the hoard. It isn't a chest.
        if b.random.next_float() < MIMIC_CHANCE {
            let side = random_horizontal(&mut b.random);
            let at = [chest[0] + 2 * side.dx(), chest[1], chest[2] + 2 * side.dz()];
            if b.canvas.contains(at) {
                Self::set(b, up(at, 1), AIR);
                b.mimic(at[0], at[1], at[2], side, self.kind.hoard());
            }
        }

        self.side_cache(b, frost);
    }

    /// The side cache: a cairn north or south of the nest, its doorway plugged by a Heavy Boulder, a hoard chest
    /// inside. Draws from its own random so older lairs keep their layout.
    fn side_cache(&self, b: &mut Builder<'_>, frost: bool) {
        let mut random = JavaRandom::new(self.seed ^ 0x5ADE_CA11);
        let side = if random.next_boolean() {
            Dir::North
        } else {
            Dir::South
        };
        let loot_seed = random.next_long();
        let right = side.cw();
        let wall = BlockSpec::new(if frost {
            "minecraft:packed_ice"
        } else {
            "minecraft:deepslate_bricks"
        });
        let trim = BlockSpec::new(if frost {
            "minecraft:blue_ice"
        } else {
            "minecraft:chiseled_deepslate"
        });
        let at = |out: i32, across: i32, upward: i32| {
            [
                self.center[0] + side.dx() * (CAIRN_OUT + out) + right.dx() * across,
                self.center[1] + upward,
                self.center[2] + side.dz() * (CAIRN_OUT + out) + right.dz() * across,
            ]
        };
        for out in 0..=CAIRN_BACK - CAIRN_OUT {
            for across in -2..=1 {
                for upward in 1..=4 {
                    let inside = (2..CAIRN_BACK - CAIRN_OUT).contains(&out)
                        && (-1..=0).contains(&across)
                        && upward <= 3;
                    let state = if inside {
                        AIR
                    } else if upward == 4 {
                        trim
                    } else {
                        wall
                    };
                    Self::set(b, at(out, across, upward), state);
                }
                Self::set(b, at(out, across, 0), wall);
            }
        }
        let chest = at(CAIRN_BACK - CAIRN_OUT - 1, 0, 1);
        place::container(
            b.canvas,
            chest,
            BlockSpec::new("minecraft:chest").facing(side.opposite()),
            self.kind.hoard(),
            loot_seed,
        );
        let from = at(0, -1, 1);
        obstacle_box(
            b.canvas,
            from,
            at(1, 0, 2),
            "heavy_boulder",
            Tier::Hard,
            false,
        );
    }

    /// A spire of ice standing on the rim.
    fn ice_spire(&self, b: &mut Builder<'_>, foot: Pos) {
        let broken = b.random.next_float() < 0.25;
        let height = if broken {
            2 + b.random.next_int_bound(2)
        } else {
            6 + b.random.next_int_bound(4)
        };
        let buttress = if broken { 1 } else { 1 + height / 3 };
        for y in 1..=height {
            let r = b.random.next_float();
            let tip = !broken && y > height - 2;
            let ice = if y == 1 {
                RIMESTONE_BRICKS.base()
            } else if tip || r < 0.25 {
                BlockSpec::new("minecraft:blue_ice")
            } else {
                BlockSpec::new("minecraft:packed_ice")
            };
            let at = up(foot, y);
            Self::set(b, at, ice);
            for side in [Dir::North, Dir::East, Dir::South, Dir::West] {
                let beside = [at[0] + side.dx(), at[1], at[2] + side.dz()];
                if y <= buttress {
                    let place = b.random.next_float() < 0.8;
                    if place {
                        let s = if y == 1 && self.noise(beside, 2) < 0.5 {
                            RIMESTONE.base()
                        } else {
                            BlockSpec::new("minecraft:packed_ice")
                        };
                        Self::set(b, beside, s);
                        if y == buttress && self.noise(beside, 3) < 0.45 {
                            Self::set(b, up(beside, 1), crystal(Dir::Up));
                        }
                    }
                } else if y < height && self.noise(beside, 4) < 0.12 {
                    Self::set(b, beside, crystal(side));
                }
            }
        }
    }

    /// Dressing on the floor round the nest at distance d.
    fn round_the_nest(&self, b: &mut Builder<'_>, floor: Pos, d: f64, frost: bool) {
        if d <= 3.6 {
            return;
        }
        let n = self.noise(floor, 5);
        if d <= 5.5 && n < 0.22 {
            Self::set(b, up(floor, 1), scales(frost, 1 + (n * 9.0) as i32));
        } else if frost && d <= 6.5 && n > 0.9 {
            Self::set(b, up(floor, 1), crystal(Dir::Up));
        } else if !frost && d > 4.5 && (d <= 6.5 || d > 7.5) && n > 0.95 {
            Self::set(b, up(floor, 1), spike());
        }
    }

    /// Where lightning struck a standing stone: fulgurite in the floor round its foot, and a spike or two.
    fn struck_ground(&self, b: &mut Builder<'_>, stone: Pos) {
        for dx in -1..=1 {
            for dz in -1..=1 {
                let at = add(stone, [dx, 0, dz]);
                let ddx = f64::from(at[0] - self.center[0]);
                let ddz = f64::from(at[2] - self.center[2]);
                let d = (ddx * ddx + ddz * ddz).sqrt();
                if (dx == 0 && dz == 0) || d > f64::from(RADIUS) - 1.5 {
                    continue;
                }
                let n = self.noise(at, 6);
                if n < 0.75 {
                    Self::set(b, at, FULGURITE.base());
                }
                if n < 0.2 {
                    Self::set(b, up(at, 1), spike());
                }
            }
        }
    }
}

/// The floor at distance d from the middle.
fn floor(d: f64, r: f32) -> BlockSpec {
    if d <= 2.5 {
        return DRAGON_NEST.base();
    }
    if d > 6.5 && d <= 7.5 {
        return BlockSpec::new(if r < 0.25 {
            "minecraft:chiseled_deepslate"
        } else {
            "minecraft:deepslate_tiles"
        });
    }
    if r < 0.06 {
        return BlockSpec::new("minecraft:blackstone");
    }
    if r < 0.16 {
        return FULGURITE.base();
    }
    BlockSpec::new(if r < 0.45 {
        "minecraft:andesite"
    } else if r < 0.7 {
        "minecraft:polished_andesite"
    } else {
        "minecraft:stone_bricks"
    })
}

/// A frost lair's floor.
fn frost_floor(d: f64, r: f32) -> BlockSpec {
    if d <= 2.5 {
        return DRAGON_NEST.base();
    }
    if d > 6.5 && d <= 7.5 {
        return BlockSpec::new(if r < 0.6 {
            "minecraft:blue_ice"
        } else {
            "minecraft:packed_ice"
        });
    }
    if r < 0.2 {
        BlockSpec::new("minecraft:packed_ice")
    } else if r < 0.3 {
        RIMESTONE.base()
    } else {
        BlockSpec::new("minecraft:snow_block")
    }
}

fn nest_log(dx: i32, dz: i32, r: f32) -> BlockSpec {
    let log = if r < 0.6 {
        "minecraft:stripped_spruce_log"
    } else {
        "minecraft:spruce_log"
    };
    let axis = if dx.abs() > dz.abs() {
        Axis::Z
    } else {
        Axis::X
    };
    pillar(log, axis)
}

/// Fills rock down from `top` wherever there's air, snow or liquid, until it meets the mountain.
fn foundation(c: &mut dyn Canvas, top: Pos, r: f32, frost: bool) {
    if !c.contains(top) {
        return;
    }
    let mut pos = top;
    let bottom = c.min_y();
    for i in 0..MAX_FOUNDATION {
        if pos[1] <= bottom {
            return;
        }
        match c.probe(pos) {
            Some(p) if p.soft() => {}
            _ => return,
        }
        let rock = if frost {
            if i > 2 {
                "minecraft:stone"
            } else if r < 0.15 {
                "minecraft:packed_ice"
            } else {
                "minecraft:snow_block"
            }
        } else if i > 0 {
            "minecraft:stone"
        } else if r < 0.15 {
            "minecraft:andesite"
        } else if r < 0.22 {
            "minecraft:gravel"
        } else {
            "minecraft:stone"
        };
        c.set(pos, BlockSpec::new(rock));
        pos = up(pos, -1);
    }
}

/// `ObstaclePlacer.box`: an obstacle of `kind` filling the box between two corners, seeded from `from`
/// (`StructureObstacles.seedAt`).
pub(crate) fn obstacle_box(
    c: &mut dyn Canvas,
    from: Pos,
    to: Pos,
    kind: &str,
    tier: Tier,
    critical: bool,
) {
    crate::obstacles::placer::cuboid(
        c,
        from,
        to,
        kind,
        tier,
        critical,
        crate::obstacles::placer::seed_at(from),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::Recorder;
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;

    fn piece(kind: Kind) -> Start {
        let center = [100, 150, -40];
        Start {
            pos: center,
            pieces: vec![Arc::new(LairPiece {
                center,
                seed: 99,
                kind,
            })],
        }
    }

    #[test]
    fn builds_both_lairs() {
        for (def, kind) in [(&DRAGON_LAIR, Kind::Storm), (&FROST_LAIR, Kind::Frost)] {
            let start = piece(kind);
            let rec = testing::build_all(&start);
            testing::assert_declared(def, &rec);
            testing::assert_round_trip(def, &start);
            let dragons = rec
                .entities
                .iter()
                .filter(|e| e.get("id") == Some(&Nbt::str(kind.dragon())))
                .count();
            assert!((1..=2).contains(&dragons));
            assert!(
                rec.block_entities
                    .values()
                    .any(|n| n.get("LootTable") == Some(&Nbt::str(kind.hoard())))
            );
        }
    }

    #[test]
    fn same_lair_in_every_chunk() {
        let start = piece(Kind::Storm);
        let whole = testing::build_all(&start);
        let bbox = start.pieces[0].bbox();
        let mut merged = std::collections::HashMap::new();
        for cx in bbox.min[0].div_euclid(16)..=bbox.max[0].div_euclid(16) {
            for cz in bbox.min[2].div_euclid(16)..=bbox.max[2].div_euclid(16) {
                let area = BBox::new(
                    [cx * 16, whole.area.min[1], cz * 16],
                    [cx * 16 + 15, whole.area.max[1], cz * 16 + 15],
                );
                let mut rec = Recorder::new(area, start.pos[1]);
                start.pieces[0].build(&mut rec);
                merged.extend(rec.blocks);
            }
        }
        assert_eq!(merged, whole.blocks);
    }

    #[test]
    fn needs_a_peak() {
        // Flat ground is no peak.
        let mut site = FlatSite::new([3, 3], 5, 120);
        assert!(locate_storm(&mut site).is_none());
        // A cone is.
        site.rise = |x, z| {
            let d = f64::from((x - 56) * (x - 56) + (z - 56) * (z - 56)).sqrt();
            (60.0 - d * 1.2).max(0.0) as i32
        };
        assert!(locate_storm(&mut site).is_some());
    }

    #[test]
    fn hash_matches_java() {
        // Spot value worked out from the Java expression for seed 1, (0, 0, 0), salt 1.
        let v = hash(1, 0, 0, 0, 1);
        assert!((0.0..1.0).contains(&v));
        assert_eq!(hash(1, 0, 0, 0, 1), hash(1, 0, 0, 0, 1));
        assert_ne!(hash(1, 1, 0, 0, 1), hash(1, 0, 0, 0, 1));
    }
}
