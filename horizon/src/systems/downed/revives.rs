//! Bringing a Downed player back with healing (Java `Revives`).
//!
//! - Heals: a heal on a Downed player revives them with `max(1, amount)` HP when it comes from
//!   someone else: another player's skill or power-up ([`as_healer`]) or [`heal_from`]. Every
//!   other heal is the player's own (natural regen, Second Wind, Hit Dice) and is blocked.
//! - Feeding: right-clicking a Downed player with a Potion of Healing, a golden apple, an
//!   enchanted golden apple or a Mug of Ale uses it on them ([`feed`]).

use std::sync::Mutex;

use mod_api::{
    ActiveEffect, Hand, InteractionResult, ItemStack, PlayerRef, ServerHost, SoundSource, Tag,
};

use super::{is_downed_now, is_stable, revive, stabilise};
use crate::core::DndClass;
use crate::systems::party::player_by_entity;
use crate::systems::{log, util};

/// HP a golden apple (or helping a stable player up) stands you up with.
pub const APPLE_HP: f32 = 4.0;
/// Java `Tavern.ALE`.
pub const ALE: &str = "dndclasses:ale";

/// The players whose skills are running (innermost last): heals on anyone else are outside heals.
static HEALERS: Mutex<Vec<u128>> = Mutex::new(Vec::new());
/// Depth of outside heals ([`heal_from`]).
static OUTSIDE: Mutex<u32> = Mutex::new(0);
/// Outside heals that landed on Downed players, resolved on the server tick: (player, amount).
static REVIVES: Mutex<Vec<(u128, f32)>> = Mutex::new(Vec::new());

/// Runs a skill of `player`'s: anything it heals (other than the healer) counts as an outside
/// heal and revives a Downed target.
pub fn as_healer(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    f: impl FnOnce(&mut dyn ServerHost) -> bool,
) -> bool {
    HEALERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(player.uuid());
    let result = f(host);
    HEALERS.lock().unwrap_or_else(|e| e.into_inner()).pop();
    result
}

/// Heals `target` on behalf of someone else; revives them if they're Downed.
pub fn heal_from(host: &mut dyn ServerHost, target: mod_api::LivingRef, amount: f32) {
    *OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    let _ = target.heal(host, amount);
    *OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
}

/// `living_heal`: a Downed player's heal is cancelled; an outside heal stands them up (next tick).
/// True cancels the heal.
///
/// TODO(horizon-api): the heal hook carries no cause, so Instant Health and Regeneration from
/// someone else's potion or beacon count as the player's own and are blocked (Java
/// `DownedHealMixin` redirects those effect heals).
pub fn on_heal(entity: u32, amount: f32) -> bool {
    let Some(p) = player_by_entity(entity) else {
        return false;
    };
    if !is_downed_now(p.uuid) {
        return false;
    }
    let healer = HEALERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .last()
        .copied();
    let outside = *OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()) > 0
        || healer.is_some_and(|h| h != p.uuid);
    if outside && amount > 0.0 {
        REVIVES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((p.uuid, amount.max(1.0)));
    }
    true
}

pub fn server_tick(host: &mut dyn ServerHost) {
    let revives = std::mem::take(&mut *REVIVES.lock().unwrap_or_else(|e| e.into_inner()));
    for (uuid, amount) in revives {
        if let Some(player) = host.player(uuid) {
            log::info!(
                "[Downed] {} revived by a heal of {amount}",
                util::name(host, player)
            );
            revive(host, player, amount);
        }
    }
}

