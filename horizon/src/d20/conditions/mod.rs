//! 5e conditions (Java `classes/Conditions/`): a `Condition` on a creature, with a source, a duration and an
//! optional repeat save to shake it off. Not status effects: they don't show in the inventory and every client
//! sees them through a synced mask.
//!
//! ```ignore
//! if d20::saves::of_entry(victim, &MIND_BLAST).source(Some(me)).roll(host).failed() {
//!     conditions::of(victim, Condition::Stunned).source(host, Some(me)).ticks(60)
//!         .repeat_save_entry(&MIND_BLAST, 40).apply(host);
//! }
//! ```
//!
//! Rules: the same condition, source and key refreshes (never stacks); initial saves are the caller's job,
//! repeat saves are rolled here; creative and spectator players are immune; bosses shrug off control after 20
//! ticks; death clears everything and going Downed clears everything but Petrified.

pub mod class_features;
pub mod command;
pub mod effects;
pub mod immunities;
pub mod ticker;

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, ClientHost, Compound, EntityRef, EntityUuid,
    Holder, ServerHost,
};

use crate::core::Ability;

use super::Creature;
use super::label::Label;
use super::nbt;
use super::saves::MobSave;
use super::scores::ability_by_id;

pub const VETO: i32 = i32::MIN;
pub const INDEFINITE: i32 = -1;
/// Key of sourceless instances that didn't name one.
pub const NO_KEY: &str = "none";

/// The ordinal is the bit in the synced mask, so new ones are appended, never inserted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Condition {
    Prone,
    Frightened,
    Restrained,
    Blinded,
    Stunned,
    Petrified,
    Poisoned,
    Charmed,
    Incapacitated,
    Paralyzed,
}

impl Condition {
    pub const ALL: [Condition; 10] = [
        Condition::Prone,
        Condition::Frightened,
        Condition::Restrained,
        Condition::Blinded,
        Condition::Stunned,
        Condition::Petrified,
        Condition::Poisoned,
        Condition::Charmed,
        Condition::Incapacitated,
        Condition::Paralyzed,
    ];

    /// Default length when a caller or command gives none (ticks; `INDEFINITE` for holds).
    pub fn default_ticks(self) -> i32 {
        match self {
            Condition::Prone => 60,
            Condition::Frightened => 160,
            Condition::Restrained | Condition::Petrified => INDEFINITE,
            Condition::Blinded => 100,
            Condition::Stunned | Condition::Incapacitated | Condition::Paralyzed => 60,
            Condition::Poisoned | Condition::Charmed => 200,
        }
    }

    pub fn ordinal(self) -> u32 {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0) as u32
    }

    pub fn bit(self) -> i32 {
        1 << self.ordinal()
    }

    pub fn id(self) -> &'static str {
        match self {
            Condition::Prone => "prone",
            Condition::Frightened => "frightened",
            Condition::Restrained => "restrained",
            Condition::Blinded => "blinded",
            Condition::Stunned => "stunned",
            Condition::Petrified => "petrified",
            Condition::Poisoned => "poisoned",
            Condition::Charmed => "charmed",
            Condition::Incapacitated => "incapacitated",
            Condition::Paralyzed => "paralyzed",
        }
    }

    pub fn translation_key(self) -> String {
        format!("condition.dndclasses.{}", self.id())
    }

    /// Stunned, Petrified, Incapacitated and Paralyzed: the creature can't act.
    pub fn incapacitates(self) -> bool {
        matches!(
            self,
            Condition::Stunned
                | Condition::Petrified
                | Condition::Incapacitated
                | Condition::Paralyzed
        )
    }

    /// Restrained, Stunned, Paralyzed and Petrified root the creature.
    pub fn roots(self) -> bool {
        matches!(
            self,
            Condition::Restrained
                | Condition::Stunned
                | Condition::Paralyzed
                | Condition::Petrified
        )
    }

    pub fn by_id(id: &str) -> Option<Condition> {
        Self::ALL
            .into_iter()
            .find(|c| c.id().eq_ignore_ascii_case(id))
    }
}

/// A repeat save that can end an instance: rolled every `every` ticks, the next at game time `next_at`. A success
/// ends the instance; a failure keeps it, or with `escalate_to` swaps it for that condition for `escalate_ticks`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepeatSave {
    pub ability: Ability,
    pub dc: i32,
    pub every: i32,
    pub label_key: String,
    pub tags: Vec<String>,
    pub escalate_to: Option<Condition>,
    pub escalate_ticks: i32,
    pub next_at: i64,
}

