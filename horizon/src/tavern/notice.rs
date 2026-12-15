//! Bounty notices (Java `BountyNoticeItem` and `BountyRewards`): the notice's data, hunt progress on
//! kills, exploration checks every second, and handing a finished notice in at a board.

use mod_api::{
    Compound, HostSide, InteractionResult, ItemPart, ItemStack, LevelRef, ServerHost, SoundSource,
    StructureSearch, Tag, Text, UseItemEvent,
};

use super::bounty::Bounty;
use super::{BOUNTY_NOTICE, dungeon, item_data, set_item_data};
use crate::core::nbt;
use crate::quest::host as qh;
use crate::quest::util::{Color, PlayerId, TextExt, log_info, tr};

const BOUNTY: &str = "Bounty";
const PROGRESS: &str = "Progress";

const EXPLORE_CHECK_INTERVAL: u64 = 20;
const VISITS_KEY: &str = "BountyExpeditions";
const MAX_VISITS: usize = 128;

// ------------------------------------------------------------------ the notice's data

/// A fresh notice for `bounty`, named after it.
pub fn create(host: &dyn mod_api::Host, bounty: &Bounty) -> Option<ItemStack> {
    let mut stack = qh::stack(host, BOUNTY_NOTICE, 1)?;
    let mut data = Compound::new();
    nbt::put_string(&mut data, BOUNTY, bounty.id);
    set_item_data(&mut stack, data);
    let name = tr("item.dndclasses.bounty_notice.named", vec![bounty.title()]).not_italic();
    let lore = tooltip(&stack, bounty);
    let _ = stack.set_display(host, Some(&name), &lore);
    Some(stack)
}

/// The notice's bounty, None for any other item or a blank notice.
pub fn bounty_of(host: &dyn mod_api::Host, stack: &ItemStack) -> Option<&'static Bounty> {
    if !super::is_item(host, stack, BOUNTY_NOTICE) {
        return None;
    }
    Bounty::by_id(&nbt::string(&item_data(stack), BOUNTY)?)
}

pub fn progress(stack: &ItemStack) -> i32 {
    nbt::int_or(&item_data(stack), PROGRESS, 0)
}

pub fn set_progress(host: &dyn mod_api::Host, stack: &mut ItemStack, bounty: &Bounty, value: i32) {
    let mut data = item_data(stack);
    nbt::put_int(&mut data, PROGRESS, value);
    set_item_data(stack, data);
    refresh_display(host, stack, bounty);
}

pub fn is_complete(stack: &ItemStack, bounty: &Bounty) -> bool {
    progress(stack) >= bounty.count
}

/// Pure progress rule: whether a kill of a mob in `matches` tags advances the notice.
pub fn kill_counts(bounty: &Bounty, progress: i32, matches: bool) -> bool {
    bounty.is_hunt() && progress < bounty.count && matches
}

/// The reward line (Java `BountyNoticeItem.rewardText`).
pub fn reward_text(bounty: &Bounty) -> Text {
    if bounty.is_dungeon() {
        tr(
            "bounty.dndclasses.reward.dungeon",
            vec![lit_i(bounty.emeralds), lit_i(bounty.class_xp)],
        )
    } else {
        tr(
            "bounty.dndclasses.reward",
            vec![lit_i(bounty.emeralds), lit_i(bounty.class_xp)],
        )
    }
}

fn lit_i(v: i32) -> Text {
    crate::quest::util::lit(v.to_string())
}

