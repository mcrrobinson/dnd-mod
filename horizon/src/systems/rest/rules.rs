//! The rests and death saves game rules (Java `Rest/DndRules`), in the `dndclasses:dnd` category.

use std::sync::OnceLock;

use mod_api::{BoolGameRuleKey, IntGameRuleKey, PlayerRef, Registrar, ServerHost};

use crate::systems::lifecycle::RULE_CATEGORY;
use crate::systems::log;

static RESTS: OnceLock<BoolGameRuleKey> = OnceLock::new();
static CHARGE_TRICKLE_MINUTES: OnceLock<IntGameRuleKey> = OnceLock::new();
static DEATH_SAVES: OnceLock<IntGameRuleKey> = OnceLock::new();
static LAST_STAND: OnceLock<BoolGameRuleKey> = OnceLock::new();
static PVP_DOWNED: OnceLock<BoolGameRuleKey> = OnceLock::new();

/// Declares `dndclasses:dnd_rests`, `dnd_charge_trickle_minutes`, `dnd_death_saves`,
/// `dnd_last_stand` and `dnd_pvp_downed` (Java `dndRests`, `dndChargeTrickleMinutes`,
/// `dndDeathSaves`, `dndLastStand`, `dndPvpDowned`). Call after `lifecycle::register`.
pub fn register(r: &mut dyn Registrar) {
    let bool_rule =
        |r: &mut dyn Registrar, id: &str, default: bool, slot: &OnceLock<BoolGameRuleKey>| match r
            .game_rule_bool(id, RULE_CATEGORY, default)
        {
            Ok(key) => {
                let _ = slot.set(key);
            }
            Err(e) => log::error!("{id} game rule: {e:?}"),
        };
    let int_rule = |r: &mut dyn Registrar,
                    id: &str,
                    default: i32,
                    min: i32,
                    max: i32,
                    slot: &OnceLock<IntGameRuleKey>| {
        match r.game_rule_int(id, RULE_CATEGORY, default, min, max) {
            Ok(key) => {
                let _ = slot.set(key);
            }
            Err(e) => log::error!("{id} game rule: {e:?}"),
        }
    };
    bool_rule(r, "dnd_rests", true, &RESTS);
    int_rule(
        r,
        "dnd_charge_trickle_minutes",
        10,
        0,
        1440,
        &CHARGE_TRICKLE_MINUTES,
    );
    int_rule(r, "dnd_death_saves", 1, 0, 2, &DEATH_SAVES);
    bool_rule(r, "dnd_last_stand", true, &LAST_STAND);
    bool_rule(r, "dnd_pvp_downed", true, &PVP_DOWNED);
}

fn read_bool(
    host: &dyn ServerHost,
    player: PlayerRef,
    key: &OnceLock<BoolGameRuleKey>,
    default: bool,
) -> bool {
    match (key.get(), player.level(host)) {
        (Some(k), Some(level)) => level.game_rule_bool(host, *k).unwrap_or(default),
        _ => default,
    }
}

fn read_int(
    host: &dyn ServerHost,
    player: PlayerRef,
    key: &OnceLock<IntGameRuleKey>,
    default: i32,
) -> i32 {
    match (key.get(), player.level(host)) {
        (Some(k), Some(level)) => level.game_rule_int(host, *k).unwrap_or(default),
        _ => default,
    }
}

/// Charges gate major actives and rests restore them.
pub fn rests(host: &dyn ServerHost, player: PlayerRef) -> bool {
    read_bool(host, player, &RESTS, true)
}

/// Real minutes alive per free charge; 0 turns the trickle off.
pub fn charge_trickle_minutes(host: &dyn ServerHost, player: PlayerRef) -> i32 {
    read_int(host, player, &CHARGE_TRICKLE_MINUTES, 10)
}

/// 0 off, 1 Downed when a party member is near (default), 2 Downed when any player is near.
pub fn death_saves(host: &dyn ServerHost, player: PlayerRef) -> i32 {
    read_int(host, player, &DEATH_SAVES, 1)
}

/// Solo players get one Last Stand roll instead of dying.
pub fn last_stand(host: &dyn ServerHost, player: PlayerRef) -> bool {
    read_bool(host, player, &LAST_STAND, true)
}

/// Players downed by another player go Downed instead of dying.
pub fn pvp_downed(host: &dyn ServerHost, player: PlayerRef) -> bool {
    read_bool(host, player, &PVP_DOWNED, true)
}
