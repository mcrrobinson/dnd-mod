//! Brimstone Sanctums (Java `world/gen/sanctum`, docs/structures/brimstone-sanctum.md): the exiles' chapel-town
//! in the Nether, the Tiefling home. A round platform of basalt and blackstone on pillars down to the Nether
//! floor, ringed by a brimstone wall with an iron-bar gate, holding the Pact Hall (the hearth), the Brass
//! Market, the Alchemist's den and the Refuge with its respawn anchors.
//!
//! Local layout (gate to the south, b grows towards it): pact hall a -5..5, b -14..-3; den a -13..-7,
//! b -9..-2; refuge a -13..-6, b 2..10; market stalls a 8..12 at b -6, 0, 6; gate at b = 17, three wide.
// TODO(port): the Tiefling home bonuses (Java `SanctumRefuge`: free Refuge anchors, fire immunity inside) are
// gameplay, not layout; they belong with racial homes.

pub mod pieces;

use super::canvas::BBox;
use super::desolation::NoEntities;
use super::dir::Dir;
use super::site::{Noise, Site};
use super::{Piece, PieceData, Start, StructureDef};
use pieces::{Den, Market, PactHall, Platform, Refuge, Sanctum};
use std::collections::HashMap;
use std::sync::Arc;

pub const BRIMSTONE_SANCTUM: StructureDef = StructureDef {
    name: "brimstone_sanctum",
    blocks: BLOCKS,
    locate,
    load,
};

/// Radius of the platform.
pub const PLATFORM: i32 = 18;
/// Radius of the wall ring.
pub const WALL: i32 = 17;
/// The floor must be between these heights (the lava sea's surface is at 31).
pub const MIN_FLOOR: i32 = 40;
pub const MAX_FLOOR: i32 = 100;
/// Open air needed above the middle of the floor.
pub const HEADROOM: i32 = 18;
/// No rock may stand this many blocks or less above the platform at any sample: the tallest building.
pub const CEILING: i32 = 14;
/// Bumps up to this high above the platform are cut away; anything higher counts as ceiling.
pub const MAX_BUMP: i32 = 5;
/// The ground under each sample must be this close below the platform: the pillars' longest reach.
pub const MAX_DROP: i32 = 14;
const RINGS: [i32; 4] = [5, 10, 14, PLATFORM];
const RING_SAMPLES: [i32; 4] = [8, 12, 16, 20];
/// How many of the samples may stand off the biome.
const MAX_OFF_BIOME: i32 = 5;
/// How many candidate floors in the middle column are tried, from the lowest up.
const MAX_TRIES: i32 = 3;
/// Market stall centres (a, b) in the sanctum's frame.
pub const STALLS: [[i32; 2]; 3] = [[10, -6], [10, 0], [10, 6]];

const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:basalt",
    "minecraft:polished_basalt",
    "minecraft:smooth_basalt",
    "minecraft:blackstone",
    "minecraft:polished_blackstone",
    "minecraft:polished_blackstone_bricks",
    "minecraft:cracked_polished_blackstone_bricks",
    "minecraft:chiseled_polished_blackstone",
    "minecraft:gilded_blackstone",
    "minecraft:polished_blackstone_slab",
    "minecraft:iron_bars",
    "minecraft:soul_lantern",
    "minecraft:soul_campfire",
    "minecraft:iron_chain",
    "minecraft:crimson_planks",
    "minecraft:crimson_stairs",
    "minecraft:crimson_fence",
    "minecraft:red_stained_glass_pane",
    "minecraft:crying_obsidian",
    "minecraft:red_candle",
    "minecraft:chest",
    "minecraft:barrel",
    "minecraft:black_wall_banner",
    "minecraft:nether_bricks",
    "minecraft:nether_brick_slab",
    "minecraft:brewing_stand",
    "minecraft:water_cauldron",
    "minecraft:cauldron",
    "minecraft:magma_block",
    "minecraft:crafting_table",
    "minecraft:soul_sand",
    "minecraft:nether_wart",
    "minecraft:orange_wool",
    "minecraft:yellow_wool",
    "minecraft:red_wool",
    "minecraft:respawn_anchor",
    "minecraft:red_carpet",
    "dndclasses:brimstone",
    "dndclasses:brimstone_bricks",
    "dndclasses:brimstone_brick_slab",
    "dndclasses:brimstone_brick_wall",
    "dndclasses:polished_brimstone",
    "dndclasses:hellbrass",
    "dndclasses:cut_hellbrass",
    "dndclasses:cut_hellbrass_slab",
    "dndclasses:sulphur_vent",
    "dndclasses:infernal_script_panel",
    "dndclasses:pact_sigil_tile",
    "dndclasses:contract_lectern",
    "dndclasses:soulfire_sconce",
    "dndclasses:chain_hung_censer",
];

