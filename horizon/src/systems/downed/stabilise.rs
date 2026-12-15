//! Helping a Downed player by holding right-click on them (Java `Stabilise`). The client sends
//! `dndclasses:downed_help_hold` with the target's entity id while use is held on a player (-1
//! when it stops); the server checks distance, line of sight and the helper's hand every tick
//! and counts 60 ticks (faster for a party Healer).
//!
//! - On an unstable player: they're stable, and the helper rolls Medicine (DC 15). A success
//!   means they stand up in 10 s instead of 30 s.
//! - On a stable player: help up, they stand up with 4 HP.
//!
//! Interrupted if the helper lets go, looks away, moves out of range, takes damage or is Downed.
//! The player who downed you (PvP) can't stabilise you.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, PlayerRef, ServerHost,
    SoundSource, Text,
};

use crate::core::nbt;

use super::revives::APPLE_HP;
use super::saves::{self, Advantage};
use super::{STABLE_TICKS, is_downed_now, revive, stabilise_for, state};
use crate::systems::party::{self, synergies};
use crate::systems::{log, util};

pub const HOLD_TICKS: i32 = 60;
pub const RANGE: f64 = 3.5;
pub const MEDICINE_DC: i32 = 15;
/// A stable player's stand-up timer after a Medicine success.
pub const MEDICINE_STABLE_TICKS: i32 = 200;

/// What a helper's HUD shows: who they're helping, whether that player is stable, and the
/// progress in ticks (Java `DownedHudSync` helping flag). Synced to the helper.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Helping {
    pub target: String,
    pub stable: bool,
    pub ticks: i32,
}

fn encode(h: &Helping) -> Result<Compound, AttachmentError> {
    let mut d = Compound::new();
    nbt::put_string(&mut d, "target", &h.target);
    nbt::put_int(&mut d, "stable", i32::from(h.stable));
    nbt::put_int(&mut d, "ticks", h.ticks);
    Ok(d)
}

fn decode(d: &Compound) -> Result<Helping, AttachmentError> {
    Ok(Helping {
        target: nbt::string(d, "target").unwrap_or_default(),
        stable: nbt::int_or(d, "stable", 0) != 0,
        ticks: nbt::int_or(d, "ticks", 0),
    })
}

pub static HELPING: AttachmentType<Helping> = AttachmentType {
    namespace: "dndclasses",
    name: "helping",
    default: Helping::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: true,
};

fn show_helping(host: &mut dyn ServerHost, helper: u128, view: Helping) {
    if HELPING.get(host, Holder::Player(helper)).ok() != Some(view.clone()) {
        let _ = HELPING.set(host, Holder::Player(helper), view);
    }
}

#[derive(Clone, Copy, Debug)]
struct Hold {
    target: u128,
    ticks: i32,
    /// The helper's health when the hold started or last ticked (a drop interrupts).
    health: f32,
}

#[derive(Default)]
struct Holds {
    holds: HashMap<u128, Hold>,
    /// The target each helper just finished with: they let go before helping them again.
    done: HashMap<u128, u128>,
}

static HOLDS: Mutex<Option<Holds>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Holds) -> R) -> R {
    f(HOLDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Holds::default))
}

/// The helper's progress on their current target, 0 to 1, or -1 if they aren't helping anyone.
pub fn progress(helper: u128) -> f32 {
    with(|h| {
        h.holds
            .get(&helper)
            .map(|h| h.ticks as f32 / HOLD_TICKS as f32)
            .unwrap_or(-1.0)
    })
}

/// Who the helper is holding use on, if anyone.
pub fn target(helper: u128) -> Option<u128> {
    with(|h| h.holds.get(&helper).map(|h| h.target))
}

/// The helper furthest along on this Downed player.
pub fn helper_of(target: u128) -> Option<u128> {
    with(|h| {
        h.holds
            .iter()
            .filter(|(_, hold)| hold.target == target)
            .max_by_key(|(_, hold)| hold.ticks)
            .map(|(id, _)| *id)
    })
}

