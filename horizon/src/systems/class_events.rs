//! Port of `ClassEvents`: the class rules that hang off vanilla events.
//!
//! - Necromancer melee withers the target (5 ticks, level I).
//! - Blood Hunter sword hits set the target on fire for 8 s (Fire Aspect II).
//! - Fighters can't draw bows or crossbows; Paladins, Fighters and Artificers can't drink potions
//!   (splash and lingering still throw). Checked on both sides, as in Java, so the client refuses
//!   before the draw or drink animation starts; only the server sends the action-bar line.
//! - Dying to the brewing-stand explosion leaves a respawn hint.
//!
//! Mana regeneration lives in [`super::lifecycle::mana_tick`]; Lunge belongs to the enchantments
//! package.

use std::sync::RwLock;

use mod_api::{
    ActiveEffect, AttackEntityEvent, Flow, Holder, Host, HostSide, Identifier, InteractionResult,
    ItemStack, LivingDeathEvent, RightClickItemEvent, ServerHost, Text,
};

use super::{lifecycle, util};
use crate::core::{CHARACTER, DndClass};

/// `ModDamageTypes.BREWING_STAND_DAMAGE`.
pub const BREWING_STAND_DAMAGE: &str = "dndclasses:brewing_stand_explosion";
const BREWING_STAND_HINT: &str = "Maybe get a alchamist to brew next time...";
const NECROMANCER_WITHER_TICKS: i32 = 5;
const BLOOD_HUNTER_FIRE_TICKS: i32 = 8 * 20;

/// Items Fighters can't use. Java tested `instanceof BowItem || CrossbowItem`; other packages
/// add their own bow items with [`add_bow`].
static BOWS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Mark a modded item as a bow, so Fighters can't draw it.
pub fn add_bow(item_id: &str) {
    BOWS.write()
        .unwrap_or_else(|e| e.into_inner())
        .push(item_id.to_owned());
}

/// What a class may not do with the item it right-clicks, and the action-bar line that says so.
/// `is` says whether the item is the one with the given id.
pub fn use_ban(class: DndClass, is: impl Fn(&str) -> bool) -> Option<&'static str> {
    if class == DndClass::Fighter
        && (is("minecraft:bow")
            || is("minecraft:crossbow")
            || BOWS
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|b| is(b)))
    {
        return Some("Fighters cannot use bows!");
    }
    if !is("minecraft:potion") {
        return None;
    }
    match class {
        DndClass::Artificer => Some("Potions have no effect on you!"),
        DndClass::Paladin | DndClass::Fighter => Some("You are not allowed to drink potions!"),
        _ => None,
    }
}

/// `attack_entity`: the attacker is `host.players().acting_player()`.
pub fn attack_entity(host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
    let Some(player) = host.players().acting_player() else {
        return Flow::Continue;
    };
    let class = CHARACTER
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or_default()
        .class;
    if class != DndClass::Necromancer && class != DndClass::BloodHunter {
        return Flow::Continue;
    }
    let Some(target) = host.entity(event.entity as u32) else {
        return Flow::Continue;
    };
    let Some(target_living) = host.living(target) else {
        return Flow::Continue;
    };
    match class {
        DndClass::Necromancer => {
            if let Some(wither) = host.effect_key("minecraft:wither") {
                let _ = target_living.add_effect(
                    host,
                    &ActiveEffect::new(wither, NECROMANCER_WITHER_TICKS, 0, false, true, true),
                );
            }
        }
        DndClass::BloodHunter => {
            let holding_sword = util::living(host, player)
                .and_then(|me| me.hand_item(host, mod_api::Hand::Main))
                .is_some_and(|stack| is_sword(host, &stack));
            if holding_sword {
                let _ = target.set_remaining_fire_ticks(host, BLOOD_HUNTER_FIRE_TICKS);
            }
        }
        _ => {}
    }
    Flow::Continue
}

fn is_sword(host: &dyn ServerHost, stack: &ItemStack) -> bool {
    let Ok(tag) = Identifier::parse("minecraft:swords") else {
        return false;
    };
    let tags = host.tags();
    tags.key(&tag)
        .and_then(|key| tags.is_in_tag(stack.item(), key))
        .unwrap_or(false)
}

fn item_is(host: &dyn Host, stack: &ItemStack, id: &str) -> bool {
    Identifier::parse(id).ok().and_then(|id| host.item_key(&id)) == Some(stack.item())
}

/// `right_click_item`: the class item bans.
pub fn right_click_item(host: HostSide<'_>, event: &mut RightClickItemEvent<'_>) -> Flow {
    match host {
        HostSide::Server(host) => {
            let class = lifecycle::class_of(host, event.click.player);
            let stack = event.click.stack;
            let Some(message) = use_ban(class, |id| item_is(&*host, stack, id)) else {
                return Flow::Continue;
            };
            if let Some(player) = host.player(event.click.player) {
                util::action_bar(host, player, Text::literal(message));
            }
            *event.cancellation_result = InteractionResult::Fail;
            Flow::Cancel
        }
        HostSide::Client(host) => {
            let class = crate::client::state::get().character.class;
            let stack = event.click.stack;
            if use_ban(class, |id| item_is(&*host, stack, id)).is_none() {
                return Flow::Continue;
            }
            *event.cancellation_result = InteractionResult::Fail;
            Flow::Cancel
        }
    }
}

/// `living_death`: the brewing-stand hint for players.
pub fn living_death(host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
    if event.source.damage_type != BREWING_STAND_DAMAGE {
        return Flow::Continue;
    }
    let Some(entity) = host.entity(event.entity) else {
        return Flow::Continue;
    };
    if let Some(player) = util::players(host)
        .into_iter()
        .find(|p| p.entity() == entity)
    {
        lifecycle::set_respawn_hint(player.uuid(), BREWING_STAND_HINT);
    }
    Flow::Continue
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bans_match_java() {
        let ban = |class, item: &str| use_ban(class, |id| id == item);
        assert_eq!(
            ban(DndClass::Fighter, "minecraft:bow"),
            Some("Fighters cannot use bows!")
        );
        assert_eq!(
            ban(DndClass::Fighter, "minecraft:crossbow"),
            Some("Fighters cannot use bows!")
        );
        assert_eq!(
            ban(DndClass::Fighter, "minecraft:potion"),
            Some("You are not allowed to drink potions!")
        );
        assert_eq!(
            ban(DndClass::Paladin, "minecraft:potion"),
            Some("You are not allowed to drink potions!")
        );
        assert_eq!(
            ban(DndClass::Artificer, "minecraft:potion"),
            Some("Potions have no effect on you!")
        );
        assert_eq!(ban(DndClass::Fighter, "minecraft:splash_potion"), None);
        assert_eq!(ban(DndClass::Ranger, "minecraft:bow"), None);
        assert_eq!(ban(DndClass::Wizard, "minecraft:potion"), None);
    }
}
