//! Elven enclaves (Java `world/gen/enclave`, docs/structures/elven-enclave.md): treetop halls round a giant
//! Heart Tree in the birch and flower forests, joined by rope bridges, with a Moonwell, an archery glade and
//! flower gardens on the forest floor. Laid out afresh for every enclave by [`planner`].

pub mod base;
pub mod bridge;
pub mod ground;
pub mod grounds;
pub mod heart;
pub mod planner;
pub mod talan;

use super::canvas::Canvas;
use super::desolation::{self, Level, NoEntities};
use super::site::{Columns, Site};
use super::{Piece, PieceData, Start, StructureDef, spread};
use std::sync::Arc;

pub const ELVEN_ENCLAVE: StructureDef = StructureDef {
    name: "elven_enclave",
    blocks: BLOCKS,
    locate,
    load,
};

/// Chunks between an enclave and a goblin camp's start (camps check the same the other way round).
pub const CAMP_CLEARANCE: i32 = 8;

const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:dirt",
    "minecraft:rooted_dirt",
    "minecraft:grass_block",
    "minecraft:moss_block",
    "minecraft:moss_carpet",
    "minecraft:coarse_dirt",
    "minecraft:water",
    "minecraft:glass",
    "minecraft:sea_lantern",
    "minecraft:calcite",
    "minecraft:amethyst_cluster",
    "minecraft:birch_fence",
    "minecraft:white_banner",
    "minecraft:birch_wood",
    "minecraft:stripped_birch_wood",
    "minecraft:birch_planks",
    "minecraft:birch_leaves",
    "minecraft:flowering_azalea_leaves",
    "minecraft:ladder",
    "minecraft:vine",
    "minecraft:lantern",
    "minecraft:iron_chain",
    "minecraft:cave_vines",
    "minecraft:cave_vines_plant",
    "minecraft:bookshelf",
    "minecraft:enchanting_table",
    "minecraft:lectern",
    "minecraft:loom",
    "minecraft:chest",
    "minecraft:barrel",
    "minecraft:potted_flowering_azalea_bush",
    "minecraft:potted_lily_of_the_valley",
    "minecraft:potted_fern",
    "minecraft:potted_blue_orchid",
    "minecraft:cartography_table",
    "minecraft:brewing_stand",
    "minecraft:hay_block",
    "minecraft:target",
    "minecraft:fletching_table",
    "minecraft:sweet_berry_bush",
    "minecraft:beehive",
    "minecraft:lily_of_the_valley",
    "minecraft:oxeye_daisy",
    "minecraft:azure_bluet",
    "minecraft:cornflower",
    "minecraft:allium",
    "minecraft:white_tulip",
    "minecraft:pink_tulip",
    "minecraft:blue_orchid",
    "minecraft:dandelion",
    "dndclasses:heartwood_wood",
    "dndclasses:stripped_heartwood_log",
    "dndclasses:heartwood_planks",
    "dndclasses:heartwood_stairs",
    "dndclasses:heartwood_fence",
    "dndclasses:polished_moonstone",
    "dndclasses:moonstone_bricks",
    "dndclasses:living_wood",
    "dndclasses:silverleaf",
    "dndclasses:glimmercap",
    "dndclasses:moonpetal",
    "dndclasses:starglass_pane",
    "dndclasses:sylvan_glyph_stone",
    "dndclasses:woven_rope_plank",
    "dndclasses:hanging_rope_plank",
    "dndclasses:wanted_poster",
    "dndclasses:green_bedroll",
];

/// The site check (Java `ElvenEnclaveStructure.getStructurePosition`).
fn locate(site: &mut dyn Site) -> Option<Start> {
    let [cx, cz] = site.chunk();
    if spread::GOBLIN_CAMPS.near(site.seed(), cx, cz, CAMP_CLEARANCE) {
        return None;
    }
    let [x, z] = site.center();
    let desolate = site.flag("desolate");
    let mut columns = Columns::new(site);
    if !planner::is_good_site(&mut columns, x, z) {
        return None;
    }
    let y = columns.ground(x, z);
    let mut start = planner::plan(&mut columns, x, y, z);
    if desolate {
        let chunk = site.chunk();
        start.pieces = start
            .pieces
            .into_iter()
            .map(|p| Arc::new(Desolate(p, Some(chunk))) as Arc<dyn Piece>)
            .collect();
    }
    Some(start)
}

/// A piece of a desolate enclave: built the same, with no one in it, knowing its start's chunk (for the level it
/// withers to: bridges fall by it).
#[derive(Debug)]
pub struct Desolate(pub Arc<dyn Piece>, pub Option<[i32; 2]>);