/// One instance; a refresh replaces it. Times are game time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub condition: Condition,
    pub key: String,
    pub source: Option<u128>,
    pub source_name: Option<String>,
    pub applied_at: i64,
    /// Game time, or -1 when indefinite.
    pub ends_at: i64,
    pub save: Option<RepeatSave>,
    pub ends_with_source: bool,
    pub transient: bool,
}

impl Instance {
    /// Ticks left, or -1 when indefinite.
    pub fn remaining_ticks(&self, now: i64) -> i32 {
        if self.ends_at < 0 {
            -1
        } else {
            (self.ends_at - now).max(0) as i32
        }
    }

    pub fn indefinite(&self) -> bool {
        self.ends_at < 0
    }

    /// The source's name for messages: a translation key when set with `source_name_key` (stored as `#key`).
    pub fn source_label(&self) -> Option<Label> {
        self.source_name
            .as_ref()
            .map(|n| match n.strip_prefix('#') {
                Some(key) => Label::tr(key),
                None => Label::literal(n.clone()),
            })
    }

    /// Whether this ends later than `other` (indefinite counts as latest).
    pub fn ends_after(&self, other: &Instance) -> bool {
        if self.indefinite() {
            return !other.indefinite();
        }
        !other.indefinite() && self.ends_at > other.ends_at
    }

    fn same_slot(&self, c: Condition, source: Option<u128>, key: &str) -> bool {
        self.condition == c && self.key == key && self.source == source
    }

    pub fn to_nbt(&self) -> Compound {
        let mut n = Compound::new();
        nbt::put_string(&mut n, "Id", self.condition.id());
        nbt::put_string(&mut n, "Key", &self.key);
        if let Some(s) = self.source {
            nbt::put_uuid(&mut n, "Source", s);
        }
        if let Some(name) = &self.source_name {
            nbt::put_string(&mut n, "SourceName", name);
        }
        nbt::put_long(&mut n, "Applied", self.applied_at);
        nbt::put_long(&mut n, "Ends", self.ends_at);
        if let Some(save) = &self.save {
            let mut s = Compound::new();
            nbt::put_string(&mut s, "Ability", save.ability.short_key());
            nbt::put_int(&mut s, "Dc", save.dc);
            nbt::put_int(&mut s, "Every", save.every);
            nbt::put_long(&mut s, "Next", save.next_at);
            nbt::put_string(&mut s, "Label", &save.label_key);
            nbt::put_strings(&mut s, "Tags", &save.tags);
            if let Some(e) = save.escalate_to {
                nbt::put_string(&mut s, "Escalate", e.id());
                nbt::put_int(&mut s, "EscalateTicks", save.escalate_ticks);
            }
            nbt::put_compound(&mut n, "Save", s);
        }
        if self.ends_with_source {
            nbt::put_bool(&mut n, "WithSource", true);
        }
        n
    }

    pub fn from_nbt(n: &Compound) -> Option<Instance> {
        let condition = Condition::by_id(&nbt::string(n, "Id")?)?;
        let save = nbt::compound(n, "Save").and_then(|s| {
            Some(RepeatSave {
                ability: ability_by_id(&nbt::string(s, "Ability")?)?,
                dc: nbt::int_or(s, "Dc", 0),
                every: nbt::int_or(s, "Every", 1).max(1),
                label_key: nbt::string(s, "Label").unwrap_or_default(),
                tags: nbt::strings(s, "Tags"),
                escalate_to: nbt::string(s, "Escalate").and_then(|e| Condition::by_id(&e)),
                escalate_ticks: nbt::int_or(s, "EscalateTicks", 0),
                next_at: nbt::long(s, "Next").unwrap_or(0),
            })
        });
        Some(Instance {
            condition,
            key: nbt::string(n, "Key").unwrap_or_else(|| NO_KEY.into()),
            source: nbt::uuid(n, "Source"),
            source_name: nbt::string(n, "SourceName"),
            applied_at: nbt::long(n, "Applied").unwrap_or(0),
            ends_at: nbt::long(n, "Ends").unwrap_or(-1),
            save,
            ends_with_source: nbt::bool_or(n, "WithSource", false),
            transient: false,
        })
    }
}

/// Derived mask: every condition's bit, plus Incapacitated when any incapacitating one is present.
pub fn compute_mask(list: &[Instance]) -> i32 {
    list.iter().fold(0, |m, i| {
        m | i.condition.bit()
            | if i.condition.incapacitates() {
                Condition::Incapacitated.bit()
            } else {
                0
            }
    })
}

