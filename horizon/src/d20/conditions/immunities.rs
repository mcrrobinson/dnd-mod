//! The built-in immunities and the boss rule (Java `ConditionImmunities`): creative and spectator players are
//! immune to everything; bosses to Petrified, Charmed and Frightened, and their Stunned, Paralyzed,
//! Incapacitated, Restrained and Prone are capped at `BOSS_CAP_TICKS`, after which that condition can't land
//! again for `BOSS_SHRUG_TICKS`; undead and anything Petrified to Poisoned; entity type tags
//! `#dndclasses:condition_immune/<id>` add immunities without code.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{EntityRef, ServerHost};

use super::super::Creature;
use super::{Condition, has, register_apply_hook, register_immunity};

pub const BOSS_CAP_TICKS: i32 = 20;
pub const BOSS_SHRUG_TICKS: i64 = 200;

/// Whether a creature is a boss (Java `Boss` interface on the entity class).
pub type BossCheck = fn(&mut dyn ServerHost, Creature) -> bool;
// Set by the entities package (`entities::interop::register`).
static BOSS_CHECK: RwLock<Option<BossCheck>> = RwLock::new(None);

pub fn set_boss_check(f: BossCheck) {
    if let Ok(mut b) = BOSS_CHECK.write() {
        *b = Some(f);
    }
}

pub fn is_boss(host: &mut dyn ServerHost, c: Creature) -> bool {
    c.player.is_none()
        && BOSS_CHECK
            .read()
            .ok()
            .and_then(|b| *b)
            .is_some_and(|f| f(host, c))
}

/// Boss UUID + condition to the game time it can be controlled by that condition again.
static SHRUG_UNTIL: Mutex<Option<HashMap<(u128, Condition), i64>>> = Mutex::new(None);

fn boss_control(c: Condition) -> bool {
    matches!(
        c,
        Condition::Stunned
            | Condition::Paralyzed
            | Condition::Incapacitated
            | Condition::Restrained
            | Condition::Prone
    )
}

/// The tag that makes an entity type immune: `dndclasses:condition_immune/<id>`.
pub fn tag(c: Condition) -> String {
    format!("dndclasses:condition_immune/{}", c.id())
}

fn immunity(
    host: &mut dyn ServerHost,
    target: Creature,
    c: Condition,
    _: Option<EntityRef>,
) -> Option<String> {
    if let Some(p) = target.player_ref(host)
        && (p.is_creative(host).unwrap_or(false) || p.is_spectator(host).unwrap_or(false))
    {
        return Some("condition.dndclasses.immune.creative".into());
    }
    if is_boss(host, target) {
        if matches!(
            c,
            Condition::Petrified | Condition::Charmed | Condition::Frightened
        ) {
            return Some("condition.dndclasses.immune.boss".into());
        }
        let now = target.game_time(host);
        let uuid = target.uuid(host).unwrap_or(0);
        let until = SHRUG_UNTIL
            .lock()
            .ok()
            .and_then(|m| m.as_ref().and_then(|m| m.get(&(uuid, c)).copied()));
        if until.is_some_and(|u| now < u) {
            return Some("condition.dndclasses.immune.shrugs_off".into());
        }
    }
    let kind = target
        .entity
        .kind(host)
        .map(|k| k.id(host))
        .unwrap_or_default();
    if c == Condition::Poisoned {
        if host.entity_type_in_tag(&kind, "minecraft:undead") {
            return Some("condition.dndclasses.immune.undead".into());
        }
        if has(target, Condition::Petrified) {
            return Some("condition.dndclasses.immune.petrified".into());
        }
    }
    if !kind.is_empty() && host.entity_type_in_tag(&kind, &tag(c)) {
        return Some("condition.dndclasses.immune.nature".into());
    }
    None
}

fn boss_cap(
    host: &mut dyn ServerHost,
    target: Creature,
    c: Condition,
    _: Option<EntityRef>,
    ticks: i32,
) -> i32 {
    if !boss_control(c) || !is_boss(host, target) {
        return ticks;
    }
    let now = target.game_time(host);
    let uuid = target.uuid(host).unwrap_or(0);
    if let Ok(mut m) = SHRUG_UNTIL.lock() {
        let m = m.get_or_insert_with(HashMap::new);
        m.retain(|_, t| *t >= now);
        m.insert(
            (uuid, c),
            now + i64::from(BOSS_CAP_TICKS) + BOSS_SHRUG_TICKS,
        );
    }
    if (0..=BOSS_CAP_TICKS).contains(&ticks) {
        ticks
    } else {
        BOSS_CAP_TICKS
    }
}

pub(crate) fn register() {
    register_immunity(immunity);
    register_apply_hook(boss_cap);
    register_apply_hook(boss_cap);
}
