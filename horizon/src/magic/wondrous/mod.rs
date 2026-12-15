//! Wondrous items with their own use (Java `magic/items/`). Shared: the "is its magic awake for
//! me" check every use goes through (Java `MagicItemUse`), and the dawn and long-rest recharges.

pub mod boss;
pub mod burglar;
pub mod decanter;
pub mod deck;
pub mod gaze;
pub mod holding;
pub mod lute;
pub mod passages;
pub mod rod;
pub mod scale_mail;
pub mod sending;
pub mod tome;
pub mod vorpal;
pub mod wand;

use mod_api::{ItemStack, PlayerRef, ServerHost, Text};

use super::{attunement, data, inv, registry};
use crate::items::colored;

/// Java `MagicItemUse.ready`: whether the item's magic works for the player, telling them why not.
pub fn ready(host: &mut dyn ServerHost, player: PlayerRef, stack: &ItemStack) -> bool {
    if attunement::is_active(host, player.uuid(), stack) {
        return true;
    }
    let line = if data::is_dormant(stack) {
        colored(
            Text::translate("magic.dndclasses.use.dormant", vec![]),
            "gray",
        )
    } else if registry::info(host, stack)
        .is_some_and(|i| !attunement::class_allowed(host, player.uuid(), &i))
    {
        colored(
            Text::translate("magic.dndclasses.use.wrong_class", vec![]),
            "red",
        )
    } else {
        colored(
            Text::translate("magic.dndclasses.use.attune", vec![]),
            "red",
        )
    };
    let _ = player.action_bar(host, line);
    false
}

/// A roll in `1..=sides`, from the d20 package's dice.
pub fn die(sides: u32) -> i32 {
    crate::d20::dice::dice(1, sides)
}

/// Dawn and long rest recharges of one stack (Java each item's `recharge`). True when it changed.
fn recharge(host: &dyn mod_api::Host, stack: &mut ItemStack) -> bool {
    let is = |id: &str| crate::items::stack::is(host, stack, id);
    let before = stack.clone();
    if is(wand::WAND) {
        wand::recharge(stack);
    } else if is(gaze::GORGONS_GAZE) {
        gaze::recharge_gaze(stack);
    } else if is(gaze::EYE) {
        gaze::recharge_eye(stack);
    } else if is(sending::STONE) {
        sending::recharge(stack);
    } else {
        return false;
    }
    *stack != before
}

fn recharges(host: &dyn mod_api::Host, stack: &ItemStack) -> bool {
    [wand::WAND, gaze::GORGONS_GAZE, gaze::EYE, sending::STONE]
        .iter()
        .any(|id| crate::items::stack::is(host, stack, id))
}

/// Once a second: items that recharge at dawn (Java `inventoryTick` + `MagicData.newDawn`), the
/// Burglar's Ring's curse and the Sending Stone's pair id.
pub fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    deck::second_tick(host, player);
    let day = player
        .entity()
        .level(host)
        .and_then(|l| l.day_time(host))
        .map_or(0, data::day);
    for (slot, mut stack) in inv::slots(host, player) {
        let mut changed = false;
        if recharges(host, &stack) && data::new_dawn(&mut stack, day) {
            recharge(host, &mut stack);
            changed = true;
        }
        if crate::items::stack::is(host, &stack, crate::magic::effects::BURGLARS_RING) {
            changed |= burglar::ensure_curse(&mut stack);
        }
        if crate::items::stack::is(host, &stack, sending::STONE) && sending::pair(&stack).is_none()
        {
            sending::set_pair(&mut stack, crate::magic::fresh_uuid());
            changed = true;
        }
        if changed {
            inv::write(host, player, slot, stack);
        }
    }
}

/// After a long rest (Java `RestEvents.AFTER_REST` LONG): the wand regains 1d6+1, the Gaze its
/// charge, the Eye one charge, Sending Stones all theirs and the Phylactery Locket is ready again.
pub fn long_rest(host: &mut dyn ServerHost, player: PlayerRef) {
    for (slot, mut stack) in inv::slots(host, player) {
        let changed = if crate::items::stack::is(host, &stack, boss::LOCKET) {
            let before = stack.clone();
            boss::recharge(&mut stack);
            stack != before
        } else {
            recharge(host, &mut stack)
        };
        if changed {
            inv::write(host, player, slot, stack);
        }
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    wand::register(r);
    rod::register(r);
    decanter::register(r);
    vorpal::register(r);
    boss::register(r);
    burglar::register(r);
    deck::register(r);
    gaze::register(r);
    holding::register(r);
    lute::register(r);
    sending::register(r);
    tome::register(r);
}

/// A gray or coloured action-bar line from a lang key with arguments.
pub fn say(host: &mut dyn ServerHost, player: PlayerRef, key: &str, args: Vec<Text>, color: &str) {
    let _ = player.action_bar(host, colored(Text::translate(key, args), color));
}

/// Charges clamped to `0..=max` (Java `MathHelper.clamp(MagicData.charges(stack, max), 0, max)`).
pub fn charges(stack: &ItemStack, max: i32) -> i32 {
    data::charges(stack, max).clamp(0, max)
}

/// The durability-bar look of a charged item: shown while identified and not full.
pub fn charge_bar(stack: &ItemStack, max: i32, color: u32) -> Option<(i32, u32)> {
    let c = charges(stack, max);
    (data::is_identified(stack) && c < max)
        .then(|| ((13.0 * c as f32 / max as f32).round() as i32, color))
}

/// "Charges: c/max" in `color`, then the item's `.tooltip` line in gray, both once identified.
pub fn charge_tooltip(event: &mut mod_api::TooltipEvent<'_>, id: &str, max: i32, color: &str) {
    if !data::is_identified(event.stack) {
        return;
    }
    let path = id.trim_start_matches("dndclasses:");
    let args = vec![
        Text::literal(charges(event.stack, max).to_string()),
        Text::literal(max.to_string()),
    ];
    event.lines.push((
        colored(
            Text::translate(format!("item.dndclasses.{path}.charges"), args),
            color,
        ),
        u32::MAX,
    ));
    event.lines.push((
        colored(
            Text::translate(format!("item.dndclasses.{path}.tooltip"), vec![]),
            "gray",
        ),
        u32::MAX,
    ));
}

/// The item's `.tooltip` line in gray once identified.
pub fn plain_tooltip(event: &mut mod_api::TooltipEvent<'_>, id: &str) {
    if data::is_identified(event.stack) {
        let path = id.trim_start_matches("dndclasses:");
        event.lines.push((
            colored(
                Text::translate(format!("item.dndclasses.{path}.tooltip"), vec![]),
                "gray",
            ),
            u32::MAX,
        ));
    }
}

pub fn creative(host: &dyn mod_api::Host, player: PlayerRef) -> bool {
    player.abilities(host).is_some_and(|a| a.instabuild)
}
