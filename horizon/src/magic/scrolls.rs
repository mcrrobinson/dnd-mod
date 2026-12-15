//! Spell scrolls (Java `ScrollItem`): Identify reveals the item in the other hand; Remove Curse
//! breaks the reader's cursed bond. Used up on success, 1 s cooldown.

use mod_api::{
    Hand, HostSide, InteractionResult, ItemPart, ServerHost, Text, TooltipEvent, UseItemEvent,
};

use super::{identify, inv, remove_curse};
use crate::items::colored;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spell {
    Identify,
    RemoveCurse,
}

impl Spell {
    fn id(self) -> &'static str {
        match self {
            Spell::Identify => "identify",
            Spell::RemoveCurse => "remove_curse",
        }
    }
}

pub struct Scroll(pub Spell);

fn identify(host: &mut dyn ServerHost, player: mod_api::PlayerRef, hand: Hand) -> bool {
    let slot = match hand {
        Hand::Main => inv::OFF_HAND_SLOT,
        Hand::Off => inv::selected(host, player),
    };
    let target = inv::get(host, player, slot).filter(|s| identify::is_unidentified(host, s));
    let Some(target) = target else {
        let line = colored(
            Text::translate("item.dndclasses.scroll_of_identify.how", vec![]),
            "gray",
        );
        let _ = player.action_bar(host, line);
        return false;
    };
    identify::reveal(host, player, slot, target, "scroll");
    true
}

#[mod_api::horizon_part]
impl ItemPart for Scroll {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        let used = match self.0 {
            Spell::Identify => identify(host, player, event.hand),
            Spell::RemoveCurse => remove_curse::scroll(host, player),
        };
        if !used {
            return Some(InteractionResult::Fail);
        }
        let creative = player.abilities(host).is_some_and(|a| a.instabuild);
        let living = host.living(player.entity())?;
        if !creative {
            let rest = event.stack.clone().shrink(1);
            let _ = living.set_hand_item(host, event.hand, rest);
        }
        let group = host.item_cooldown_group(event.stack);
        player.set_item_cooldown(host, &group, 20);
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        let key = format!("item.dndclasses.scroll_of_{}.tooltip", self.0.id());
        event
            .lines
            .push((colored(Text::translate(key, vec![]), "gray"), u32::MAX));
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let identify = r.item_key("dndclasses:scroll_of_identify");
    r.item_part(identify, Scroll(Spell::Identify));
    let remove = r.item_key("dndclasses:scroll_of_remove_curse");
    r.item_part(remove, Scroll(Spell::RemoveCurse));
}
