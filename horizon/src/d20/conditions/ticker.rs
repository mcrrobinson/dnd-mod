//! Runs the live conditions once a tick (Java `ConditionTicker`): expiry, repeat saves (and escalation),
//! source-gone checks and the per-condition upkeep in `effects::tick`. Only tracked creatures are walked.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::ServerHost;

use super::super::Creature;
use super::super::label::Label;
use super::super::saves;
use super::{EndReason, Instance};

/// Ticks an `ends_with_source` instance survives its source being gone.
pub const SOURCE_GRACE_TICKS: i64 = 100;
/// Further than this from its source counts as gone.
pub const SOURCE_RANGE: f64 = 64.0;

/// The instance whose repeat save is being rolled right now (Diamond Soul claims only those).
static ROLLING: Mutex<Option<Instance>> = Mutex::new(None);
/// "target|condition|source|key" to the game time its source went missing.
static GONE_SINCE: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);

/// Whether a Downed player's repeat saves pause (the systems package's Downed state).
pub type DownedSource = fn(&mut dyn ServerHost, u128) -> bool;
// TODO(merge): systems — `d20::conditions::ticker::set_downed_source(downed::is)`, and call
// `conditions::end_matching(.., |i| i.condition != Petrified, EndReason::Downed, None)` when a player goes Downed.
static DOWNED: RwLock<Option<DownedSource>> = RwLock::new(None);

pub fn set_downed_source(f: DownedSource) {
    if let Ok(mut d) = DOWNED.write() {
        *d = Some(f);
    }
}

fn is_downed(host: &mut dyn ServerHost, player: u128) -> bool {
    DOWNED
        .read()
        .ok()
        .and_then(|d| *d)
        .is_some_and(|f| f(host, player))
}

/// The condition instance whose repeat save is being rolled right now, or None outside a repeat save.
pub fn rolling_repeat_save() -> Option<Instance> {
    ROLLING.lock().ok().and_then(|r| r.clone())
}

fn gone_key(target: Creature, inst: &Instance) -> String {
    format!(
        "{:?}|{}|{:?}|{}",
        target.player.unwrap_or(u128::from(target.entity.id())),
        inst.condition.id(),
        inst.source,
        inst.key
    )
}

pub(crate) fn forget_gone(target: Creature, inst: &Instance) {
    if let Ok(mut g) = GONE_SINCE.lock()
        && let Some(m) = g.as_mut()
    {
        m.remove(&gone_key(target, inst));
    }
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    super::refresh_player_ids(host);
    for target in super::tracked() {
        if !target.alive(host) {
            // Unloaded or dead: a saved creature is tracked again when it loads (death ends them in living_death).
            if host.living(target.entity).is_none() {
                super::unload(target);
            }
            continue;
        }
        tick_creature(host, target);
    }
}

fn tick_creature(host: &mut dyn ServerHost, target: Creature) {
    let now = target.game_time(host);
    for inst in super::all(target) {
        if !super::contains(target, &inst) {
            continue; // ended by an earlier one this tick (escalation)
        }
        if inst.ends_at >= 0 && now >= inst.ends_at {
            super::end(host, target, &inst, EndReason::Expired, None);
            continue;
        }
        if inst.ends_with_source && source_gone(host, target, &inst, now) {
            super::end(host, target, &inst, EndReason::SourceGone, None);
            continue;
        }
        if let Some(save) = &inst.save
            && now >= save.next_at
        {
            repeat_save(host, target, &inst, now);
        }
    }
    if target.alive(host) {
        super::effects::tick(host, target, now);
    }
}

fn source_gone(host: &mut dyn ServerHost, target: Creature, inst: &Instance, now: i64) -> bool {
    let Some(_) = inst.source else { return false };
    let source = super::resolve(host, inst.source);
    let gone = match source {
        None => true,
        Some(s) => {
            let dead = host.living(s).and_then(|l| l.alive(host)) == Some(false);
            let far = target
                .entity
                .position(host)
                .and_then(|p| s.distance_to_sqr(host, p))
                .is_none_or(|d| d > SOURCE_RANGE * SOURCE_RANGE);
            dead || far
        }
    };
    let key = gone_key(target, inst);
    let mut g = GONE_SINCE.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    if !gone {
        map.remove(&key);
        return false;
    }
    // A hold whose holder is gone ends at once; anything else gets a grace period.
    if inst.transient {
        return true;
    }
    let since = *map.entry(key).or_insert(now);
    now - since >= SOURCE_GRACE_TICKS
}

fn repeat_save(host: &mut dyn ServerHost, target: Creature, inst: &Instance, now: i64) {
    let Some(save) = inst.save.clone() else {
        return;
    };
    let mut next = inst.clone();
    if let Some(s) = next.save.as_mut() {
        s.next_at = now + i64::from(save.every);
    }
    if let Some(p) = target.player
        && is_downed(host, p)
    {
        super::replace(host, target, inst, next); // Downed players' repeat saves pause
        return;
    }
    let source = super::resolve(host, inst.source);
    let outer = ROLLING
        .lock()
        .ok()
        .and_then(|mut r| r.replace(inst.clone()));
    let result = saves::of(target, save.ability, save.dc)
        .label(save.label_key.as_str())
        .source(source)
        .tag_list(save.tags.clone())
        .on_success(Label::tr("condition.dndclasses.save.ends"))
        .on_failure(Label::tr(if save.escalate_to.is_some() {
            "condition.dndclasses.save.worsens"
        } else {
            "condition.dndclasses.save.lasts"
        }))
        .roll(host);
    if let Ok(mut r) = ROLLING.lock() {
        *r = outer;
    }
    if !super::contains(target, inst) {
        return; // a hook ended it while rolling
    }
    if result.succeeded() {
        super::end(host, target, inst, EndReason::Saved, None);
    } else if save.escalate_to.is_some() {
        super::escalate(host, target, inst);
    } else {
        super::replace(host, target, inst, next);
    }
}
