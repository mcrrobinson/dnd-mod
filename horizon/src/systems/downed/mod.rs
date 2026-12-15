//! The Downed state (Java `classes/Downed/Downed`): a player at 0 HP who rolls death saves instead
//! of dying. See [`events`] for when it happens and [`saves`] for the rolls.
//!
//! The tally lives on the server in memory and in the [`DOWNED`] attachment, which is saved (so a
//! server stop resumes it), synced to the owner (their HUD) and dropped on death.
//!
//! API for other systems: [`down`], [`stabilise`], [`revive`], [`bleed_out`], [`is_downed`],
//! [`is_stable`], [`saves`], [`snapshot`], [`as_healer`].

pub mod events;
pub mod revives;
pub mod saves;
pub mod stabilise;

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, AttributeModifier, AttributeOperation,
    Compound, Holder, Identifier, ModifierLifetime, PlayerRef, ServerHost, SoundSource, Text,
};

use super::{log, party, util};
use crate::core::nbt;

pub use revives::as_healer;

pub const BIT_DOWNED: u8 = 1;
pub const BIT_STABLE: u8 = 2;
/// Ticks between death saves (one 5e round).
pub const SAVE_INTERVAL: i32 = 120;
pub const PASSES_TO_STABLE: i32 = 3;
pub const FAILS_TO_DIE: i32 = 3;
/// A stable player stands up on their own after this many ticks.
pub const STABLE_TICKS: i32 = 600;
/// Holding the power-up key this long gives up.
pub const GIVE_UP_TICKS: i32 = 60;
/// Damage immunity after standing up, so the same blow doesn't down you again.
pub const GRACE_TICKS: u64 = 20;
/// Each type of non-melee damage costs at most one fail per this many ticks.
pub const HAZARD_COOLDOWN: i32 = 30;
/// One attacker's melee hits cost fails at most this often.
pub const MELEE_COOLDOWN: i32 = 10;
/// Movement speed while Downed, on top of vanilla's crawl slowdown.
pub const SPEED_PENALTY: f64 = -0.5;
const SPEED_MODIFIER: &str = "dndclasses:downed";
pub const SOUND_DOWNED: &str = "dndclasses:player.downed";
pub const SOUND_REVIVED: &str = "dndclasses:player.revived";

/// One Downed player's tally (server side).
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub passes: i32,
    pub fails: i32,
    pub stable: bool,
    /// Ticks to the next death save.
    pub next_save: i32,
    /// Ticks until a stable player stands up.
    pub stable_left: i32,
    /// Who downed them (a mob's or player's UUID).
    pub attacker: Option<u128>,
    pub damage_type: String,
    /// Damage type -> ticks until it can cost another fail.
    pub hazard_cooldown: HashMap<String, i32>,
    /// Attacker entity id -> ticks until their melee can cost another fail.
    pub melee_cooldown: HashMap<u32, i32>,
    pub giving_up: bool,
    pub give_up_held: i32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            passes: 0,
            fails: 0,
            stable: false,
            next_save: SAVE_INTERVAL,
            stable_left: 0,
            attacker: None,
            damage_type: "minecraft:generic".into(),
            hazard_cooldown: HashMap::new(),
            melee_cooldown: HashMap::new(),
            giving_up: false,
            give_up_held: 0,
        }
    }
}

/// What the attachment carries: the saved tally and the HUD numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub bits: u8,
    pub passes: i32,
    pub fails: i32,
    /// Ticks to the next save (or to standing up).
    pub ticks_left: i32,
    pub give_up_held: i32,
    pub stable_left: i32,
    pub attacker: Option<u128>,
    pub damage_type: String,
    /// Who is holding use on them, and how far along (HUD only).
    pub helper: String,
    pub helper_ticks: i32,
}

impl Snapshot {
    pub fn downed(&self) -> bool {
        self.bits & BIT_DOWNED != 0
    }
    pub fn stable(&self) -> bool {
        self.bits & BIT_STABLE != 0
    }
}