// ---------------------------------------------------------------- persistence and sync

#[allow(clippy::ptr_arg)] // the codec signature takes `&T`
fn encode_list(list: &Vec<Instance>) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    nbt::put_compounds(
        &mut c,
        "list",
        list.iter()
            .filter(|i| !i.transient)
            .map(Instance::to_nbt)
            .collect(),
    );
    Ok(c)
}

fn decode_list(c: &Compound) -> Result<Vec<Instance>, AttachmentError> {
    Ok(nbt::compounds(c, "list")
        .iter()
        .filter_map(Instance::from_nbt)
        .collect())
}

/// The saved (non-transient) instances (Java persistent key `dndConditions`). Lasts through relogs and unloads.
pub static CONDITIONS: AttachmentType<Vec<Instance>> = AttachmentType {
    namespace: "dndclasses",
    name: "conditions",
    default: Vec::new,
    codec: Some(AttachmentCodec {
        encode: encode_list,
        decode: decode_list,
    }),
    copy_on_death: false,
    sync: false,
};

fn encode_mask(m: &i32) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    nbt::put_int(&mut c, "mask", *m);
    Ok(c)
}

fn decode_mask(c: &Compound) -> Result<i32, AttachmentError> {
    Ok(nbt::int_or(c, "mask", 0))
}

/// The mask every client sees (Java tracked data `DND$CONDITIONS`).
pub static MASK: AttachmentType<i32> = AttachmentType {
    namespace: "dndclasses",
    name: "condition_mask",
    default: || 0,
    codec: Some(AttachmentCodec {
        encode: encode_mask,
        decode: decode_mask,
    }),
    copy_on_death: false,
    sync: true,
};

// ---------------------------------------------------------------- live state

/// Players by UUID, everything else by entity id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Player(u128),
    Entity(u32),
}

fn key(c: Creature) -> Key {
    match c.player {
        Some(u) => Key::Player(u),
        None => Key::Entity(c.entity.id()),
    }
}

#[derive(Clone)]
struct Tracked {
    creature: Creature,
    list: Vec<Instance>,
    mask: i32,
}

#[derive(Default)]
struct Live {
    tracked: HashMap<Key, Tracked>,
    /// Player entity id to UUID, refreshed each tick, so host-less hooks (damage) can find a player's mask.
    player_ids: HashMap<u32, u128>,
    /// Source UUID to the entity id last resolved for it, for host-less target checks.
    source_ids: HashMap<u128, u32>,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> R {
    let mut g = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Live::default))
}

fn list_of(target: Creature) -> Vec<Instance> {
    with_live(|l| {
        l.tracked
            .get(&key(target))
            .map(|t| t.list.clone())
            .unwrap_or_default()
    })
}

/// Replaces the live list; persists, syncs the mask and runs the mask-change effects.
fn store(host: &mut dyn ServerHost, target: Creature, list: Vec<Instance>) {
    let mask = compute_mask(&list);
    let before = with_live(|l| {
        let before = l.tracked.get(&key(target)).map_or(0, |t| t.mask);
        if list.is_empty() {
            l.tracked.remove(&key(target));
        } else {
            l.tracked.insert(
                key(target),
                Tracked {
                    creature: target,
                    list: list.clone(),
                    mask,
                },
            );
        }
        before
    });
    let _ = CONDITIONS.set(host, target.holder(), list);
    if before != mask
        || MASK
            .get_existing(host, target.holder())
            .ok()
            .flatten()
            .unwrap_or(0)
            != mask
    {
        let _ = MASK.set(host, target.holder(), mask);
    }
    effects::on_mask_changed(host, target, before, mask);
}

/// Reads a creature's saved instances into the live set (entity join, player login).
pub fn load(host: &mut dyn ServerHost, target: Creature) {
    if with_live(|l| l.tracked.contains_key(&key(target))) {
        return;
    }
    let saved = CONDITIONS
        .get_existing(host, target.holder())
        .ok()
        .flatten()
        .unwrap_or_default();
    if saved.is_empty() {
        if MASK
            .get_existing(host, target.holder())
            .ok()
            .flatten()
            .unwrap_or(0)
            != 0
        {
            let _ = MASK.set(host, target.holder(), 0);
        }
        return;
    }
    let mask = compute_mask(&saved);
    with_live(|l| {
        l.tracked.insert(
            key(target),
            Tracked {
                creature: target,
                list: saved,
                mask,
            },
        )
    });
    let _ = MASK.set(host, target.holder(), mask);
    effects::on_loaded(host, target);
}

