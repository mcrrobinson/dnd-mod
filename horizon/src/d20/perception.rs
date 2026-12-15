//! Passive and active Perception (Java `PerceptionService`, `Perception`, `Perceivable`, `TrapSense`).
//!
//! The Search/Study key (`key.dnd-classes.study`, V) sends `dndclasses:study` with the creature under the client's
//! crosshair (or -1). The server asks the target handlers in order (Study registers one); if none takes it, or
//! there is no creature, the player Searches: a Perception roll on a `SEARCH_COOLDOWN` cooldown that reveals every
//! `Perceivable` within `SEARCH_RANGE` blocks whose DC the total meets (natural 20 finds all, natural 1 nothing).
//!
//! Things to notice are `hide` registrations (a block or an entity) plus whatever the registered providers report
//! (obstacles, mimics, dungeon traps: Horizon has no "block entity implements an interface" lookup).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use mod_api::{
    ClientHost, CrosshairTarget, EntityRef, LevelRef, PayloadCodec, PayloadId, PlayerRef,
    Registrar, ServerHost, ToClient, ToServer, VarInt,
};

use crate::core::{DndClass, MOD_ID};

use super::dice::Outcome;
use super::label::Label;
use super::scores::Skill;
use super::{Creature, checks, hud, log, sheet};

/// How close you must be for passive Perception to notice something registered with `hide`.
pub const PASSIVE_RANGE: f64 = 6.0;
/// How far a Search reaches.
pub const SEARCH_RANGE: f64 = 8.0;
/// Ticks between passive checks of the `hide` registrations.
pub const PASSIVE_INTERVAL: u64 = 20;
/// HUD label of the Search roll.
pub const SEARCH_LABEL: &str = "skill.dndclasses.search";
/// Ticks between Searches (10 s).
pub const SEARCH_COOLDOWN: u64 = 200;
/// How far away a creature can be looked at with the key.
pub const STUDY_RANGE: f64 = 16.0;
/// How long a Search outlines what it found.
pub const OUTLINE_TICKS: i32 = 100;

/// Registered by the shared key list (`client::keys::STUDY`).
pub const KEY_ID: &str = crate::client::keys::STUDY;
pub const KEY_LABEL: &str = "key.dnd-classes.study";
pub const STUDY_PAYLOAD: &str = "dndclasses:study";
pub const PERCEIVED_PAYLOAD: &str = "dndclasses:perceived";

/// How the client marks something it perceived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Faint breathing puffs over a dormant mimic, while it stays dormant.
    Breath,
    /// A red outline (entities) or a red box (blocks).
    Outline,
}

