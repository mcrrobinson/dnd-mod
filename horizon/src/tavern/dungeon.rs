//! Dungeon clearance notices (Java `DungeonBounties`): binding a notice to the nearest uncleared
//! dungeon of its theme, and completing it when that dungeon is cleared.
//!
//! [`nearest`] and [`is_registered`] read the dungeon registry (`crate::dungeon`).

use mod_api::{ItemStack, LevelRef, ServerHost, Text};

use super::bounty::{Bounty, DungeonTheme};
use super::{item_data, long, notice, put_long, set_item_data};
use crate::core::nbt;
use crate::quest::host as qh;
use crate::quest::util::{Color, PlayerId, TextExt, lit, log_info, tr};

pub const SEARCH_RADIUS: i32 = 2000;

const START_KEY: &str = "StartKey";
const DIMENSION: &str = "Dimension";
const NAME: &str = "DungeonName";
const TIER: &str = "DungeonTier";

const TIER_NUMERALS: [&str; 4] = ["I", "II", "III", "IV"];

/// What the dungeon registry tells about one dungeon (Java `DungeonState`).
#[derive(Clone, Debug)]
pub struct DungeonInfo {
    pub start_key: i64,
    pub name: Text,
    pub tier: i32,
    pub entrance: [i32; 3],
}

/// The nearest uncleared dungeon of `theme` within `radius` blocks: a recorded one, or the nearest
/// structure of that theme not yet visited (Java `DungeonRegistry.nearest` with `locateStructure`).
pub fn nearest(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], theme: DungeonTheme, radius: i32) -> Option<DungeonInfo> {
    let dim = level.dimension().id(host).unwrap_or_default();
    let t = crate::dungeon::Theme::by_id(theme.id());
    let known = crate::dungeon::nearest(&dim, pos, Some(t), true, f64::from(radius));
    let info = |s: &crate::dungeon::DungeonState| DungeonInfo { start_key: s.start_key, name: s.name(), tier: s.tier(), entrance: s.entrance };
    let best = known.as_ref().map(info);
    let dist = |e: [i32; 3]| f64::from(e[0] - pos[0]).powi(2) + f64::from(e[2] - pos[2]).powi(2);
    let structure = format!("dndclasses:{}", theme.id());
    let search = mod_api::StructureSearch::new(pos, (radius >> 4).max(1));
    let located = level.find_nearest_structure(host, &structure, search).and_then(|r| {
        let key = super::notice::chunk_long(r.position);
        let known = crate::dungeon::get(&dim, key);
        if known.as_ref().is_some_and(|s| s.is_cleared()) {
            return None;
        }
        // An unvisited dungeon: the start chunk's middle, at the tier its distance from spawn gives.
        // TODO(horizon-api): no structure start access, so its rolled tier and entrance aren't known
        // until a ward reports in; the distance tier (without the planner's 25% nudge) stands in.
        Some(known.as_ref().map(info).unwrap_or_else(|| {
            let entrance = [r.position[0] + 8, pos[1], r.position[2] + 8];
            DungeonInfo {
                start_key: key,
                name: crate::dungeon::state::dungeon_name(key, t),
                tier: crate::dungeon::state::estimated_tier(t, entrance[0], entrance[2]),
                entrance,
            }
        }))
    });
    match (best, located) {
        (Some(b), Some(l)) => Some(if dist(l.entrance) < dist(b.entrance) && dist(l.entrance) <= f64::from(radius).powi(2) { l } else { b }),
        (b, l) => b.or(l.filter(|l| dist(l.entrance) <= f64::from(radius).powi(2))),
    }
}

/// Whether any structure of `theme` is registered (Java `DungeonRegistry.isRegistered`).
pub fn is_registered(host: &mut dyn ServerHost, theme: DungeonTheme) -> bool {
    crate::quest::host::in_tag(host, "minecraft:worldgen/structure", &format!("dndclasses:{}", theme.id()), "dndclasses:dungeons")
}

/// A map to the dungeon (Java `DungeonMaps.create`). TODO(horizon-api): no map decorations or exploration
/// fill, so a plain filled map centred on the entrance (see GAPS.md "Explorer maps").
fn map_to(host: &mut dyn ServerHost, player: PlayerId, level: LevelRef, dungeon: &DungeonInfo) {
    let title = tr(
        "item.dndclasses.dungeon_map.named",
        vec![dungeon.name.clone()],
    );
    let snbt = match level.new_map(host, [dungeon.entrance[0], dungeon.entrance[2]], 2, &[]) {
        Some(id) => format!(
            "{{id:\"minecraft:filled_map\",count:1,components:{{\"minecraft:map_id\":{id}}}}}"
        ),
        None => "{id:\"minecraft:map\",count:1}".to_owned(),
    };
    if let Some(mut stack) = host.item_from_snbt(&snbt) {
        let _ = stack.set_display(host, Some(&title.not_italic()), &[]);
        qh::give_stack(host, player, stack);
    }
}