/// Drops a creature from the live set without ending anything (unload, logout): its saved copy stays.
pub fn unload(target: Creature) {
    with_live(|l| l.tracked.remove(&key(target)));
}

pub fn unload_player(uuid: u128) {
    with_live(|l| l.tracked.remove(&Key::Player(uuid)));
}

pub fn unload_entity(id: u32) {
    with_live(|l| l.tracked.remove(&Key::Entity(id)));
}

/// Forgets every live creature (server stop).
pub(crate) fn reset() {
    with_live(|l| *l = Live::default());
}

pub(crate) fn refresh_player_ids(host: &mut dyn ServerHost) {
    let players = host.players().server_players();
    with_live(|l| {
        l.player_ids = players
            .iter()
            .map(|p| (p.entity().id(), p.uuid()))
            .collect();
        if l.source_ids.len() > 4096 {
            l.source_ids.clear();
        }
        // A player's entity id changes on respawn: keep the tracked handle current.
        for p in &players {
            if let Some(t) = l.tracked.get_mut(&Key::Player(p.uuid())) {
                t.creature.entity = p.entity();
            }
        }
    });
}

fn tracked() -> Vec<Creature> {
    with_live(|l| l.tracked.values().map(|t| t.creature).collect())
}

// ---------------------------------------------------------------- queries

/// The raw mask (derived Incapacitated bit included). Server: the live set.
pub fn mask(target: Creature) -> i32 {
    with_live(|l| l.tracked.get(&key(target)).map_or(0, |t| t.mask))
}

/// The mask by entity id, for hooks that get no server host (damage). Players are found by their entity id.
pub fn mask_by_entity_id(id: u32) -> i32 {
    with_live(|l| {
        let k = l
            .player_ids
            .get(&id)
            .map_or(Key::Entity(id), |u| Key::Player(*u));
        l.tracked.get(&k).map_or(0, |t| t.mask)
    })
}

/// A creature from an entity handle without a server host: players are recognised by the entity ids seen this tick.
pub fn creature_cached(entity: EntityRef) -> Creature {
    let player = with_live(|l| l.player_ids.get(&entity.id()).copied());
    Creature { entity, player }
}

/// The player uuid behind an entity id, from the ids seen this tick.
pub fn player_uuid_cached(id: u32) -> Option<u128> {
    with_live(|l| l.player_ids.get(&id).copied())
}

pub fn is_player_entity(id: u32) -> bool {
    with_live(|l| l.player_ids.contains_key(&id))
}

/// Incapacitated is also true when any incapacitating condition is present.
pub fn has(target: Creature, c: Condition) -> bool {
    mask(target) & c.bit() != 0
}

/// False while Incapacitated (mob specials, player attacks, item use and the power-up key check it).
pub fn can_act(target: Creature) -> bool {
    !has(target, Condition::Incapacitated)
}

/// False while Restrained, Stunned, Paralyzed or Petrified.
pub fn can_move(target: Creature) -> bool {
    mask_can_move(mask(target))
}

pub fn mask_can_move(mask: i32) -> bool {
    let rooted = Condition::Restrained.bit()
        | Condition::Stunned.bit()
        | Condition::Paralyzed.bit()
        | Condition::Petrified.bit();
    mask & rooted == 0
}

/// Client: a creature's synced mask (other players' and mobs' visuals). Needs `&mut` for the attachment read,
/// so call it from a client tick.
pub fn client_mask(host: &mut dyn ClientHost, holder: Holder) -> i32 {
    MASK.get_existing(host, holder).ok().flatten().unwrap_or(0)
}

/// Every live instance (one per source and key).
pub fn all(target: Creature) -> Vec<Instance> {
    list_of(target)
}

/// The instance of that condition that ends last (indefinite wins).
pub fn get(target: Creature, c: Condition) -> Option<Instance> {
    let mut best: Option<Instance> = None;
    for i in list_of(target).into_iter().filter(|i| i.condition == c) {
        if best.as_ref().is_none_or(|b| i.ends_after(b)) {
            best = Some(i);
        }
    }
    best
}

/// Resolves a source UUID to a loaded entity.
pub fn resolve(host: &mut dyn ServerHost, source: Option<u128>) -> Option<EntityRef> {
    let uuid = source?;
    let e = host
        .player(uuid)
        .map(|p| p.entity())
        .or_else(|| host.entity_by_uuid(EntityUuid(uuid)));
    if let Some(e) = e {
        with_live(|l| l.source_ids.insert(uuid, e.id()));
    }
    e
}