/// Something a perceptive character can notice: a disguised mimic, an armed trap, a hidden door.
pub trait Perceivable: Send + Sync {
    /// The DC to notice it, passively or with a Search.
    fn perception_dc(&self) -> i32;
    /// Perception (spotting) or Investigation (working out a mechanism: the better of the two bonuses is used).
    fn perception_skill(&self) -> Skill {
        Skill::Perception
    }
    /// Where it is, for range checks; None once gone.
    fn perception_pos(&self, host: &mut dyn ServerHost) -> Option<[f64; 3]>;
    /// True while there is still something for this player to notice.
    fn hidden_from(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool;
    /// The player noticed it; `searched` for an active Search, false for passive Perception.
    fn perceive(&self, host: &mut dyn ServerHost, player: PlayerRef, searched: bool);
    /// For logs.
    fn describe(&self) -> String;
    /// The creature it is, if it is one in disguise (a dormant mimic): Studying it Searches instead.
    fn entity_id(&self) -> Option<u32> {
        None
    }
}

/// Reports the perceivables within `range` of a point (obstacles, mimics, traps).
pub type Provider = fn(&mut dyn ServerHost, [f64; 3], f64) -> Vec<Arc<dyn Perceivable>>;
static PROVIDERS: RwLock<Vec<Provider>> = RwLock::new(Vec::new());

pub fn register_provider(f: Provider) {
    if let Ok(mut v) = PROVIDERS.write() {
        v.push(f);
    }
}

/// The key pressed while looking at a creature (a Study). True when it handled the press.
pub type TargetHandler = fn(&mut dyn ServerHost, PlayerRef, EntityRef) -> bool;
static TARGET_HANDLERS: RwLock<Vec<TargetHandler>> = RwLock::new(Vec::new());

pub fn register_target_handler(f: TargetHandler) {
    if let Ok(mut v) = TARGET_HANDLERS.write() {
        v.push(f);
    }
}

/// Who notices a dungeon trap passively (Java `TrapSense`); swap with `set_trap_sense`.
pub type TrapSense = fn(&mut dyn ServerHost, PlayerRef, i32) -> bool;
static TRAP_SENSE: RwLock<Option<TrapSense>> = RwLock::new(None);

pub fn set_trap_sense(f: Option<TrapSense>) {
    if let Ok(mut t) = TRAP_SENSE.write() {
        *t = f;
    }
}

/// The default: Rogues and Rangers always spot traps; anyone else when passive Perception meets the DC.
pub fn default_trap_sense(host: &mut dyn ServerHost, player: PlayerRef, dc: i32) -> bool {
    matches!(
        sheet::class_of(host, player.uuid()),
        DndClass::Rogue | DndClass::Ranger
    ) || notices_passively(host, player, Skill::Perception, dc)
}

pub fn spots_trap(host: &mut dyn ServerHost, player: PlayerRef, dc: i32) -> bool {
    let f = TRAP_SENSE
        .read()
        .ok()
        .and_then(|t| *t)
        .unwrap_or(default_trap_sense);
    f(host, player, dc)
}

// ---------------------------------------------------------------- passive scores

/// The passive score used against something of this skill: passive Perception, or for Investigation the better
/// of passive Perception and passive Investigation.
pub fn passive(host: &mut dyn ServerHost, player: PlayerRef, skill: Skill) -> i32 {
    let s = sheet::sheet(host, player);
    let perception = s.passive(Some(&*host), Skill::Perception);
    match skill {
        Skill::Investigation => perception.max(s.passive(Some(&*host), Skill::Investigation)),
        Skill::Perception => perception,
        other => s.passive(Some(&*host), other),
    }
}

pub fn notices_passively(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    skill: Skill,
    dc: i32,
) -> bool {
    passive(host, player, skill) >= dc
}

/// The check bonus a Search uses against something of this skill.
pub fn search_bonus(host: &mut dyn ServerHost, player: PlayerRef, skill: Skill) -> i32 {
    let s = sheet::sheet(host, player);
    let perception = s.check(Skill::Perception);
    match skill {
        Skill::Investigation => perception.max(s.check(Skill::Investigation)),
        Skill::Perception => perception,
        other => s.check(other),
    }
}

fn dist_sqr(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

/// Passive check of one perceivable against the players in range. Returns how many noticed it.
pub fn passive_check(host: &mut dyn ServerHost, thing: &dyn Perceivable, range: f64) -> usize {
    let Some(at) = thing.perception_pos(host) else {
        return 0;
    };
    let mut noticed = 0;
    for p in host.players().server_players() {
        if p.is_spectator(host).unwrap_or(false) || !Creature::player(p).alive(host) {
            continue;
        }
        let Some(pos) = p.entity().position(host) else {
            continue;
        };
        if dist_sqr(pos, at) > range * range || !thing.hidden_from(host, p) {
            continue;
        }
        let (skill, dc) = (thing.perception_skill(), thing.perception_dc());
        let score = passive(host, p, skill);
        if score >= dc {
            log(format!(
                "[Perception] {} notices {} (passive {score} vs DC {dc})",
                Creature::player(p).name(host),
                thing.describe()
            ));
            thing.perceive(host, p, false);
            noticed += 1;
        }
    }
    noticed
}

// ---------------------------------------------------------------- registry

/// Called when a player notices a hidden thing.
pub type NoticeListener = Arc<dyn Fn(&mut dyn ServerHost, PlayerRef, bool) + Send + Sync>;

/// A `hide` registration. Each player notices it once. In memory only: re-register on load.
pub struct Hidden {
    level: LevelRef,
    pos: Option<[i32; 3]>,
    entity: Option<EntityRef>,
    dc: i32,
    skill: Skill,
    on_noticed: NoticeListener,
    noticed_by: Mutex<HashSet<u128>>,
    removed: AtomicBool,
}

impl Hidden {
    /// Stops it being noticed (the door opened, the trap was dismantled).
    pub fn remove(&self) {
        self.removed.store(true, Ordering::Relaxed);
    }

    pub fn noticed_by(&self, player: u128) -> bool {
        self.noticed_by.lock().is_ok_and(|s| s.contains(&player))
    }

    pub fn pos(&self) -> Option<[i32; 3]> {
        self.pos
    }

    pub fn entity(&self) -> Option<EntityRef> {
        self.entity
    }

    fn gone(&self, host: &mut dyn ServerHost) -> bool {
        self.removed.load(Ordering::Relaxed)
            || self.entity.is_some_and(|e| e.position(host).is_none())
    }
}

impl Perceivable for Hidden {
    fn perception_dc(&self) -> i32 {
        self.dc
    }

    fn perception_skill(&self) -> Skill {
        self.skill
    }

    fn perception_pos(&self, host: &mut dyn ServerHost) -> Option<[f64; 3]> {
        match (self.entity, self.pos) {
            (Some(e), _) => e.position(host),
            (None, Some(p)) => Some([
                f64::from(p[0]) + 0.5,
                f64::from(p[1]) + 0.5,
                f64::from(p[2]) + 0.5,
            ]),
            _ => None,
        }
    }

    fn hidden_from(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        let here = player.entity().level(host) == Some(self.level);
        !self.removed.load(Ordering::Relaxed) && here && !self.noticed_by(player.uuid())
    }

    fn perceive(&self, host: &mut dyn ServerHost, player: PlayerRef, searched: bool) {
        let fresh = self
            .noticed_by
            .lock()
            .is_ok_and(|mut s| s.insert(player.uuid()));
        if fresh {
            (self.on_noticed)(host, player, searched);
        }
    }

    fn describe(&self) -> String {
        let at = self.pos.map_or_else(
            || format!("entity {}", self.entity.map_or(0, |e| e.id())),
            |p| format!("{}, {}, {}", p[0], p[1], p[2]),
        );
        format!("hidden {} DC {} at {at}", self.skill.id(), self.dc)
    }
}

static HIDDEN: Mutex<Vec<Arc<Hidden>>> = Mutex::new(Vec::new());

/// Hides a block position in a level: noticed passively within `PASSIVE_RANGE`, or by
/// a Search.
pub fn hide_block(
    level: LevelRef,
    pos: [i32; 3],
    dc: i32,
    skill: Skill,
    on_noticed: NoticeListener,
) -> Arc<Hidden> {
    add(Hidden {
        level,
        pos: Some(pos),
        entity: None,
        dc,
        skill,
        on_noticed,
        noticed_by: Mutex::default(),
        removed: AtomicBool::new(false),
    })
}

/// Hides an entity (dropped once it's gone).
pub fn hide_entity(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    dc: i32,
    skill: Skill,
    on_noticed: NoticeListener,
) -> Option<Arc<Hidden>> {
    let level = entity.level(host)?;
    Some(add(Hidden {
        level,
        pos: None,
        entity: Some(entity),
        dc,
        skill,
        on_noticed,
        noticed_by: Mutex::default(),
        removed: AtomicBool::new(false),
    }))
}

fn add(h: Hidden) -> Arc<Hidden> {
    let h = Arc::new(h);
    if let Ok(mut v) = HIDDEN.lock() {
        v.push(h.clone());
    }
    h
}

fn registered(host: &mut dyn ServerHost) -> Vec<Arc<Hidden>> {
    let list: Vec<Arc<Hidden>> = HIDDEN.lock().map(|v| v.clone()).unwrap_or_default();
    let live: Vec<Arc<Hidden>> = list.into_iter().filter(|h| !h.gone(host)).collect();
    if let Ok(mut v) = HIDDEN.lock() {
        v.retain(|h| {
            live.iter().any(|l| Arc::ptr_eq(l, h))
                || !h.removed.load(Ordering::Relaxed) && h.entity.is_none()
        });
    }
    live
}

/// Everything within range of a point that can be noticed.
pub fn near(host: &mut dyn ServerHost, centre: [f64; 3], range: f64) -> Vec<Arc<dyn Perceivable>> {
    let mut found: Vec<Arc<dyn Perceivable>> = Vec::new();
    for h in registered(host) {
        if h.perception_pos(host)
            .is_some_and(|p| dist_sqr(p, centre) <= range * range)
        {
            found.push(h);
        }
    }
    let providers = PROVIDERS.read().map(|v| v.clone()).unwrap_or_default();
    for f in providers {
        found.extend(f(host, centre, range));
    }
    found
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    if !sheet::now_ticks().is_multiple_of(PASSIVE_INTERVAL) {
        return;
    }
    for h in registered(host) {
        passive_check(host, &*h, PASSIVE_RANGE);
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut v) = HIDDEN.lock() {
        v.clear();
    }
    if let Ok(mut m) = LAST_SEARCH.lock() {
        *m = None;
    }
}

// ---------------------------------------------------------------- the key

#[derive(PayloadCodec, Clone, Debug)]
pub struct StudyPacket {
    pub target: VarInt,
}

/// Mark 0 = breath, 1 = outline; `entity` -1 for a block mark at `pos`.
#[derive(PayloadCodec, Clone, Debug)]
pub struct PerceivedPacket {
    pub mark: i32,
    pub entity: i32,
    pub pos: Vec<i32>,
    pub ticks: VarInt,
}

static STUDY_TOKEN: OnceLock<ToServer<StudyPacket>> = OnceLock::new();
static PERCEIVED_TOKEN: OnceLock<ToClient<PerceivedPacket>> = OnceLock::new();
static LAST_SEARCH: Mutex<Option<HashMap<u128, u64>>> = Mutex::new(None);

pub(crate) fn register(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let view = payloads.registrar("1");
    let study = view.optional().play_to_server_typed::<StudyPacket>(
        PayloadId(STUDY_PAYLOAD.into()),
        |value, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?;
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            on_key(host, player, value.target.0);
            Ok(())
        },
    );
    let _ = STUDY_TOKEN.set(study);
    let perceived = view.optional().play_to_client_typed::<PerceivedPacket>(
        PayloadId(PERCEIVED_PAYLOAD.into()),
        |value, _| {
            if let Ok(mut m) = MARKS.lock() {
                m.push(value);
            }
            Ok(())
        },
    );
    let _ = PERCEIVED_TOKEN.set(perceived);
}

/// Client: a press of the key sends the creature under the crosshair, or -1.
pub(crate) fn client_tick(host: &mut dyn ClientHost) {
    if !host.consume_click(MOD_ID, KEY_ID) {
        return;
    }
    let target = match host.crosshair_target() {
        Some(CrosshairTarget::Entity { entity, .. }) => entity.id() as i32,
        _ => -1,
    };
    if let Some(t) = STUDY_TOKEN.get() {
        let _ = t.send(
            host,
            &StudyPacket {
                target: VarInt(target),
            },
        );
    }
}

/// Marks received; Horizon has no per-player outline route yet, so they are only kept (see GAPS.md).
static MARKS: Mutex<Vec<PerceivedPacket>> = Mutex::new(Vec::new());

/// Drops the Search cooldown; called on logout.
pub fn forget(player: u128) {
    if let Ok(mut m) = LAST_SEARCH.lock()
        && let Some(m) = m.as_mut()
    {
        m.remove(&player);
    }
}

fn on_key(host: &mut dyn ServerHost, player: PlayerRef, target_id: i32) {
    if !Creature::player(player).alive(host) || player.is_spectator(host).unwrap_or(false) {
        return;
    }
    let target = valid_target(host, player, target_id).or_else(|| pick(host, player));
    if let Some(t) = target {
        let handlers = TARGET_HANDLERS
            .read()
            .map(|v| v.clone())
            .unwrap_or_default();
        for h in handlers {
            if h(host, player, t) {
                return;
            }
        }
    }
    search(host, player);
}

fn usable_target(host: &mut dyn ServerHost, player: PlayerRef, e: EntityRef) -> bool {
    if e.id() == player.entity().id() || host.living(e).and_then(|l| l.alive(host)) != Some(true) {
        return false;
    }
    let Some(pos) = player.entity().position(host) else {
        return false;
    };
    let reach = STUDY_RANGE + 2.0;
    if e.distance_to_sqr(host, pos)
        .is_none_or(|d| d > reach * reach)
    {
        return false;
    }
    if host
        .living(player.entity())
        .and_then(|l| l.has_line_of_sight(host, e))
        != Some(true)
    {
        return false;
    }
    // A creature still in disguise (a dormant mimic) is not a creature yet: Search it instead.
    let Some(at) = e.position(host) else {
        return true;
    };
    !near(host, at, 1.0)
        .iter()
        .any(|t| t.entity_id() == Some(e.id()) && t.hidden_from(host, player))
}

fn valid_target(host: &mut dyn ServerHost, player: PlayerRef, id: i32) -> Option<EntityRef> {
    let e = host.entity(u32::try_from(id).ok()?)?;
    usable_target(host, player, e).then_some(e)
}

/// Where a ray from `from` along unit `dir` enters the box, if within `max`.
pub fn ray_box(from: [f64; 3], dir: [f64; 3], b: [[f64; 3]; 2], max: f64) -> Option<f64> {
    let (mut lo, mut hi) = (0.0f64, max);
    for i in 0..3 {
        if dir[i].abs() < 1e-9 {
            if from[i] < b[0][i] || from[i] > b[1][i] {
                return None;
            }
            continue;
        }
        let (t1, t2) = ((b[0][i] - from[i]) / dir[i], (b[1][i] - from[i]) / dir[i]);
        lo = lo.max(t1.min(t2));
        hi = hi.min(t1.max(t2));
        if lo > hi {
            return None;
        }
    }
    Some(lo)
}

/// The vanilla crosshair only reaches a few blocks; the server picks the creature in view up to `STUDY_RANGE`.
fn pick(host: &mut dyn ServerHost, player: PlayerRef) -> Option<EntityRef> {
    let me = player.entity();
    let (eye, dir, level) = (
        me.eye_position(host)?,
        me.view_vector(host)?,
        me.level(host)?,
    );
    let end = [
        eye[0] + dir[0] * STUDY_RANGE,
        eye[1] + dir[1] * STUDY_RANGE,
        eye[2] + dir[2] * STUDY_RANGE,
    ];
    let min = [
        eye[0].min(end[0]) - 1.0,
        eye[1].min(end[1]) - 1.0,
        eye[2].min(end[2]) - 1.0,
    ];
    let max = [
        eye[0].max(end[0]) + 1.0,
        eye[1].max(end[1]) + 1.0,
        eye[2].max(end[2]) + 1.0,
    ];
    let mut best: Option<(f64, EntityRef)> = None;
    for e in level.entities_in(host, min, max)? {
        if e.id() == me.id() || host.living(e).is_none() {
            continue;
        }
        let Some(b) = e.bounding_box(host) else {
            continue;
        };
        let grown = [
            [b[0][0] - 0.3, b[0][1] - 0.3, b[0][2] - 0.3],
            [b[1][0] + 0.3, b[1][1] + 0.3, b[1][2] + 0.3],
        ];
        if let Some(t) = ray_box(eye, dir, grown, STUDY_RANGE)
            && best.is_none_or(|(bt, _)| t < bt)
        {
            best = Some((t, e));
        }
    }
    let (_, e) = best?;
    usable_target(host, player, e).then_some(e)
}

/// Ticks until the player can Search again (0: now).
pub fn cooldown(player: u128) -> u64 {
    let now = sheet::now_ticks();
    let last = LAST_SEARCH
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(&player).copied()));
    match last {
        Some(l) if now >= l => SEARCH_COOLDOWN.saturating_sub(now - l),
        _ => 0,
    }
}

