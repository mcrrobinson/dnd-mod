//! Dungeon clearance notices (Java `DungeonBounties`): binding a notice to the nearest uncleared
//! dungeon of its theme, and completing it when that dungeon is cleared.
//!
//! The dungeon registry belongs to the dungeons package; [`nearest`] and [`is_registered`] are the
//! contract it fills in (TODO(merge): dungeons). Until then no dungeon bounty is posted.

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

/// The nearest uncleared dungeon of `theme` within `radius` blocks. TODO(merge): dungeons.
pub fn nearest(
    _host: &mut dyn ServerHost,
    _level: LevelRef,
    _pos: [i32; 3],
    _theme: DungeonTheme,
    _radius: i32,
) -> Option<DungeonInfo> {
    None
}

/// Whether any structure of `theme` is registered (Java `DungeonRegistry.isRegistered`). TODO(merge): dungeons.
pub fn is_registered(_host: &mut dyn ServerHost, _theme: DungeonTheme) -> bool {
    false
}

/// A map to the dungeon (Java `DungeonMaps.create`). TODO(merge): dungeons; an explorer-style map until then.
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
