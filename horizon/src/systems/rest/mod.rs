//! Rests (Java `classes/Rest/`): charges, Hit Dice, short rests at a campfire, long rests in a
//! bed or at a party camp.
//!
//! State lives in the [`REST`] attachment (Java persistent `dndRest`); the owner's HUD reads the
//! synced [`REST_VIEW`] (Java `RestSnapshot` / `S2C_REST_STATE`).
//!
//! API for other packages: [`add_after_rest`] (Java `RestEvents.AFTER_REST`), [`add_refusal`]
//! (`RestEvents.ALLOW_REST`), [`add_danger`] (boss fights), [`bed::add_rule`] (`BedRest.RULE`),
//! [`complete`], [`can_short_rest`], [`can_long_rest`], [`try_long_rest`], [`forget_long_rest`],
//! [`charges`], [`hit_dice`], [`camp::use_campfire`] (the Bedroll item), [`is_resting`].

pub mod bed;
pub mod camp;
pub mod charges;
pub mod command;
pub mod hit_dice;
pub mod rules;
pub mod session;

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, LivingIncomingDamageEvent,
    PlayerRef, Registrar, ServerHost, Tag, Text,
};

use super::{downed, lifecycle, log, party, progression, specials, util};
use crate::core::{mana, nbt};

pub const SHORT_RESTS_PER_LONG: i32 = 2;
/// Ticks after a short rest before the next (3 minutes).
pub const SHORT_REST_COOLDOWN: i64 = 3 * 60 * 20;
pub const TICKS_PER_DAY: i64 = 24000;
/// Effects a long rest removes.
const LONG_REST_CLEARS: [&str; 6] = [
    "minecraft:poison",
    "minecraft:wither",
    "minecraft:hunger",
    "minecraft:weakness",
    "minecraft:slowness",
    "minecraft:mining_fatigue",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestKind {
    Short,
    Long,
}

impl RestKind {
    pub fn label(self) -> &'static str {
        match self {
            RestKind::Short => "short rest",
            RestKind::Long => "long rest",
        }
    }
    /// 1 short, 2 long (0 is no session on the wire).
    pub fn wire(self) -> i32 {
        match self {
            RestKind::Short => 1,
            RestKind::Long => 2,
        }
    }
}

/// What gave the rest (Java `RestSource`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestSource {
    Campfire,
    Bed,
    Camp,
    Tavern,
    Admin,
}

// ---- State ----

/// One player's rest bookkeeping (Java `RestState`; `lastStandReadyAt` is
/// `downed::saves::LAST_STAND_READY`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestState {
    /// False until first saved: [`state`] then fills in a full set of charges.
    pub saved: bool,
    pub charges: i32,
    pub temp_charges: i32,
    pub hit_dice_spent: i32,
    pub short_rests_since_long: i32,
    /// Overworld game time the last short rest ended (0: none).
    pub last_short_rest_end: i64,
    /// Overworld day of the last long rest (-1: never).
    pub last_long_rest_day: i64,
    pub trickle_ticks: i32,
    pub wizard_recovery_used: bool,
}

impl Default for RestState {
    fn default() -> Self {
        RestState {
            saved: false,
            charges: 0,
            temp_charges: 0,
            hit_dice_spent: 0,
            short_rests_since_long: 0,
            last_short_rest_end: 0,
            last_long_rest_day: -1,
            trickle_ticks: 0,
            wizard_recovery_used: false,
        }
    }
}

fn long(d: &Compound, key: &str, default: i64) -> i64 {
    match d.get(&key.into()) {
        Some(Tag::Long(v)) => *v,
        Some(Tag::Int(v)) => i64::from(*v),
        _ => default,
    }
}