/// A Search: rolls Perception and reveals what it finds nearby. None while on cooldown.
pub fn search(host: &mut dyn ServerHost, player: PlayerRef) -> Option<super::dice::Roll> {
    let wait = cooldown(player.uuid());
    if wait > 0 {
        let secs = Label::literal(wait.div_ceil(20).to_string());
        let _ = player.action_bar(
            host,
            Label::tr_args("search.dndclasses.cooldown", vec![secs]).to_text(),
        );
        return None;
    }
    if let Ok(mut m) = LAST_SEARCH.lock() {
        m.get_or_insert_with(HashMap::new)
            .insert(player.uuid(), sheet::now_ticks());
    }
    let roll = checks::skill(host, player, Skill::Perception, 0, &["search"])
        .label(SEARCH_LABEL)
        .roll(host);
    let extra = roll.modifier - sheet::check_bonus(host, player, Skill::Perception);
    let Some(at) = player.entity().position(host) else {
        return Some(roll);
    };
    let mut found = 0;
    for thing in near(host, at, SEARCH_RANGE) {
        if !thing.hidden_from(host, player) {
            continue;
        }
        let total = roll.natural + search_bonus(host, player, thing.perception_skill()) + extra;
        let spotted = spotted(roll.outcome, total, thing.perception_dc());
        log(format!(
            "[Perception] {} searches: {} total {total} vs DC {} -> {}",
            Creature::player(player).name(host),
            thing.describe(),
            thing.perception_dc(),
            if spotted { "found" } else { "missed" }
        ));
        if spotted {
            thing.perceive(host, player, true);
            found += 1;
        }
    }
    let detail = match found {
        0 => Label::tr("search.dndclasses.nothing"),
        1 => Label::tr("search.dndclasses.found_one"),
        n => Label::tr_args(
            "search.dndclasses.found",
            vec![Label::literal(n.to_string())],
        ),
    };
    hud::show(host, player, &roll, detail);
    Some(roll)
}