impl State {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            bits: BIT_DOWNED | if self.stable { BIT_STABLE } else { 0 },
            passes: self.passes,
            fails: self.fails,
            ticks_left: if self.stable {
                self.stable_left
            } else {
                self.next_save
            },
            give_up_held: self.give_up_held,
            stable_left: self.stable_left,
            attacker: self.attacker,
            damage_type: self.damage_type.clone(),
            helper: String::new(),
            helper_ticks: 0,
        }
    }

    fn from_snapshot(s: &Snapshot) -> Self {
        Self {
            passes: s.passes,
            fails: s.fails,
            stable: s.stable(),
            stable_left: s.stable_left,
            attacker: s.attacker,
            damage_type: if s.damage_type.is_empty() {
                "minecraft:generic".into()
            } else {
                s.damage_type.clone()
            },
            ..Self::default()
        }
    }

    /// Adds fails; true when the player should bleed out. A hit knocks a stable player back to
    /// rolling saves.
    pub fn add_fails(&mut self, count: i32) -> bool {
        self.fails = (self.fails + count).min(FAILS_TO_DIE);
        if self.stable {
            self.stable = false;
            self.next_save = SAVE_INTERVAL;
        }
        self.fails >= FAILS_TO_DIE
    }

    /// Adds a pass; true when the player becomes stable.
    pub fn add_pass(&mut self) -> bool {
        self.passes += 1;
        self.passes >= PASSES_TO_STABLE
    }
}

fn encode(s: &Snapshot) -> Result<Compound, AttachmentError> {
    let mut d = Compound::new();
    nbt::put_int(&mut d, "bits", i32::from(s.bits));
    nbt::put_int(&mut d, "passes", s.passes);
    nbt::put_int(&mut d, "fails", s.fails);
    nbt::put_int(&mut d, "ticksLeft", s.ticks_left);
    nbt::put_int(&mut d, "giveUpHeld", s.give_up_held);
    nbt::put_int(&mut d, "stableLeft", s.stable_left);
    if let Some(a) = s.attacker {
        nbt::put_string(&mut d, "attacker", &format!("{a:032x}"));
    }
    nbt::put_string(&mut d, "damageType", &s.damage_type);
    if !s.helper.is_empty() {
        nbt::put_string(&mut d, "helper", &s.helper);
        nbt::put_int(&mut d, "helperTicks", s.helper_ticks);
    }
    Ok(d)
}

fn decode(d: &Compound) -> Result<Snapshot, AttachmentError> {
    Ok(Snapshot {
        bits: nbt::int_or(d, "bits", 0) as u8,
        passes: nbt::int_or(d, "passes", 0),
        fails: nbt::int_or(d, "fails", 0),
        ticks_left: nbt::int_or(d, "ticksLeft", 0),
        give_up_held: nbt::int_or(d, "giveUpHeld", 0),
        stable_left: nbt::int_or(d, "stableLeft", 0),
        attacker: nbt::string(d, "attacker").and_then(|s| u128::from_str_radix(&s, 16).ok()),
        damage_type: nbt::string(d, "damageType").unwrap_or_default(),
        helper: nbt::string(d, "helper").unwrap_or_default(),
        helper_ticks: nbt::int_or(d, "helperTicks", 0),
    })
}

/// The Downed tally (Java persistent `dndDowned` plus the synced DataTracker bits): saved, synced
/// to the owner for the HUD, gone on death.
pub static DOWNED: AttachmentType<Snapshot> = AttachmentType {
    namespace: "dndclasses",
    name: "downed",
    default: Snapshot::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: true,
};

static STATES: Mutex<Option<HashMap<u128, State>>> = Mutex::new(None);
/// Server tick each player's post-revive damage immunity ends.
static GRACE: Mutex<Option<HashMap<u128, u64>>> = Mutex::new(None);

fn with_states<R>(f: impl FnOnce(&mut HashMap<u128, State>) -> R) -> R {
    f(STATES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new))
}

fn with_grace<R>(f: impl FnOnce(&mut HashMap<u128, u64>) -> R) -> R {
    f(GRACE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new))
}

/// The player's state, if Downed (a copy).
pub fn state(player: u128) -> Option<State> {
    with_states(|s| s.get(&player).cloned())
}

/// Edits the player's state, if Downed.
pub fn edit<R>(player: u128, f: impl FnOnce(&mut State) -> R) -> Option<R> {
    with_states(|s| s.get_mut(&player).map(f))
}

// ---- Queries ----