/// Nether terrain for one site check: whole noise columns, read once each (heightmaps in the Nether find the
/// bedrock roof).
struct NetherColumns<'a> {
    site: &'a mut dyn Site,
    min_y: i32,
    columns: HashMap<(i32, i32), Vec<Noise>>,
}

impl NetherColumns<'_> {
    fn state(&mut self, x: i32, y: i32, z: i32) -> Noise {
        let min_y = self.min_y;
        let site = &mut *self.site;
        let column = self
            .columns
            .entry((x, z))
            .or_insert_with(|| site.noise_column(x, z));
        usize::try_from(y - min_y)
            .ok()
            .and_then(|i| column.get(i).copied())
            .unwrap_or(Noise::Air)
    }

    fn solid(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.state(x, y, z) == Noise::Solid
    }

    /// Whether every block from y1 to y2 is air.
    fn clear(&mut self, x: i32, y1: i32, y2: i32, z: i32) -> bool {
        (y1..=y2).all(|y| self.state(x, y, z) == Noise::Air)
    }

    /// Whether solid ground lies within MAX_DROP below the platform (scanning down from `top`), above the lava
    /// sea and with no lava on the way.
    fn ground_below(&mut self, x: i32, top: i32, z: i32) -> bool {
        let bottom = top - MAX_BUMP - MAX_DROP;
        for y in (bottom..=top).rev() {
            match self.state(x, y, z) {
                Noise::Liquid => return false,
                Noise::Solid => return y >= MIN_FLOOR - 1,
                Noise::Air => {}
            }
        }
        false
    }

    fn biome_allowed(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.site.biome_ok(x, y, z)
    }
}

/// The platform height for a sanctum centred on x/z, or `None` if no floor there works.
fn find_floor(columns: &mut NetherColumns, x: i32, z: i32) -> Option<i32> {
    let mut tries = 0;
    let mut y = MIN_FLOOR;
    while y <= MAX_FLOOR && tries < MAX_TRIES {
        if columns.solid(x, y, z) && columns.clear(x, y + 1, y + HEADROOM, z) {
            tries += 1;
            if columns.biome_allowed(x, y + 1, z) && site_fits(columns, x, y, z) {
                return Some(y);
            }
            y += HEADROOM;
        }
        y += 1;
    }
    None
}

/// Whether every ring sample round x/z suits a platform at `y`.
fn site_fits(columns: &mut NetherColumns, x: i32, y: i32, z: i32) -> bool {
    let mut off_biome = 0;
    for (ring, (&radius, &n)) in RINGS.iter().zip(RING_SAMPLES.iter()).enumerate() {
        for i in 0..n {
            let angle =
                (f64::from(i) + ring as f64 * 0.5) * 2.0 * std::f64::consts::PI / f64::from(n);
            let sx = x + (angle.cos() * f64::from(radius)).round() as i32;
            let sz = z + (angle.sin() * f64::from(radius)).round() as i32;
            if !columns.clear(sx, y + MAX_BUMP + 1, y + CEILING, sz)
                || !columns.ground_below(sx, y + MAX_BUMP, sz)
            {
                return false;
            }
            if !columns.biome_allowed(sx, y + 1, sz) {
                off_biome += 1;
                if off_biome > MAX_OFF_BIOME {
                    return false;
                }
            }
        }
    }
    true
}

/// The site check (Java `BrimstoneSanctumStructure.getStructurePosition`).
fn locate(site: &mut dyn Site) -> Option<Start> {
    let [cx, cz] = site.chunk();
    let [x, z] = site.center();
    let min_y = site.min_y();
    let desolate = site.flag("desolate");
    let floor = {
        let mut columns = NetherColumns {
            site: &mut *site,
            min_y,
            columns: HashMap::new(),
        };
        find_floor(&mut columns, x, z)?
    };
    let center = [x, floor, z];
    // ChunkPos.toLong
    let key = (i64::from(cx) & 0xFFFF_FFFF) | (i64::from(cz) << 32);
    let mut start = plan(site, center, key);
    if desolate {
        start.pieces = start
            .pieces
            .into_iter()
            .map(|p| Arc::new(Desolate(p)) as Arc<dyn Piece>)
            .collect();
    }
    Some(start)
}