/// A natural 20 finds everything, a natural 1 nothing; otherwise the total must meet the DC.
pub fn spotted(outcome: Outcome, total: i32, dc: i32) -> bool {
    outcome == Outcome::Critical || outcome != Outcome::Fumble && total >= dc
}

/// Marks an entity on one player's client for `ticks`.
pub fn mark_entity(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    entity: EntityRef,
    mark: Mark,
    ticks: i32,
) {
    send_mark(
        host,
        player,
        PerceivedPacket {
            mark: mark as i32,
            entity: entity.id() as i32,
            pos: vec![],
            ticks: VarInt(ticks),
        },
    );
}

/// Marks a block on one player's client for `ticks`.
pub fn mark_block(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
    mark: Mark,
    ticks: i32,
) {
    send_mark(
        host,
        player,
        PerceivedPacket {
            mark: mark as i32,
            entity: -1,
            pos: pos.to_vec(),
            ticks: VarInt(ticks),
        },
    );
}

fn send_mark(host: &mut dyn ServerHost, player: PlayerRef, packet: PerceivedPacket) {
    if let Some(t) = PERCEIVED_TOKEN.get() {
        let _ = t.send(host, player, &packet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_twenty_and_one_override_dc() {
        assert!(spotted(Outcome::Critical, 1, 30));
        assert!(!spotted(Outcome::Fumble, 40, 10));
        assert!(spotted(Outcome::Success, 15, 15));
        assert!(!spotted(Outcome::Failure, 14, 15));
    }

    #[test]
    fn ray_hits_box_ahead_only() {
        let b = [[4.0, -1.0, -1.0], [6.0, 1.0, 1.0]];
        assert_eq!(ray_box([0.0; 3], [1.0, 0.0, 0.0], b, 16.0), Some(4.0));
        assert_eq!(ray_box([0.0; 3], [-1.0, 0.0, 0.0], b, 16.0), None);
        assert_eq!(ray_box([0.0; 3], [1.0, 0.0, 0.0], b, 3.0), None);
    }
}