/// Whether the player is Downed (Java `Downed.is`). Needs no host: hooks without one use it too.
pub fn is_downed_now(player: u128) -> bool {
    with_states(|s| s.contains_key(&player))
}

/// Whether the player is Downed.
pub fn is_downed(host: &mut dyn ServerHost, player: u128) -> bool {
    let _ = host;
    is_downed_now(player)
}

/// Whether the Downed player is stable.
pub fn is_stable(host: &mut dyn ServerHost, player: u128) -> bool {
    let _ = host;
    with_states(|s| s.get(&player).is_some_and(|st| st.stable))
}

/// A Downed player's death saves so far: (passes, fails).
pub fn saves(host: &mut dyn ServerHost, player: u128) -> (i32, i32) {
    let _ = host;
    with_states(|s| {
        s.get(&player)
            .map(|st| (st.passes, st.fails))
            .unwrap_or((0, 0))
    })
}

/// The tally for the HUDs, or `None` if not Downed.
pub fn snapshot(player: u128) -> Option<Snapshot> {
    with_states(|s| s.get(&player).map(State::snapshot))
}

/// Passes, fails and seconds to the next save (or to standing up) (Java `Downed.tally`).
pub fn tally(player: u128) -> Option<[i32; 3]> {
    snapshot(player).map(|s| [s.passes, s.fails, (s.ticks_left + 19) / 20])
}

/// True for a moment after standing up: hits are ignored so the same blow can't down you again.
pub fn in_grace(player: u128) -> bool {
    let now = party::now();
    with_grace(|g| g.get(&player).is_some_and(|until| now < *until))
}

fn start_grace(player: u128) {
    let until = party::now() + GRACE_TICKS;
    with_grace(|g| g.insert(player, until));
}

// ---- Listeners ----

/// Called after a player goes Downed with the damage type that downed them (Java
/// `DownedEvents.AFTER_DOWNED`: quests, obstacles, Indomitable reset).
pub type AfterDowned = fn(&mut dyn ServerHost, PlayerRef, &str);
static AFTER_DOWNED: std::sync::RwLock<Vec<AfterDowned>> = std::sync::RwLock::new(Vec::new());

pub fn add_after_downed(f: AfterDowned) {
    AFTER_DOWNED
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

// ---- State changes ----

/// Downs a player: 1 HP, crawling, death saves every 6 s. Does nothing if already Downed.
pub fn down(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    damage_type: &str,
    attacker: Option<u128>,
) {
    if is_downed_now(player.uuid()) {
        return;
    }
    let state = State {
        attacker: attacker.filter(|a| *a != player.uuid()),
        damage_type: damage_type.to_owned(),
        ..State::default()
    };
    with_states(|s| s.insert(player.uuid(), state.clone()));
    if let Some(living) = util::living(host, player) {
        let _ = living.set_health(host, 1.0);
        for effect in ["minecraft:regeneration", "minecraft:absorption"] {
            if let Some(key) = host.effect_key(effect) {
                let _ = living.remove_effect(host, key);
            }
        }
        let _ = living.set_absorption(host, 0.0);
        let _ = living.set_sprinting(host, false);
    }
    // TODO(horizon-api): no stop fall flying / stop using item / closing the open menu, and no
    // forced crawl pose, jump or sprint lock for a Downed player (Java DataTracker mixins).
    let _ = player.entity().stop_riding(host);
    apply(host, player, &state);
    play_at(host, player, SOUND_DOWNED, 1.0, 1.0);
    let line = util::style(util::colored("You're Downed! ", "red"), |s| s.bold = Some(true)).append(util::colored(
        "Death save every 6 s: 3 passes and you're stable, 3 fails and you die. Hold the power-up key to give up.",
        "gray",
    ));
    util::tell(host, player, line);
    let name = util::name(host, player);
    tell_party(
        host,
        player,
        util::colored(format!("{name} is Downed!"), "red"),
    );
    log::info!("[Downed] {name} downed by {damage_type}");
    for f in AFTER_DOWNED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        f(host, player, damage_type);
    }
}

/// Makes a Downed player stable: no more saves; they stand up on their own after 30 s.
pub fn stabilise(host: &mut dyn ServerHost, player: PlayerRef) {
    stabilise_for(host, player, STABLE_TICKS);
}

