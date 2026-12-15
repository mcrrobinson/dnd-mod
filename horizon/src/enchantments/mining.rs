//! Tree Feller and Grid Miner (Java `TreeFeller`, `GridMiner`): breaking a block also breaks the
//! connected blocks, each as the player mined it (Fortune, durability, protection, creative).

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};

use mod_api::{EquipmentSlot, Identifier, PlayerDestroyedBlockEvent, PlayerRef, ServerHost};

use super::{GRID_MINER, TREE_FELLER};
use crate::items::stack;

pub const TREE_MAX_STEPS: u32 = 10;
pub const TREE_MAX_LOGS: usize = 64;
pub const GRID_MAX_STEPS_LEVEL_1: u32 = 2;
pub const GRID_MAX_BLOCKS_LEVEL_1: usize = 16;
pub const GRID_MAX_STEPS_LEVEL_2: u32 = 4;
pub const GRID_MAX_BLOCKS_LEVEL_2: usize = 48;

/// Faces only.
pub const FACES: [[i32; 3]; 6] = [
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [1, 0, 0],
    [-1, 0, 0],
];
/// Six faces plus the twelve edge diagonals.
pub const FACES_AND_EDGES: [[i32; 3]; 18] = [
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [1, 0, 0],
    [-1, 0, 0],
    [1, 1, 0],
    [1, -1, 0],
    [-1, 1, 0],
    [-1, -1, 0],
    [0, 1, 1],
    [0, -1, 1],
    [0, 1, -1],
    [0, -1, -1],
    [1, 0, 1],
    [-1, 0, 1],
    [1, 0, -1],
    [-1, 0, -1],
];

const LOGS: &[&str] = &[
    "minecraft:oak_log",
    "minecraft:spruce_log",
    "minecraft:birch_log",
    "minecraft:jungle_log",
    "minecraft:acacia_log",
    "minecraft:dark_oak_log",
    "minecraft:mangrove_log",
    "minecraft:cherry_log",
    "minecraft:crimson_stem",
    "minecraft:warped_stem",
];

thread_local! {
    /// Set while the extra blocks are breaking, so they don't chain (Java `breakingExtra`).
    static BREAKING_EXTRA: Cell<bool> = const { Cell::new(false) };
}

/// Breadth-first search from `origin` (already broken, not included) through `neighbours` for
/// blocks matching `filter`, nearest first, up to `max_steps` steps and `max_blocks` blocks
/// (Java `GridMiner.findConnected`).
pub fn find_connected(
    origin: [i32; 3],
    neighbours: &[[i32; 3]],
    max_steps: u32,
    max_blocks: usize,
    mut filter: impl FnMut([i32; 3]) -> bool,
) -> Vec<[i32; 3]> {
    let mut found = Vec::new();
    let mut steps = HashMap::new();
    let mut queue = VecDeque::new();
    steps.insert(origin, 0u32);
    queue.push_back(origin);
    while let Some(pos) = queue.pop_front() {
        if found.len() >= max_blocks {
            break;
        }
        let step = steps[&pos];
        if step >= max_steps {
            continue;
        }
        for offset in neighbours {
            let next = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
            if steps.contains_key(&next) {
                continue;
            }
            steps.insert(next, step + 1);
            if !filter(next) {
                continue;
            }
            found.push(next);
            queue.push_back(next);
            if found.len() >= max_blocks {
                break;
            }
        }
    }
    found
}

fn in_item_tag(host: &dyn ServerHost, stack: &mod_api::ItemStack, tag: &str) -> bool {
    let tags = host.tags();
    Identifier::parse(tag)
        .ok()
        .and_then(|id| tags.key(&id))
        .and_then(|key| tags.is_in_tag(stack.item(), key))
        .unwrap_or(false)
}

