//! Grabs and holds (a Mimic's jaws, an Owlbear's hug) and the jump-to-struggle escape (Java `Grapple`,
//! `GrappleClient`), plus the Prone stand-up on jump (Java `ConditionSync.standUp`), which shares the jump press.
//!
//! A creature that holds another calls [`hold`] when the hold starts and [`release`] when it ends. A held
//! creature is Restrained (transient, key [`CONDITION_KEY`] unless given). A held player's client is told
//! (`dndclasses:held`), and while held each jump press sends `dndclasses:struggle`: an escape check with the
//! better of Athletics and Acrobatics against the grab's DC, at most once per [`STRUGGLE_COOLDOWN`] ticks.
//! A success calls the holder's [`Holder::break_free`]. Holds are checked every tick against
//! [`Holder::is_holding`], so a holder that dies or lets go never leaves a creature held.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::{
    ClientHost, EntityRef, PayloadCodec, PayloadId, PlayerRef, Registrar, ServerHost, ToClient,
    ToServer,
};

use super::conditions::{self, Condition, EndReason};
use super::label::Label;
use super::scores::Skill;
use super::{Creature, checks, hud, log, sheet};

pub const STRUGGLE_PAYLOAD: &str = "dndclasses:struggle";
pub const HELD_PAYLOAD: &str = "dndclasses:held";
pub const STAND_UP_PAYLOAD: &str = "dndclasses:stand_up";
/// Minimum ticks between two escape checks by one player.
pub const STRUGGLE_COOLDOWN: u64 = 10;
/// Advantage-filter tag on grab saves and escape checks.
pub const TAG: &str = "grapple";
/// Key of the Restrained condition a hold applies.
pub const CONDITION_KEY: &str = "grapple";
/// Ticks after falling Prone before a player can stand with jump.
pub const STAND_UP_DELAY: i64 = 10;

/// Something holding a creature (implemented by the mobs package).
pub trait Holder: Send + Sync {
    /// Whether it still holds `victim` (alive, not removed, hold not over).
    fn is_holding(&self, host: &mut dyn ServerHost, victim: Creature) -> bool;
    /// The victim won an escape check: let go.
    fn break_free(&self, host: &mut dyn ServerHost, victim: Creature);
    /// The entity doing the holding, recorded as the Restrained source; None for a non-entity holder.
    fn entity(&self) -> Option<EntityRef> {
        None
    }
}

#[derive(Clone)]
struct Hold {
    holder: Arc<dyn Holder>,
    dc: i32,
    name_key: String,
}

#[derive(Clone)]
struct Restraint {
    victim: Creature,
    holder: Arc<dyn Holder>,
    key: String,
}