/// The C2S hold payload.
pub fn set_holding(host: &mut dyn ServerHost, helper: PlayerRef, target_id: i32) {
    let hold = with(|h| h.holds.get(&helper.uuid()).copied());
    let target = if target_id < 0 {
        None
    } else {
        party::player_by_entity(target_id as u32).and_then(|p| host.player(p.uuid))
    };
    let Some(target) = target else {
        with(|h| h.done.remove(&helper.uuid()));
        if let Some(hold) = hold {
            interrupt(host, helper, hold, Some("You let go."));
        }
        return;
    };
    if hold.is_some_and(|h| h.target == target.uuid()) {
        return;
    }
    if with(|h| h.done.get(&helper.uuid()) == Some(&target.uuid())) {
        return;
    }
    with(|h| h.done.remove(&helper.uuid()));
    if let Some(hold) = hold {
        interrupt(host, helper, hold, None);
    }
    if let Some(refusal) = refusal(host, helper, target) {
        if !refusal.is_empty() {
            util::action_bar(host, helper, util::colored(refusal, "gray"));
        }
        return;
    }
    let health = util::living(host, helper)
        .and_then(|l| l.health(host))
        .unwrap_or(0.0);
    with(|h| {
        h.holds.insert(
            helper.uuid(),
            Hold {
                target: target.uuid(),
                ticks: 0,
                health,
            },
        )
    });
    let (a, b) = (util::name(host, helper), util::name(host, target));
    log::info!("[Downed] {a} starts helping {b}");
    let rate = synergies::stabilise_rate(host, helper, target.uuid());
    if rate > 1 {
        log::info!(
            "[Party] Triage: {a} helps {b} {rate}x as fast ({} ticks)",
            (HOLD_TICKS + rate - 1) / rate
        );
    }
}

/// Why the helper can't help the target right now (empty: silently), or `None` if they can.
fn refusal(host: &mut dyn ServerHost, helper: PlayerRef, target: PlayerRef) -> Option<String> {
    if target.uuid() == helper.uuid() || !is_downed_now(target.uuid()) {
        return Some(String::new());
    }
    if is_downed_now(helper.uuid())
        || util::living(host, helper).and_then(|l| l.alive(host)) != Some(true)
        || helper.is_spectator(host) == Some(true)
    {
        return Some("You can't help anyone right now.".into());
    }
    let name = util::name(host, target);
    if state(target.uuid()).is_some_and(|s| s.attacker == Some(helper.uuid())) {
        return Some(format!("You downed {name}: you won't help them up."));
    }
    // TODO(horizon-api): Java refuses when the main hand item has a use action (food, bows...);
    // there's no use-action query, so only an empty hand counts.
    let living = util::living(host, helper)?;
    if living
        .hand_item(host, mod_api::Hand::Main)
        .is_some_and(|s| s.count() > 0)
    {
        return Some(format!("Empty your hand to help {name}."));
    }
    let close = party::distance_sq(host, helper, target).is_some_and(|d| d <= RANGE * RANGE);
    if !close || living.has_line_of_sight(host, target.entity()) != Some(true) {
        return Some(format!("Too far to help {name}."));
    }
    None
}

pub fn tick(host: &mut dyn ServerHost) {
    step(host);
    for player in util::players(host) {
        let hold = with(|h| h.holds.get(&player.uuid()).copied());
        let view = match hold.and_then(|hold| host.player(hold.target).map(|t| (hold, t))) {
            Some((hold, target)) => Helping {
                target: util::name(host, target),
                stable: super::is_stable(host, target.uuid()),
                ticks: hold.ticks,
            },
            None => Helping::default(),
        };
        show_helping(host, player.uuid(), view);
    }
}

