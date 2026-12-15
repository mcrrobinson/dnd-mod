//! XP sources and per-second class work (Java `ProgressionEvents`): kills give class XP (shared
//! with the party), feed the bestiary and run the class's `on_kill`; every second each player's
//! class gets its `second_tick`.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{EntityRef, LivingDeathPostEvent, MobCategory, PlayerRef, ServerHost};

use super::{actions, add_xp, current};
use crate::systems::party::{self, events::XP_PROGRESSION};
use crate::systems::{specials, util};

/// Class XP for killing a hostile mob, on top of the class's own `kill_xp`.
pub const HOSTILE_KILL_XP: i32 = 2;

/// After a player kills something (magic items, feats: Java `MagicEffects.onKill`,
/// `FeatEffects.onKill`).
pub type KillListener = fn(&mut dyn ServerHost, PlayerRef, EntityRef, &str);
/// Once a second per player (Java `MagicEffects.secondTick`, `FeatEffects.secondTick`).
pub type SecondListener = fn(&mut dyn ServerHost, PlayerRef);
/// True for a kill that gives no class XP (Java `BossMinions.givesNothing`).
pub type NoXp = fn(&mut dyn ServerHost, EntityRef) -> bool;

static KILL_LISTENERS: RwLock<Vec<KillListener>> = RwLock::new(Vec::new());
static SECOND_LISTENERS: RwLock<Vec<SecondListener>> = RwLock::new(Vec::new());
static NO_XP: RwLock<Vec<NoXp>> = RwLock::new(Vec::new());
/// Entity id -> type id of things dying this tick (`living_death_post` doesn't carry the type).
static DYING: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);

/// From `living_death`: remember the dying entity's type for [`on_kill`].
pub fn remember_kind(entity: u32, kind: &str) {
    DYING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(entity, kind.to_owned());
}

fn take_kind(entity: u32) -> Option<String> {
    DYING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|m| m.remove(&entity))
}

pub fn add_kill_listener(f: KillListener) {
    KILL_LISTENERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

pub fn add_second_listener(f: SecondListener) {
    SECOND_LISTENERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

/// Boss minions (entities package) give nothing.
pub fn add_no_xp(f: NoXp) {
    NO_XP.write().unwrap_or_else(|e| e.into_inner()).push(f);
}

/// From `living_death_post` (Java `AFTER_DEATH`).
pub fn on_kill(host: &mut dyn ServerHost, event: &LivingDeathPostEvent<'_>) {
    let kind = take_kind(event.entity);
    if event.attacker == 0 || event.attacker == event.entity {
        return;
    }
    let Some(info) = party::player_by_entity(event.attacker) else {
        return;
    };
    let Some(player) = host.player(info.uuid) else {
        return;
    };
    let Some(killed) = host.entity(event.entity) else {
        return;
    };
    let damage_type = event.damage_type;
    let class = super::class_of(host, player.uuid());
    let special = specials::get(class);
    let mut xp = if killed.classification(host) == Some(MobCategory::Monster) {
        HOSTILE_KILL_XP
    } else {
        0
    };
    if let Some(s) = special {
        xp += s.kill_xp(host, player, killed, damage_type);
    }
    let gives_nothing = NO_XP
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .into_iter()
        .any(|f| f(host, killed));
    if !gives_nothing {
        // Split with party members nearby, like vanilla XP; each gets it in their own class.
        party::events::share_xp(host, player, xp, XP_PROGRESSION, &mut |h, p, n| {
            add_xp(h, p, n)
        });
    }
    if let Some(s) = special
        && s.uses_bestiary()
        && s.learns_from(host, killed)
        && let Some(id) = kind
    {
        actions::learn(host, player, &id);
    }
    if let Some(s) = special {
        let progress = current(host, player.uuid());
        s.on_kill(host, player, &progress, killed, damage_type);
    }
    for f in KILL_LISTENERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        f(host, player, killed, damage_type);
    }
}

/// Every second: the class's `second_tick` and the listeners. Attribute bonuses are
/// `attribute_rules`' job.
pub fn second_tick(host: &mut dyn ServerHost) {
    // Deaths that were cancelled (Downed, totems) never reach `on_kill`.
    DYING.lock().unwrap_or_else(|e| e.into_inner()).take();
    for player in util::players(host) {
        let progress = current(host, player.uuid());
        if let Some(s) = specials::get(progress.class) {
            s.second_tick(host, player, &progress);
        }
        for f in SECOND_LISTENERS
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            f(host, player);
        }
    }
}
