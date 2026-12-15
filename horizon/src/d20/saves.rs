//! Saving throws against monsters, traps and items (Java `SavingThrow`, `SaveResult`, `MobSaveInfo`): d20 + the
//! target's save bonus against a DC, shown on the compact save lane beside the crosshair.
//!
//! ```ignore
//! let r = d20::saves::of(victim, Ability::Dex, 14)
//!     .label("save.dndclasses.fire_breath")   // lane shows "Fire breath (DEX)"; default "DEX save"
//!     .exposure_entity(dragon, "breath", 60)  // one roll per breath, reused for 60 ticks
//!     .halves_damage()
//!     .tags(&["fire"])
//!     .roll(host);
//! victim.hurt(host, "minecraft:mob_attack", r.damage(4.0), ...);
//! if r.failed() { /* the effect a success avoids */ }
//! ```
//!
//! Anti-spam: one roll per exposure inside its window; at most one save packet per player per
//! `THROTTLE_TICKS`, repeats merged into a counter; non-players roll silently with `NON_PLAYER_BONUS`;
//! creative and spectator players roll but see nothing.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{EntityRef, PlayerRef, ServerHost};

use crate::core::Ability;

use super::Creature;
use super::checks;
use super::dice::{Advantage, Bonus, Display, Outcome, Roll, RollBuilder, RollKind};
use super::hud;
use super::label::Label;
use super::scores::save_translation_key;
use super::sheet;

/// Minimum ticks between two save-lane packets to one player.
pub const THROTTLE_TICKS: u64 = 10;
/// Flat save bonus for anything without a character sheet.
pub const NON_PLAYER_BONUS: i32 = 1;
const PRUNE_EVERY_TICKS: u64 = 200;

// ---------------------------------------------------------------- the result

/// What came of a saving throw. Use it to scale what the attack does. A result from the exposure cache
/// (`fresh` false) is the same outcome as the first roll of that exposure.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveResult {
    pub roll: Roll,
    pub halves_damage: bool,
    pub fresh: bool,
    success_damage: f32,
    failure_damage: f32,
    /// The feature that changed the damage multipliers (Evasion) or overruled the save, shown on the lane.
    pub note: Option<Label>,
}

impl SaveResult {
    pub fn new(roll: Roll, halves_damage: bool, fresh: bool) -> Self {
        SaveResult {
            roll,
            halves_damage,
            fresh,
            success_damage: 0.5,
            failure_damage: 1.0,
            note: None,
        }
    }

    pub fn outcome(&self) -> Outcome {
        self.roll.outcome
    }

    /// Success or Critical (natural 20).
    pub fn succeeded(&self) -> bool {
        self.roll.succeeded()
    }

    pub fn failed(&self) -> bool {
        !self.succeeded()
    }

    /// Damage after the save: for a `halves_damage` save, half on a success and full on a failure (or what
    /// `with_damage_multipliers` set); other saves don't change damage.
    pub fn damage(&self, full: f32) -> f32 {
        if !self.halves_damage {
            return full;
        }
        full * if self.succeeded() {
            self.success_damage
        } else {
            self.failure_damage
        }
    }

    /// An effect's duration after the save: half the ticks on a success, all of them on a failure.
    pub fn duration(&self, ticks: i32) -> i32 {
        if self.succeeded() { ticks / 2 } else { ticks }
    }

    /// Other damage multipliers, naming the feature responsible (Evasion: 0 on a success, 0.5 on a failure).
    pub fn with_damage_multipliers(
        mut self,
        on_success: f32,
        on_failure: f32,
        note: Option<Label>,
    ) -> Self {
        self.success_damage = on_success;
        self.failure_damage = on_failure;
        self.note = note;
        self
    }

    /// A failed save turned into a success by something outside the roll (Legendary Resistance).
    pub fn overruled(mut self, note: Label) -> Self {
        self.roll.outcome = Outcome::Success;
        self.note = Some(note);
        self
    }