/// The tooltip lines (Java `appendTooltip`). TODO(horizon-api): no dynamic item tooltip on the server, so
/// the lines are written into the lore whenever the notice changes, and the glint of a finished notice
/// is the `enchantment_glint_override` component.
pub fn tooltip(stack: &ItemStack, bounty: &Bounty) -> Vec<Text> {
    let mut lines = vec![bounty.description().color(Color::Gray).italic()];
    if bounty.is_dungeon()
        && let Some(name) = dungeon::dungeon_name(stack)
    {
        lines.push(
            tr(
                "bounty.dndclasses.dungeon.target",
                vec![name, dungeon::challenge_text(dungeon::tier(stack))],
            )
            .color(Color::Aqua)
            .not_italic(),
        );
    }
    let state = if is_complete(stack, bounty) {
        tr("bounty.dndclasses.complete", vec![]).color(Color::Green)
    } else if bounty.is_dungeon() {
        let key = if dungeon::is_bound(stack) {
            "bounty.dndclasses.progress.dungeon"
        } else {
            "bounty.dndclasses.progress.dungeon_unbound"
        };
        tr(key, vec![]).color(Color::Yellow)
    } else if bounty.is_hunt() {
        tr(
            "bounty.dndclasses.progress.hunt",
            vec![lit_i(progress(stack)), lit_i(bounty.count)],
        )
        .color(Color::Yellow)
    } else {
        tr("bounty.dndclasses.progress.explore", vec![]).color(Color::Yellow)
    };
    lines.push(state.not_italic());
    let reward = if bounty.is_dungeon() && dungeon::is_bound(stack) {
        tr(
            "bounty.dndclasses.reward",
            vec![
                lit_i(dungeon::emeralds(bounty, stack)),
                lit_i(bounty.class_xp),
            ],
        )
    } else {
        reward_text(bounty)
    };
    lines.push(reward.color(Color::Gold).not_italic());
    lines
}

pub fn refresh_display(host: &dyn mod_api::Host, stack: &mut ItemStack, bounty: &Bounty) {
    let name = tr("item.dndclasses.bounty_notice.named", vec![bounty.title()]).not_italic();
    let lore = tooltip(stack, bounty);
    let _ = stack.set_display(host, Some(&name), &lore);
    let mut patch = Compound::new();
    if is_complete(stack, bounty) {
        patch.insert("minecraft:enchantment_glint_override".into(), Tag::Byte(1));
    } else {
        patch.insert(
            "!minecraft:enchantment_glint_override".into(),
            Tag::Compound(Compound::new()),
        );
    }
    let _ = stack.apply_components(&patch);
}

