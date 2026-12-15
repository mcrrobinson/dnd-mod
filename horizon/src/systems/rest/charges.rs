//! Charges (Java `Rest/Charges`): major actives cost charges that only rests (and a slow trickle)
//! restore. Off with `dnd_rests false`.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{PlayerRef, ServerHost};

use super::{RestState, rules, save, state, sync};
use crate::core::DndClass;
use crate::systems::progression::{self, SkillNode};
use crate::systems::specials::{self, RechargeGroup};
use crate::systems::{downed, util};

const SHORT_GROUP_MAX: [i32; 4] = [2, 2, 3, 3];
const LONG_GROUP_MAX: [i32; 4] = [3, 4, 5, 6];
/// Most gems the HUD draws.
pub const MAX_SHOWN: i32 = 6;

static COST_OVERRIDES: RwLock<Vec<(String, i32)>> = RwLock::new(Vec::new());
/// Trickle progress kept in memory between saves (Java `TRICKLE`).
static TRICKLE: Mutex<Option<HashMap<u128, i32>>> = Mutex::new(None);

fn with_trickle<R>(f: impl FnOnce(&mut HashMap<u128, i32>) -> R) -> R {
    f(TRICKLE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new))
}

/// Changes a node's charge cost (Java `Charges.overrideCost`).
pub fn override_cost(node_id: &str, cost: i32) {
    let mut all = COST_OVERRIDES.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|(id, _)| id != node_id);
    all.push((node_id.to_owned(), cost.max(0)));
}

/// The charges an active costs; 1 for none (Java `Charges.cost`).
pub fn cost(node: Option<&SkillNode>) -> i32 {
    let Some(node) = node else { return 1 };
    COST_OVERRIDES
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(id, _)| *id == node.id)
        .map_or_else(|| node.charge_cost(), |(_, c)| *c)
}

/// The class's recharge group (Java `Charges.group`).
pub fn group(class: DndClass) -> RechargeGroup {
    specials::get(class).map_or_else(|| RechargeGroup::default_for(class), |s| s.recharge_group())
}

/// Max charges for a class at a level (Java `Charges.max(class, level)`).
pub fn max_for(class: DndClass, group: RechargeGroup, level: i32) -> i32 {
    if class == DndClass::None {
        return 0;
    }
    let tier = if level >= 10 {
        3
    } else if level >= 7 {
        2
    } else if level >= 4 {
        1
    } else {
        0
    };
    match group {
        RechargeGroup::Short => SHORT_GROUP_MAX[tier],
        RechargeGroup::Long => LONG_GROUP_MAX[tier],
    }
}

pub fn max(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    let class = progression::class_of(host, player.uuid());
    let level = progression::get(host, player.uuid(), class).level();
    max_for(class, group(class), level)
}

fn off(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    !rules::rests(host, player) || progression::class_of(host, player.uuid()) == DndClass::None
}

/// Whether the player can pay for the active; always true with rests off or no class.
pub fn can_afford(host: &mut dyn ServerHost, player: PlayerRef, node: Option<&SkillNode>) -> bool {
    if off(host, player) {
        return true;
    }
    let s = state(host, player);
    s.charges + s.temp_charges >= cost(node)
}

/// Takes the active's charges, temporary ones first.
pub fn spend(host: &mut dyn ServerHost, player: PlayerRef, node: Option<&SkillNode>) {
    let cost = cost(node);
    if cost <= 0 || off(host, player) {
        return;
    }
    let mut s = state(host, player);
    let from_temp = cost.min(s.temp_charges);
    s.temp_charges -= from_temp;
    s.charges = (s.charges - (cost - from_temp)).max(0);
    save(host, player, s);
    sync(host, player);
}

/// Gives `n` charges back, up to the max.
pub fn restore(host: &mut dyn ServerHost, player: PlayerRef, n: i32) {
    let max = max(host, player);
    edit(host, player, |s| s.charges = max.min(s.charges + n.max(0)));
}

/// Sets the charges (clamped to 0..=max).
pub fn set(host: &mut dyn ServerHost, player: PlayerRef, n: i32) {
    let max = max(host, player);
    edit(host, player, |s| s.charges = n.clamp(0, max.max(0)));
}