fn encode(s: &RestState) -> Result<Compound, AttachmentError> {
    let mut d = Compound::new();
    nbt::put_int(&mut d, "charges", s.charges);
    nbt::put_int(&mut d, "tempCharges", s.temp_charges);
    nbt::put_int(&mut d, "hitDiceSpent", s.hit_dice_spent);
    nbt::put_int(&mut d, "shortRestsSinceLong", s.short_rests_since_long);
    d.insert("lastShortRestEnd".into(), Tag::Long(s.last_short_rest_end));
    d.insert("lastLongRestDay".into(), Tag::Long(s.last_long_rest_day));
    nbt::put_int(&mut d, "trickleTicks", s.trickle_ticks);
    nbt::put_int(
        &mut d,
        "wizardRecoveryUsed",
        i32::from(s.wizard_recovery_used),
    );
    Ok(d)
}

fn decode(d: &Compound) -> Result<RestState, AttachmentError> {
    Ok(RestState {
        saved: true,
        charges: nbt::int_or(d, "charges", 0),
        temp_charges: nbt::int_or(d, "tempCharges", 0),
        hit_dice_spent: nbt::int_or(d, "hitDiceSpent", 0),
        short_rests_since_long: nbt::int_or(d, "shortRestsSinceLong", 0),
        last_short_rest_end: long(d, "lastShortRestEnd", 0),
        last_long_rest_day: long(d, "lastLongRestDay", -1),
        trickle_ticks: nbt::int_or(d, "trickleTicks", 0),
        wizard_recovery_used: nbt::int_or(d, "wizardRecoveryUsed", 0) != 0,
    })
}

/// Java persistent `dndRest`: saved, kept through death (ClassLifecycle copied it), not synced.
pub static REST: AttachmentType<RestState> = AttachmentType {
    namespace: "dndclasses",
    name: "rest",
    default: RestState::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: false,
};

/// The player's rest state; a player never saved starts with full charges.
pub fn state(host: &mut dyn ServerHost, player: PlayerRef) -> RestState {
    let mut s = REST
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or_default();
    if !s.saved {
        s.charges = charges::max(host, player);
    }
    s
}

pub fn save(host: &mut dyn ServerHost, player: PlayerRef, mut s: RestState) {
    s.saved = true;
    let _ = REST.set(host, Holder::Player(player.uuid()), s);
}

// ---- Synced view (Java RestSnapshot / RestSync) ----

/// What the owner's HUD and `/dndclass charges` show (Java `RestSnapshot`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestView {
    pub enabled: bool,
    pub charges: i32,
    pub max: i32,
    pub temp: i32,
    /// 0 short, 1 long (`RechargeGroup` ordinal).
    pub group: i32,
    pub hit_dice_left: i32,
    pub hit_dice_max: i32,
    pub die_size: i32,
    pub short_rests_left: i32,
    /// 0 none, 1 short, 2 long.
    pub session_kind: i32,
    pub session_progress: i32,
    pub session_total: i32,
}

impl RestView {
    pub fn group_label(&self) -> &'static str {
        if self.group == 0 {
            "short rest"
        } else {
            "long rest"
        }
    }
}

const VIEW_KEYS: [&str; 11] = [
    "charges",
    "max",
    "temp",
    "group",
    "hitDiceLeft",
    "hitDiceMax",
    "dieSize",
    "shortRestsLeft",
    "sessionKind",
    "sessionProgress",
    "sessionTotal",
];

