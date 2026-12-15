//! The quest engine (Java `quest/`): data-driven quests with chains, party-shared progress and
//! per-hero rewards, `/quest`, and the client view the Journal and tracker read.
//!
//! The manager is world state behind one lock; [`with_manager`] hands it a host-backed
//! [`QuestWorld`] that defers every write to players (chat, items, reputation, maps) until the
//! lock is released, so a hook the write fires can use the quest engine again.

pub mod actions;
pub mod client;
pub mod command;
pub mod contracts;
pub mod hooks;
pub mod host;
pub mod manager;
pub mod model;
pub mod reload;
pub mod sync;
pub mod util;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

use mod_api::{Compound, Holder, ServerHost, Text};

use self::host as qh;
use self::manager::{QuestManager, QuestWorld};
use self::model::{Action, IdOrTag, QuestDefinition};
use self::util::PlayerId;
use crate::faction::ReputationTier;

// ------------------------------------------------------------------ loaded quests

static QUESTS: RwLock<BTreeMap<String, Arc<QuestDefinition>>> = RwLock::new(BTreeMap::new());

pub fn get(id: &str) -> Option<Arc<QuestDefinition>> {
    QUESTS.read().ok()?.get(id).cloned()
}

pub fn all() -> Vec<Arc<QuestDefinition>> {
    QUESTS
        .read()
        .map(|q| q.values().cloned().collect())
        .unwrap_or_default()
}

/// Parses every `data/<ns>/quests/<path>.json`; a bad file is logged and skipped.
pub fn load(files: &[(String, Vec<u8>)]) -> BTreeMap<String, Arc<QuestDefinition>> {
    let mut loaded = BTreeMap::new();
    for (id, bytes) in files {
        match util::parse_object(bytes).and_then(|json| QuestDefinition::parse(id, &json)) {
            Ok(q) => {
                loaded.insert(id.clone(), Arc::new(q));
            }
            Err(e) => util::log_warn("Quests", format!("Skipping quest {id}: {e}")),
        }
    }
    for q in loaded.values() {
        for action in q
            .stages
            .iter()
            .flat_map(|s| s.on_complete.iter())
            .chain(&q.rewards)
            .chain(&q.on_accept)
        {
            if let Action::StartQuest { quest } = action
                && !loaded.contains_key(quest)
            {
                util::log_warn("Quests", format!("{} starts unknown quest {quest}", q.id));
            }
        }
    }
    util::log_info("Quests", format!("Loaded {} quests", loaded.len()));
    loaded
}

pub fn publish(quests: BTreeMap<String, Arc<QuestDefinition>>) {
    if let Ok(mut q) = QUESTS.write() {
        *q = quests;
    }
    RESYNC_ALL.store(true, std::sync::atomic::Ordering::Relaxed);
}

static RESYNC_ALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// ------------------------------------------------------------------ world state

static MANAGER: Mutex<Option<QuestManager>> = Mutex::new(None);

/// Deferred writes the host world collects while the manager is locked.
pub enum Deferred {
    Tell(PlayerId, Text),
    ActionBar(PlayerId, Text),
    Sound(PlayerId, &'static str, f32, f32),
    Action(PlayerId, Arc<QuestDefinition>, Action),
}

/// The host-backed world: reads go straight to the host, writes are queued.
pub struct HostWorld<'h> {
    pub host: &'h mut dyn ServerHost,
    pub deferred: Vec<Deferred>,
}

fn static_sound(s: &str) -> &'static str {
    match s {
        "minecraft:ui.toast.in" => "minecraft:ui.toast.in",
        "minecraft:ui.toast.challenge_complete" => "minecraft:ui.toast.challenge_complete",
        "minecraft:entity.player.levelup" => "minecraft:entity.player.levelup",
        "minecraft:item.book.page_turn" => "minecraft:item.book.page_turn",
        _ => "minecraft:ui.button.click",
    }
}