/// The entity id `resolve` last found for a source UUID (the ticker resolves every live source each tick).
pub fn resolved_id(uuid: u128) -> Option<u32> {
    with_live(|l| l.source_ids.get(&uuid).copied())
}

/// The source entity of the latest-ending instance, if loaded.
pub fn source_of(host: &mut dyn ServerHost, target: Creature, c: Condition) -> Option<EntityRef> {
    let inst = get(target, c)?;
    resolve(host, inst.source)
}

/// Whether `target` has an instance of `c` from `source`.
pub fn has_from(target: Creature, c: Condition, source: Option<u128>) -> bool {
    let Some(s) = source else { return false };
    has(target, c)
        && list_of(target)
            .iter()
            .any(|i| i.condition == c && i.source == Some(s))
}

// ---------------------------------------------------------------- events and hooks

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    Expired,
    Saved,
    Removed,
    SourceGone,
    Escalated,
    Death,
    Downed,
}

/// The last word of a reason key, for logs and command output ("undead").
pub fn reason_word(key: &str) -> &str {
    key.rsplit('.').next().unwrap_or(key)
}

/// A reason key ("condition.dndclasses.immune.undead") when immune.
pub type ImmunityFn =
    fn(&mut dyn ServerHost, Creature, Condition, Option<EntityRef>) -> Option<String>;
/// Before an instance lands: return the ticks to use (-1 indefinite), or `VETO`.
pub type ApplyHookFn = fn(&mut dyn ServerHost, Creature, Condition, Option<EntityRef>, i32) -> i32;
/// After an instance lands (`fresh`: it wasn't there before from this source/key).
pub type AppliedFn = fn(&mut dyn ServerHost, Creature, &Instance, bool);
pub type EndedFn = fn(&mut dyn ServerHost, Creature, &Instance, EndReason);

static IMMUNITIES: RwLock<Vec<ImmunityFn>> = RwLock::new(Vec::new());
static APPLY_HOOKS: RwLock<Vec<ApplyHookFn>> = RwLock::new(Vec::new());
static APPLIED: RwLock<Vec<AppliedFn>> = RwLock::new(Vec::new());
static ENDED: RwLock<Vec<EndedFn>> = RwLock::new(Vec::new());

fn push<T>(lock: &RwLock<Vec<T>>, f: T) {
    if let Ok(mut v) = lock.write() {
        v.push(f);
    }
}

fn snapshot<T: Copy>(lock: &RwLock<Vec<T>>) -> Vec<T> {
    lock.read().map(|v| v.clone()).unwrap_or_default()
}

pub fn register_immunity(f: ImmunityFn) {
    push(&IMMUNITIES, f);
}

pub fn register_apply_hook(f: ApplyHookFn) {
    push(&APPLY_HOOKS, f);
}

pub fn on_applied(f: AppliedFn) {
    push(&APPLIED, f);
}

pub fn on_ended(f: EndedFn) {
    push(&ENDED, f);
}

/// Would `c` land on `target` from `source`? The reason key when immune.
pub fn immune_reason(
    host: &mut dyn ServerHost,
    target: Creature,
    c: Condition,
    source: Option<EntityRef>,
) -> Option<String> {
    snapshot(&IMMUNITIES)
        .into_iter()
        .find_map(|f| f(host, target, c, source))
}

pub fn is_immune(
    host: &mut dyn ServerHost,
    target: Creature,
    c: Condition,
    source: Option<EntityRef>,
) -> bool {
    immune_reason(host, target, c, source).is_some()
}

// ---------------------------------------------------------------- removal

/// End every instance of `c` (reason Removed). Returns whether anything ended.
pub fn remove(host: &mut dyn ServerHost, target: Creature, c: Condition) -> bool {
    end_matching(host, target, |i| i.condition == c, EndReason::Removed, None)
}

/// End the instances of `c` from that source (None = sourceless ones).
pub fn remove_from(
    host: &mut dyn ServerHost,
    target: Creature,
    c: Condition,
    source: Option<u128>,
) -> bool {
    end_matching(
        host,
        target,
        |i| i.condition == c && i.source == source,
        EndReason::Removed,
        None,
    )
}

/// End the instance with that key from any source.
pub fn remove_key(host: &mut dyn ServerHost, target: Creature, c: Condition, k: &str) -> bool {
    end_matching(
        host,
        target,
        |i| i.condition == c && i.key == k,
        EndReason::Removed,
        None,
    )
}