    fn cached(&self) -> Self {
        SaveResult {
            fresh: false,
            ..self.clone()
        }
    }
}

// ---------------------------------------------------------------- hooks

/// What a pre-roll hook does to the save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreRoll {
    /// The save fails without a roll (lane: "DEX save ✘ auto-fail (Stunned)"); rerolls can't save it.
    AutoFail(Label),
    /// Adds advantage or disadvantage, for players and non-players alike.
    Mode(Advantage, Label),
}

/// Looks at a save before it's rolled (Conditions: STR and DEX auto-fail while Stunned). Asked for every target.
pub type PreRollFn = fn(&mut dyn ServerHost, Creature, Ability, &[String]) -> Option<PreRoll>;
/// Changes a result after the roll, before it's cached and shown (Evasion). Runs for every target.
pub type ResultHookFn = fn(&mut dyn ServerHost, Creature, Ability, SaveResult) -> SaveResult;
/// Gives a player's failed, visible save a second roll (Indomitable): returning a name uses it up; the
/// failed roll is shown under that name and the save is rolled again.
pub type RerollFn = fn(&mut dyn ServerHost, PlayerRef, Ability, &Roll) -> Option<Label>;

static PRE_ROLLS: RwLock<Vec<PreRollFn>> = RwLock::new(Vec::new());
static RESULT_HOOKS: RwLock<Vec<ResultHookFn>> = RwLock::new(Vec::new());
static REROLLS: RwLock<Vec<RerollFn>> = RwLock::new(Vec::new());

pub fn register_pre_roll(f: PreRollFn) {
    if let Ok(mut v) = PRE_ROLLS.write() {
        v.push(f);
    }
}

pub fn register_result_hook(f: ResultHookFn) {
    if let Ok(mut v) = RESULT_HOOKS.write() {
        v.push(f);
    }
}

pub fn register_reroll(f: RerollFn) {
    if let Ok(mut v) = REROLLS.write() {
        v.push(f);
    }
}

fn snapshot<T: Copy>(lock: &RwLock<Vec<T>>) -> Vec<T> {
    lock.read().map(|v| v.clone()).unwrap_or_default()
}

// ---------------------------------------------------------------- state

#[derive(Clone)]
struct CachedExposure {
    result: SaveResult,
    expires_at: i64,
}

struct Pending {
    roll: Roll,
    detail: Label,
    count: i32,
}

#[derive(Default)]
struct Lane {
    last_sent: Option<u64>,
    /// Insertion-ordered by merge key.
    pending: Vec<(String, Pending)>,
}

#[derive(Default)]
struct State {
    /// Target UUID to exposure key (source + ":" + tag) to its result.
    exposures: HashMap<u128, HashMap<String, CachedExposure>>,
    /// Player UUID to their throttle state.
    lanes: HashMap<u128, Lane>,
    /// Target UUID to the game time of its last save (fresh or cached).
    last_save: HashMap<u128, i64>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

// ---------------------------------------------------------------- creature save listings

/// A creature's registered save, so its Study card and its attack use the same numbers (Java
/// `MobSaveInfo.Entry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MobSave {
    pub label_key: String,
    pub ability: Ability,
    pub dc: i32,
    pub halves_damage: bool,
    /// Lang key of what a failure does (the Study card's line), `<key>.failure` on the lane.
    pub effect_key: String,
}

static MOB_SAVES: RwLock<Vec<(String, MobSave)>> = RwLock::new(Vec::new());
/// Reloadable sources (the data-driven rules), listed after the registered entries.
pub type MobSaveProvider = fn(&str) -> Vec<MobSave>;
static MOB_SAVE_PROVIDERS: RwLock<Vec<MobSaveProvider>> = RwLock::new(Vec::new());