#[derive(Default)]
struct State {
    /// Victim entity id to who restrains it (players and mobs).
    restrained: HashMap<u32, Restraint>,
    /// Held player uuid to their hold.
    holds: HashMap<u128, Hold>,
    /// Player uuid to the tick of their last escape check.
    last_struggle: HashMap<u128, u64>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

fn same(a: &Arc<dyn Holder>, b: &Arc<dyn Holder>) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

/// `holder` now holds `victim`; a player can struggle against `dc`. `name_key` names the hold in the escape
/// check's result ("Mimic's jaws").
pub fn hold(
    host: &mut dyn ServerHost,
    victim: Creature,
    holder: Arc<dyn Holder>,
    dc: i32,
    name_key: &str,
) {
    hold_with_key(host, victim, holder, dc, name_key, CONDITION_KEY);
}

/// As [`hold`], with the key of the Restrained condition it applies (the Gelatinous Cube uses "engulf").
pub fn hold_with_key(
    host: &mut dyn ServerHost,
    victim: Creature,
    holder: Arc<dyn Holder>,
    dc: i32,
    name_key: &str,
    condition_key: &str,
) {
    restrain(host, victim, holder.clone(), condition_key);
    let Some(uuid) = victim.player else { return };
    let was_held = with(|s| {
        s.holds
            .insert(
                uuid,
                Hold {
                    holder,
                    dc,
                    name_key: name_key.to_string(),
                },
            )
            .is_some()
    });
    if !was_held && let Some(p) = host.player(uuid) {
        send_held(host, p, true);
    }
}

/// The hold on `victim` is over (if `holder` is the one holding it).
pub fn release(host: &mut dyn ServerHost, victim: Creature, holder: &Arc<dyn Holder>) {
    unrestrain(host, victim, holder);
    let Some(uuid) = victim.player else { return };
    let removed = with(|s| {
        if s.holds.get(&uuid).is_some_and(|h| same(&h.holder, holder)) {
            s.holds.remove(&uuid);
            true
        } else {
            false
        }
    });
    if removed && let Some(p) = host.player(uuid) {
        send_held(host, p, false);
    }
}

fn restrain(host: &mut dyn ServerHost, victim: Creature, holder: Arc<dyn Holder>, key: &str) {
    let applied = conditions::of(victim, Condition::Restrained)
        .key(key)
        .transient_instance()
        .source(host, holder.entity())
        .apply(host);
    if applied.is_some() {
        with(|s| {
            s.restrained.insert(
                victim.entity.id(),
                Restraint {
                    victim,
                    holder,
                    key: key.to_string(),
                },
            )
        });
    }
}

fn unrestrain(host: &mut dyn ServerHost, victim: Creature, holder: &Arc<dyn Holder>) {
    let r = with(|s| {
        if s.restrained
            .get(&victim.entity.id())
            .is_some_and(|r| same(&r.holder, holder))
        {
            s.restrained.remove(&victim.entity.id())
        } else {
            None
        }
    });
    if let Some(r) = r {
        drop_condition(host, &r);
    }
}

fn drop_condition(host: &mut dyn ServerHost, r: &Restraint) {
    match r.holder.entity() {
        Some(e) => {
            let uuid = e.uuid(host);
            conditions::remove_from(host, r.victim, Condition::Restrained, uuid);
        }
        None => {
            conditions::remove_key(host, r.victim, Condition::Restrained, &r.key);
        }
    }
}

pub fn is_held(player: u128) -> bool {
    with(|s| s.holds.contains_key(&player))
}

/// A held player pressed jump: an escape check, if the cooldown allows.
pub fn struggle(host: &mut dyn ServerHost, player: PlayerRef) {
    let uuid = player.uuid();
    let Some(hold) = with(|s| s.holds.get(&uuid).cloned()) else {
        return;
    };
    let me = Creature::player(player);
    if !hold.holder.is_holding(host, me) {
        return;
    }
    let now = sheet::now_ticks();
    let ready = with(|s| {
        if s.last_struggle
            .get(&uuid)
            .is_some_and(|t| now.saturating_sub(*t) < STRUGGLE_COOLDOWN)
        {
            false
        } else {
            s.last_struggle.insert(uuid, now);
            true
        }
    });
    if !ready {
        return;
    }
    let skill = escape_skill(host, player);
    let roll = checks::skill(host, player, skill, hold.dc, &[TAG]).roll(host);
    let free = roll.succeeded();
    log(format!(
        "[Grapple] {} struggles against {} ({} vs DC {}): {}",
        me.name(host),
        hold.name_key,
        skill.id(),
        hold.dc,
        if free { "breaks free" } else { "still held" }
    ));
    let key = if free {
        "grapple.dndclasses.escaped"
    } else {
        "grapple.dndclasses.still_held"
    };
    hud::show(
        host,
        player,
        &roll,
        Label::tr_args(key, vec![Label::tr(hold.name_key.clone())]),
    );
    if free {
        hold.holder.break_free(host, me);
        release(host, me, &hold.holder);
    }
}

/// The better of the player's Athletics and Acrobatics (Athletics on a tie).
pub fn escape_skill(host: &mut dyn ServerHost, player: PlayerRef) -> Skill {
    let s = sheet::sheet(host, player);
    if s.check(Skill::Acrobatics) > s.check(Skill::Athletics) {
        Skill::Acrobatics
    } else {
        Skill::Athletics
    }
}

/// A Prone player pressed jump: stands up at least [`STAND_UP_DELAY`] ticks after falling, not while held.
pub fn stand_up(host: &mut dyn ServerHost, player: PlayerRef) {
    let me = Creature::player(player);
    let Some(prone) = conditions::all(me)
        .into_iter()
        .filter(|i| i.condition == Condition::Prone)
        .max_by_key(|i| i.applied_at)
    else {
        return;
    };
    if conditions::has(me, Condition::Restrained)
        || !conditions::can_act(me)
        || !conditions::can_move(me)
    {
        let _ = player.action_bar(host, Label::tr("condition.dndclasses.prone.held").to_text());
        return;
    }
    if me.game_time(host) - prone.applied_at < STAND_UP_DELAY {
        return;
    }
    conditions::end_matching(
        host,
        me,
        |i| i.condition == Condition::Prone,
        EndReason::Removed,
        Some("stood up"),
    );
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    // Holders that let go without calling release (died, removed) free their Restrained victims
    let restrained: Vec<Restraint> = with(|s| s.restrained.values().cloned().collect());
    for r in restrained {
        let alive = r.victim.alive(host);
        if !alive || !r.holder.is_holding(host, r.victim) {
            with(|s| s.restrained.remove(&r.victim.entity.id()));
            if alive {
                drop_condition(host, &r);
            }
        }
    }
    let holds: Vec<(u128, Hold)> = with(|s| s.holds.iter().map(|(k, v)| (*k, v.clone())).collect());
    for (uuid, hold) in holds {
        match host.player(uuid) {
            None => {
                with(|s| s.holds.remove(&uuid));
            }
            Some(p) => {
                if !hold.holder.is_holding(host, Creature::player(p)) {
                    with(|s| s.holds.remove(&uuid));
                    send_held(host, p, false);
                }
            }
        }
    }
    let now = sheet::now_ticks();
    with(|s| {
        s.last_struggle
            .retain(|_, t| now.saturating_sub(*t) <= STRUGGLE_COOLDOWN)
    });
}

/// Drops a player's hold and cooldown; called on disconnect.
pub fn forget(player: u128) {
    with(|s| {
        s.holds.remove(&player);
        s.last_struggle.remove(&player);
    });
}

pub(crate) fn server_stopped() {
    if let Ok(mut g) = STATE.lock() {
        *g = None;
    }
}

// ---------------------------------------------------------------- packets and the client

#[derive(PayloadCodec, Clone, Debug)]
pub struct HeldPacket {
    pub held: bool,
}

#[derive(PayloadCodec, Clone, Debug)]
pub struct JumpPacket {
    pub pressed: bool,
}

static HELD_TOKEN: OnceLock<ToClient<HeldPacket>> = OnceLock::new();
static STRUGGLE_TOKEN: OnceLock<ToServer<JumpPacket>> = OnceLock::new();
static STAND_UP_TOKEN: OnceLock<ToServer<JumpPacket>> = OnceLock::new();
/// Client: whether the server says we're held.
static CLIENT_HELD: AtomicBool = AtomicBool::new(false);
static HINT_PENDING: AtomicBool = AtomicBool::new(false);
static JUMP_WAS_DOWN: AtomicBool = AtomicBool::new(false);

pub(crate) fn register(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let view = payloads.registrar("1");
    let struggle_token = view.optional().play_to_server_typed::<JumpPacket>(
        PayloadId(STRUGGLE_PAYLOAD.into()),
        |_, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?;
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            struggle(host, player);
            Ok(())
        },
    );
    let _ = STRUGGLE_TOKEN.set(struggle_token);
    let stand = view.optional().play_to_server_typed::<JumpPacket>(
        PayloadId(STAND_UP_PAYLOAD.into()),
        |_, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?;
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            stand_up(host, player);
            Ok(())
        },
    );
    let _ = STAND_UP_TOKEN.set(stand);
    let held = view.optional().play_to_client_typed::<HeldPacket>(
        PayloadId(HELD_PAYLOAD.into()),
        |v, _| {
            if v.held && !CLIENT_HELD.load(Ordering::Relaxed) {
                HINT_PENDING.store(true, Ordering::Relaxed);
            }
            CLIENT_HELD.store(v.held, Ordering::Relaxed);
            Ok(())
        },
    );
    let _ = HELD_TOKEN.set(held);
}