/// Stabilises with a custom stand-up timer (e.g. a Medicine success).
pub fn stabilise_for(host: &mut dyn ServerHost, player: PlayerRef, stand_up_ticks: i32) {
    let Some(state) = edit(player.uuid(), |st| {
        st.stable = true;
        st.passes = 0;
        st.fails = 0;
        st.stable_left = stand_up_ticks;
        st.clone()
    }) else {
        return;
    };
    apply(host, player, &state);
    let line = util::style(util::colored("You're stable. ", "yellow"), |s| {
        s.bold = Some(true)
    })
    .append(util::colored(
        format!(
            "You'll stand up in {} s, unless you're hit.",
            (stand_up_ticks + 19) / 20
        ),
        "gray",
    ));
    util::tell(host, player, line);
    let name = util::name(host, player);
    tell_party(
        host,
        player,
        util::colored(format!("{name} is stable."), "yellow"),
    );
    log::info!("[Downed] {name} is stable");
}

/// Stands a Downed player up with `health` HP. Does nothing if they aren't Downed.
pub fn revive(host: &mut dyn ServerHost, player: PlayerRef, health: f32) {
    if with_states(|s| s.remove(&player.uuid())).is_none() {
        return;
    }
    release(host, player);
    if let Some(living) = util::living(host, player) {
        let max = living.max_health(host).unwrap_or(20.0);
        let _ = living.set_health(host, health.min(max).max(1.0));
    }
    stand_up_effects(host, player);
    util::tell(
        host,
        player,
        util::style(util::colored("You're back on your feet!", "green"), |s| {
            s.bold = Some(true)
        }),
    );
    let name = util::name(host, player);
    tell_party(
        host,
        player,
        util::colored(format!("{name} is back up."), "green"),
    );
    log::info!("[Downed] {name} stood up");
}

/// Resistance I for 3 s, a moment of damage immunity, and a little fanfare (also Last Stand).
pub fn stand_up_effects(host: &mut dyn ServerHost, player: PlayerRef) {
    start_grace(player.uuid());
    if let (Some(living), Some(key)) = (
        util::living(host, player),
        host.effect_key("minecraft:resistance"),
    ) {
        let _ = living.add_effect(
            host,
            &mod_api::ActiveEffect::new(key, 60, 0, false, true, true),
        );
    }
    play_at(host, player, SOUND_REVIVED, 0.8, 1.0);
    // TODO(horizon-api): heart particles need a registered particle key (`Registrar::particle_key`).
}

/// Players dying from their wounds, so the death hook lets them go.
static BLEEDING: Mutex<Vec<u128>> = Mutex::new(Vec::new());

/// Whether the player is bleeding out right now (the death hook must not down them again).
pub fn bleeding_out(player: u128) -> bool {
    BLEEDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&player)
}

/// The player dies from their wounds with the damage type that downed them. A Totem of Undying
/// in hand still saves them (the game's hurt path pops it).
pub fn bleed_out(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(state) = with_states(|s| s.remove(&player.uuid())) else {
        return;
    };
    release(host, player);
    let name = util::name(host, player);
    log::info!("[Downed] {name} died ({})", state.damage_type);
    let attacker = state.attacker.and_then(|a| entity_by_uuid(host, a));
    BLEEDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(player.uuid());
    // TODO(horizon-api): no direct `die(source)`: hurt for far more than max health with the
    // stored type; an invulnerability window could swallow it, so health is zeroed first.
    let hit = player
        .entity()
        .hurt(host, &state.damage_type, f32::MAX / 4.0, attacker, attacker);
    if hit != Some(true) {
        let _ = player
            .entity()
            .hurt(host, "minecraft:generic_kill", f32::MAX / 4.0, None, None);
    }
    BLEEDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|p| *p != player.uuid());
    if util::living(host, player).and_then(|l| l.alive(host)) == Some(true) {
        // A totem saved them.
        start_grace(player.uuid());
        log::info!("[Downed] {name} was saved by a totem");
    }
}

fn entity_by_uuid(host: &mut dyn ServerHost, uuid: u128) -> Option<mod_api::EntityRef> {
    host.player(uuid).map(|p| p.entity())
}