/// End everything.
pub fn clear(host: &mut dyn ServerHost, target: Creature) {
    end_matching(host, target, |_| true, EndReason::Removed, None);
}

/// End everything matching, with a reason (death, Downed).
pub fn end_matching(
    host: &mut dyn ServerHost,
    target: Creature,
    which: impl Fn(&Instance) -> bool,
    reason: EndReason,
    note: Option<&str>,
) -> bool {
    let list = list_of(target);
    let (ended, kept): (Vec<Instance>, Vec<Instance>) = list.into_iter().partition(|i| which(i));
    if ended.is_empty() {
        return false;
    }
    store(host, target, kept);
    for inst in &ended {
        after_end(host, target, inst, reason, note);
    }
    true
}

fn after_end(
    host: &mut dyn ServerHost,
    target: Creature,
    inst: &Instance,
    reason: EndReason,
    note: Option<&str>,
) {
    let name = target.name(host);
    super::log(format!(
        "[Conditions] {name} -{} ({})",
        inst.condition.id(),
        note.map_or_else(|| format!("{reason:?}").to_lowercase(), str::to_string)
    ));
    ticker::forget_gone(target, inst);
    effects::on_ended(host, target, inst, reason);
    for f in snapshot(&ENDED) {
        f(host, target, inst, reason);
    }
}

/// Ends one instance (ticker: expiry, saves, source gone, escalation).
pub(crate) fn end(
    host: &mut dyn ServerHost,
    target: Creature,
    inst: &Instance,
    reason: EndReason,
    note: Option<&str>,
) {
    let mut list = list_of(target);
    let Some(pos) = list.iter().position(|i| i == inst) else {
        return;
    };
    list.remove(pos);
    store(host, target, list);
    after_end(host, target, inst, reason, note);
}

/// Replaces one instance in place (next save time).
pub(crate) fn replace(host: &mut dyn ServerHost, target: Creature, old: &Instance, next: Instance) {
    let mut list = list_of(target);
    if let Some(slot) = list.iter_mut().find(|i| *i == old) {
        *slot = next;
        store(host, target, list);
    }
}

pub(crate) fn contains(target: Creature, inst: &Instance) -> bool {
    list_of(target).iter().any(|i| i == inst)
}

/// Swaps a failed repeat save's instance for its escalation, same source and key.
pub(crate) fn escalate(host: &mut dyn ServerHost, target: Creature, inst: &Instance) {
    let Some(save) = &inst.save else { return };
    let Some(next) = save.escalate_to else { return };
    super::log(format!(
        "[Conditions] {} {} -> {}",
        target.name(host),
        inst.condition.id(),
        next.id()
    ));
    end(
        host,
        target,
        inst,
        EndReason::Escalated,
        Some(&format!("escalated to {}", next.id())),
    );
    let source = resolve(host, inst.source);
    let mut b = of(target, next).key(&inst.key).ticks(save.escalate_ticks);
    b.source_uuid = inst.source;
    b.source_name = inst.source_name.clone();
    b.source_entity = source;
    if inst.ends_with_source {
        b = b.ends_with_source();
    }
    b.apply(host);
}

/// Worldgen statues: an indefinite, sourceless condition written straight to the saved list, no events.
pub fn preset(host: &mut dyn ServerHost, target: Creature, c: Condition) {
    let mut list = CONDITIONS.get(host, target.holder()).unwrap_or_default();
    list.push(Instance {
        condition: c,
        key: "preset".into(),
        source: None,
        source_name: None,
        applied_at: 0,
        ends_at: -1,
        save: None,
        ends_with_source: false,
        transient: false,
    });
    let _ = CONDITIONS.set(host, target.holder(), list);
    unload(target);
    load(host, target);
}

// ---------------------------------------------------------------- the builder

#[derive(Clone, Debug)]
pub struct Builder {
    target: Creature,
    condition: Condition,
    source_entity: Option<EntityRef>,
    source_uuid: Option<u128>,
    source_name: Option<String>,
    key: Option<String>,
    ticks: i32,
    save: Option<(Ability, i32, i32)>,
    save_label: Option<String>,
    save_tags: Vec<String>,
    escalate: Option<(Condition, i32)>,
    ends_with_source: bool,
    transient: bool,
    silent: bool,
}

