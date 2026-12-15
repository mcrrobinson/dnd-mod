//! Dungeons (Java `world/gen/dungeon`, `DungeonStructure` and `DungeonStructures`): 9-13 rooms on a planned route
//! below the surface, reached by a stair from an entrance on the surface. One structure type serves every theme;
//! each theme is its own structure JSON (`crypt.json`, `goblin_warren.json`, `dwarven_ruin.json`) whose
//! `"theme"` key picks the blocks, with its own structure set, all in the `#dndclasses:dungeons` tag.

pub mod campaign;
pub mod dressing;
pub mod entrance;
pub mod piece;
pub mod planner;
pub mod rooms;
pub mod theme;

use std::sync::Arc;

use super::site::{Site, near_generating};
use super::spread::RandomSpread;
use super::{Piece, PieceData, Start, StructureDef};
use piece::DungeonPiece;
use theme::Theme;

pub const DUNGEON: StructureDef = StructureDef {
    name: "dungeon",
    blocks: BLOCKS,
    locate,
    load,
};

/// Keeps this many chunks clear of these structures (only ones that really generate there, unlike a structure
/// set's exclusion zone).
const CLEARANCE: i32 = 8;
/// Dungeons keep this many chunks clear of another theme's dungeon (see [`other_dungeons`]).
const DUNGEON_CLEARANCE: i32 = 10;

type Locate = fn(&mut dyn Site) -> Option<Start>;

fn keep_clear_of() -> [(&'static RandomSpread, Locate); 3] {
    [
        (
            &super::spread::HOBBIT_VILLAGES,
            super::village::HOBBIT_VILLAGE.locate,
        ),
        (
            &super::burrow::DWARVEN_FORTRESSES,
            super::fortress::DWARVEN_FORTRESS.locate,
        ),
        (
            &super::burrow::BEHOLDER_LAIRS,
            super::beholder::BEHOLDER_LAIR.locate,
        ),
    ]
}

/// The other themes' dungeon sets this theme keeps clear of. Only one side of each pair checks (the later theme
/// checks the earlier ones), since a check runs the other dungeon's own site checks.
fn other_dungeons(theme: Theme) -> &'static [(&'static RandomSpread, Locate)] {
    match theme {
        Theme::GoblinWarren => &[(&super::burrow::CRYPTS, locate_crypt)],
        Theme::DwarvenRuin => &[
            (&super::burrow::CRYPTS, locate_crypt),
            (&super::burrow::GOBLIN_WARRENS, locate_goblin_warren),
        ],
        Theme::Crypt => &[],
    }
}

fn locate_crypt(site: &mut dyn Site) -> Option<Start> {
    locate_theme(site, Theme::Crypt)
}

fn locate_goblin_warren(site: &mut dyn Site) -> Option<Start> {
    locate_theme(site, Theme::GoblinWarren)
}

fn locate(site: &mut dyn Site) -> Option<Start> {
    let theme = Theme::by_id(site.text("theme").as_deref().unwrap_or("crypt"));
    locate_theme(site, theme)
}

fn locate_theme(site: &mut dyn Site, theme: Theme) -> Option<Start> {
    // TODO(horizon-api): the Java let a /place command skip the dry-land and clearance checks (it spotted the
    // command by its biome predicate passing the void); a GenerationContext can't tell /place from world
    // generation, so placed dungeons need the same dry ground as natural ones.
    let placed = false;
    let plan_site = planner::find_site(site, theme, placed)?;
    let layout = planner::plan(&mut planner::SiteDraws(site), &plan_site, theme)?;
    if !placed {
        for (set, other) in keep_clear_of() {
            if near_generating(site, set, CLEARANCE, other).is_some() {
                return None;
            }
        }
        for &(set, other) in other_dungeons(theme) {
            if near_generating(site, set, DUNGEON_CLEARANCE, other).is_some() {
                return None;
            }
        }
    }
    Some(Start {
        pos: plan_site.entrance(),
        pieces: layout
            .pieces
            .into_iter()
            .map(|p| Arc::new(p) as Arc<dyn Piece>)
            .collect(),
    })
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    Ok(Arc::new(DungeonPiece::load(kind, f)?))
}