fn send_held(host: &mut dyn ServerHost, player: PlayerRef, held: bool) {
    if let Some(t) = HELD_TOKEN.get() {
        let _ = t.send(host, player, &HeldPacket { held });
    }
}

/// Client: a jump press sends a struggle while held and a stand-up while Prone.
pub(crate) fn client_tick(host: &mut dyn ClientHost) {
    let Some(me) = host.local_player() else {
        CLIENT_HELD.store(false, Ordering::Relaxed);
        return;
    };
    if HINT_PENDING.swap(false, Ordering::Relaxed) {
        let _ = host.show_action_bar(Label::tr("grapple.dndclasses.held_hint").to_text());
    }
    // TODO(horizon-api): no read of the vanilla jump key's press count or binding; the default space key's
    // held state is edge-detected instead, so a rebound jump key doesn't struggle or stand up.
    let down = host.is_key_down("key.keyboard.space");
    let pressed = down && !JUMP_WAS_DOWN.swap(down, Ordering::Relaxed);
    if !down {
        JUMP_WAS_DOWN.store(false, Ordering::Relaxed);
    }
    if !pressed || !host.playing() {
        return;
    }
    let prone = conditions::client_mask(host, mod_api::Holder::Player(me.uuid()))
        & Condition::Prone.bit()
        != 0;
    if prone && let Some(t) = STAND_UP_TOKEN.get() {
        let _ = t.send(host, &JumpPacket { pressed: true });
    }
    if CLIENT_HELD.load(Ordering::Relaxed)
        && let Some(t) = STRUGGLE_TOKEN.get()
    {
        let _ = t.send(host, &JumpPacket { pressed: true });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nobody;
    impl Holder for Nobody {
        fn is_holding(&self, _: &mut dyn ServerHost, _: Creature) -> bool {
            false
        }
        fn break_free(&self, _: &mut dyn ServerHost, _: Creature) {}
    }

    #[test]
    fn holders_compare_by_identity() {
        let a: Arc<dyn Holder> = Arc::new(Nobody);
        let b: Arc<dyn Holder> = Arc::new(Nobody);
        assert!(same(&a, &a.clone()));
        assert!(!same(&a, &b));
    }
}