/// Places the pieces. Order matters: the platform clears and levels everything the buildings stand on.
fn plan(site: &mut dyn Site, center: [i32; 3], key: i64) -> Start {
    let gate = Dir::from_horizontal(site.next_int_bound(4));
    let mut s = || Sanctum {
        center,
        gate,
        seed: site.next_long(),
        key,
    };
    let mut pieces: Vec<Arc<dyn Piece>> = vec![
        Arc::new(Platform(s())),
        Arc::new(PactHall(s())),
        Arc::new(Den(s())),
        Arc::new(Refuge(s())),
    ];
    for [a, b] in STALLS {
        pieces.push(Arc::new(Market {
            s: s(),
            stall_a: a,
            stall_b: b,
        }));
    }
    Start {
        pos: center,
        pieces,
    }
}

/// A piece of a desolate sanctum: built the same, with no one in it.
#[derive(Debug)]
pub struct Desolate(pub Arc<dyn Piece>);

impl Piece for Desolate {
    fn kind(&self) -> &'static str {
        self.0.kind()
    }
    fn bbox(&self) -> BBox {
        self.0.bbox()
    }
    fn build(&self, c: &mut dyn super::canvas::Canvas) {
        self.0.build(&mut NoEntities(c));
    }
    fn save(&self, out: &mut PieceData) {
        self.0.save(out);
        out.int("Desolate", 1);
    }
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    let s = Sanctum {
        center: f.get_pos("Center")?,
        gate: Dir::from_horizontal(f.get_int("Gate")?),
        seed: f.get_long("Seed")?,
        key: f.get_long("Sanctum")?,
    };
    let piece: Arc<dyn Piece> = match kind {
        Platform::KIND => Arc::new(Platform(s)),
        PactHall::KIND => Arc::new(PactHall(s)),
        Den::KIND => Arc::new(Den(s)),
        Refuge::KIND => Arc::new(Refuge(s)),
        Market::KIND => Arc::new(Market {
            s,
            stall_a: f.get_int("StallA")?,
            stall_b: f.get_int("StallB")?,
        }),
        other => return Err(format!("unknown brimstone sanctum piece {other}")),
    };
    Ok(if f.get_bool("Desolate") {
        Arc::new(Desolate(piece))
    } else {
        piece
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::{Nbt, Recorder};
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;

    fn sanctum(seed: i64) -> Start {
        let mut site = FlatSite::new([3, 4], seed, 60);
        locate(&mut site).expect("flat floor at 60 suits a sanctum")
    }

    #[test]
    fn builds_a_whole_sanctum() {
        let start = sanctum(9);
        let rec = testing::build_all(&start);
        testing::assert_declared(&BRIMSTONE_SANCTUM, &rec);
        testing::assert_round_trip(&BRIMSTONE_SANCTUM, &start);
        assert_eq!(start.pieces.len(), 7);
        let altar = rec
            .block_entities
            .values()
            .filter(|n| n.get("LootTable") == Some(&Nbt::str(pieces::ALTAR_LOOT)))
            .count();
        assert_eq!(altar, 1);
        let exiles = rec
            .entities
            .iter()
            .filter(|e| e.get("id") == Some(&Nbt::str("dndclasses:tiefling_exile")))
            .count();
        assert!((4..=6).contains(&exiles));
        assert!(rec.names().contains("minecraft:respawn_anchor"));
    }

    #[test]
    fn same_sanctum_in_every_chunk() {
        let start = sanctum(2);
        let whole = testing::build_all(&start);
        let area = whole.area;
        let mut merged = std::collections::HashMap::new();
        let mut entities = 0;
        for cx in area.min[0].div_euclid(16)..=area.max[0].div_euclid(16) {
            for cz in area.min[2].div_euclid(16)..=area.max[2].div_euclid(16) {
                let chunk = BBox::new(
                    [cx * 16, area.min[1], cz * 16],
                    [cx * 16 + 15, area.max[1], cz * 16 + 15],
                );
                let mut rec = Recorder::new(chunk, start.pos[1]);
                for p in &start.pieces {
                    p.build(&mut rec);
                }
                entities += rec.entities.len();
                merged.extend(rec.blocks);
            }
        }
        assert_eq!(merged, whole.blocks);
        assert_eq!(entities, whole.entities.len());
    }

    #[test]
    fn no_floor_no_sanctum() {
        // Ground below the lowest allowed floor.
        let mut site = FlatSite::new([0, 0], 1, 20);
        assert!(locate(&mut site).is_none());
    }
}