/// Drops the state without any effect (the player died some other way, or respawned).
pub fn forget(host: &mut dyn ServerHost, player: PlayerRef) {
    with_states(|s| s.remove(&player.uuid()));
    with_grace(|g| g.remove(&player.uuid()));
    release(host, player);
}

/// Clears the synced state and the speed modifier.
fn release(host: &mut dyn ServerHost, player: PlayerRef) {
    let _ = DOWNED.set(host, Holder::Player(player.uuid()), Snapshot::default());
    if let (Some(living), Ok(id)) = (
        util::living(host, player),
        Identifier::parse(SPEED_MODIFIER),
    ) {
        living.remove_attribute_modifier(host, "minecraft:movement_speed", &id);
    }
}

/// Stores the synced state and adds the speed modifier.
fn apply(host: &mut dyn ServerHost, player: PlayerRef, state: &State) {
    let mut snapshot = state.snapshot();
    if let Some(helper) = stabilise::helper_of(player.uuid()).and_then(|h| host.player(h)) {
        snapshot.helper = util::name(host, helper);
        snapshot.helper_ticks =
            (stabilise::progress(helper.uuid()) * stabilise::HOLD_TICKS as f32) as i32;
    }
    if DOWNED.get(host, Holder::Player(player.uuid())).ok() != Some(snapshot.clone()) {
        let _ = DOWNED.set(host, Holder::Player(player.uuid()), snapshot);
    }
    let Some(living) = util::living(host, player) else {
        return;
    };
    let Ok(id) = Identifier::parse(SPEED_MODIFIER) else {
        return;
    };
    let present = living
        .attribute_modifiers(host, "minecraft:movement_speed")
        .is_some_and(|m| m.iter().any(|m| m.id == id));
    if !present {
        let modifier =
            AttributeModifier::new(id, SPEED_PENALTY, AttributeOperation::AddMultipliedTotal);
        living.add_attribute_modifier(
            host,
            "minecraft:movement_speed",
            modifier,
            ModifierLifetime::Transient,
        );
    }
}

/// On join: resumes a state saved by a server stop, with a fresh 6 s timer.
pub fn resume(host: &mut dyn ServerHost, player: PlayerRef) {
    let saved = DOWNED
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or_default();
    if !saved.downed() {
        return;
    }
    if util::living(host, player).and_then(|l| l.alive(host)) != Some(true) {
        let _ = DOWNED.set(host, Holder::Player(player.uuid()), Snapshot::default());
        return;
    }
    let state = State::from_snapshot(&saved);
    with_states(|s| s.insert(player.uuid(), state.clone()));
    if let Some(living) = util::living(host, player) {
        let health = living.health(host).unwrap_or(1.0);
        let _ = living.set_health(host, health.min(1.0));
    }
    apply(host, player, &state);
    util::tell(host, player, util::colored("You're still Downed.", "red"));
    log::info!(
        "[Downed] {} resumed Downed ({} passes, {} fails)",
        util::name(host, player),
        state.passes,
        state.fails
    );
}

/// A new player entity for the same player (leaving the End): keep the state on it.
pub fn reapply(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Some(state) = state(player.uuid()) {
        apply(host, player, &state);
    }
}

/// Adds fails (from a roll or a hit); three and the player bleeds out.
pub fn add_fails(host: &mut dyn ServerHost, player: PlayerRef, count: i32) {
    let Some((dead, state)) = edit(player.uuid(), |st| (st.add_fails(count), st.clone())) else {
        return;
    };
    apply(host, player, &state);
    if dead {
        bleed_out(host, player);
    }
}

pub fn add_pass(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some((stable, state)) = edit(player.uuid(), |st| (st.add_pass(), st.clone())) else {
        return;
    };
    apply(host, player, &state);
    if stable {
        stabilise(host, player);
    }
}

/// Whether the player is holding the give-up key (C2S hold payload).
pub fn set_giving_up(player: u128, holding: bool) {
    edit(player, |st| {
        st.giving_up = holding;
        if !holding {
            st.give_up_held = 0;
        }
    });
}