pub fn is_bound(stack: &ItemStack) -> bool {
    item_data(stack).contains_key(&START_KEY.into())
}

pub fn dungeon_name(stack: &ItemStack) -> Option<Text> {
    // TODO(horizon-api): no Text JSON serializer, so the name is kept as plain text.
    nbt::string(&item_data(stack), NAME).map(lit)
}

/// The bound dungeon's challenge tier, 1-4 (1 when unbound).
pub fn tier(stack: &ItemStack) -> i32 {
    nbt::int(&item_data(stack), TIER).map_or(1, |t| t.clamp(1, 4))
}

pub fn challenge_text(tier: i32) -> Text {
    tr(
        "dungeon.dndclasses.challenge",
        vec![lit(TIER_NUMERALS[(tier.clamp(1, 4) - 1) as usize])],
    )
}

pub fn emeralds(bounty: &Bounty, stack: &ItemStack) -> i32 {
    if bounty.is_dungeon() {
        bounty.emeralds_for(tier(stack))
    } else {
        bounty.emeralds
    }
}

/// Binds `notice` to the nearest dungeon and gives the player a map to it; false (and a message) when
/// there is none, so the notice stays on the board.
pub fn bind_taken(
    host: &mut dyn ServerHost,
    player: PlayerId,
    level: LevelRef,
    pos: [i32; 3],
    notice: &mut ItemStack,
    bounty: &Bounty,
) -> bool {
    let Some(theme) = bounty.theme() else {
        return false;
    };
    let Some(found) = nearest(host, level, pos, theme, SEARCH_RADIUS) else {
        log_info(
            "Bounty",
            format!(
                "No uncleared {} within {SEARCH_RADIUS} blocks of {pos:?}",
                theme.id()
            ),
        );
        qh::action_bar(
            host,
            player,
            tr("bounty.dndclasses.dungeon.none", vec![]).color(Color::Gray),
        );
        return false;
    };
    let mut data = item_data(notice);
    put_long(&mut data, START_KEY, found.start_key);
    nbt::put_string(
        &mut data,
        DIMENSION,
        level
            .dimension()
            .id(host)
            .as_deref()
            .unwrap_or("minecraft:overworld"),
    );
    nbt::put_string(&mut data, NAME, &found.name.plain());
    nbt::put_int(&mut data, TIER, found.tier);
    set_item_data(notice, data);
    notice::refresh_display(host, notice, bounty);
    log_info(
        "Bounty",
        format!(
            "{} bound to dungeon {} (tier {}) at {:?}",
            bounty.id, found.start_key, found.tier, found.entrance
        ),
    );
    map_to(host, player, level, &found);
    qh::tell(
        host,
        player,
        tr(
            "bounty.dndclasses.dungeon.bound",
            vec![found.name.clone(), challenge_text(found.tier)],
        )
        .color(Color::Gray)
        .italic(),
    );
    true
}

/// A dungeon was cleared (Java `DungeonEvents.CLEARED`): the dungeons package calls this with its
/// participants, and each matching bound notice is completed.
pub fn on_cleared(
    host: &mut dyn ServerHost,
    dimension: &str,
    start_key: i64,
    participants: &[PlayerId],
) {
    for &player in participants {
        if crate::dm::is_dm(host, player) {
            continue;
        }
        let Some(p) = qh::player(host, player) else {
            continue;
        };
        for (slot, mut stack) in p.inventory_slots(host).unwrap_or_default() {
            let Some(bounty) = notice::bounty_of(host, &stack) else {
                continue;
            };
            let data = item_data(&stack);
            if !bounty.is_dungeon()
                || notice::is_complete(&stack, bounty)
                || long(&data, START_KEY) != Some(start_key)
                || nbt::string(&data, DIMENSION).as_deref() != Some(dimension)
            {
                continue;
            }
            notice::set_progress(host, &mut stack, bounty, bounty.count);
            let _ = p.set_inventory_slot(host, slot, Some(stack));
            log_info(
                "Bounty",
                format!(
                    "{} completed {} by clearing {start_key}",
                    qh::name(host, player),
                    bounty.id
                ),
            );
            qh::tell(
                host,
                player,
                tr("bounty.dndclasses.completed", vec![bounty.title()]).color(Color::Green),
            );
            qh::sound(
                host,
                player,
                "minecraft:ui.toast.challenge_complete",
                0.6,
                1.0,
            );
        }
    }
}