/// Starts building a condition on `target`. Server side only.
pub fn of(target: Creature, condition: Condition) -> Builder {
    Builder {
        target,
        condition,
        source_entity: None,
        source_uuid: None,
        source_name: None,
        key: None,
        ticks: INDEFINITE,
        save: None,
        save_label: None,
        save_tags: Vec::new(),
        escalate: None,
        ends_with_source: false,
        transient: false,
        silent: false,
    }
}

impl Builder {
    /// UUID + display name; default key "<source uuid>".
    pub fn source(mut self, host: &mut dyn ServerHost, source: Option<EntityRef>) -> Self {
        self.source_entity = source;
        self.source_uuid = source.and_then(|s| s.uuid(host));
        if let Some(s) = source {
            self.source_name = s.name(host);
        }
        self
    }

    /// For sourceless instances (a trap, an item).
    pub fn source_name(mut self, name: &str) -> Self {
        self.source_name = Some(name.to_string());
        self
    }

    /// A translated source name ("condition.dndclasses.source.command").
    pub fn source_name_key(mut self, key: &str) -> Self {
        self.source_name = Some(format!("#{key}"));
        self
    }

    /// Same condition + source + key refreshes, never stacks.
    pub fn key(mut self, key: &str) -> Self {
        self.key = Some(key.to_string());
        self
    }

    /// Default `INDEFINITE`.
    pub fn ticks(mut self, ticks: i32) -> Self {
        self.ticks = if ticks < 0 { INDEFINITE } else { ticks };
        self
    }

    pub fn repeat_save(mut self, ability: Ability, dc: i32, every_ticks: i32) -> Self {
        self.save = Some((ability, dc, every_ticks.max(1)));
        self
    }

    /// Ability, DC and label from the entry.
    pub fn repeat_save_entry(mut self, entry: &MobSave, every_ticks: i32) -> Self {
        self = self.repeat_save(entry.ability, entry.dc, every_ticks);
        if self.save_label.is_none() {
            self.save_label = Some(entry.label_key.clone());
        }
        self
    }

    /// Default "condition.dndclasses.<id>.save".
    pub fn save_label(mut self, key: &str) -> Self {
        self.save_label = Some(key.to_string());
        self
    }

    /// Added to "condition" and the condition id.
    pub fn save_tags(mut self, tags: &[&str]) -> Self {
        self.save_tags.extend(tags.iter().map(|t| t.to_string()));
        self
    }

    /// A failed repeat save swaps to `next`.
    pub fn escalate_on_failure(mut self, next: Condition, next_ticks: i32) -> Self {
        self.escalate = Some((next, next_ticks));
        self
    }

    /// Ends when the source dies, leaves or is more than 64 blocks away (100 ticks grace).
    pub fn ends_with_source(mut self) -> Self {
        self.ends_with_source = true;
        self
    }

    /// Not saved (holds owned by live code).
    pub fn transient_instance(mut self) -> Self {
        self.transient = true;
        self
    }

    /// No action-bar message.
    pub fn silent(mut self) -> Self {
        self.silent = true;
        self
    }

