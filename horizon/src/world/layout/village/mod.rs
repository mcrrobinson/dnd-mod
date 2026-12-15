//! Hobbit villages (Java `world/gen/village`): a green in the middle with hobbit holes, gardens, an orchard,
//! market stalls, a pond and the Green Dragon inn scattered round it, joined by winding lanes. Laid out afresh
//! for every village by [`planner`]. A desolate village (`"desolate": true` in its structure JSON) is built the
//! same with no one living in it.

pub mod food;
pub mod garden;
pub mod green;
pub mod grounds;
pub mod hobbit;
pub mod inn;
pub mod market;
pub mod orchard;
pub mod path;
pub mod planner;
pub mod pond;
pub mod smial;

use super::site::{Columns, Site};
use super::{Piece, PieceData, Start, StructureDef};
use hobbit::Kind;
use std::sync::Arc;

pub const HOBBIT_VILLAGE: StructureDef = StructureDef {
    name: "hobbit_village",
    blocks: BLOCKS,
    locate,
    load,
};

/// The site check (Java `HobbitVillageStructure.getStructurePosition`).
fn locate(site: &mut dyn Site) -> Option<Start> {
    let [x, z] = site.center();
    let desolate = site.flag("desolate");
    let mut cols = Columns::new(site);
    if !planner::is_good_site(&mut cols, x, z) {
        return None;
    }
    let y = cols.ground(x, z);
    let pieces = planner::plan(&mut cols, x, y, z, desolate);
    Some(Start {
        pos: [x, y, z],
        pieces,
    })
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    match kind {
        "hobbit_path" => Ok(Arc::new(path::PathPiece::load(f)?)),
        "hobbit_village_grounds" => Ok(Arc::new(grounds::GroundsPiece::load(f)?)),
        other => match Kind::ALL.into_iter().find(|k| k.id() == other) {
            Some(k) => Ok(Arc::new(hobbit::load(k, f)?)),
            None => Err(format!("unknown hobbit village piece {other}")),
        },
    }
}

const BLOCKS: &[&str] = &[
    "dndclasses:ale_cask",
    "dndclasses:bounty_board",
    "dndclasses:hanging_herbs",
    "dndclasses:hearth_stone",
    "dndclasses:larder_shelf",
    "dndclasses:mossy_thatch",
    "dndclasses:mossy_thatch_slab",
    "dndclasses:mossy_thatch_stairs",
    "dndclasses:oak_tavern_bench",
    "dndclasses:onion_string",
    "dndclasses:pipeweed_bundle",
    "dndclasses:round_door_frame_stone",
    "dndclasses:round_door_frame_stone_stairs",
    "dndclasses:round_door_keystone",
    "dndclasses:smial_turf_wall",
    "dndclasses:spruce_tavern_table",
    "dndclasses:thatch",
    "dndclasses:thatch_slab",
    "dndclasses:thatch_stairs",
    "dndclasses:timbered_wattle_and_daub",
    "dndclasses:wanted_poster",
    "dndclasses:wattle_and_daub",
    "minecraft:air",
    "minecraft:allium",
    "minecraft:andesite",
    "minecraft:azalea_leaves",
    "minecraft:azure_bluet",
    "minecraft:barrel",
    "minecraft:beehive",
    "minecraft:beetroots",
    "minecraft:birch_door",
    "minecraft:birch_fence",
    "minecraft:birch_fence_gate",
    "minecraft:birch_planks",
    "minecraft:blue_wool",
    "minecraft:bookshelf",
    "minecraft:brick_stairs",
    "minecraft:bricks",
    "minecraft:brown_carpet",
    "minecraft:cake",
    "minecraft:campfire",
    "minecraft:candle",
    "minecraft:candle_cake",
    "minecraft:carrots",
    "minecraft:carved_pumpkin",
    "minecraft:chest",
    "minecraft:chiseled_stone_bricks",
    "minecraft:clay",
    "minecraft:coarse_dirt",
    "minecraft:cobblestone",
    "minecraft:composter",
    "minecraft:cornflower",
    "minecraft:crimson_door",
    "minecraft:crimson_planks",
    "minecraft:dandelion",
    "minecraft:dark_oak_log",
    "minecraft:dirt",
    "minecraft:dirt_path",
    "minecraft:farmland",
    "minecraft:fern",
    "minecraft:flowering_azalea_leaves",
    "minecraft:furnace",
    "minecraft:glass_pane",
    "minecraft:grass_block",
    "minecraft:gravel",
    "minecraft:green_bed",
    "minecraft:green_carpet",
    "minecraft:green_wool",
    "minecraft:hay_block",
    "minecraft:ladder",
    "minecraft:lantern",
    "minecraft:light_blue_wool",
    "minecraft:lilac",
    "minecraft:lily_of_the_valley",
    "minecraft:lily_pad",
    "minecraft:lime_bed",
    "minecraft:lime_carpet",
    "minecraft:mangrove_door",
    "minecraft:mangrove_planks",
    "minecraft:melon",
    "minecraft:moss_block",
    "minecraft:mossy_cobblestone",
    "minecraft:mossy_cobblestone_wall",
    "minecraft:mud_bricks",
    "minecraft:oak_door",
    "minecraft:oak_fence",
    "minecraft:oak_fence_gate",
    "minecraft:oak_leaves",
    "minecraft:oak_log",
    "minecraft:oak_planks",
    "minecraft:oak_sign",
    "minecraft:oak_stairs",
    "minecraft:orange_bed",
    "minecraft:orange_candle",
    "minecraft:orange_carpet",
    "minecraft:orange_tulip",
    "minecraft:orange_wool",
    "minecraft:oxeye_daisy",
    "minecraft:packed_mud",
    "minecraft:peony",
    "minecraft:pink_tulip",
    "minecraft:polished_blackstone_button",
    "minecraft:poppy",
    "minecraft:potatoes",
    "minecraft:potted_azalea_bush",
    "minecraft:potted_cornflower",
    "minecraft:potted_dandelion",
    "minecraft:potted_fern",
    "minecraft:potted_flowering_azalea_bush",
    "minecraft:potted_lily_of_the_valley",
    "minecraft:potted_poppy",
    "minecraft:potted_red_tulip",
    "minecraft:pumpkin",
    "minecraft:red_bed",
    "minecraft:red_candle_cake",
    "minecraft:red_carpet",
    "minecraft:red_tulip",
    "minecraft:red_wool",
    "minecraft:rooted_dirt",
    "minecraft:rose_bush",
    "minecraft:sand",
    "minecraft:short_grass",
    "minecraft:smoker",
    "minecraft:spruce_fence",
    "minecraft:spruce_fence_gate",
    "minecraft:spruce_log",
    "minecraft:spruce_planks",
    "minecraft:spruce_slab",
    "minecraft:spruce_stairs",
    "minecraft:spruce_trapdoor",
    "minecraft:stone",
    "minecraft:stripped_spruce_log",
    "minecraft:sugar_cane",
    "minecraft:sunflower",
    "minecraft:sweet_berry_bush",
    "minecraft:warped_door",
    "minecraft:warped_planks",
    "minecraft:water",
    "minecraft:water_cauldron",
    "minecraft:wheat",
    "minecraft:white_candle",
    "minecraft:white_tulip",
    "minecraft:white_wool",
    "minecraft:yellow_bed",
    "minecraft:yellow_candle",
    "minecraft:yellow_candle_cake",
    "minecraft:yellow_carpet",
    "minecraft:yellow_wall_banner",
    "minecraft:yellow_wool",
];

#[cfg(test)]
mod tests;