impl QuestWorld for HostWorld<'_> {
    fn quest(&self, id: &str) -> Option<Arc<QuestDefinition>> {
        get(id)
    }
    fn is_online(&mut self, player: PlayerId) -> bool {
        self.host.player(player).is_some()
    }
    fn is_ignored(&mut self, player: PlayerId) -> bool {
        crate::dm::is_dm(self.host, player)
    }
    fn day(&mut self) -> i64 {
        qh::day(self.host)
    }
    fn tier(&mut self, player: PlayerId, faction: &str) -> Option<ReputationTier> {
        let f = crate::faction::get(faction)?;
        Some(crate::faction::tier(self.host, player, &f))
    }
    fn faction_name(&mut self, faction: &str) -> Text {
        crate::faction::faction_name(faction)
    }
    fn count_items(&mut self, player: PlayerId, item: &IdOrTag) -> i32 {
        qh::count_items(self.host, player, item)
    }
    fn take_items(&mut self, player: PlayerId, item: &IdOrTag, amount: i32) -> i32 {
        qh::take_items(self.host, player, item, amount)
    }
    fn nearby_party(&mut self, player: PlayerId) -> Vec<PlayerId> {
        contracts::nearby_party_members(self.host, player, contracts::SHARE_RADIUS)
    }
    fn party(&mut self, player: PlayerId) -> Option<Vec<PlayerId>> {
        contracts::party_members(self.host, player)
    }
    fn name(&mut self, player: PlayerId) -> String {
        qh::name(self.host, player)
    }
    fn tell(&mut self, player: PlayerId, text: Text) {
        self.deferred.push(Deferred::Tell(player, text));
    }
    fn action_bar(&mut self, player: PlayerId, text: Text) {
        self.deferred.push(Deferred::ActionBar(player, text));
    }
    fn sound(&mut self, player: PlayerId, sound: &str, volume: f32, pitch: f32) {
        self.deferred
            .push(Deferred::Sound(player, static_sound(sound), volume, pitch));
    }
    fn run_action(&mut self, player: PlayerId, quest: &QuestDefinition, action: &Action) {
        let quest = get(&quest.id).unwrap_or_else(|| Arc::new(quest.clone()));
        self.deferred
            .push(Deferred::Action(player, quest, action.clone()));
    }
}

/// Runs `f` on the world's quest manager, then applies the writes it queued.
pub fn with_manager<R>(
    host: &mut dyn ServerHost,
    f: impl FnOnce(&mut QuestManager, &mut HostWorld<'_>) -> R,
) -> R {
    let (result, deferred) = {
        let mut guard = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
        let manager = guard.get_or_insert_with(QuestManager::new);
        let mut world = HostWorld {
            host: &mut *host,
            deferred: Vec::new(),
        };
        let r = f(manager, &mut world);
        (r, world.deferred)
    };
    for d in deferred {
        match d {
            Deferred::Tell(p, t) => qh::tell(host, p, t),
            Deferred::ActionBar(p, t) => qh::action_bar(host, p, t),
            Deferred::Sound(p, s, v, pitch) => qh::sound(host, p, s, v, pitch),
            Deferred::Action(p, q, a) => actions::run(host, p, &q, &a),
        }
    }
    result
}

/// Read-only access (no world calls).
pub fn read_manager<R>(f: impl FnOnce(&QuestManager) -> R) -> R {
    let mut guard = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(QuestManager::new))
}

// ------------------------------------------------------------------ persistence
//
// TODO(horizon-api): there is no world-wide SavedData; the Java keeps `dndclasses_quests` in the
// overworld's PersistentStateManager. The manager is saved as a Level attachment on the
// overworld, written from `level_tick_post` when the overworld is the level in place.

fn encode(c: &Compound) -> Result<Compound, mod_api::AttachmentError> {
    Ok(c.clone())
}

fn decode(c: &Compound) -> Result<Compound, mod_api::AttachmentError> {
    Ok(c.clone())
}

