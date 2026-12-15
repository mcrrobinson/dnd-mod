//! Persuasion (Java `Persuasion`): a Bard sneak + right-clicks a villager with an empty hand to persuade it, a
//! Persuasion check against DC 12 (shifted by faction standing), once per villager per day. Success earns
//! reputation that lowers prices (x2 on a natural 20); a natural 1 offends it.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{EntityRef, PlayerRef, ServerHost};

use crate::core::DndClass;

use super::dice::{Outcome, PERSUASION};
use super::label::Label;
use super::scores::Skill;
use super::{checks, hud, log, sheet};

pub const DC: i32 = 12;
pub const SUCCESS_REPUTATION: i32 = 40;
pub const CRITICAL_REPUTATION: i32 = 80;
pub const FUMBLE_REPUTATION: i32 = 25;
const HEARTS_EVENT: u8 = 14;
const ANGRY_EVENT: u8 = 13;

/// The faction standing DC shift (Hostile +5 ... Exalted -6), from the campaign package's reputation.
pub type DcShift = fn(&mut dyn ServerHost, PlayerRef, EntityRef) -> i32;
static DC_SHIFT: RwLock<Option<DcShift>> = RwLock::new(None);

pub fn set_dc_shift(f: DcShift) {
    if let Ok(mut d) = DC_SHIFT.write() {
        *d = Some(f);
    }
}

/// "villager uuid/player uuid" to the day the player last tried.
static LAST_TRIED: Mutex<Option<HashMap<(u128, u128), i64>>> = Mutex::new(None);

fn day(host: &dyn mod_api::Host, e: EntityRef) -> i64 {
    e.level(host).and_then(|l| l.day_time(host)).unwrap_or(0) / 24000
}

/// The DC to persuade `target` from a base: shifted by standing, at least 1.
pub fn dc(host: &mut dyn ServerHost, player: PlayerRef, target: EntityRef, base: i32) -> i32 {
    let shift = DC_SHIFT
        .read()
        .ok()
        .and_then(|d| *d)
        .map_or(0, |f| f(host, player, target));
    (base + shift).max(1)
}

/// True if `player` already tried to persuade `villager` today (Insight reads this).
pub fn tried_today(host: &mut dyn ServerHost, player: u128, villager: EntityRef) -> bool {
    let Some(v) = villager.uuid(host) else {
        return false;
    };
    let today = day(host, villager);
    LAST_TRIED
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(&(v, player)).copied()))
        == Some(today)
}

/// An adult villager with a trade (not jobless, not a nitwit).
pub fn has_trade(host: &mut dyn ServerHost, villager: EntityRef) -> bool {
    let adult = host.living(villager).and_then(|l| l.baby(host)) != Some(true);
    let prof = host
        .merchant(villager)
        .and_then(|m| m.profession(host))
        .unwrap_or_default();
    adult && !prof.is_empty() && prof != "minecraft:none" && prof != "minecraft:nitwit"
}

/// A sneaking, empty-handed main-hand use on an entity. True when it handled it.
pub fn on_interact(host: &mut dyn ServerHost, player: PlayerRef, target: EntityRef) -> bool {
    if target
        .kind(host)
        .is_none_or(|k| k.id(host) != "minecraft:villager")
        || player.entity().is_crouching(host) != Some(true)
    {
        return false;
    }
    let empty = host
        .living(player.entity())
        .and_then(|l| l.hand_item(host, mod_api::Hand::Main))
        .is_none();
    if !empty || sheet::class_of(host, player.uuid()) != DndClass::Bard || !has_trade(host, target)
    {
        return false;
    }
    let busy = host.living(target).and_then(|l| l.is_sleeping(host)) == Some(true)
        || host
            .merchant(target)
            .and_then(|m| m.trading_player(host))
            .is_some();
    if busy {
        return false;
    }
    let Some(v) = target.uuid(host) else {
        return false;
    };
    let today = day(host, target);
    let tried = LAST_TRIED.lock().ok().is_some_and(|mut m| {
        let m = m.get_or_insert_with(HashMap::new);
        m.retain(|_, d| *d == today);
        m.insert((v, player.uuid()), today) == Some(today)
    });
    if tried {
        let _ = player.action_bar(
            host,
            Label::tr("skill.dndclasses.persuasion.already").to_text(),
        );
        let _ = target.play_sound(host, "minecraft:entity.villager.no", 1.0, 1.0);
        return true;
    }
    let dc = dc(host, player, target, DC);
    let roll = checks::skill(host, player, Skill::Persuasion, dc, &["villager"])
        .label(PERSUASION)
        .roll(host);
    // TODO(horizon-api): no villager gossip route (`Villager.getGossips().add`), so reputation (and the price change
    // it drives) isn't granted; the roll, sounds and particles are.
    let (key, reputation) = match roll.outcome {
        Outcome::Critical => ("skill.dndclasses.persuasion.critical", CRITICAL_REPUTATION),
        Outcome::Success => ("skill.dndclasses.persuasion.success", SUCCESS_REPUTATION),
        Outcome::Failure => ("skill.dndclasses.persuasion.failure", 0),
        Outcome::Fumble => ("skill.dndclasses.persuasion.fumble", -FUMBLE_REPUTATION),
    };
    if reputation > 0 {
        target.broadcast_event(host, HEARTS_EVENT);
        let _ = target.play_sound(host, "minecraft:entity.villager.yes", 1.0, 1.0);
    } else {
        if reputation < 0 {
            target.broadcast_event(host, ANGRY_EVENT);
        }
        let _ = target.play_sound(
            host,
            "minecraft:entity.villager.no",
            1.0,
            if reputation < 0 { 0.8 } else { 1.0 },
        );
    }
    log(format!(
        "[Persuasion] villager {v:x}: {:?} (reputation {reputation})",
        roll.outcome
    ));
    hud::show(host, player, &roll, Label::tr(key));
    true
}

/// Only today's attempts still matter.
pub fn prune_old_days(today: i64) {
    if let Ok(mut m) = LAST_TRIED.lock()
        && let Some(m) = m.as_mut()
    {
        m.retain(|_, d| *d == today);
    }
}