fn step(host: &mut dyn ServerHost) {
    let holds: Vec<(u128, Hold)> = with(|h| h.holds.iter().map(|(k, v)| (*k, *v)).collect());
    for (helper_id, hold) in holds {
        let (Some(helper), Some(target)) = (host.player(helper_id), host.player(hold.target))
        else {
            with(|h| h.holds.remove(&helper_id));
            continue;
        };
        if !is_downed_now(target.uuid()) || party::distance_sq(host, helper, target).is_none() {
            with(|h| h.holds.remove(&helper_id));
            continue;
        }
        // Java checks `hurtTime > 0`; a health drop since the last tick stands in.
        let health = util::living(host, helper)
            .and_then(|l| l.health(host))
            .unwrap_or(0.0);
        if health < hold.health {
            interrupt(host, helper, hold, Some("Interrupted: you were hit."));
            continue;
        }
        if let Some(refusal) = refusal(host, helper, target) {
            let message = if refusal.is_empty() {
                None
            } else {
                Some(format!("Interrupted. {refusal}"))
            };
            interrupt(host, helper, hold, message.as_deref());
            continue;
        }
        let rate = synergies::stabilise_rate(host, helper, target.uuid());
        let ticks = (hold.ticks + rate).min(HOLD_TICKS);
        let stable = super::is_stable(host, target.uuid());
        if ticks >= HOLD_TICKS {
            with(|h| {
                h.holds.remove(&helper_id);
                h.done.insert(helper_id, target.uuid());
            });
            complete(host, helper, target, stable);
            continue;
        }
        with(|h| {
            h.holds.insert(
                helper_id,
                Hold {
                    ticks,
                    health,
                    ..hold
                },
            )
        });
    }
}

fn complete(host: &mut dyn ServerHost, helper: PlayerRef, target: PlayerRef, stable: bool) {
    if let (Some(level), Some(pos)) = (target.level(host), target.entity().position(host)) {
        let _ = level.play_sound(
            host,
            "minecraft:item.armor.equip_leather",
            pos,
            SoundSource::Players,
            1.0,
            1.0,
        );
    }
    let (helper_name, target_name) = (util::name(host, helper), util::name(host, target));
    if stable {
        log::info!("[Downed] {helper_name} helped {target_name} up");
        revive(host, target, APPLE_HP);
        util::action_bar(
            host,
            helper,
            util::colored(format!("You help {target_name} up."), "green"),
        );
        return;
    }
    // TODO(merge): d20 — Java rolls `SkillCheck.builder(helper, Skill.MEDICINE, 15)` with the
    // helper's Wisdom modifier and proficiency; this is a flat d20.
    let r = saves::roll(host, helper, MEDICINE_DC, Advantage::Normal);
    let quick = r.outcome.succeeded();
    let detail = if quick {
        format!(
            "{target_name} stands up in {} s",
            MEDICINE_STABLE_TICKS / 20
        )
    } else {
        format!("{target_name} is stable")
    };
    saves::show(
        host,
        helper,
        "skill.dndclasses.medicine",
        r,
        Text::literal(detail),
    );
    log::info!(
        "[Downed] {helper_name} stabilised {target_name} (Medicine {:?})",
        r.outcome
    );
    stabilise_for(
        host,
        target,
        if quick {
            MEDICINE_STABLE_TICKS
        } else {
            STABLE_TICKS
        },
    );
}

fn interrupt(host: &mut dyn ServerHost, helper: PlayerRef, hold: Hold, message: Option<&str>) {
    with(|h| h.holds.remove(&helper.uuid()));
    if hold.ticks > 0
        && let Some(m) = message
    {
        util::action_bar(host, helper, util::colored(m, "gray"));
    }
    log::info!(
        "[Downed] {} stopped helping after {} ticks{}",
        util::name(host, helper),
        hold.ticks,
        message.map(|m| format!(": {m}")).unwrap_or_default()
    );
}

/// Disconnect.
pub fn forget(player: u128) {
    with(|h| {
        h.holds.remove(&player);
        h.done.remove(&player);
    });
}

pub fn reset() {
    *HOLDS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