/// Registers a creature's save under its entity type id and returns the entry.
pub fn register_mob_save(
    entity_type: &str,
    label_key: &str,
    ability: Ability,
    dc: i32,
    halves_damage: bool,
    effect_key: &str,
) -> MobSave {
    let entry = MobSave {
        label_key: label_key.into(),
        ability,
        dc,
        halves_damage,
        effect_key: effect_key.into(),
    };
    if let Ok(mut v) = MOB_SAVES.write() {
        v.push((entity_type.to_string(), entry.clone()));
    }
    entry
}

pub fn register_mob_save_provider(f: MobSaveProvider) {
    if let Ok(mut v) = MOB_SAVE_PROVIDERS.write() {
        v.push(f);
    }
}

/// Every save listed for an entity type (registered, then providers).
pub fn mob_saves(entity_type: &str) -> Vec<MobSave> {
    let mut out: Vec<MobSave> = MOB_SAVES
        .read()
        .map(|v| {
            v.iter()
                .filter(|(t, _)| t == entity_type)
                .map(|(_, e)| e.clone())
                .collect()
        })
        .unwrap_or_default();
    for p in snapshot(&MOB_SAVE_PROVIDERS) {
        out.extend(p(entity_type));
    }
    out
}

// ---------------------------------------------------------------- the builder

#[derive(Clone, Debug)]
enum ExposureSource {
    Entity(Option<EntityRef>),
    Key(String),
}

/// A saving throw by `target` with an ability against a DC (Java `SavingThrow.Builder`).
#[derive(Clone, Debug)]
pub struct SaveBuilder {
    target: Creature,
    ability: Ability,
    dc: i32,
    label: Option<Label>,
    source: Option<EntityRef>,
    exposure: Option<(ExposureSource, String, i64)>,
    halves_damage: bool,
    tags: Vec<String>,
    advantages: u32,
    disadvantages: u32,
    reroll_natural_ones: bool,
    bonuses: Vec<Bonus>,
    on_success: Option<Label>,
    on_failure: Option<Label>,
    silent: bool,
    secret: bool,
    display: Display,
}

/// Starts a save.
pub fn of(target: Creature, ability: Ability, dc: i32) -> SaveBuilder {
    SaveBuilder {
        target,
        ability,
        dc,
        label: None,
        source: None,
        exposure: None,
        halves_damage: false,
        tags: Vec::new(),
        advantages: 0,
        disadvantages: 0,
        reroll_natural_ones: false,
        bonuses: Vec::new(),
        on_success: None,
        on_failure: None,
        silent: false,
        secret: false,
        display: Display::SaveLane,
    }
}

/// A save from a creature's registered entry (label, ability, DC and half damage from it).
pub fn of_entry(target: Creature, entry: &MobSave) -> SaveBuilder {
    let b = of(target, entry.ability, entry.dc).label(entry.label_key.as_str());
    if entry.halves_damage {
        b.halves_damage()
    } else {
        b
    }
}

/// The plain form other packages asked for: roll and show a save, returning the result.
pub fn roll_save(
    host: &mut dyn ServerHost,
    target: Creature,
    ability: Ability,
    dc: i32,
    tags: &[&str],
) -> SaveResult {
    of(target, ability, dc).tags(tags).roll(host)
}

impl SaveBuilder {
    pub fn dc(mut self, dc: i32) -> Self {
        self.dc = dc;
        self
    }

