//! Crypt Sleepers (Java `CryptSleepers`): dormant undead laid in alcoves. A sleeper is any mob with the command
//! tag [`TAG`] and its AI off (`NoAI`). It wakes, for good, when:
//! - a living player who isn't undead-allied comes within [`WAKE_RADIUS`] blocks;
//! - something attacks it (sunlight or drowning don't count);
//! - an obstacle alarm goes off within the alarm's radius.
//!
//! Deathly Escort: a Necromancer is undead-allied, and so is every party member within [`ESCORT_RADIUS`] blocks
//! of one. Creative and spectator players never wake them.

use std::sync::Mutex;

use mod_api::{EntityRef, LevelRef, MobRef, PlayerRef, ServerHost, SoundSource};

use crate::core::DndClass;
use crate::d20::{Creature, sheet};

use super::{At, fx, interactions};

pub const TAG: &str = "dndclasses.sleeper";
pub const WAKE_RADIUS: f64 = 5.0;
pub const ESCORT_RADIUS: f64 = 6.0;
const CHECK_INTERVAL: i64 = 10;

/// (victim, attacker) entity ids from the damage hook, which has no server host; handled next server tick.
static HITS: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

/// From `register`: wakes sleepers on obstacle alarms.
pub(crate) fn register() {
    interactions::on_alarm(on_alarm);
}

pub fn is_sleeper(host: &dyn mod_api::Host, entity: EntityRef) -> bool {
    host.mob(entity).is_some()
        && entity
            .tags(host)
            .is_some_and(|t| t.iter().any(|t| t == TAG))
}

/// Lays `mob` down as a sleeper: no AI, never despawns.
pub fn sleep(host: &mut dyn ServerHost, mob: MobRef) {
    mob.entity().add_tag(host, TAG);
    mob.set_no_ai(host, true);
    mob.set_target(host, None);
    mob.set_persistence_required(host);
}

/// Wakes a sleeper and sets it on `target` if that's a player (not creative or spectating).
pub fn wake(host: &mut dyn ServerHost, level: LevelRef, mob: MobRef, target: Option<EntityRef>) {
    let entity = mob.entity();
    if !is_sleeper(host, entity) || !entity.remove_tag(host, TAG) {
        return;
    }
    mob.set_no_ai(host, false);
    if let Some(t) = target
        && let Some(uuid) = t.uuid(host)
        && let Some(p) = host.player(uuid)
        && !p.is_creative(host).unwrap_or(false)
        && !p.is_spectator(host).unwrap_or(false)
        && let Some(l) = host.living(t)
    {
        mob.set_target(host, Some(l));
    }
    let pos = fx::pos_of(host, entity);
    let height = entity.dimensions(host).map_or(1.8, |d| d[1]);
    fx::burst(
        host,
        level,
        [pos[0], pos[1] + height * 0.6, pos[2]],
        "minecraft:soul",
        8,
        [0.3, 0.4, 0.3],
        0.02,
    );
    fx::sound(
        host,
        level,
        pos,
        "minecraft:entity.zombie.ambient",
        SoundSource::Hostile,
        1.0,
        0.6,
    );
    let kind = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
    fx::log(format!(
        "[Obstacle] crypt sleeper {kind} woke at {:?}",
        fx::block_of(pos)
    ));
}

/// Whether sleepers treat the player as one of their own: a Necromancer, or a party member within
/// [`ESCORT_RADIUS`] blocks of one (Deathly Escort).
pub fn undead_allied(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    if sheet::class_of(host, player.uuid()) == DndClass::Necromancer {
        return true;
    }
    crate::systems::party::nearby_members(host, player, ESCORT_RADIUS)
        .into_iter()
        .any(|m| sheet::class_of(host, m.uuid()) == DndClass::Necromancer)
}

fn mobs_in(host: &mut dyn ServerHost, level: LevelRef, lo: [f64; 3], hi: [f64; 3]) -> Vec<MobRef> {
    let entities = level.entities_in(host, lo, hi).unwrap_or_default();
    entities
        .into_iter()
        .filter(|e| is_sleeper(host, *e))
        .filter_map(|e| host.mob(e))
        .collect()
}

fn on_alarm(host: &mut dyn ServerHost, at: At, radius: i32, cause: Option<PlayerRef>) {
    let r = f64::from(radius);
    let lo = [
        f64::from(at.pos[0]) - r,
        f64::from(at.pos[1]) - r,
        f64::from(at.pos[2]) - r,
    ];
    let hi = [
        f64::from(at.pos[0]) + 1.0 + r,
        f64::from(at.pos[1]) + 1.0 + r,
        f64::from(at.pos[2]) + 1.0 + r,
    ];
    for mob in mobs_in(host, at.level, lo, hi) {
        wake(host, at.level, mob, cause.map(PlayerRef::entity));
    }
}

/// From the incoming-damage hook: something with a causing entity hit `victim`.
pub fn note_damage(victim: i32, attacker: i32) {
    let (Ok(victim), Ok(attacker)) = (u32::try_from(victim), u32::try_from(attacker)) else {
        return;
    };
    if let Ok(mut hits) = HITS.lock()
        && hits.len() < 256
    {
        hits.push((victim, attacker));
    }
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    let hits = HITS
        .lock()
        .map(|mut h| std::mem::take(&mut *h))
        .unwrap_or_default();
    for (victim, attacker) in hits {
        let (Some(v), Some(a)) = (host.entity(victim), host.entity(attacker)) else {
            continue;
        };
        if is_sleeper(host, v)
            && let (Some(mob), Some(level)) = (host.mob(v), v.level(host))
        {
            wake(host, level, mob, Some(a));
        }
    }
    for level in host.levels().list_levels() {
        if fx::now(host, level) % CHECK_INTERVAL != 0 {
            continue;
        }
        for player in fx::players(host, level) {
            if player.is_creative(host).unwrap_or(false)
                || player.is_spectator(host).unwrap_or(false)
                || !Creature::player(player).alive(host)
            {
                continue;
            }
            let (lo, hi) = fx::player_box(host, player);
            let r = WAKE_RADIUS;
            let centre = fx::pos_of(host, player.entity());
            let near: Vec<MobRef> = mobs_in(
                host,
                level,
                [lo[0] - r, lo[1] - r, lo[2] - r],
                [hi[0] + r, hi[1] + r, hi[2] + r],
            )
            .into_iter()
            .filter(|m| fx::dist_sq(fx::pos_of(host, m.entity()), centre) <= r * r)
            .collect();
            if near.is_empty() || undead_allied(host, player) {
                continue;
            }
            for mob in near {
                wake(host, level, mob, Some(player.entity()));
            }
        }
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut h) = HITS.lock() {
        h.clear();
    }
}