impl Piece for Desolate {
    fn kind(&self) -> &'static str {
        // A desolate piece saves its inner kind, with a `Desolate` flag beside it.
        self.0.kind()
    }
    fn bbox(&self) -> super::canvas::BBox {
        self.0.bbox()
    }
    fn build(&self, c: &mut dyn Canvas) {
        match self.1 {
            Some([cx, cz]) => desolation::placing(Level::of_start(cx, cz), || {
                self.0.build(&mut NoEntities(c));
            }),
            None => self.0.build(&mut NoEntities(c)),
        }
    }
    fn save(&self, out: &mut PieceData) {
        self.0.save(out);
        out.int("Desolate", 1);
        if let Some(start) = self.1 {
            out.ints("Start", &start);
        }
    }
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    let piece: Arc<dyn Piece> = match kind {
        grounds::Grounds::KIND => Arc::new(grounds::Grounds {
            bbox: super::canvas::BBox::new(f.get_pos("Min")?, f.get_pos("Max")?),
        }),
        heart::HeartTree::KIND => Arc::new(heart::HeartTree {
            origin: f.get_pos("O")?,
            seed: f.get_long("Seed")?,
        }),
        heart::SpeakersHall::KIND => Arc::new(heart::SpeakersHall {
            origin: f.get_pos("O")?,
            seed: f.get_long("Seed")?,
        }),
        talan::Talan::KIND => Arc::new(talan::Talan {
            origin: f.get_pos("O")?,
            platform: f.get_int("Platform")?,
            seed: f.get_long("Seed")?,
        }),
        bridge::Bridge::KIND => Arc::new(bridge::Bridge {
            cells: bridge::split(f.get_str("Cells")?)?,
            landings: bridge::split(f.get_str("Landings")?)?,
            deck: f.get_int("Deck")?,
            seed: f.get_long("Seed")?,
        }),
        ground::Moonwell::KIND => Arc::new(ground::Moonwell {
            origin: f.get_pos("O")?,
            seed: f.get_long("Seed")?,
        }),
        ground::ArcheryGlade::KIND => Arc::new(ground::ArcheryGlade {
            origin: f.get_pos("O")?,
            seed: f.get_long("Seed")?,
        }),
        ground::Garden::KIND => Arc::new(ground::Garden {
            origin: f.get_pos("O")?,
            seed: f.get_long("Seed")?,
        }),
        other => return Err(format!("unknown elven enclave piece {other}")),
    };
    Ok(if f.get_bool("Desolate") {
        let start = f
            .get_ints("Start")
            .ok()
            .and_then(|s| <[i32; 2]>::try_from(s).ok());
        Arc::new(Desolate(piece, start))
    } else {
        piece
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::{BBox, Nbt, Recorder};
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;

    fn enclave(seed: i64) -> Start {
        let mut site = FlatSite::new([0, 0], seed, 70);
        for cx in 0..60 {
            site.chunk = [cx, -5];
            if let Some(start) = locate(&mut site) {
                return start;
            }
        }
        panic!("no enclave site found");
    }

    #[test]
    fn builds_a_whole_enclave() {
        let start = enclave(5);
        let rec = testing::build_all(&start);
        testing::assert_declared(&ELVEN_ENCLAVE, &rec);
        testing::assert_round_trip(&ELVEN_ENCLAVE, &start);
        let [x, y, z] = start.pos;
        // The trunk's middle, the hall's chest and talans with bridges.
        assert_eq!(
            rec.blocks.get(&[x, y + 5, z]).map(|b| b.name),
            Some("dndclasses:stripped_heartwood_log")
        );
        let heart_chests = rec
            .block_entities
            .values()
            .filter(|n| n.get("LootTable") == Some(&Nbt::str(base::HEART_LOOT)))
            .count();
        assert_eq!(heart_chests, 1);
        assert!(
            start
                .pieces
                .iter()
                .filter(|p| p.kind() == talan::Talan::KIND)
                .count()
                >= 3
        );
        assert!(
            start
                .pieces
                .iter()
                .any(|p| p.kind() == bridge::Bridge::KIND)
        );
        assert!(
            rec.entities
                .iter()
                .any(|e| e.get("id") == Some(&Nbt::str("dndclasses:elf_speaker")))
        );
        assert!(rec.names().contains("dndclasses:sylvan_glyph_stone"));
    }

    #[test]
    fn same_enclave_in_every_chunk() {
        let start = enclave(11);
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
    fn desolate_enclave_has_no_elves() {
        let start = enclave(5);
        let desolate = Start {
            pos: start.pos,
            pieces: start
                .pieces
                .into_iter()
                .map(|p| Arc::new(Desolate(p, Some([0, -5]))) as Arc<dyn Piece>)
                .collect(),
        };
        testing::assert_round_trip(&ELVEN_ENCLAVE, &desolate);
        let rec = testing::build_all(&desolate);
        assert!(rec.entities.is_empty());
    }
}