    /// What the save is against, as a translation key ("Fire breath"); the lane adds the ability.
    pub fn label(mut self, label: impl Into<Label>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Who or what forced the save (and the exposure source when none is given).
    pub fn source(mut self, source: Option<EntityRef>) -> Self {
        self.source = source;
        self
    }

    /// One roll per exposure: calls with the same attacker and tag within `window_ticks` reuse the result.
    pub fn exposure_entity(
        mut self,
        attacker: Option<EntityRef>,
        tag: &str,
        window_ticks: i64,
    ) -> Self {
        self.exposure = Some((
            ExposureSource::Entity(attacker),
            tag.to_string(),
            window_ticks,
        ));
        self
    }

    /// As `exposure_entity` for sources that aren't entities (a trap's block pos).
    pub fn exposure(mut self, source_key: &str, tag: &str, window_ticks: i64) -> Self {
        self.exposure = Some((
            ExposureSource::Key(source_key.to_string()),
            tag.to_string(),
            window_ticks,
        ));
        self
    }

    /// A success halves the damage (`SaveResult::damage`).
    pub fn halves_damage(mut self) -> Self {
        self.halves_damage = true;
        self
    }

    /// Keywords for advantage filters on the sheet ("poison", "fear", "grapple", "trap").
    pub fn tags(mut self, tags: &[&str]) -> Self {
        self.tags = tags.iter().map(|t| t.to_string()).collect();
        self
    }

    pub fn tag_list(mut self, tags: Vec<String>) -> Self {
        self.tags = tags;
        self
    }

    pub fn advantage(mut self) -> Self {
        self.advantages += 1;
        self
    }

    pub fn disadvantage(mut self) -> Self {
        self.disadvantages += 1;
        self
    }

    pub fn advantage_if(self, c: bool) -> Self {
        if c { self.advantage() } else { self }
    }

    pub fn disadvantage_if(self, c: bool) -> Self {
        if c { self.disadvantage() } else { self }
    }

    pub fn mode(self, mode: Advantage) -> Self {
        match mode {
            Advantage::Advantage => self.advantage(),
            Advantage::Disadvantage => self.disadvantage(),
            Advantage::Normal => self,
        }
    }

    /// A named bonus on this save only ("+2 aura").
    pub fn bonus(mut self, label: impl Into<Label>, amount: i32) -> Self {
        self.bonuses.push(Bonus {
            label: label.into(),
            amount,
        });
        self
    }

    pub fn reroll_natural_ones(mut self) -> Self {
        self.reroll_natural_ones = true;
        self
    }

    /// The words after the tick or cross on the lane ("half damage", "not frightened").
    pub fn on_success(mut self, text: impl Into<Label>) -> Self {
        self.on_success = Some(text.into());
        self
    }

    pub fn on_failure(mut self, text: impl Into<Label>) -> Self {
        self.on_failure = Some(text.into());
        self
    }

    /// Roll and log, but show nothing.
    pub fn silent(mut self) -> Self {
        self.silent = true;
        self
    }

    /// Show it on the big d20 panel instead of the save lane (prompted DM saves).
    pub fn main_panel(mut self) -> Self {
        self.display = Display::Main;
        self
    }

    /// Show the total but not the DC or outcome (DM secret rolls).
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    fn exposure_key(&self, host: &mut dyn ServerHost) -> Option<(String, i64)> {
        let (source, tag, window) = self.exposure.as_ref()?;
        let key = match source {
            ExposureSource::Entity(Some(e)) => e
                .uuid(host)
                .map_or("none".to_string(), |u| format!("{u:032x}")),
            ExposureSource::Entity(None) => "none".to_string(),
            ExposureSource::Key(k) => k.clone(),
        };
        Some((format!("{key}:{tag}"), *window))
    }

    /// Whether this target sees saves: a player not in creative or spectator.
    fn visible_player(&self, host: &mut dyn ServerHost) -> Option<PlayerRef> {
        let p = self.target.player_ref(host)?;
        if p.is_creative(host).unwrap_or(false) || p.is_spectator(host).unwrap_or(false) {
            return None;
        }
        Some(p)
    }

    /// Rolls (or reuses the exposure's result), shows it, and returns the result.
    pub fn roll(mut self, host: &mut dyn ServerHost) -> SaveResult {
        let now = self.target.game_time(host);
        let target_id = self.target.uuid(host).unwrap_or(0);
        with_state(|s| s.last_save.insert(target_id, now));
        let exposure = self.exposure_key(host);
        if let Some((key, _)) = &exposure
            && let Some(hit) = with_state(|s| {
                s.exposures
                    .get(&target_id)
                    .and_then(|m| m.get(key))
                    .filter(|c| c.expires_at > now)
                    .map(|c| c.result.cached())
            })
        {
            return hit;
        }
        let mut auto_fail = None;
        for f in snapshot(&PRE_ROLLS) {
            match f(host, self.target, self.ability, &self.tags) {
                Some(PreRoll::AutoFail(reason)) => {
                    auto_fail = Some(reason);
                    break;
                }
                Some(PreRoll::Mode(mode, _)) => self = self.mode(mode),
                None => {}
            }
        }
        if let Some(reason) = auto_fail {
            return self.auto_fail(host, reason, now, target_id, exposure);
        }
        let mut roll = self.roll_die(host);
        if !roll.succeeded()
            && !self.silent
            && let Some(p) = self.visible_player(host)
        {
            roll = self.reroll(host, p, roll);
        }
        let mut result = SaveResult::new(roll, self.halves_damage, true);
        for f in snapshot(&RESULT_HOOKS) {
            result = f(host, self.target, self.ability, result);
        }
        self.cache(&exposure, target_id, now, &result);
        if let Some(p) = self.target.player_ref(host) {
            let detail = self.detail(&result);
            hud::show(host, p, &result.roll, detail);
        }
        result
    }

    fn cache(&self, exposure: &Option<(String, i64)>, target: u128, now: i64, result: &SaveResult) {
        if let Some((key, window)) = exposure {
            with_state(|s| {
                s.exposures.entry(target).or_default().insert(
                    key.clone(),
                    CachedExposure {
                        result: result.clone(),
                        expires_at: now + window,
                    },
                );
            });
        }
    }

    /// A save that fails without a roll: natural 0 on the lane.
    fn auto_fail(
        &self,
        host: &mut dyn ServerHost,
        reason: Label,
        now: i64,
        target: u128,
        exposure: Option<(String, i64)>,
    ) -> SaveResult {
        let hidden = self.silent || self.visible_player(host).is_none();
        let shown = self
            .label
            .clone()
            .unwrap_or_else(|| Label::tr(save_translation_key(self.ability)));
        let roll = Roll {
            label: shown,
            ability: Some(self.ability),
            kind: RollKind::Save,
            natural: 0,
            natural2: 0,
            mode: Advantage::Normal,
            rerolled: 0,
            modifier: 0,
            bonuses: Vec::new(),
            dc: self.dc,
            outcome: Outcome::Failure,
            display: if hidden {
                Display::Silent
            } else {
                self.display
            },
            flags: 0,
        };
        super::log(format!(
            "[D20] {} auto-fail ({}) vs DC {} -> FAILURE",
            roll.label.key_or_text(),
            reason.key_or_text(),
            self.dc
        ));
        let mut result = SaveResult::new(roll.clone(), self.halves_damage, true);
        for f in snapshot(&RESULT_HOOKS) {
            result = f(host, self.target, self.ability, result);
        }
        self.cache(&exposure, target, now, &result);
        if let Some(p) = self.target.player_ref(host) {
            hud::show(
                host,
                p,
                &roll,
                Label::tr_args("save.dndclasses.auto_fail", vec![reason]),
            );
        }
        result
    }

    /// Offers the failed roll to the rerolls; the first to claim it shows it under its own name and rolls again.
    fn reroll(&self, host: &mut dyn ServerHost, player: PlayerRef, failed: Roll) -> Roll {
        for f in snapshot(&REROLLS) {
            if let Some(name) = f(host, player, self.ability, &failed) {
                super::log(format!(
                    "[D20] {}: rerolling save {} ({:?})",
                    name.key_or_text(),
                    failed.natural,
                    failed.outcome
                ));
                let mut shown = failed.clone();
                shown.label = name;
                hud::show(host, player, &shown, Label::tr("save.dndclasses.reroll"));
                return self.roll_die(host);
            }
        }
        failed
    }

    fn roll_die(&self, host: &mut dyn ServerHost) -> Roll {
        let mut hidden = self.silent;
        let mut b = match self.target.player_ref(host) {
            Some(p) => {
                hidden |= self.visible_player(host).is_none();
                let tags: Vec<&str> = self.tags.iter().map(String::as_str).collect();
                checks::save(host, p, self.ability, self.dc, &tags)
            }
            None => {
                hidden = true;
                RollBuilder::new(self.target)
                    .label(save_translation_key(self.ability))
                    .ability(Some(self.ability))
                    .kind(RollKind::Save)
                    .modifier(NON_PLAYER_BONUS)
                    .dc(self.dc)
            }
        };
        if let Some(l) = &self.label {
            b = b.label(l.clone());
        }
        for _ in 0..self.advantages {
            b = b.advantage();
        }
        for _ in 0..self.disadvantages {
            b = b.disadvantage();
        }
        for bonus in &self.bonuses {
            b = b.bonus(bonus.label.clone(), bonus.amount);
        }
        if self.reroll_natural_ones {
            b = b.reroll_natural_ones(true);
        }
        if self.secret {
            b = b.secret();
        }
        let roll = b
            .display(if hidden {
                Display::Silent
            } else {
                self.display
            })
            .roll(host);
        super::log(roll.log_line("save"));
        roll
    }

    fn detail(&self, result: &SaveResult) -> Label {
        if let Some(note) = &result.note {
            if self.halves_damage {
                let part = result.damage(1.0);
                let key = if part <= 0.0 {
                    "no_damage_note"
                } else if part < 1.0 {
                    "half_damage_note"
                } else {
                    "full_damage_note"
                };
                return Label::tr_args(format!("save.dndclasses.effect.{key}"), vec![note.clone()]);
            }
            return note.clone();
        }
        let (custom, halves) = if result.succeeded() {
            (&self.on_success, "save.dndclasses.effect.half_damage")
        } else {
            (&self.on_failure, "save.dndclasses.effect.full_damage")
        };
        match custom {
            Some(t) => t.clone(),
            None if self.halves_damage => Label::tr(halves),
            None => Label::empty(),
        }
    }
}

// ---------------------------------------------------------------- the lane throttle

/// Rows merge when they're the same save with the same outcome.
fn merge_key(roll: &Roll) -> String {
    format!(
        "{}|{:?}|{:?}",
        roll.label.key_or_text(),
        roll.ability,
        roll.outcome
    )
}

/// Sends a save-lane roll, throttled: straight away if the last save packet was at least `THROTTLE_TICKS` ago,
/// otherwise merged with any waiting save of the same label and outcome and sent when the window opens.
pub(crate) fn send_lane(host: &mut dyn ServerHost, player: PlayerRef, roll: &Roll, detail: Label) {
    let now = sheet::now_ticks();
    let send_now = with_state(|s| {
        let lane = s.lanes.entry(player.uuid()).or_default();
        if lane.pending.is_empty()
            && lane
                .last_sent
                .is_none_or(|t| now.saturating_sub(t) >= THROTTLE_TICKS)
        {
            lane.last_sent = Some(now);
            return true;
        }
        let key = merge_key(roll);
        match lane.pending.iter_mut().find(|(k, _)| *k == key) {
            Some((_, p)) => {
                p.roll = roll.clone();
                p.detail = detail.clone();
                p.count += 1;
            }
            None => lane.pending.push((
                key,
                Pending {
                    roll: roll.clone(),
                    detail: detail.clone(),
                    count: 1,
                },
            )),
        }
        false
    });
    if send_now {
        hud::send(host, player, roll, &detail, 1);
    }
}

/// Server tick: flush one waiting row per player whose window has opened; prune old exposures.
pub(crate) fn tick(host: &mut dyn ServerHost) {
    let now = sheet::now_ticks();
    let due: Vec<(u128, Pending)> = with_state(|s| {
        let mut due = Vec::new();
        s.lanes.retain(|uuid, lane| {
            if lane.pending.is_empty() {
                return lane
                    .last_sent
                    .is_some_and(|t| now.saturating_sub(t) <= 20 * 60);
            }
            if lane
                .last_sent
                .is_some_and(|t| now.saturating_sub(t) < THROTTLE_TICKS)
            {
                return true;
            }
            let (_, next) = lane.pending.remove(0);
            lane.last_sent = Some(now);
            due.push((*uuid, next));
            true
        });
        due
    });
    for (uuid, p) in due {
        match host.player(uuid) {
            Some(player) => hud::send(host, player, &p.roll, &p.detail, p.count),
            None => forget(uuid),
        }
    }
    if now.is_multiple_of(PRUNE_EVERY_TICKS) {
        let time = overworld_time(host);
        with_state(|s| {
            for m in s.exposures.values_mut() {
                m.retain(|_, c| c.expires_at > time);
            }
            s.exposures.retain(|_, m| !m.is_empty());
            s.last_save.retain(|_, t| *t >= time - 1);
        });
    }
}

fn overworld_time(host: &mut dyn ServerHost) -> i64 {
    host.players()
        .server_players()
        .first()
        .and_then(|p| p.level(host))
        .and_then(|l| l.game_time(host))
        .unwrap_or(i64::MIN / 2)
}

/// Drops a player's cached exposures and waiting packets; called on disconnect.
pub fn forget(player: u128) {
    with_state(|s| {
        s.exposures.remove(&player);
        s.lanes.remove(&player);
        s.last_save.remove(&player);
    });
}

/// Whether `target` has already made a save (rolled or reused) this tick. The data-driven saves check it so
/// damage or an effect whose own code already rolled a save isn't saved against twice.
pub fn saved_this_tick(host: &mut dyn ServerHost, target: Creature) -> bool {
    let Some(id) = target.uuid(host) else {
        return false;
    };
    let now = target.game_time(host);
    with_state(|s| s.last_save.get(&id).copied()) == Some(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roll(outcome: Outcome) -> Roll {
        Roll {
            label: Label::tr("x"),
            ability: Some(Ability::Dex),
            kind: RollKind::Save,
            natural: 10,
            natural2: 0,
            mode: Advantage::Normal,
            rerolled: 0,
            modifier: 2,
            bonuses: vec![],
            dc: 12,
            outcome,
            display: Display::SaveLane,
            flags: 0,
        }
    }

    #[test]
    fn half_damage_and_duration() {
        let ok = SaveResult::new(roll(Outcome::Success), true, true);
        assert_eq!(ok.damage(4.0), 2.0);
        assert_eq!(ok.duration(101), 50);
        let bad = SaveResult::new(roll(Outcome::Failure), true, true);
        assert_eq!(bad.damage(4.0), 4.0);
        assert_eq!(bad.duration(101), 101);
        let plain = SaveResult::new(roll(Outcome::Success), false, true);
        assert_eq!(plain.damage(4.0), 4.0);
    }

    #[test]
    fn evasion_multipliers() {
        let ok = SaveResult::new(roll(Outcome::Success), true, true)
            .with_damage_multipliers(0.0, 0.5, None);
        assert_eq!(ok.damage(10.0), 0.0);
        let bad = SaveResult::new(roll(Outcome::Failure), true, true)
            .with_damage_multipliers(0.0, 0.5, None);
        assert_eq!(bad.damage(10.0), 5.0);
        let over = bad.overruled(Label::tr("legendary"));
        assert!(over.succeeded());
    }

    #[test]
    fn merge_keys_split_by_outcome() {
        assert_ne!(
            merge_key(&roll(Outcome::Success)),
            merge_key(&roll(Outcome::Failure))
        );
        assert_eq!(
            merge_key(&roll(Outcome::Success)),
            merge_key(&roll(Outcome::Success))
        );
    }
}
