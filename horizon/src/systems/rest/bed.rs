//! Long rests in a bed (Java `BedRest`): sleep for 20 s (or until the night is skipped, once
//! fully asleep). Getting up early or being hurt gives nothing. A tavern room (another package)
//! changes the rule through [`add_rule`].

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, RwLock};

use mod_api::{PlayerRef, ServerHost, Text};

use super::{
    RestKind, RestSource, can_long_rest, can_long_rest_on, clear_session, complete_with, day,
    set_session,
};
use crate::systems::util;

/// Vanilla's "fully asleep" sleep timer.
pub const FULLY_ASLEEP: i32 = 100;
/// 20 s asleep for a long rest.
pub const BED_TICKS: i32 = 20 * 20;
const HUD_EVERY: i32 = 20;

/// What a bed gives (Java `BedRest.Rule`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub source: RestSource,
    pub asleep_ticks: i32,
}

impl Rule {
    pub const BED: Rule = Rule {
        source: RestSource::Bed,
        asleep_ticks: BED_TICKS,
    };
}

/// A special bed's rule, or `None` for an ordinary one (Java `BedRest.BedRule`).
pub type BedRule = fn(&mut dyn ServerHost, PlayerRef, [i32; 3]) -> Option<Rule>;

static RULES: RwLock<Vec<BedRule>> = RwLock::new(Vec::new());

pub fn add_rule(f: BedRule) {
    RULES.write().unwrap_or_else(|e| e.into_inner()).push(f);
}

#[derive(Clone, Copy, Debug)]
struct Session {
    rule: Rule,
    day: i64,
    asleep_ticks: i32,
}

#[derive(Default)]
struct Beds {
    sessions: HashMap<u128, Session>,
    /// Players seen asleep last tick (sleep start and stop are polled).
    sleeping: HashSet<u128>,
}

static BEDS: Mutex<Option<Beds>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Beds) -> R) -> R {
    f(BEDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Beds::default))
}

pub fn is_resting(player: u128) -> bool {
    with(|b| b.sessions.contains_key(&player))
}

fn yellow(text: Text) -> Text {
    util::style(text, |s| s.color = Some("yellow".into()))
}

fn start(host: &mut dyn ServerHost, player: PlayerRef, bed: [i32; 3]) {
    with(|b| b.sessions.remove(&player.uuid()));
    if player.is_spectator(host).unwrap_or(false) {
        return;
    }
    if let Some(refusal) = can_long_rest(host, player) {
        // Vanilla sleeping (and skipping the night) carries on; only the rest is refused.
        util::tell(host, player, yellow(refusal));
        return;
    }
    let mut rule = Rule::BED;
    for f in RULES.read().unwrap_or_else(|e| e.into_inner()).clone() {
        if let Some(r) = f(host, player, bed) {
            rule = r;
            break;
        }
    }
    let today = day(host);
    with(|b| {
        b.sessions.insert(
            player.uuid(),
            Session {
                rule,
                day: today,
                asleep_ticks: 0,
            },
        )
    });
    set_session(host, player, RestKind::Long, 0, rule.asleep_ticks);
}

/// Ends the bed rest, if any; with no reason, says so only if they'd been fully asleep.
pub fn stop(host: &mut dyn ServerHost, player: PlayerRef, reason: Option<&str>) {
    let Some(session) = with(|b| b.sessions.remove(&player.uuid())) else {
        return;
    };
    clear_session(host, player);
    let reason = reason.or((session.asleep_ticks >= FULLY_ASLEEP)
        .then_some("You got up before you'd rested: no long rest."));
    if let Some(reason) = reason {
        util::tell(host, player, util::colored(reason, "yellow"));
    }
}

pub fn tick(host: &mut dyn ServerHost) {
    for player in util::players(host) {
        let living = util::living(host, player);
        let asleep = living.and_then(|l| l.is_sleeping(host)).unwrap_or(false);
        let was = with(|b| {
            if asleep {
                !b.sleeping.insert(player.uuid())
            } else {
                b.sleeping.remove(&player.uuid())
            }
        });
        if asleep && !was {
            let bed = living
                .and_then(|l| l.sleeping_pos(host))
                .unwrap_or_default();
            start(host, player, bed);
        } else if !asleep && was {
            stop(host, player, None);
        }
    }
    let sessions: Vec<(u128, Session)> =
        with(|b| b.sessions.iter().map(|(k, v)| (*k, *v)).collect());
    for (uuid, mut session) in sessions {
        let asleep = host
            .player(uuid)
            .and_then(|p| util::living(host, p))
            .and_then(|l| l.is_sleeping(host));
        let Some(player) = host.player(uuid).filter(|_| asleep == Some(true)) else {
            with(|b| b.sessions.remove(&uuid));
            continue;
        };
        session.asleep_ticks += 1;
        if session.asleep_ticks >= session.rule.asleep_ticks {
            with(|b| b.sessions.remove(&uuid));
            finish(host, player, session);
        } else {
            with(|b| b.sessions.insert(uuid, session));
            if session.asleep_ticks % HUD_EVERY == 0 {
                set_session(
                    host,
                    player,
                    RestKind::Long,
                    session.asleep_ticks,
                    session.rule.asleep_ticks,
                );
            }
        }
    }
}

/// From `sleep_finished_time`: the night is skipped, so everyone fully asleep has rested (Java
/// `BedRest.onSleepersWoken`).
pub fn on_sleepers_woken(host: &mut dyn ServerHost, dimension: &str) {
    for player in util::players(host) {
        if player.dimension(host).map(|d| d.to_string()).as_deref() != Some(dimension) {
            continue;
        }
        let Some(session) = with(|b| b.sessions.get(&player.uuid()).copied()) else {
            continue;
        };
        let asleep = util::living(host, player)
            .and_then(|l| l.is_sleeping(host))
            .unwrap_or(false);
        if asleep && session.asleep_ticks >= FULLY_ASLEEP {
            with(|b| b.sessions.remove(&player.uuid()));
            finish(host, player, session);
        }
    }
}

fn finish(host: &mut dyn ServerHost, player: PlayerRef, session: Session) {
    clear_session(host, player);
    // Re-ask the vetoes for the day the player got into bed: the morning after a skipped night is
    // already the next day.
    if let Some(refusal) = can_long_rest_on(host, player, session.day) {
        util::tell(host, player, yellow(refusal));
        return;
    }
    complete_with(
        host,
        player,
        RestKind::Long,
        session.rule.source,
        &[player],
        session.day,
    );
}

pub fn forget(player: u128) {
    with(|b| {
        b.sessions.remove(&player);
        b.sleeping.remove(&player);
    });
}

pub fn reset() {
    with(|b| *b = Beds::default());
}