/// Every server tick: saves, the stable timer, giving up.
pub fn tick(host: &mut dyn ServerHost) {
    let now = party::now();
    let ids: Vec<u128> = with_states(|s| s.keys().copied().collect());
    if ids.is_empty() {
        with_grace(|g| g.retain(|_, until| *until >= now));
        return;
    }
    for id in ids {
        let Some(player) = host.player(id) else {
            continue;
        };
        if util::living(host, player).and_then(|l| l.alive(host)) != Some(true) {
            forget(host, player);
            continue;
        }
        enum Next {
            Nothing,
            GiveUp,
            StandUp,
            Save,
        }
        let next = edit(id, |st| {
            st.hazard_cooldown.retain(|_, v| {
                *v -= 1;
                *v > 0
            });
            st.melee_cooldown.retain(|_, v| {
                *v -= 1;
                *v > 0
            });
            if st.giving_up {
                st.give_up_held += 1;
                if st.give_up_held >= GIVE_UP_TICKS {
                    return Next::GiveUp;
                }
            } else {
                st.give_up_held = 0;
            }
            if st.stable {
                st.stable_left -= 1;
                if st.stable_left <= 0 {
                    return Next::StandUp;
                }
            } else {
                st.next_save -= 1;
                if st.next_save <= 0 {
                    st.next_save = SAVE_INTERVAL;
                    return Next::Save;
                }
            }
            Next::Nothing
        })
        .unwrap_or(Next::Nothing);
        if let Some(living) = util::living(host, player)
            && living.health(host).unwrap_or(0.0) > 1.0
        {
            let _ = living.set_health(host, 1.0);
        }
        if let Some(menu) = player.container_menu(host) {
            // Inventory and container screens stay closed while Downed.
            let _ = menu.close_container(host);
        }
        match next {
            Next::GiveUp => {
                util::tell(
                    host,
                    player,
                    util::colored("You give in to your wounds.", "dark_red"),
                );
                bleed_out(host, player);
            }
            Next::StandUp => {
                revive(host, player, 1.0);
                if let (Some(living), Some(key)) = (
                    util::living(host, player),
                    host.effect_key("minecraft:weakness"),
                ) {
                    let _ = living.add_effect(
                        host,
                        &mod_api::ActiveEffect::new(key, 200, 0, false, true, true),
                    );
                }
            }
            Next::Save => saves::roll_save(host, player),
            Next::Nothing => {}
        }
        // The tally, countdown and give-up hold reach the HUD through the synced attachment.
        if let Some(state) = state(id) {
            apply(host, player, &state);
        }
    }
}

fn play_at(host: &mut dyn ServerHost, player: PlayerRef, sound: &str, volume: f32, pitch: f32) {
    if let (Some(level), Some(pos)) = (player.level(host), player.entity().position(host)) {
        let _ = level.play_sound(host, sound, pos, SoundSource::Players, volume, pitch);
    }
}

/// Tells party members within 256 blocks.
fn tell_party(host: &mut dyn ServerHost, player: PlayerRef, line: Text) {
    for member in party::nearby_members(host, player, 256.0) {
        util::tell(host, member, line.clone());
    }
}

/// The world closed.
pub fn reset() {
    *STATES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *GRACE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    stabilise::reset();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tally_rules() {
        let mut st = State::default();
        assert!(!st.add_pass());
        assert!(!st.add_pass());
        assert!(st.add_pass());
        let mut st = State {
            stable: true,
            ..State::default()
        };
        assert!(!st.add_fails(1));
        assert!(!st.stable);
        assert_eq!(st.next_save, SAVE_INTERVAL);
        assert!(st.add_fails(2));
        assert_eq!(st.fails, FAILS_TO_DIE);
        let mut st = State::default();
        assert!(st.add_fails(5));
        assert_eq!(st.fails, 3);
    }

    #[test]
    fn snapshot_round_trips() {
        let st = State {
            passes: 1,
            fails: 2,
            stable: true,
            stable_left: 77,
            attacker: Some(9),
            ..State::default()
        };
        let snap = st.snapshot();
        assert!(snap.downed() && snap.stable());
        assert_eq!(snap.ticks_left, 77);
        let back = decode(&encode(&snap).unwrap()).unwrap();
        assert_eq!(back, snap);
        let restored = State::from_snapshot(&back);
        assert_eq!(
            (
                restored.passes,
                restored.fails,
                restored.stable,
                restored.attacker
            ),
            (1, 2, true, Some(9))
        );
    }
}