fn announce_complete(host: &mut dyn ServerHost, player: PlayerId, bounty: &Bounty) {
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

// ------------------------------------------------------------------ kills and expeditions

/// A kill by `player`: the first unfinished hunt notice it matches counts it.
pub fn on_kill(
    host: &mut dyn ServerHost,
    player: PlayerId,
    killed: mod_api::EntityRef,
    kind: &str,
) {
    // Dungeon Masters earn no bounty credit; nor do boss minions.
    if crate::quest::contracts::is_boss_minion(host, killed) || crate::dm::is_dm(host, player) {
        return;
    }
    let Some(p) = qh::player(host, player) else {
        return;
    };
    for (slot, mut stack) in p.inventory_slots(host).unwrap_or_default() {
        let Some(bounty) = bounty_of(host, &stack) else {
            continue;
        };
        let matches = bounty
            .hunt_tag()
            .is_some_and(|tag| qh::entity_type_in_tag(host, kind, tag));
        if !kill_counts(bounty, progress(&stack), matches) {
            continue;
        }
        let value = progress(&stack) + 1;
        set_progress(host, &mut stack, bounty, value);
        let _ = p.set_inventory_slot(host, slot, Some(stack));
        if value >= bounty.count {
            announce_complete(host, player, bounty);
        } else {
            qh::action_bar(
                host,
                player,
                tr(
                    "bounty.dndclasses.progress_update",
                    vec![bounty.title(), lit_i(value), lit_i(bounty.count)],
                )
                .color(Color::Yellow),
            );
        }
        return;
    }
}

/// Every second: a player standing in an exploration notice's structure completes it, once per place.
pub fn expedition_tick(host: &mut dyn ServerHost, tick: u64) {
    if !tick.is_multiple_of(EXPLORE_CHECK_INTERVAL) {
        return;
    }
    for p in qh::online(host) {
        let Some(uuid) = p.entity().known_uuid(host) else {
            continue;
        };
        let (Some(level), Some(pos)) = (p.level(host), p.entity().block_position(host)) else {
            continue;
        };
        for (slot, mut stack) in p.inventory_slots(host).unwrap_or_default() {
            let Some(bounty) = bounty_of(host, &stack) else {
                continue;
            };
            let Some(destination) = bounty.destination() else {
                continue;
            };
            if is_complete(&stack, bounty) {
                continue;
            }
            let Some(start) = structure_start(host, level, pos, destination) else {
                continue;
            };
            // Each place counts once per player for each expedition, however many notices they carry.
            let visit = format!("{}@{}", bounty.id, chunk_long(start));
            if !mark_visited(host, uuid, &visit) {
                qh::action_bar(
                    host,
                    uuid,
                    tr("bounty.dndclasses.explored_already", vec![bounty.title()])
                        .color(Color::Gray),
                );
                continue;
            }
            set_progress(host, &mut stack, bounty, bounty.count);
            let _ = p.set_inventory_slot(host, slot, Some(stack));
            announce_complete(host, uuid, bounty);
        }
    }
}

/// The start of the `structure` the position is inside, if it is inside one.
/// TODO(horizon-api): `structures_at` doesn't give the structure start; the nearest start of that
/// structure stands in for it.
fn structure_start(
    host: &dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    structure: &str,
) -> Option<[i32; 3]> {
    let inside = level
        .structures_at(host, pos)
        .unwrap_or_default()
        .iter()
        .any(|s| s.in_piece && s.structure == structure);
    if !inside {
        return None;
    }
    level
        .find_nearest_structure(host, structure, StructureSearch::new(pos, 8))
        .map(|r| r.position)
        .or(Some([pos[0] & !15, 0, pos[2] & !15]))
}

/// Java `ChunkPos.toLong` of the chunk holding a block position.
pub fn chunk_long(pos: [i32; 3]) -> i64 {
    let (x, z) = (i64::from(pos[0] >> 4), i64::from(pos[2] >> 4));
    (x & 0xFFFF_FFFF) | ((z & 0xFFFF_FFFF) << 32)
}

/// Pure visit list rule: false if already there, otherwise appended (keeping the last 128).
pub fn remember_visit(visits: &mut Vec<String>, visit: &str) -> bool {
    if visits.iter().any(|v| v == visit) {
        return false;
    }
    visits.push(visit.to_owned());
    while visits.len() > MAX_VISITS {
        visits.remove(0);
    }
    true
}

fn mark_visited(host: &mut dyn ServerHost, player: PlayerId, visit: &str) -> bool {
    let mut data = super::player_data(host, player);
    let mut visits: Vec<String> = match data.get(&VISITS_KEY.into()) {
        Some(Tag::List(list)) => list
            .iter()
            .filter_map(|t| match t {
                Tag::String(s) => Some(s.to_string_lossy()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    if !remember_visit(&mut visits, visit) {
        return false;
    }
    data.insert(
        VISITS_KEY.into(),
        Tag::List(
            visits
                .iter()
                .map(|v| Tag::String(v.as_str().into()))
                .collect(),
        ),
    );
    super::set_player_data(host, player, data);
    true
}

// ------------------------------------------------------------------ claiming

/// Hands in the notice in `slot` at `where_` (a board): emeralds, loot, XP, class XP and reputation.
pub fn claim(
    host: &mut dyn ServerHost,
    player: PlayerId,
    slot: u32,
    notice: ItemStack,
    level: LevelRef,
    where_: [f64; 3],
) -> bool {
    let Some(bounty) = bounty_of(host, &notice) else {
        return false;
    };
    if !is_complete(&notice, bounty) {
        qh::action_bar(
            host,
            player,
            tr("bounty.dndclasses.not_done", vec![bounty.title()]).color(Color::Red),
        );
        return false;
    }
    let Some(p) = qh::player(host, player) else {
        return false;
    };
    let emeralds = dungeon::emeralds(bounty, &notice);
    let _ = p.set_inventory_slot(host, slot, notice.shrink(1));
    qh::give(host, player, "minecraft:emerald", emeralds);
    // The GIFT loot context: origin at the board, this entity the player.
    match level.roll_loot(
        host,
        bounty.tier.loot_table(),
        where_,
        None,
        Some(p.entity()),
    ) {
        Ok(Some(spoils)) => spoils
            .into_iter()
            .for_each(|s| qh::give_stack(host, player, s)),
        _ => crate::quest::util::log_warn(
            "Bounty",
            format!("loot table {} is missing", bounty.tier.loot_table()),
        ),
    }
    let _ = p.give_experience_points(host, bounty.xp.max(0) as u32);
    crate::quest::contracts::add_class_xp(host, player, bounty.class_xp);
    let pos = [
        where_[0].floor() as i32,
        where_[1].floor() as i32,
        where_[2].floor() as i32,
    ];
    crate::faction::bounty_claimed(host, player, bounty.tier.is_major(), level, pos);
    qh::tell(
        host,
        player,
        tr("bounty.dndclasses.claimed", vec![bounty.title()]).color(Color::Gold),
    );
    let _ = level.play_sound(
        host,
        "minecraft:entity.player.levelup",
        where_,
        SoundSource::Players,
        0.8,
        1.2,
    );
    log_info(
        "Bounty",
        format!(
            "{} claimed {} ({emeralds} emeralds)",
            qh::name(host, player),
            bounty.id
        ),
    );
    true
}

// ------------------------------------------------------------------ the item

/// Using an unbound dungeon notice binds it to the nearest uncleared dungeon of its theme.
pub struct NoticePart;

#[mod_api::horizon_part]
impl ItemPart for NoticePart {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let bounty = bounty_of(host, event.stack)?;
        if !bounty.is_dungeon() || dungeon::is_bound(event.stack) {
            return None;
        }
        let p = qh::player(host, event.player)?;
        let slot = super::hand_slot(host, p, event.hand)?;
        let (level, pos) = (p.level(host)?, p.entity().block_position(host)?);
        let mut stack = event.stack.clone();
        if dungeon::bind_taken(host, event.player, level, pos, &mut stack, bounty) {
            let _ = p.set_inventory_slot(host, slot, Some(stack));
        }
        Some(InteractionResult::Success)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kills_count_only_for_unfinished_matching_hunts() {
        let goblins = Bounty::by_id("goblin_trouble").unwrap();
        assert!(kill_counts(goblins, 0, true));
        assert!(kill_counts(goblins, 9, true));
        assert!(!kill_counts(goblins, 10, true));
        assert!(!kill_counts(goblins, 0, false));
        assert!(!kill_counts(Bounty::by_id("dragon_lair").unwrap(), 0, true));
    }

    #[test]
    fn visits_are_remembered_once_and_capped() {
        let mut visits = Vec::new();
        assert!(remember_visit(&mut visits, "a@1"));
        assert!(!remember_visit(&mut visits, "a@1"));
        for i in 0..200 {
            remember_visit(&mut visits, &format!("b@{i}"));
        }
        assert_eq!(visits.len(), MAX_VISITS);
        assert_eq!(visits.last().unwrap(), "b@199");
        assert!(
            remember_visit(&mut visits, "a@1"),
            "the oldest visit was forgotten"
        );
    }

    #[test]
    fn chunk_long_matches_java() {
        assert_eq!(chunk_long([0, 64, 0]), 0);
        assert_eq!(chunk_long([16, 0, 32]), 1 | (2 << 32));
        assert_eq!(chunk_long([-1, 0, 0]), 0xFFFF_FFFF);
    }
}