pub static SAVED: mod_api::AttachmentType<Compound> = mod_api::AttachmentType {
    namespace: "dndclasses",
    name: "quests",
    default: Compound::new,
    codec: Some(mod_api::AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: false,
};

static LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The overworld's level tick: load the saved state once, then save it when it changed.
pub fn overworld_tick(host: &mut dyn ServerHost) {
    if !LOADED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let saved = SAVED.get(host, Holder::Level).unwrap_or_default();
        let mut guard = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(QuestManager::from_nbt(&saved));
        return;
    }
    let snapshot = {
        let mut guard = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
        let m = guard.get_or_insert_with(QuestManager::new);
        if !m.is_dirty() {
            return;
        }
        m.clear_dirty();
        m.to_nbt()
    };
    let _ = SAVED.set(host, Holder::Level, snapshot);
}

/// The world closed: forget its state so the next world loads its own.
pub fn server_stopped() {
    LOADED.store(false, std::sync::atomic::Ordering::Relaxed);
    *MANAGER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// ------------------------------------------------------------------ events (Java QuestEvents)

const TICK_INTERVAL: u64 = 20;

/// A kill by `killer` (a player, or a pet's owner) of `killed`.
pub fn on_kill(
    host: &mut dyn ServerHost,
    killer: PlayerId,
    killed: mod_api::EntityRef,
    kind: &str,
) {
    if contracts::is_boss_minion(host, killed) {
        return;
    }
    if kind == "dndclasses:lich" && contracts::lich_soul_fled(host, killed) {
        return;
    }
    let level = killed.level(host);
    let pos = killed.block_position(host).unwrap_or([0, 0, 0]);
    let mob_pos = killed.position(host).unwrap_or([0.0; 3]);
    let mut kinds = vec![kind.to_owned()];
    // TODO(merge): entities — a phylactery smashed while its Lich reforms also counts as the Lich
    // (`PhylacteryEntity.isReforming`).
    if kind == "dndclasses:phylactery"
        && killed
            .tags(host)
            .unwrap_or_default()
            .iter()
            .any(|t| t == "dndclasses.reforming")
    {
        kinds.push("dndclasses:lich".to_owned());
    }
    for as_kind in kinds {
        // Answer the matchers this killer's current stages use before locking the manager.
        let matchers: Vec<(IdOrTag, Option<IdOrTag>)> = read_manager(|m| {
            m.instances_of(killer)
                .iter()
                .filter_map(|i| get(&i.quest).map(|q| (q, i.stage)))
                .flat_map(|(q, stage)| {
                    q.stage(stage)
                        .objectives
                        .iter()
                        .filter_map(|o| match &o.kind {
                            model::ObjectiveKind::Kill { entity, within, .. } => {
                                Some((entity.clone(), within.clone()))
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        });
        let mut tag_hits = Vec::new();
        let mut structure_hits = Vec::new();
        for (entity, within) in &matchers {
            if let IdOrTag::Tag(tag) = entity {
                tag_hits.push((tag.clone(), qh::entity_type_in_tag(host, &as_kind, tag)));
            }
            if let Some(w) = within {
                let hit = level.is_some_and(|l| qh::in_structure(host, l, pos, w));
                structure_hits.push((w.clone(), hit));
            }
        }
        let in_tag = |tag: &str| tag_hits.iter().any(|(t, hit)| t == tag && *hit);
        let in_structure = |s: &IdOrTag| structure_hits.iter().any(|(m, hit)| m == s && *hit);
        let drops = with_manager(host, |m, w| {
            m.on_kill(w, killer, &as_kind, &in_tag, &in_structure)
        });
        for d in drops {
            actions::roll_quest_drop(host, killer, level, mob_pos, &d);
        }
    }
}

/// Every second: visit objectives, then the client views of players whose quests changed.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    if !tick.is_multiple_of(TICK_INTERVAL) {
        return;
    }
    for p in qh::online(host) {
        if p.is_spectator(host).unwrap_or(false) {
            continue;
        }
        let uuid = p.uuid();
        let dimension = p.dimension(host).map(|d| d.to_string()).unwrap_or_default();
        let level = p.level(host);
        let pos = p.entity().block_position(host).unwrap_or([0, 0, 0]);
        with_manager(host, |m, w| {
            let structures: Vec<String> = level
                .and_then(|l| l.structures_at(&*w.host, pos))
                .unwrap_or_default()
                .into_iter()
                .filter(|s| s.in_piece)
                .map(|s| s.structure)
                .collect();
            let host_ref: &dyn ServerHost = &*w.host;
            let membership: Vec<(IdOrTag, bool)> = m
                .instances_of(uuid)
                .iter()
                .filter_map(|i| get(&i.quest).map(|q| (q, i.stage)))
                .flat_map(|(q, stage)| {
                    q.stage(stage)
                        .objectives
                        .iter()
                        .filter_map(|o| match &o.kind {
                            model::ObjectiveKind::Visit {
                                structure: Some(s), ..
                            } => Some(s.clone()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                })
                .map(|s| {
                    let hit = structures.iter().any(|id| {
                        s.matches(id, |tag| {
                            qh::in_tag(host_ref, "minecraft:worldgen/structure", id, tag)
                        })
                    });
                    (s, hit)
                })
                .collect();
            let in_structure = |s: &IdOrTag| membership.iter().any(|(m, hit)| m == s && *hit);
            m.tick_visits(w, uuid, &dimension, &in_structure);
        });
    }
    if RESYNC_ALL.swap(false, std::sync::atomic::Ordering::Relaxed) {
        let players: Vec<PlayerId> = qh::online(host).iter().map(|p| p.uuid()).collect();
        with_manager(host, |m, _| {
            players.into_iter().for_each(|p| m.request_sync(p))
        });
    }
    let dirty = with_manager(host, |m, _| m.take_needs_sync());
    for p in dirty {
        sync::send(host, p);
    }
}

pub fn on_login(host: &mut dyn ServerHost, player: PlayerId) {
    with_manager(host, |m, w| m.on_join(w, player));
    sync::send(host, player);
}

/// Called by the raid package: a goblin raid on a settlement kind was won.
pub fn on_raid_won(host: &mut dyn ServerHost, defenders: &[PlayerId], settlement: &str) {
    with_manager(host, |m, w| m.on_raid_won(w, defenders, settlement));
}

/// Called by the party commands when a player leaves or is removed from their party
/// (registered with `systems::party::command::add_leave_listener`).
pub fn on_party_left(host: &mut dyn ServerHost, player: PlayerId) {
    with_manager(host, |m, w| m.on_party_left(w, player));
}

/// NPC dialogue: `player` spoke with an NPC with `role`.
pub fn talked_to(host: &mut dyn ServerHost, player: PlayerId, role: &str) -> manager::TalkResult {
    with_manager(host, |m, w| m.talked_to(w, player, role))
}

pub fn has_business_with(host: &mut dyn ServerHost, player: PlayerId, role: &str) -> bool {
    with_manager(host, |m, w| m.has_business_with(w, player, role))
}

pub fn check_passed(host: &mut dyn ServerHost, player: PlayerId, skill: &str) {
    with_manager(host, |m, w| m.check_passed(w, player, skill));
}

#[cfg(test)]
mod data_tests {
    /// Every quest and faction file the Java ships parses (the copies `assets` makes are the same).
    fn files(folder: &str) -> Vec<(String, Vec<u8>)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../src/main/resources/data/dndclasses")
            .join(folder);
        let mut out = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "json") {
                    let rel = path.strip_prefix(&root).unwrap().with_extension("");
                    out.push((
                        format!("dndclasses:{}", rel.to_string_lossy().replace('\\', "/")),
                        std::fs::read(&path).unwrap(),
                    ));
                }
            }
        }
        out
    }

    #[test]
    fn shipped_quests_parse() {
        let f = files("quests");
        assert!(!f.is_empty());
        for (id, bytes) in &f {
            let json = super::util::parse_object(bytes).unwrap();
            super::model::QuestDefinition::parse(id, &json).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }

    #[test]
    fn shipped_factions_parse() {
        let f = files("factions");
        assert_eq!(super::super::faction::load(&f).len(), f.len());
    }
}
