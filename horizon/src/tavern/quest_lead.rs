//! Quest leads (Java `QuestLeadItem`): a rumour from the bounty board that starts a quest when read.

use std::sync::Arc;

use mod_api::{
    Compound, HostSide, InteractionResult, ItemPart, ItemStack, ServerHost, SoundSource, Text,
    UseItemEvent,
};

use super::{QUEST_LEAD, item_data, set_item_data};
use crate::core::nbt;
use crate::quest::host as qh;
use crate::quest::model::QuestDefinition;
use crate::quest::util::{Color, PlayerId, TextExt, log_info, random_int, tr};

pub const QUEST: &str = "Quest";

/// A lead to `quest`, named after its title. TODO(horizon-api): no Text JSON serializer, so the
/// Java `Title` tag is replaced by the stack's custom name.
pub fn create(host: &dyn mod_api::Host, quest: &str, title: Option<Text>) -> Option<ItemStack> {
    let mut stack = qh::stack(host, QUEST_LEAD, 1)?;
    let mut data = Compound::new();
    nbt::put_string(&mut data, QUEST, quest);
    set_item_data(&mut stack, data);
    let lore = [
        tr("item.dndclasses.quest_lead.tooltip", vec![])
            .color(Color::Gray)
            .italic(),
        tr("item.dndclasses.quest_lead.use", vec![])
            .color(Color::Yellow)
            .not_italic(),
    ];
    let name = title.map(|t| tr("item.dndclasses.quest_lead.named", vec![t]).not_italic());
    let _ = stack.set_display(host, name.as_ref(), &lore);
    Some(stack)
}

pub fn quest_of(stack: &ItemStack) -> Option<String> {
    nbt::string(&item_data(stack), QUEST)
}

/// Weighted pick by `rumour_weight` among `open` quests; `next_int(bound)` answers in `0..bound`.
pub fn weighted_pick<T>(open: &[(T, i32)], next_int: impl FnOnce(i32) -> i32) -> Option<&T> {
    let total: i32 = open.iter().map(|(_, w)| *w).sum();
    if total <= 0 {
        return None;
    }
    let mut roll = next_int(total);
    for (item, weight) in open {
        roll -= weight;
        if roll < 0 {
            return Some(item);
        }
    }
    open.last().map(|(item, _)| item)
}

/// A rumour for `player`: a quest with a rumour weight that they could start now.
pub fn pick(host: &mut dyn ServerHost, player: PlayerId) -> Option<Arc<QuestDefinition>> {
    let quests: Vec<_> = crate::quest::all()
        .into_iter()
        .filter(|q| q.rumour_weight > 0)
        .collect();
    let open: Vec<(Arc<QuestDefinition>, i32)> = crate::quest::with_manager(host, |m, w| {
        quests
            .into_iter()
            .filter(|q| m.why_cant_start(w, player, q).is_none())
            .map(|q| {
                let weight = q.rumour_weight;
                (q, weight)
            })
            .collect()
    });
    weighted_pick(&open, random_int).cloned()
}

pub fn any_rumours() -> bool {
    crate::quest::all().iter().any(|q| q.rumour_weight > 0)
}

/// Reading a lead starts its quest; the giver requirement is waived (start never checks it).
pub struct LeadPart;

#[mod_api::horizon_part]
impl ItemPart for LeadPart {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = event.player;
        let quest = quest_of(event.stack).and_then(|id| crate::quest::get(&id));
        let Some(quest) = quest else {
            qh::action_bar(
                host,
                player,
                tr("item.dndclasses.quest_lead.stale", vec![]).color(Color::Gray),
            );
            return Some(InteractionResult::Fail);
        };
        if let Err(e) = crate::quest::with_manager(host, |m, w| m.start(w, player, &quest, false)) {
            qh::tell(host, player, (*e.0).clone().color(Color::Red));
            return Some(InteractionResult::Fail);
        }
        log_info(
            "Quests",
            format!(
                "{} followed a rumour to {}",
                qh::name(host, player),
                quest.id
            ),
        );
        let p = qh::player(host, player)?;
        if let (Some(level), Some(at)) = (p.level(host), p.entity().position(host)) {
            let _ = level.play_sound(
                host,
                "minecraft:item.book.page_turn",
                at,
                SoundSource::Players,
                1.0,
                0.8,
            );
        }
        if !p.is_creative(host).unwrap_or(false)
            && let Some(slot) = super::hand_slot(host, p, event.hand)
        {
            let _ = p.set_inventory_slot(host, slot, event.stack.clone().shrink(1));
        }
        Some(InteractionResult::Success)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rumours_pick_by_weight() {
        let open = [("a", 1), ("b", 3)];
        assert_eq!(weighted_pick(&open, |_| 0), Some(&"a"));
        assert_eq!(weighted_pick(&open, |_| 1), Some(&"b"));
        assert_eq!(weighted_pick(&open, |t| t - 1), Some(&"b"));
        assert_eq!(weighted_pick::<&str>(&[], |_| 0), None);
        assert_eq!(weighted_pick(&[("z", 0)], |_| 0), None);
    }
}