    /// Applies it. Returns the instance, or None if immune or vetoed.
    pub fn apply(self, host: &mut dyn ServerHost) -> Option<Instance> {
        let target = self.target;
        if !target.alive(host) {
            return None;
        }
        load(host, target);
        let name = target.name(host);
        if let Some(reason) = immune_reason(host, target, self.condition, self.source_entity) {
            let word = reason.rsplit('.').next().unwrap_or(&reason).to_string();
            super::log(format!(
                "[Conditions] {name} immune to {} ({word})",
                self.condition.id()
            ));
            return None;
        }
        let mut ticks = self.ticks;
        for f in snapshot(&APPLY_HOOKS) {
            ticks = f(host, target, self.condition, self.source_entity, ticks);
            if ticks == VETO {
                super::log(format!(
                    "[Conditions] {name} {} vetoed",
                    self.condition.id()
                ));
                return None;
            }
            if ticks < 0 {
                ticks = INDEFINITE;
            }
        }
        if ticks == 0 {
            return None;
        }
        let now = target.game_time(host);
        let slot_key = self.key.clone().unwrap_or_else(|| {
            self.source_uuid
                .map_or_else(|| NO_KEY.to_string(), |u| format!("{u:032x}"))
        });
        let save = self.save.map(|(ability, dc, every)| {
            let mut tags = vec!["condition".to_string(), self.condition.id().to_string()];
            tags.extend(self.save_tags.iter().cloned());
            RepeatSave {
                ability,
                dc,
                every,
                label_key: self
                    .save_label
                    .clone()
                    .unwrap_or_else(|| format!("{}.save", self.condition.translation_key())),
                tags,
                escalate_to: self.escalate.map(|e| e.0),
                escalate_ticks: self.escalate.map_or(0, |e| e.1),
                next_at: now + i64::from(every),
            }
        });
        let inst = Instance {
            condition: self.condition,
            key: slot_key.clone(),
            source: self.source_uuid,
            source_name: self.source_name.clone(),
            applied_at: now,
            ends_at: if ticks < 0 {
                -1
            } else {
                now + i64::from(ticks)
            },
            save: save.clone(),
            ends_with_source: self.ends_with_source,
            transient: self.transient,
        };
        let mut list = list_of(target);
        let existing = list
            .iter()
            .position(|o| o.same_slot(self.condition, self.source_uuid, &slot_key));
        if let Some(i) = existing
            && !inst.ends_after(&list[i])
        {
            return Some(list[i].clone()); // refresh, not stack: the old one already lasts at least as long
        }
        let fresh_condition = !has(target, self.condition);
        if let Some(i) = existing {
            list.remove(i);
        }
        list.push(inst.clone());
        store(host, target, list);
        super::log(format!(
            "[Conditions] {name} +{} ({}, {}{})",
            self.condition.id(),
            self.source_name.as_deref().unwrap_or("no source"),
            if ticks < 0 {
                "indefinite".to_string()
            } else {
                format!("{ticks}t")
            },
            save.as_ref().map_or(String::new(), |s| format!(
                ", save {} {}/{}t{}",
                s.ability.short_key(),
                s.dc,
                s.every,
                s.escalate_to
                    .map_or(String::new(), |e| format!(" -> {}", e.id()))
            ))
        ));
        effects::on_applied(host, target, &inst, fresh_condition, self.silent);
        for f in snapshot(&APPLIED) {
            f(host, target, &inst, existing.is_none());
        }
        Some(inst)
    }
}

/// Wires the system in; called from `d20::register`.
pub(crate) fn register() {
    immunities::register();
    effects::register();
    class_features::register();
}

/// Label helper for condition names.
pub fn name_label(c: Condition) -> Label {
    Label::tr(c.translation_key())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(c: Condition, ends: i64) -> Instance {
        Instance {
            condition: c,
            key: NO_KEY.into(),
            source: Some(7),
            source_name: Some("Lich".into()),
            applied_at: 1,
            ends_at: ends,
            save: Some(RepeatSave {
                ability: Ability::Wis,
                dc: 15,
                every: 60,
                label_key: "x".into(),
                tags: vec!["condition".into(), "frightened".into()],
                escalate_to: Some(Condition::Petrified),
                escalate_ticks: -1,
                next_at: 61,
            }),
            ends_with_source: true,
            transient: false,
        }
    }

    #[test]
    fn mask_derives_incapacitated() {
        let m = compute_mask(&[inst(Condition::Stunned, 10)]);
        assert_ne!(m & Condition::Incapacitated.bit(), 0);
        assert!(!mask_can_move(m));
        assert_eq!(
            compute_mask(&[inst(Condition::Prone, 10)]) & Condition::Incapacitated.bit(),
            0
        );
    }

    #[test]
    fn ends_after_rules() {
        assert!(inst(Condition::Prone, -1).ends_after(&inst(Condition::Prone, 100)));
        assert!(!inst(Condition::Prone, -1).ends_after(&inst(Condition::Prone, -1)));
        assert!(inst(Condition::Prone, 200).ends_after(&inst(Condition::Prone, 100)));
        assert!(!inst(Condition::Prone, 100).ends_after(&inst(Condition::Prone, -1)));
    }

    #[test]
    fn nbt_round_trip_and_transient_skipped() {
        let a = inst(Condition::Frightened, 500);
        assert_eq!(Instance::from_nbt(&a.to_nbt()), Some(a.clone()));
        let mut t = inst(Condition::Restrained, -1);
        t.transient = true;
        let back = decode_list(&encode_list(&vec![a.clone(), t]).unwrap()).unwrap();
        assert_eq!(back, vec![a]);
    }

    #[test]
    fn defaults_and_ids() {
        assert_eq!(Condition::Frightened.default_ticks(), 160);
        assert_eq!(Condition::Petrified.default_ticks(), INDEFINITE);
        assert_eq!(Condition::by_id("PARALYZED"), Some(Condition::Paralyzed));
        assert_eq!(Condition::Paralyzed.bit(), 1 << 9);
    }
}