impl RestView {
    fn ints(&self) -> [i32; 11] {
        [
            self.charges,
            self.max,
            self.temp,
            self.group,
            self.hit_dice_left,
            self.hit_dice_max,
            self.die_size,
            self.short_rests_left,
            self.session_kind,
            self.session_progress,
            self.session_total,
        ]
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn encode_view(v: &RestView) -> Result<Compound, AttachmentError> {
    let mut d = Compound::new();
    nbt::put_int(&mut d, "enabled", i32::from(v.enabled));
    for (key, value) in VIEW_KEYS.iter().zip(v.ints()) {
        nbt::put_int(&mut d, key, value);
    }
    Ok(d)
}

fn decode_view(d: &Compound) -> Result<RestView, AttachmentError> {
    let i = |k: &str| nbt::int_or(d, k, 0);
    Ok(RestView {
        enabled: i("enabled") != 0,
        charges: i("charges"),
        max: i("max"),
        temp: i("temp"),
        group: i("group"),
        hit_dice_left: i("hitDiceLeft"),
        hit_dice_max: i("hitDiceMax"),
        die_size: i("dieSize"),
        short_rests_left: i("shortRestsLeft"),
        session_kind: i("sessionKind"),
        session_progress: i("sessionProgress"),
        session_total: i("sessionTotal"),
    })
}

/// The owner's rest HUD (Java `S2C_REST_STATE`): synced, rebuilt on join.
pub static REST_VIEW: AttachmentType<RestView> = AttachmentType {
    namespace: "dndclasses",
    name: "rest_view",
    default: RestView::default,
    codec: Some(AttachmentCodec {
        encode: encode_view,
        decode: decode_view,
    }),
    copy_on_death: false,
    sync: true,
};

/// Player -> [kind, progress, total] of the rest in progress.
static SESSIONS: Mutex<Option<HashMap<u128, [i32; 3]>>> = Mutex::new(None);

fn with_sessions<R>(f: impl FnOnce(&mut HashMap<u128, [i32; 3]>) -> R) -> R {
    f(SESSIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new))
}

/// Shows a rest in progress on the player's HUD (Java `RestSync.setSession`).
pub fn set_session(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    kind: RestKind,
    progress: i32,
    total: i32,
) {
    with_sessions(|s| s.insert(player.uuid(), [kind.wire(), progress, total]));
    sync(host, player);
}

/// Clears the HUD's rest in progress (Java `RestSync.clearSession`).
pub fn clear_session(host: &mut dyn ServerHost, player: PlayerRef) {
    if with_sessions(|s| s.remove(&player.uuid())).is_some() {
        sync(host, player);
    }
}

/// Java `RestSync.snapshot`.
pub fn view(host: &mut dyn ServerHost, player: PlayerRef) -> RestView {
    let s = state(host, player);
    let class = progression::class_of(host, player.uuid());
    let session = with_sessions(|m| m.get(&player.uuid()).copied()).unwrap_or_default();
    RestView {
        enabled: rules::rests(host, player),
        charges: s.charges,
        max: charges::max(host, player),
        temp: s.temp_charges,
        group: match charges::group(class) {
            specials::RechargeGroup::Short => 0,
            specials::RechargeGroup::Long => 1,
        },
        hit_dice_left: hit_dice::remaining(host, player, &s),
        hit_dice_max: hit_dice::max(host, player),
        die_size: hit_dice::die_size(class),
        short_rests_left: (SHORT_RESTS_PER_LONG - s.short_rests_since_long).max(0),
        session_kind: session[0],
        session_progress: session[1],
        session_total: session[2],
    }
}

/// Pushes the view to the owner if it changed (Java `RestSync.sync`).
pub fn sync(host: &mut dyn ServerHost, player: PlayerRef) {
    let v = view(host, player);
    let holder = Holder::Player(player.uuid());
    if REST_VIEW.get(host, holder).ok() != Some(v) {
        let _ = REST_VIEW.set(host, holder, v);
    }
}

// ---- Events (Java RestEvents) ----

/// After a rest's benefits (Java `RestEvents.AfterRest`).
pub type AfterRest = fn(&mut dyn ServerHost, PlayerRef, RestKind, RestSource);
/// A reason the player can't rest now, or `None` (Java `RestEvents.AllowRest`).
pub type Refusal = fn(&mut dyn ServerHost, PlayerRef, RestKind) -> Option<Text>;
/// A reason resting is dangerous (monsters, a boss fight), or `None`.
pub type Danger = fn(&mut dyn ServerHost, PlayerRef) -> Option<Text>;

static AFTER_REST: RwLock<Vec<AfterRest>> = RwLock::new(Vec::new());
static REFUSALS: RwLock<Vec<Refusal>> = RwLock::new(Vec::new());
static DANGERS: RwLock<Vec<Danger>> = RwLock::new(Vec::new());

pub fn add_after_rest(f: AfterRest) {
    AFTER_REST
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

/// Conditions, dungeons and the like veto rests here.
pub fn add_refusal(f: Refusal) {
    REFUSALS.write().unwrap_or_else(|e| e.into_inner()).push(f);
}

/// Boss fights (entities package) add a danger: it stops short rests and camps from starting.
pub fn add_danger(f: Danger) {
    DANGERS.write().unwrap_or_else(|e| e.into_inner()).push(f);
}

/// The first refusal from the listeners (Java `ALLOW_REST.invoker().refuse`).
pub fn refusal(host: &mut dyn ServerHost, player: PlayerRef, kind: RestKind) -> Option<Text> {
    for f in REFUSALS.read().unwrap_or_else(|e| e.into_inner()).clone() {
        if let Some(reason) = f(host, player, kind) {
            return Some(reason);
        }
    }
    None
}

fn downed_refusal(host: &mut dyn ServerHost, player: PlayerRef, _: RestKind) -> Option<Text> {
    downed::events::rest_refusal(host, player)
}

/// The extra dangers (boss fights) from [`add_danger`].
pub fn extra_danger(host: &mut dyn ServerHost, player: PlayerRef) -> Option<Text> {
    for f in DANGERS.read().unwrap_or_else(|e| e.into_inner()).clone() {
        if let Some(reason) = f(host, player) {
            return Some(reason);
        }
    }
    None
}

// ---- Time ----

/// Overworld game time (Java `server.getOverworld().getTime()`).
pub fn now(host: &dyn ServerHost) -> i64 {
    host.level("minecraft:overworld")
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

/// Overworld day number (Java `GameTime.day(server)`).
pub fn day(host: &dyn ServerHost) -> i64 {
    host.level("minecraft:overworld")
        .and_then(|l| l.day_time(host))
        .unwrap_or(0)
        / TICKS_PER_DAY
}

/// Overworld time of day, 0 to 23999.
pub fn time_of_day(host: &dyn ServerHost) -> i64 {
    // Always the overworld's clock (Java `PartyCamp` passes the overworld), so the Underdark's fixed
    // midnight never applies here.
    host.level("minecraft:overworld")
        .and_then(|l| l.day_time(host))
        .unwrap_or(0)
        .rem_euclid(TICKS_PER_DAY)
}

// ---- Rests ----

/// "m:ss" for a tick count, rounding up to whole seconds.
pub fn format_wait(ticks: i64) -> String {
    let seconds = (ticks + 19) / 20;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Why the player can't short rest now, or `None` (Java `Rests.canShortRest`).
pub fn can_short_rest(host: &mut dyn ServerHost, player: PlayerRef) -> Option<Text> {
    let s = state(host, player);
    if s.short_rests_since_long >= SHORT_RESTS_PER_LONG {
        return Some(Text::literal(format!(
            "You've had {SHORT_RESTS_PER_LONG} short rests: you need a long rest first."
        )));
    }
    if s.last_short_rest_end > 0 {
        let wait = s.last_short_rest_end + SHORT_REST_COOLDOWN - now(host);
        if wait > 0 {
            return Some(Text::literal(format!(
                "You can short rest again in {}",
                format_wait(wait)
            )));
        }
    }
    refusal(host, player, RestKind::Short)
}

/// Why the player can't long rest today, or `None` (Java `Rests.canLongRest`).
pub fn can_long_rest(host: &mut dyn ServerHost, player: PlayerRef) -> Option<Text> {
    let today = day(host);
    can_long_rest_on(host, player, today)
}

/// [`can_long_rest`] for a rest that started on `started_day`.
pub fn can_long_rest_on(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    started_day: i64,
) -> Option<Text> {
    if started_day <= state(host, player).last_long_rest_day {
        return Some(Text::literal("You've already had a long rest today."));
    }
    refusal(host, player, RestKind::Long)
}

/// Gives a long rest if allowed; the refusal otherwise (Java `Rests.tryLongRest`).
pub fn try_long_rest(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    source: RestSource,
) -> Option<Text> {
    let refusal = can_long_rest(host, player);
    if refusal.is_none() {
        complete(host, player, RestKind::Long, source);
    }
    refusal
}

pub fn last_long_rest_day(host: &mut dyn ServerHost, player: PlayerRef) -> i64 {
    state(host, player).last_long_rest_day
}

/// Lets the player long rest again today (`/dndclass rest <player> allow`).
pub fn forget_long_rest(host: &mut dyn ServerHost, player: PlayerRef) {
    let mut s = state(host, player);
    s.last_long_rest_day = -1;
    save(host, player, s);
}

/// Whether a short rest, bed rest or camp is in progress.
pub fn is_resting(player: u128) -> bool {
    session::is_resting(player) || bed::is_resting(player) || camp::in_camp(player)
}

/// Ends the player's short rest in progress, if any, telling them why (Java
/// `RestSession.cancel`).
pub fn cancel_session(host: &mut dyn ServerHost, player: PlayerRef, reason: &str) {
    session::cancel(host, player, Some(reason));
}

/// A rest's benefits, alone (Java `Rests.complete(player, kind, source)`).
pub fn complete(host: &mut dyn ServerHost, player: PlayerRef, kind: RestKind, source: RestSource) {
    let today = day(host);
    complete_with(host, player, kind, source, &[player], today);
}

/// A rest's benefits; `companions` rested together (the player included).
pub fn complete_with(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    kind: RestKind,
    source: RestSource,
    companions: &[PlayerRef],
    started_day: i64,
) {
    let mut s = state(host, player);
    let max = charges::max(host, player);
    let charges_before = s.charges;
    let class = progression::class_of(host, player.uuid());
    let special = specials::get(class);
    let mut hit_dice_line = None;
    let mut hit_dice_back = 0;
    match kind {
        RestKind::Short => {
            let gained = special.map_or(0, |sp| sp.short_rest_charges(host, player, max));
            s.charges = max.min(s.charges + gained.max(0));
            hit_dice_line = hit_dice::spend_on_short_rest(host, player, &mut s);
            s.short_rests_since_long += 1;
            s.last_short_rest_end = now(host);
        }
        RestKind::Long => {
            if let Some(living) = util::living(host, player) {
                let full = living.max_health(host).unwrap_or(20.0);
                living.set_health(host, full);
                for id in LONG_REST_CLEARS {
                    if let Some(key) = host.effect_key(id) {
                        let _ = living.remove_effect(host, key);
                    }
                }
            }
            s.charges = max;
            hit_dice_back = hit_dice::restore_on_long_rest(host, player, &mut s);
            s.short_rests_since_long = 0;
            s.wizard_recovery_used = false;
            s.last_long_rest_day = s.last_long_rest_day.max(started_day);
        }
    }
    let charges_after = s.charges;
    save(host, player, s);
    mana::set(host, player.uuid(), mana::MANA_ICONS);
    if kind == RestKind::Short
        && let Some(sp) = special
    {
        sp.on_short_rest(host, player, companions);
    }
    let mut detail = String::from(if kind == RestKind::Long {
        "health, mana"
    } else {
        "mana restored"
    });
    if kind == RestKind::Long {
        detail.push_str(if max > 0 {
            " and charges restored"
        } else {
            " restored"
        });
        if hit_dice_back > 0 {
            detail.push_str(&format!(
                ", {hit_dice_back} Hit {} back",
                if hit_dice_back == 1 { "Die" } else { "Dice" }
            ));
        }
    } else if max > 0 && rules::rests(host, player) {
        let back = charges_after - charges_before;
        detail.push_str(&format!(
            ", {back} charge{} back",
            if back == 1 { "" } else { "s" }
        ));
    }
    let summary = util::colored(
        if kind == RestKind::Short {
            "Short rest: "
        } else {
            "Long rest: "
        },
        "gold",
    )
    .append(util::colored(detail, "yellow"));
    util::tell(host, player, summary);
    if let Some(line) = hit_dice_line {
        util::tell(host, player, line);
    }
    sync(host, player);
    for f in AFTER_REST.read().unwrap_or_else(|e| e.into_inner()).clone() {
        f(host, player, kind, source);
    }
}

// ---- Wiring ----

/// From `systems::register`.
pub fn register(r: &mut dyn Registrar) {
    rules::register(r);
    session::register(r);
    command::register();
    add_refusal(downed_refusal);
    lifecycle::add_class_change_listener(charges::on_class_change);
}

/// Players hurt this tick (from the host-less damage hook).
static HURT: Mutex<Vec<u128>> = Mutex::new(Vec::new());

/// From `living_incoming_damage` once nothing cancelled it: hurt players stop resting.
pub fn incoming_damage(event: &LivingIncomingDamageEvent<'_>) {
    if event.container.new_damage() <= 0.0 {
        return;
    }
    if let Some(victim) = party::player_by_entity(event.entity as u32)
        && is_resting(victim.uuid)
    {
        HURT.lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(victim.uuid);
    }
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let hurt = std::mem::take(&mut *HURT.lock().unwrap_or_else(|e| e.into_inner()));
    for uuid in hurt {
        let Some(player) = host.player(uuid) else {
            continue;
        };
        session::cancel(host, player, Some("you were hurt"));
        bed::stop(host, player, Some("You were woken up: no long rest."));
        if !camp::ambushed(uuid) {
            camp::leave(host, player, Some("you were hurt"));
        }
    }
    session::tick(host, tick);
    bed::tick(host);
    camp::tick(host, tick);
    if tick.is_multiple_of(20) {
        charges::trickle_second(host);
        for player in util::players(host) {
            sync(host, player);
        }
    }
}

pub fn on_join(host: &mut dyn ServerHost, player: PlayerRef) {
    sync(host, player);
}

pub fn on_respawned(host: &mut dyn ServerHost, player: PlayerRef) {
    sync(host, player);
}

pub fn on_logout(host: &mut dyn ServerHost, player: PlayerRef) {
    charges::flush_trickle(host, player);
    session::forget(player.uuid());
    bed::forget(player.uuid());
    camp::forget(player.uuid());
    with_sessions(|s| s.remove(&player.uuid()));
    log::debug!("[Rest] forgot {}", player.uuid());
}

pub fn on_server_stopping(host: &mut dyn ServerHost) {
    charges::flush_all_trickle(host);
}

pub fn on_server_stopped() {
    session::reset();
    bed::reset();
    camp::reset();
    with_sessions(HashMap::clear);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits() {
        assert_eq!(format_wait(3600), "3:00");
        assert_eq!(format_wait(1), "0:01");
        assert_eq!(format_wait(1221), "1:02");
    }

    #[test]
    fn state_round_trip() {
        let s = RestState {
            saved: true,
            charges: 3,
            temp_charges: 1,
            hit_dice_spent: 2,
            short_rests_since_long: 1,
            last_short_rest_end: 123_456_789_012,
            last_long_rest_day: 7,
            trickle_ticks: 40,
            wizard_recovery_used: true,
        };
        assert_eq!(decode(&encode(&s).unwrap()).unwrap(), s);
        let v = RestView {
            enabled: true,
            charges: 2,
            max: 4,
            session_kind: 1,
            session_total: 600,
            ..Default::default()
        };
        assert_eq!(decode_view(&encode_view(&v).unwrap()).unwrap(), v);
    }
}