/// Every block a dungeon piece places, in any theme.
pub const BLOCKS: &[&str] = &[
    "dndclasses:adventurers_signpost",
    "dndclasses:arcane_seal",
    "dndclasses:blood_seal",
    "dndclasses:burial_niche_wall",
    "dndclasses:collapsed_passage",
    "dndclasses:collapsed_rubble",
    "dndclasses:cracked_runic_deepslate_brick_slab",
    "dndclasses:cracked_runic_deepslate_brick_stairs",
    "dndclasses:cracked_runic_deepslate_bricks",
    "dndclasses:crude_glyph_daub",
    "dndclasses:crumbling_floor",
    "dndclasses:dart_launcher",
    "dndclasses:dungeon_ward",
    "dndclasses:flame_vent",
    "dndclasses:funerary_relief",
    "dndclasses:goblin_junk_pile",
    "dndclasses:grave_candle_cluster",
    "dndclasses:grave_moss",
    "dndclasses:grave_moss_carpet",
    "dndclasses:greater_arcane_seal",
    "dndclasses:heavy_boulder",
    "dndclasses:hoard_coffer",
    "dndclasses:holy_ward",
    "dndclasses:lesser_arcane_seal",
    "dndclasses:lich_sigil_floor",
    "dndclasses:mossy_runic_deepslate_bricks",
    "dndclasses:ossuary_bricks",
    "dndclasses:ossuary_gate",
    "dndclasses:patchwork_hide",
    "dndclasses:patchwork_hide_carpet",
    "dndclasses:phylactery_pedestal",
    "dndclasses:rune_block",
    "dndclasses:runic_deepslate_bricks",
    "dndclasses:sarcophagus",
    "dndclasses:scrap_lashed_planks",
    "dndclasses:scrap_lashed_slab",
    "dndclasses:tarnished_gilding",
    "dndclasses:trap_trigger",
    "dndclasses:war_order_board",
    "minecraft:air",
    "minecraft:andesite",
    "minecraft:barrel",
    "minecraft:black_terracotta",
    "minecraft:black_wool",
    "minecraft:bone_block",
    "minecraft:brown_wool",
    "minecraft:campfire",
    "minecraft:candle",
    "minecraft:carved_pumpkin",
    "minecraft:chest",
    "minecraft:chipped_anvil",
    "minecraft:chiseled_deepslate",
    "minecraft:chiseled_stone_bricks",
    "minecraft:coarse_dirt",
    "minecraft:cobbled_deepslate",
    "minecraft:cobbled_deepslate_slab",
    "minecraft:cobblestone",
    "minecraft:cobblestone_stairs",
    "minecraft:cobweb",
    "minecraft:composter",
    "minecraft:cracked_deepslate_bricks",
    "minecraft:cracked_deepslate_tiles",
    "minecraft:cracked_polished_blackstone_bricks",
    "minecraft:cracked_stone_bricks",
    "minecraft:damaged_anvil",
    "minecraft:deepslate_tiles",
    "minecraft:dirt",
    "minecraft:gilded_blackstone",
    "minecraft:grass_block",
    "minecraft:gravel",
    "minecraft:hay_block",
    "minecraft:iron_bars",
    "minecraft:iron_chain",
    "minecraft:iron_door",
    "minecraft:ladder",
    "minecraft:lantern",
    "minecraft:lectern",
    "minecraft:light_blue_terracotta",
    "minecraft:lime_terracotta",
    "minecraft:mossy_cobblestone",
    "minecraft:mossy_stone_brick_wall",
    "minecraft:mossy_stone_bricks",
    "minecraft:mud",
    "minecraft:oak_log",
    "minecraft:orange_terracotta",
    "minecraft:packed_mud",
    "minecraft:pointed_dripstone",
    "minecraft:polished_andesite",
    "minecraft:polished_blackstone_brick_slab",
    "minecraft:polished_blackstone_brick_wall",
    "minecraft:polished_blackstone_bricks",
    "minecraft:polished_blackstone_slab",
    "minecraft:polished_deepslate",
    "minecraft:polished_deepslate_slab",
    "minecraft:polished_deepslate_stairs",
    "minecraft:polished_deepslate_wall",
    "minecraft:red_carpet",
    "minecraft:red_terracotta",
    "minecraft:rooted_dirt",
    "minecraft:skeleton_skull",
    "minecraft:soul_lantern",
    "minecraft:soul_soil",
    "minecraft:spruce_fence",
    "minecraft:spruce_log",
    "minecraft:stone",
    "minecraft:stone_brick_stairs",
    "minecraft:stone_bricks",
    "minecraft:stripped_spruce_log",
    "minecraft:torch",
    "minecraft:tuff",
    "minecraft:white_terracotta",
    "minecraft:yellow_terracotta",
    "minecraft:zombie_head",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing::{assert_declared, assert_round_trip, build_all};

    #[test]
    fn every_theme_builds_with_declared_blocks_and_reloads() {
        for theme in Theme::ALL {
            let mut built = 0;
            for seed in 0..12 {
                let mut site = FlatSite::new([40 + seed as i32 * 3, -20], seed, 70);
                let Some(start) = locate_theme(&mut site, theme) else {
                    continue;
                };
                built += 1;
                let rec = build_all(&start);
                assert_declared(&DUNGEON, &rec);
                assert_round_trip(&DUNGEON, &start);
            }
            assert!(built > 0, "no {theme:?} dungeon located");
        }
    }
}