pub fn player_destroyed_block(host: &mut dyn ServerHost, event: &PlayerDestroyedBlockEvent) {
    if BREAKING_EXTRA.with(Cell::get) {
        return;
    }
    let Some(player) = host.players().acting_player() else {
        return;
    };
    let Some(tool) = host
        .living(player.entity())
        .and_then(|l| l.equipment(host, EquipmentSlot::MainHand))
    else {
        return;
    };
    let Some(level) = player.entity().level(host) else {
        return;
    };

    let block_id =
        |host: &dyn ServerHost, pos: [i32; 3]| level.block(host, pos).map(|b| b.id(host));
    let broken = host
        .block_state_string(event.state)
        .map(|s| s.split('[').next().unwrap_or_default().to_owned());

    // Tree Feller: an axe, breaking a log.
    if broken.as_deref().is_some_and(|b| LOGS.contains(&b))
        && in_item_tag(host, &tool, "minecraft:axes")
        && stack::enchantment_level(&tool, TREE_FELLER) > 0
    {
        let found = find_connected(event.pos, &FACES, TREE_MAX_STEPS, TREE_MAX_LOGS, |pos| {
            block_id(host, pos).is_some_and(|b| LOGS.contains(&b.as_str()))
        });
        break_as_player(host, player, &found, TREE_FELLER);
        return;
    }

    // Grid Miner: a pickaxe or shovel, mining what the tool is right for.
    let mineable = if in_item_tag(host, &tool, "minecraft:pickaxes") {
        "minecraft:mineable/pickaxe"
    } else if in_item_tag(host, &tool, "minecraft:shovels") {
        "minecraft:mineable/shovel"
    } else {
        return;
    };
    let grid = stack::enchantment_level(&tool, GRID_MINER);
    if grid == 0 {
        return;
    }
    let (steps, max) = if grid >= 2 {
        (GRID_MAX_STEPS_LEVEL_2, GRID_MAX_BLOCKS_LEVEL_2)
    } else {
        (GRID_MAX_STEPS_LEVEL_1, GRID_MAX_BLOCKS_LEVEL_1)
    };
    let found = find_connected(event.pos, &FACES_AND_EDGES, steps, max, |pos| {
        // Java `ItemStack.isSuitableFor`: the tool's block tag and tier; air never matches.
        let Some(block) = level.block(host, pos) else {
            return false;
        };
        let Some(state) = level.block_state(host, pos) else {
            return false;
        };
        host.block_in_tag(block, mineable) == Some(true)
            && player.has_correct_tool_for_drops(host, state) == Some(true)
    });
    break_as_player(host, player, &found, GRID_MINER);
}

/// Breaks each block as the player; stops once the tool breaks or loses the enchantment.
fn break_as_player(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    positions: &[[i32; 3]],
    enchantment: &str,
) {
    BREAKING_EXTRA.with(|b| b.set(true));
    for pos in positions {
        let held = host
            .living(player.entity())
            .and_then(|l| l.equipment(host, EquipmentSlot::MainHand));
        if held.is_none_or(|s| stack::enchantment_level(&s, enchantment) == 0) {
            break;
        }
        player.destroy_block(host, *pos, false);
    }
    BREAKING_EXTRA.with(|b| b.set(false));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nearest_first_within_steps_and_cap() {
        // A straight column of matching blocks above the origin.
        let column = |p: [i32; 3]| p[0] == 0 && p[2] == 0 && p[1] > 0;
        let found = find_connected([0, 0, 0], &FACES, 10, 64, column);
        assert_eq!(found.len(), 10);
        assert_eq!(found[0], [0, 1, 0]);
        assert_eq!(found[9], [0, 10, 0]);
        let capped = find_connected([0, 0, 0], &FACES, 10, 3, column);
        assert_eq!(capped, vec![[0, 1, 0], [0, 2, 0], [0, 3, 0]]);
    }

    #[test]
    fn grid_level_one_fills_a_wall_up_to_sixteen() {
        let wall = |p: [i32; 3]| p[2] == 0;
        let found = find_connected(
            [0, 0, 0],
            &FACES_AND_EDGES,
            GRID_MAX_STEPS_LEVEL_1,
            GRID_MAX_BLOCKS_LEVEL_1,
            wall,
        );
        assert_eq!(found.len(), 16);
        assert!(found.iter().all(|p| p[0].abs() <= 2 && p[1].abs() <= 2));
    }
}