/// The Instant Health a potion stack heals, if it's a Potion of Healing.
fn potion_heal(host: &dyn ServerHost, stack: &ItemStack) -> Option<f32> {
    if !util_is(host, stack, "minecraft:potion") {
        return None;
    }
    let contents = stack
        .components()?
        .as_nbt()
        .get(&"minecraft:potion_contents".into())?
        .clone();
    let potion = match contents {
        Tag::String(s) => s.to_string_lossy(),
        Tag::Compound(c) => match c.get(&"potion".into()) {
            Some(Tag::String(s)) => s.to_string_lossy(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    // Instant Health heals 4 << amplifier.
    match potion.as_str() {
        "minecraft:healing" => Some(4.0),
        "minecraft:strong_healing" => Some(8.0),
        _ => None,
    }
}

fn util_is(host: &dyn ServerHost, stack: &ItemStack, id: &str) -> bool {
    mod_api::Identifier::parse(id)
        .ok()
        .and_then(|id| host.item_key(&id))
        == Some(stack.item())
}

/// Whether the stack is something you can feed a Downed player.
pub fn can_feed(host: &dyn ServerHost, stack: &ItemStack, target_stable: bool) -> bool {
    potion_heal(host, stack).is_some()
        || util_is(host, stack, "minecraft:golden_apple")
        || util_is(host, stack, "minecraft:enchanted_golden_apple")
        || util_is(host, stack, ALE) && !target_stable
}

/// `entity_interact` on the server: the helper uses their held healing item on a Downed player.
pub fn feed(
    host: &mut dyn ServerHost,
    target_entity: i32,
    hand: Hand,
) -> Option<InteractionResult> {
    let helper = host.players().acting_player()?;
    let target = player_by_entity(target_entity as u32)?;
    if !is_downed_now(target.uuid) || is_downed_now(helper.uuid()) {
        return None;
    }
    let target = host.player(target.uuid)?;
    let living = util::living(host, helper)?;
    let stack = living.hand_item(host, hand)?;
    let stable = is_stable(host, target.uuid());
    if !can_feed(host, &stack, stable) {
        return None;
    }
    let target_name = util::name(host, target);
    if let Some(amount) = potion_heal(host, &stack) {
        // Java `PotionImmunity.isImmune(target, INSTANT_HEALTH)`: Fighters refuse potion buffs,
        // Artificers and Paladins ignore every potion.
        if matches!(
            crate::systems::lifecycle::class_of(host, target.uuid()),
            DndClass::Fighter | DndClass::Artificer | DndClass::Paladin
        ) {
            util::action_bar(
                host,
                helper,
                util::colored(format!("{target_name} shrugs off potions."), "gray"),
            );
            return Some(InteractionResult::Fail);
        }
        revive(host, target, amount);
        used(
            host,
            helper,
            target,
            hand,
            stack,
            Some("minecraft:glass_bottle"),
            "a Potion of Healing",
        );
        return Some(InteractionResult::Success);
    }
    let golden = util_is(host, &stack, "minecraft:golden_apple");
    if golden || util_is(host, &stack, "minecraft:enchanted_golden_apple") {
        revive(host, target, APPLE_HP);
        // The apple's effects (TODO(horizon-api): no hunger API to feed the target).
        let effects: &[(&str, i32, i32)] = if golden {
            &[
                ("minecraft:regeneration", 100, 1),
                ("minecraft:absorption", 2400, 0),
            ]
        } else {
            &[
                ("minecraft:regeneration", 400, 1),
                ("minecraft:resistance", 6000, 0),
                ("minecraft:fire_resistance", 6000, 0),
                ("minecraft:absorption", 2400, 3),
            ]
        };
        if let Some(t) = util::living(host, target) {
            for (id, ticks, amp) in effects {
                if let Some(key) = host.effect_key(id) {
                    let _ = t.add_effect(
                        host,
                        &ActiveEffect::new(key, *ticks, *amp, false, true, true),
                    );
                }
            }
        }
        used(
            host,
            helper,
            target,
            hand,
            stack,
            None,
            if golden {
                "a golden apple"
            } else {
                "an enchanted golden apple"
            },
        );
        return Some(InteractionResult::Success);
    }
    // A Mug of Ale.
    if stable {
        return Some(InteractionResult::Fail);
    }
    stabilise(host, target);
    util::tell(host, target, util::colored("A stiff drink.", "gold"));
    used(host, helper, target, hand, stack, None, "a Mug of Ale");
    log::info!("[Downed] fed {target_name} ale");
    Some(InteractionResult::Success)
}

fn used(
    host: &mut dyn ServerHost,
    helper: PlayerRef,
    target: PlayerRef,
    hand: Hand,
    mut stack: ItemStack,
    leftover: Option<&str>,
    what: &str,
) {
    let (helper_name, target_name) = (util::name(host, helper), util::name(host, target));
    log::info!("[Downed] {helper_name} fed {target_name} {what}");
    if let (Some(level), Some(pos)) = (target.level(host), target.entity().position(host)) {
        let _ = level.play_sound(
            host,
            "minecraft:entity.generic.drink",
            pos,
            SoundSource::Players,
            0.8,
            1.0,
        );
    }
    util::action_bar(
        host,
        helper,
        util::colored(format!("You give {target_name} {what}."), "green"),
    );
    if helper.is_creative(host) == Some(true) {
        return;
    }
    let Some(living) = util::living(host, helper) else {
        return;
    };
    let left = stack.count().saturating_sub(1);
    let leftover = leftover
        .and_then(|id| mod_api::Identifier::parse(id).ok())
        .and_then(|id| host.item_key(&id))
        .map(ItemStack::of);
    if left == 0 {
        let _ = living.set_hand_item(host, hand, leftover);
    } else {
        let _ = stack.set_count(left);
        let _ = living.set_hand_item(host, hand, Some(stack));
        if let Some(extra) = leftover {
            let _ = helper.give_stack(host, extra);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn apple_hp() {
        assert_eq!(super::APPLE_HP, 4.0);
    }
}