/// Adds temporary charges (the Well Rested effect), spent first.
pub fn add_temp(host: &mut dyn ServerHost, player: PlayerRef, n: i32) {
    edit(host, player, |s| {
        s.temp_charges = (s.temp_charges + n).max(0)
    });
}

fn edit(host: &mut dyn ServerHost, player: PlayerRef, f: impl FnOnce(&mut RestState)) {
    let mut s = state(host, player);
    f(&mut s);
    save(host, player, s);
    sync(host, player);
}

/// A class change: a first class starts full; otherwise charges are capped and Hit Dice reset
/// (Java `Charges.onClassChange`).
pub fn on_class_change(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    old: DndClass,
    _new: DndClass,
) {
    let max = max(host, player);
    with_trickle(|t| t.remove(&player.uuid()));
    edit(host, player, |s| {
        s.charges = if old == DndClass::None {
            max
        } else {
            s.charges.min(max)
        };
        s.hit_dice_spent = 0;
        s.trickle_ticks = 0;
    });
}

/// One free charge per `dnd_charge_trickle_minutes` alive (Java `Charges.trickleSecond`).
pub fn trickle_second(host: &mut dyn ServerHost) {
    let players = util::players(host);
    let Some(first) = players.first().copied() else {
        return;
    };
    if !rules::rests(host, first) {
        return;
    }
    let minutes = rules::charge_trickle_minutes(host, first);
    if minutes <= 0 {
        return;
    }
    let needed = minutes * 60 * 20;
    for player in players {
        let alive = util::living(host, player)
            .and_then(|l| l.alive(host))
            .unwrap_or(false);
        if player.is_spectator(host).unwrap_or(false)
            || !alive
            || downed::is_downed_now(player.uuid())
        {
            continue;
        }
        let max = max(host, player);
        let mut s = state(host, player);
        let uuid = player.uuid();
        let mut ticks = with_trickle(|t| t.get(&uuid).copied()).unwrap_or(s.trickle_ticks);
        if s.charges >= max {
            with_trickle(|t| t.insert(uuid, 0));
            continue;
        }
        ticks += 20;
        if ticks >= needed {
            with_trickle(|t| t.insert(uuid, 0));
            s.trickle_ticks = 0;
            s.charges = max.min(s.charges + 1);
            save(host, player, s);
        } else {
            with_trickle(|t| t.insert(uuid, ticks));
        }
    }
}

/// Saves the in-memory trickle (logout).
pub fn flush_trickle(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(ticks) = with_trickle(|t| t.remove(&player.uuid())) else {
        return;
    };
    let mut s = state(host, player);
    if s.trickle_ticks != ticks {
        s.trickle_ticks = ticks;
        save(host, player, s);
    }
}

/// Saves everyone's trickle before the server stops.
pub fn flush_all_trickle(host: &mut dyn ServerHost) {
    for player in util::players(host) {
        flush_trickle(host, player);
    }
    with_trickle(HashMap::clear);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maxes() {
        assert_eq!(max_for(DndClass::None, RechargeGroup::Long, 10), 0);
        assert_eq!(max_for(DndClass::Fighter, RechargeGroup::Short, 1), 2);
        assert_eq!(max_for(DndClass::Fighter, RechargeGroup::Short, 7), 3);
        assert_eq!(max_for(DndClass::Wizard, RechargeGroup::Long, 3), 3);
        assert_eq!(max_for(DndClass::Wizard, RechargeGroup::Long, 4), 4);
        assert_eq!(max_for(DndClass::Wizard, RechargeGroup::Long, 9), 5);
        assert_eq!(max_for(DndClass::Wizard, RechargeGroup::Long, 12), 6);
    }

    #[test]
    fn cost_overrides() {
        assert_eq!(cost(None), 1);
        override_cost("test_node", 3);
        override_cost("test_node", -1);
        assert_eq!(
            COST_OVERRIDES
                .read()
                .unwrap()
                .iter()
                .find(|(id, _)| id == "test_node")
                .unwrap()
                .1,
            0
        );
    }
}
