//! Quest state for the whole world (Java `QuestManager`, `QuestInstance`): the started quest
//! instances, and per player the finished quests, the tracked quest and pending actions (rewards
//! waiting at the giver, and stage actions for participants who were offline).
//!
//! The manager is pure: everything it needs from the game, and everything it does to players,
//! goes through [`QuestWorld`], so the logic is unit-tested without a host and the host glue can
//! defer its writes until the manager's lock is released.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use mod_api::{Compound, Tag, Text};

use super::model::{
    Action, IdOrTag, MAX_ACTIVE, Objective, ObjectiveKind, QuestDefinition, QuestDrop, role_name,
};
use super::util::{self, Color, PlayerId, TextExt, lit, tr};
use crate::faction::ReputationTier;

/// What the manager asks of the game and does to players.
pub trait QuestWorld {
    fn quest(&self, id: &str) -> Option<Arc<QuestDefinition>>;
    fn is_online(&mut self, player: PlayerId) -> bool;
    /// DMs in DM mode: never participants, and their actions give no progress.
    fn is_ignored(&mut self, player: PlayerId) -> bool;
    fn day(&mut self) -> i64;
    /// The player's tier with a faction, or None for an unknown faction.
    fn tier(&mut self, player: PlayerId, faction: &str) -> Option<ReputationTier>;
    fn faction_name(&mut self, faction: &str) -> Text;
    fn count_items(&mut self, player: PlayerId, item: &IdOrTag) -> i32;
    fn take_items(&mut self, player: PlayerId, item: &IdOrTag, amount: i32) -> i32;
    /// Party members online, in the same dimension and within the share radius (player excluded).
    fn nearby_party(&mut self, player: PlayerId) -> Vec<PlayerId>;
    /// The player's party, the player included, or None.
    fn party(&mut self, player: PlayerId) -> Option<Vec<PlayerId>>;
    fn name(&mut self, player: PlayerId) -> String;
    fn display_name(&mut self, player: PlayerId) -> Text {
        let n = self.name(player);
        lit(n)
    }
    fn tell(&mut self, player: PlayerId, text: Text);
    fn action_bar(&mut self, player: PlayerId, text: Text);
    fn sound(&mut self, player: PlayerId, sound: &str, volume: f32, pitch: f32);
    /// Runs one per-hero action for an online player.
    fn run_action(&mut self, player: PlayerId, quest: &QuestDefinition, action: &Action);
}

/// Why a quest command or start failed, as a message for the player.
#[derive(Clone, Debug, PartialEq)]
pub struct QuestError(pub Box<Text>);

pub type QuestResult<T> = Result<T, QuestError>;

fn err<T>(key: &str, args: Vec<Text>) -> QuestResult<T> {
    Err(QuestError(Box::new(tr(key, args))))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingKind {
    /// `on_accept` actions (the player was added while offline).
    Accept,
    /// A stage's `on_complete` actions (the stage finished while they were offline).
    Stage,
    /// The finished quest's rewards, paid at the giver.
    Reward,
}

impl PendingKind {
    fn name(self) -> &'static str {
        match self {
            PendingKind::Accept => "ACCEPT",
            PendingKind::Stage => "STAGE",
            PendingKind::Reward => "REWARD",
        }
    }
    fn by_name(s: &str) -> Option<Self> {
        match s {
            "ACCEPT" => Some(PendingKind::Accept),
            "STAGE" => Some(PendingKind::Stage),
            "REWARD" => Some(PendingKind::Reward),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub quest: String,
    pub kind: PendingKind,
    pub stage: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerRecord {
    /// Finished quests and the day they were finished, oldest first.
    pub finished: Vec<(String, i64)>,
    pub pending: Vec<Pending>,
    pub tracked: i32,
}

impl Default for PlayerRecord {
    fn default() -> Self {
        PlayerRecord {
            finished: Vec::new(),
            pending: Vec::new(),
            tracked: -1,
        }
    }
}

/// One started quest, shared by its participants.
#[derive(Clone, Debug, PartialEq)]
pub struct QuestInstance {
    pub id: i32,
    pub quest: String,
    /// Current stage, 0-based.
    pub stage: usize,
    pub progress: Vec<i32>,
    pub flags: BTreeSet<String>,
    /// In join order.
    pub participants: Vec<PlayerId>,
    pub started_day: i64,
}

impl QuestInstance {
    pub fn progress(&self, index: usize) -> i32 {
        self.progress.get(index).copied().unwrap_or(0)
    }

    fn set_progress(&mut self, index: usize, value: i32) {
        if index >= self.progress.len() {
            self.progress.resize(index + 1, 0);
        }
        self.progress[index] = value;
    }

    fn set_stage(&mut self, stage: usize, objectives: usize) {
        self.stage = stage;
        self.progress = vec![0; objectives];
    }

    pub fn has(&self, player: PlayerId) -> bool {
        self.participants.contains(&player)
    }
}

/// What talking to an NPC did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TalkResult {
    pub hand_ins: i32,
    pub rewarded: Vec<Text>,
}

impl TalkResult {
    pub fn any(&self) -> bool {
        self.hand_ins > 0 || !self.rewarded.is_empty()
    }
}

/// A quest drop to spawn at the killed mob for the killer.
#[derive(Clone, Debug, PartialEq)]
pub struct DropRoll {
    pub item: String,
    pub chance: f64,
}

#[derive(Debug, Default)]
pub struct QuestManager {
    next_id: i32,
    instances: BTreeMap<i32, QuestInstance>,
    players: HashMap<PlayerId, PlayerRecord>,
    /// Players whose client view is out of date.
    needs_sync: HashSet<PlayerId>,
    dirty: bool,
}

const SOUND_TOAST_IN: &str = "minecraft:ui.toast.in";
const SOUND_CHALLENGE: &str = "minecraft:ui.toast.challenge_complete";
const SOUND_LEVELUP: &str = "minecraft:entity.player.levelup";

impl QuestManager {
    pub fn new() -> Self {
        QuestManager {
            next_id: 1,
            ..Default::default()
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn take_needs_sync(&mut self) -> Vec<PlayerId> {
        self.needs_sync.drain().collect()
    }

    pub fn request_sync(&mut self, player: PlayerId) {
        self.needs_sync.insert(player);
    }

    // ------------------------------------------------------------ reading

    pub fn instances_of(&self, player: PlayerId) -> Vec<&QuestInstance> {
        self.instances.values().filter(|i| i.has(player)).collect()
    }

    fn ids_of(&self, player: PlayerId) -> Vec<i32> {
        self.instances
            .values()
            .filter(|i| i.has(player))
            .map(|i| i.id)
            .collect()
    }

    pub fn instance_of(&self, player: PlayerId, quest: &str) -> Option<&QuestInstance> {
        self.instances
            .values()
            .find(|i| i.quest == quest && i.has(player))
    }

    pub fn instance(&self, id: i32) -> Option<&QuestInstance> {
        self.instances.get(&id)
    }

    pub fn has_finished(&self, player: PlayerId, quest: &str) -> bool {
        self.players
            .get(&player)
            .is_some_and(|r| r.finished.iter().any(|(q, _)| q == quest))
    }

    pub fn finished(&self, player: PlayerId) -> Vec<(String, i64)> {
        self.players
            .get(&player)
            .map(|r| r.finished.clone())
            .unwrap_or_default()
    }

    pub fn unclaimed(&self, player: PlayerId) -> Vec<String> {
        self.players
            .get(&player)
            .map(|r| {
                r.pending
                    .iter()
                    .filter(|p| p.kind == PendingKind::Reward)
                    .map(|p| p.quest.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn tracked(&self, player: PlayerId) -> i32 {
        self.players.get(&player).map_or(-1, |r| r.tracked)
    }

    fn record(&mut self, player: PlayerId) -> &mut PlayerRecord {
        self.players.entry(player).or_default()
    }

    fn title(world: &dyn QuestWorld, quest: &str) -> Text {
        world
            .quest(quest)
            .map(|q| q.title.clone())
            .unwrap_or_else(|| lit(quest))
    }

    /// Why `player` can't take `quest` right now, or None if they can.
    pub fn why_cant_start(
        &self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        quest: &QuestDefinition,
    ) -> Option<Text> {
        if world.is_ignored(player) {
            return Some(tr("quest.dndclasses.error.ignored", vec![]));
        }
        if self.instance_of(player, &quest.id).is_some() {
            return Some(tr(
                "quest.dndclasses.error.already_active",
                vec![quest.title.clone()],
            ));
        }
        if self.instances_of(player).len() >= MAX_ACTIVE {
            return Some(tr(
                "quest.dndclasses.error.too_many",
                vec![lit(MAX_ACTIVE.to_string())],
            ));
        }
        if let Some((_, day)) = self
            .players
            .get(&player)
            .and_then(|r| r.finished.iter().find(|(q, _)| *q == quest.id))
        {
            if !quest.repeatable() {
                return Some(tr(
                    "quest.dndclasses.error.already_done",
                    vec![quest.title.clone()],
                ));
            }
            let wait = day + i64::from(quest.cooldown_days) - world.day();
            if wait > 0 {
                return Some(tr(
                    "quest.dndclasses.error.cooldown",
                    vec![quest.title.clone(), lit(wait.to_string())],
                ));
            }
        }
        for required in &quest.requires.quests {
            if !self.has_finished(player, required) {
                return Some(tr(
                    "quest.dndclasses.error.requires_quest",
                    vec![Self::title(world, required)],
                ));
            }
        }
        let any = &quest.requires.any_quests;
        if !any.is_empty() && !any.iter().any(|q| self.has_finished(player, q)) {
            let mut names = util::empty();
            for (i, q) in any.iter().enumerate() {
                if i > 0 {
                    names = names.append(tr("quest.dndclasses.error.or", vec![]));
                }
                names = names.append(Self::title(world, q));
            }
            return Some(tr("quest.dndclasses.error.requires_quest", vec![names]));
        }
        for (faction, needed) in &quest.requires.rep {
            if let Some(tier) = world.tier(player, faction)
                && !tier.at_least(*needed)
            {
                let fname = world.faction_name(faction);
                return Some(tr(
                    "quest.dndclasses.error.requires_rep",
                    vec![needed.display_name(), fname],
                ));
            }
        }
        None
    }

    // ------------------------------------------------------------ starting and joining

    /// Starts `quest` for `starter` and their nearby party. `admin` skips the requirement,
    /// finished and cooldown checks (admin commands, rumours).
    pub fn start(
        &mut self,
        world: &mut dyn QuestWorld,
        starter: PlayerId,
        quest: &Arc<QuestDefinition>,
        admin: bool,
    ) -> QuestResult<i32> {
        if admin {
            if world.is_ignored(starter) {
                return err("quest.dndclasses.error.ignored", vec![]);
            }
            if self.instance_of(starter, &quest.id).is_some() {
                return err(
                    "quest.dndclasses.error.already_active",
                    vec![quest.title.clone()],
                );
            }
            if self.instances_of(starter).len() >= MAX_ACTIVE {
                return err(
                    "quest.dndclasses.error.too_many",
                    vec![lit(MAX_ACTIVE.to_string())],
                );
            }
        } else if let Some(why) = self.why_cant_start(world, starter, quest) {
            return Err(QuestError(Box::new(why)));
        }
        let mut participants = vec![starter];
        let nearby = world.nearby_party(starter);
        for member in &nearby {
            if world.is_ignored(*member) {
                continue;
            }
            if self.instance_of(*member, &quest.id).is_some()
                || self.instances_of(*member).len() >= MAX_ACTIVE
            {
                world.tell(
                    *member,
                    tr("quest.dndclasses.skipped_self", vec![quest.title.clone()])
                        .color(Color::Gray),
                );
                let name = world.display_name(*member);
                world.tell(
                    starter,
                    tr("quest.dndclasses.skipped", vec![name, quest.title.clone()])
                        .color(Color::Gray),
                );
                continue;
            }
            participants.push(*member);
        }
        let id = self.create(world, quest, participants);
        let names = self.names(world, id);
        let starter_name = world.name(starter);
        util::log_info(
            "Quests",
            format!(
                "#{id} {} started by {starter_name} with {names:?}",
                quest.id
            ),
        );
        // Party members too far away (or in another dimension) can join later.
        if let Some(party) = world.party(starter) {
            for member in party {
                if member != starter
                    && !nearby.contains(&member)
                    && world.is_online(member)
                    && !world.is_ignored(member)
                {
                    let name = world.display_name(starter);
                    world.tell(
                        member,
                        tr(
                            "quest.dndclasses.join_offer",
                            vec![name, quest.title.clone()],
                        )
                        .color(Color::Yellow)
                        .append(lit(" "))
                        .append(join_link(id)),
                    );
                }
            }
        }
        Ok(id)
    }

    /// Starts a quest from a reward action; failures are told to the player.
    fn start_from_action(&mut self, world: &mut dyn QuestWorld, player: PlayerId, quest_id: &str) {
        let Some(quest) = world.quest(quest_id) else {
            util::log_warn("Quests", format!("start_quest: unknown quest {quest_id}"));
            return;
        };
        if self.instance_of(player, quest_id).is_some() {
            return;
        }
        if let Err(QuestError(text)) = self.start(world, player, &quest, true) {
            world.tell(player, (*text).color(Color::Red));
        }
    }

    /// The next quest in a chain, for the same participants (online or not).
    fn start_follow_up(
        &mut self,
        world: &mut dyn QuestWorld,
        quest_id: &str,
        from: &[PlayerId],
        from_id: i32,
    ) {
        let Some(quest) = world.quest(quest_id) else {
            util::log_warn("Quests", format!("start_quest: unknown quest {quest_id}"));
            return;
        };
        let participants: Vec<PlayerId> = from
            .iter()
            .copied()
            .filter(|p| {
                self.instance_of(*p, quest_id).is_none() && self.instances_of(*p).len() < MAX_ACTIVE
            })
            .collect();
        if !participants.is_empty() {
            let id = self.create(world, &quest, participants);
            let names = self.names(world, id);
            util::log_info(
                "Quests",
                format!("#{id} {quest_id} follows on from #{from_id} with {names:?}"),
            );
        }
    }

    fn create(
        &mut self,
        world: &mut dyn QuestWorld,
        quest: &Arc<QuestDefinition>,
        participants: Vec<PlayerId>,
    ) -> i32 {
        let id = self.next_id;
        self.next_id += 1;
        let instance = QuestInstance {
            id,
            quest: quest.id.clone(),
            stage: 0,
            progress: vec![0; quest.stage(0).objectives.len()],
            flags: BTreeSet::new(),
            participants: participants.clone(),
            started_day: world.day(),
        };
        self.instances.insert(id, instance);
        for p in &participants {
            self.record(*p).tracked = id;
        }
        for p in self.online(world, id) {
            world.tell(
                p,
                tr("quest.dndclasses.started", vec![quest.title.clone()]).color(Color::Gold),
            );
            self.announce_stage(world, p, quest, id);
            world.sound(p, SOUND_TOAST_IN, 1.0, 1.0);
        }
        self.run_actions(
            world,
            Some(id),
            quest,
            &quest.on_accept,
            PendingKind::Accept,
            0,
            &participants,
        );
        self.changed(id);
        id
    }

    /// `/quest join`: a party member joins a quest another member started.
    pub fn join(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        instance_id: i32,
    ) -> QuestResult<i32> {
        let quest = self
            .instances
            .get(&instance_id)
            .and_then(|i| world.quest(&i.quest));
        let (Some(instance), Some(quest)) = (self.instances.get(&instance_id), quest) else {
            return err(
                "quest.dndclasses.error.no_instance",
                vec![lit(instance_id.to_string())],
            );
        };
        if instance.has(player) {
            return err(
                "quest.dndclasses.error.already_active",
                vec![quest.title.clone()],
            );
        }
        if world.is_ignored(player) {
            return err("quest.dndclasses.error.ignored", vec![]);
        }
        let party = world.party(player);
        let shares = party
            .as_ref()
            .is_some_and(|members| instance.participants.iter().any(|p| members.contains(p)));
        if !shares {
            return err("quest.dndclasses.error.not_party", vec![]);
        }
        if self.instance_of(player, &quest.id).is_some() {
            return err(
                "quest.dndclasses.error.already_active",
                vec![quest.title.clone()],
            );
        }
        if self.instances_of(player).len() >= MAX_ACTIVE {
            return err(
                "quest.dndclasses.error.too_many",
                vec![lit(MAX_ACTIVE.to_string())],
            );
        }
        let name = world.display_name(player);
        for other in self.online(world, instance_id) {
            world.tell(
                other,
                tr(
                    "quest.dndclasses.joined_other",
                    vec![name.clone(), quest.title.clone()],
                )
                .color(Color::Yellow),
            );
        }
        if let Some(i) = self.instances.get_mut(&instance_id) {
            i.participants.push(player);
        }
        self.record(player).tracked = instance_id;
        world.tell(
            player,
            tr("quest.dndclasses.joined", vec![quest.title.clone()]).color(Color::Gold),
        );
        self.announce_stage(world, player, &quest, instance_id);
        self.run_actions(
            world,
            Some(instance_id),
            &quest,
            &quest.on_accept,
            PendingKind::Accept,
            0,
            &[player],
        );
        let n = world.name(player);
        util::log_info("Quests", format!("#{instance_id} {}: {n} joined", quest.id));
        self.changed(instance_id);
        Ok(instance_id)
    }

    /// The newest quest a party member is on that `player` could join.
    pub fn latest_offer(&self, world: &mut dyn QuestWorld, player: PlayerId) -> Option<i32> {
        let party = world.party(player)?;
        self.instances
            .values()
            .filter(|i| {
                !i.has(player)
                    && i.participants.iter().any(|p| party.contains(p))
                    && self.instance_of(player, &i.quest).is_none()
            })
            .map(|i| i.id)
            .max()
    }

    /// Leaves a quest; the others keep it. Returns the quest's title.
    pub fn abandon(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        quest_id: &str,
    ) -> QuestResult<Text> {
        let Some(id) = self.instance_of(player, quest_id).map(|i| i.id) else {
            return err("quest.dndclasses.error.not_active", vec![lit(quest_id)]);
        };
        let title = Self::title(world, quest_id);
        self.changed(id);
        self.remove_participant(id, player);
        let name = world.display_name(player);
        if self.instances.contains_key(&id) {
            for other in self.online(world, id) {
                world.tell(
                    other,
                    tr(
                        "quest.dndclasses.abandoned_other",
                        vec![name.clone(), title.clone()],
                    )
                    .color(Color::Gray),
                );
            }
        }
        let n = world.name(player);
        util::log_info("Quests", format!("#{id} {quest_id}: {n} abandoned"));
        Ok(title)
    }

    fn remove_participant(&mut self, id: i32, player: PlayerId) {
        if let Some(i) = self.instances.get_mut(&id) {
            i.participants.retain(|p| *p != player);
            if i.participants.is_empty() {
                self.instances.remove(&id);
            }
        }
        let newest = self.newest(player);
        let record = self.record(player);
        if record.tracked == id {
            record.tracked = newest;
        }
        self.needs_sync.insert(player);
        self.mark_dirty();
    }

    pub fn track(&mut self, player: PlayerId, quest_id: &str) -> QuestResult<()> {
        let Some(id) = self.instance_of(player, quest_id).map(|i| i.id) else {
            return err("quest.dndclasses.error.not_active", vec![lit(quest_id)]);
        };
        self.record(player).tracked = id;
        self.needs_sync.insert(player);
        self.mark_dirty();
        Ok(())
    }

    fn newest(&self, player: PlayerId) -> i32 {
        self.ids_of(player).into_iter().max().unwrap_or(-1)
    }

    /// A player left their party: they keep their own copy of every shared quest at its current
    /// progress, and the party keeps the original.
    pub fn on_party_left(&mut self, world: &mut dyn QuestWorld, player: PlayerId) {
        for id in self.ids_of(player) {
            let Some(instance) = self.instances.get_mut(&id) else {
                continue;
            };
            if instance.participants.len() < 2 {
                continue;
            }
            let quest = instance.quest.clone();
            self.changed(id);
            let instance = self.instances.get_mut(&id).expect("checked above");
            instance.participants.retain(|p| *p != player);
            let mut fork = instance.clone();
            fork.id = self.next_id;
            self.next_id += 1;
            fork.participants = vec![player];
            let fork_id = fork.id;
            self.instances.insert(fork_id, fork);
            let record = self.record(player);
            if record.tracked == id {
                record.tracked = fork_id;
            }
            let n = world.name(player);
            util::log_info(
                "Quests",
                format!("#{id} {quest}: {n} left the party, forked as #{fork_id}"),
            );
            if world.is_online(player) {
                let title = Self::title(world, &quest);
                world.tell(
                    player,
                    tr("quest.dndclasses.forked", vec![title]).color(Color::Gray),
                );
            }
            self.changed(fork_id);
        }
    }

    // ------------------------------------------------------------ progress

    /// A kill by `killer`. `kind` is the type it counts as; `in_structure` answers whether the kill
    /// happened inside a structure matcher. Returns the quest drops to roll for the killer (each
    /// at most once per quest, already filtered for `max`).
    pub fn on_kill(
        &mut self,
        world: &mut dyn QuestWorld,
        killer: PlayerId,
        kind: &str,
        entity_in_tag: &dyn Fn(&str) -> bool,
        in_structure: &dyn Fn(&IdOrTag) -> bool,
    ) -> Vec<DropRoll> {
        let mut drops = Vec::new();
        if world.is_ignored(killer) {
            return drops;
        }
        for id in self.ids_of(killer) {
            let Some(quest) = self.instances.get(&id).and_then(|i| world.quest(&i.quest)) else {
                continue;
            };
            let instance = &self.instances[&id];
            let objectives = &quest.stage(instance.stage).objectives;
            let mut counted = None;
            let mut drop: Option<&QuestDrop> = None;
            for (i, o) in objectives.iter().enumerate() {
                let ObjectiveKind::Kill {
                    entity,
                    within,
                    drop: d,
                    count,
                } = &o.kind
                else {
                    continue;
                };
                if !entity.matches(kind, entity_in_tag)
                    || within.as_ref().is_some_and(|w| !in_structure(w))
                {
                    continue;
                }
                if drop.is_none() {
                    drop = d.as_ref();
                }
                if counted.is_none() && instance.progress(i) < *count {
                    counted = Some(i);
                }
            }
            if let Some(d) = drop {
                let enough = self.has_enough(world, killer, id, objectives, d);
                let n = world.name(killer);
                util::log_info(
                    "Quests",
                    format!(
                        "#{id} {}: quest drop {} for {n}: {}",
                        quest.id,
                        d.item,
                        if enough { "has enough" } else { "rolled" }
                    ),
                );
                if !enough {
                    drops.push(DropRoll {
                        item: d.item.clone(),
                        chance: d.chance,
                    });
                }
            }
            if let Some(i) = counted {
                self.advance(world, id, &quest, i, 1);
            }
        }
        drops
    }

    fn has_enough(
        &self,
        world: &mut dyn QuestWorld,
        killer: PlayerId,
        id: i32,
        objectives: &[Objective],
        drop: &QuestDrop,
    ) -> bool {
        if drop.max <= 0 {
            return false;
        }
        let m = IdOrTag::Id(drop.item.clone());
        let mut have = world.count_items(killer, &m);
        for (i, o) in objectives.iter().enumerate() {
            if let ObjectiveKind::Deliver { item, .. } = &o.kind
                && *item == m
            {
                have += self.instances[&id].progress(i);
            }
        }
        have >= drop.max
    }

    /// Every second: `player` standing where a visit objective asks them to be.
    pub fn tick_visits(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        dimension: &str,
        in_structure: &dyn Fn(&IdOrTag) -> bool,
    ) {
        if world.is_ignored(player) {
            return;
        }
        for id in self.ids_of(player) {
            let Some(quest) = self.instances.get(&id).and_then(|i| world.quest(&i.quest)) else {
                continue;
            };
            let instance = &self.instances[&id];
            let hit = quest
                .stage(instance.stage)
                .objectives
                .iter()
                .enumerate()
                .find(|(i, o)| {
                    let ObjectiveKind::Visit {
                        structure,
                        dimension: dim,
                    } = &o.kind
                    else {
                        return false;
                    };
                    instance.progress(*i) < 1
                        && match (dim, structure) {
                            (Some(d), _) => d == dimension,
                            (None, Some(s)) => in_structure(s),
                            _ => false,
                        }
                });
            if let Some((i, _)) = hit {
                self.advance(world, id, &quest, i, 1);
            }
        }
    }

    /// `player` spoke with an NPC with `role`: counts talk objectives, hands in items, then pays out
    /// finished quests the role gives.
    pub fn talked_to(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        role: &str,
    ) -> TalkResult {
        if world.is_ignored(player) {
            return TalkResult::default();
        }
        let mut hand_ins = 0;
        while hand_ins < 32 && self.hand_in_once(world, player, role, true) {
            hand_ins += 1;
        }
        let rewarded = self
            .claim_where(world, player, &|q| q.giver.as_deref() == Some(role))
            .into_iter()
            .map(|q| q.title.clone())
            .collect();
        TalkResult { hand_ins, rewarded }
    }

    /// Whether talking to `role` would do anything right now. Changes nothing.
    pub fn has_business_with(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        role: &str,
    ) -> bool {
        if world.is_ignored(player) {
            return false;
        }
        if self.hand_in_once(world, player, role, false) {
            return true;
        }
        self.unclaimed(player).iter().any(|q| {
            world
                .quest(q)
                .is_some_and(|d| d.giver.as_deref() == Some(role))
        })
    }

    fn hand_in_once(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        role: &str,
        apply: bool,
    ) -> bool {
        for id in self.ids_of(player) {
            let Some(quest) = self.instances.get(&id).and_then(|i| world.quest(&i.quest)) else {
                continue;
            };
            let stage = self.instances[&id].stage;
            for (i, o) in quest.stage(stage).objectives.iter().enumerate() {
                let needed = o.count() - self.instances[&id].progress(i);
                if needed <= 0 {
                    continue;
                }
                match &o.kind {
                    ObjectiveKind::Talk { role: r } if r == role => {
                        if apply {
                            self.advance(world, id, &quest, i, 1);
                        }
                        return true;
                    }
                    ObjectiveKind::Deliver { item, role: r, .. }
                        if r == role && world.count_items(player, item) > 0 =>
                    {
                        if apply {
                            let given = world.take_items(player, item, needed);
                            self.advance(world, id, &quest, i, given);
                        }
                        return true;
                    }
                    ObjectiveKind::Collect { item, consume, .. }
                        if quest.giver.as_deref() == Some(role)
                            && world.count_items(player, item) >= needed =>
                    {
                        if apply {
                            if *consume {
                                world.take_items(player, item, needed);
                            }
                            self.advance(world, id, &quest, i, needed);
                        }
                        return true;
                    }
                    _ => {}
                }
            }
        }
        false
    }

    /// `player` passed a d20 check for `skill` in dialogue.
    pub fn check_passed(&mut self, world: &mut dyn QuestWorld, player: PlayerId, skill: &str) {
        if world.is_ignored(player) {
            return;
        }
        for id in self.ids_of(player) {
            let Some(quest) = self.instances.get(&id).and_then(|i| world.quest(&i.quest)) else {
                continue;
            };
            let instance = &self.instances[&id];
            let hit = quest
                .stage(instance.stage)
                .objectives
                .iter()
                .enumerate()
                .position(|(i, o)| {
                    matches!(&o.kind, ObjectiveKind::Check { skill: s, .. } if s == skill)
                        && instance.progress(i) < 1
                });
            if let Some(i) = hit {
                self.advance(world, id, &quest, i, 1);
            }
        }
    }

    /// A goblin raid on a `settlement` kind was won; `defenders` took part.
    pub fn on_raid_won(
        &mut self,
        world: &mut dyn QuestWorld,
        defenders: &[PlayerId],
        settlement: &str,
    ) {
        let mut done = HashSet::new();
        for player in defenders {
            if world.is_ignored(*player) {
                continue;
            }
            for id in self.ids_of(*player) {
                if !done.insert(id) {
                    continue;
                }
                let Some(quest) = self.instances.get(&id).and_then(|i| world.quest(&i.quest))
                else {
                    continue;
                };
                let instance = &self.instances[&id];
                let hit = quest.stage(instance.stage).objectives.iter().enumerate().position(|(i, o)| {
                    matches!(&o.kind, ObjectiveKind::Defend { settlement: s } if s == settlement) && instance.progress(i) < 1
                });
                if let Some(i) = hit {
                    self.advance(world, id, &quest, i, 1);
                }
            }
        }
    }

    fn advance(
        &mut self,
        world: &mut dyn QuestWorld,
        id: i32,
        quest: &Arc<QuestDefinition>,
        index: usize,
        amount: i32,
    ) {
        let Some(instance) = self.instances.get_mut(&id) else {
            return;
        };
        let objectives = &quest.stage(instance.stage).objectives;
        let Some(objective) = objectives.get(index) else {
            return;
        };
        let before = instance.progress(index);
        let after = objective.count().min(before + amount);
        if after == before {
            return;
        }
        instance.set_progress(index, after);
        let line = tr(
            "quest.dndclasses.progress",
            vec![
                objective.description(),
                lit(after.to_string()),
                lit(objective.count().to_string()),
            ],
        )
        .color(Color::Yellow);
        let all_done = objectives
            .iter()
            .enumerate()
            .all(|(i, o)| instance.progress(i) >= o.count());
        self.changed(id);
        for p in self.online(world, id) {
            world.action_bar(p, line.clone());
        }
        if all_done {
            self.complete_stage(world, id, quest);
        }
    }

    /// The `complete_stage` action: finishes the current stage as if its objectives were done.
    /// With `stage` (1-based) set, only when the instance is on that stage.
    fn complete_stage_from_action(
        &mut self,
        world: &mut dyn QuestWorld,
        id: i32,
        quest: &Arc<QuestDefinition>,
        stage: i32,
    ) {
        let Some(instance) = self.instances.get(&id) else {
            return;
        };
        if instance.quest != quest.id {
            return;
        }
        if stage > 0 && instance.stage as i32 + 1 != stage {
            util::log_info(
                "Quests",
                format!(
                    "#{id} {}: complete_stage {stage} skipped, on stage {}",
                    quest.id,
                    instance.stage + 1
                ),
            );
            return;
        }
        self.complete_stage(world, id, quest);
    }

    fn complete_stage(
        &mut self,
        world: &mut dyn QuestWorld,
        id: i32,
        quest: &Arc<QuestDefinition>,
    ) {
        let Some(instance) = self.instances.get(&id) else {
            return;
        };
        let index = instance.stage;
        let participants = instance.participants.clone();
        let stage = quest.stage(index);
        let names = self.names(world, id);
        util::log_info(
            "Quests",
            format!(
                "#{id} {}: stage {}/{} complete ({names:?})",
                quest.id,
                index + 1,
                quest.stages.len()
            ),
        );
        let stage_name = stage.title.clone().unwrap_or_else(|| quest.title.clone());
        let last = index + 1 >= quest.stages.len();
        if !last {
            for p in self.online(world, id) {
                world.tell(
                    p,
                    tr("quest.dndclasses.stage_complete", vec![stage_name.clone()])
                        .color(Color::Green),
                );
                world.sound(p, SOUND_CHALLENGE, 0.6, 1.0);
            }
        }
        if last {
            self.finish(world, id, quest);
        } else {
            let next = quest.stage(index + 1).objectives.len();
            if let Some(i) = self.instances.get_mut(&id) {
                i.set_stage(index + 1, next);
            }
            for p in self.online(world, id) {
                self.announce_stage(world, p, quest, id);
            }
        }
        let instance = self.instances.contains_key(&id).then_some(id);
        self.run_actions(
            world,
            instance,
            quest,
            &stage.on_complete,
            PendingKind::Stage,
            index as i32,
            &participants,
        );
        for p in &participants {
            self.needs_sync.insert(*p);
        }
        self.mark_dirty();
    }

    /// The quest is done: every participant gets its rewards as a pending payout.
    fn finish(&mut self, world: &mut dyn QuestWorld, id: i32, quest: &Arc<QuestDefinition>) {
        let names = self.names(world, id);
        let Some(instance) = self.instances.remove(&id) else {
            return;
        };
        let today = world.day();
        util::log_info(
            "Quests",
            format!("#{id} {}: finished by {names:?}", quest.id),
        );
        for p in &instance.participants {
            let newest = self.newest(*p);
            let record = self.record(*p);
            record.finished.retain(|(q, _)| *q != quest.id);
            record.finished.push((quest.id.clone(), today));
            record.pending.push(Pending {
                quest: quest.id.clone(),
                kind: PendingKind::Reward,
                stage: 0,
            });
            if record.tracked == id {
                record.tracked = newest;
            }
            self.needs_sync.insert(*p);
            if !world.is_online(*p) {
                continue;
            }
            world.tell(
                *p,
                tr("quest.dndclasses.finished", vec![quest.title.clone()]).color(Color::Gold),
            );
            world.sound(*p, SOUND_CHALLENGE, 0.8, 1.0);
            match &quest.giver {
                Some(giver) => world.tell(
                    *p,
                    tr("quest.dndclasses.return_to", vec![role_name(giver)]).color(Color::Yellow),
                ),
                None => {
                    self.claim_where(world, *p, &|q| q.giver.is_none());
                }
            }
        }
        self.mark_dirty();
    }

    /// Pays the player's finished quests given by `role` (any role if None); returns how many paid.
    pub fn claim(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        role: Option<&str>,
    ) -> usize {
        self.claim_where(world, player, &|q| {
            role.is_none() || q.giver.as_deref() == role
        })
        .len()
    }

    fn claim_where(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        which: &dyn Fn(&QuestDefinition) -> bool,
    ) -> Vec<Arc<QuestDefinition>> {
        let mut paid = Vec::new();
        let Some(record) = self.players.get(&player) else {
            return paid;
        };
        for pending in record.pending.clone() {
            if pending.kind != PendingKind::Reward {
                continue;
            }
            let Some(quest) = world.quest(&pending.quest) else {
                continue;
            };
            if !which(&quest) {
                continue;
            }
            if let Some(r) = self.players.get_mut(&player)
                && let Some(pos) = r.pending.iter().position(|p| *p == pending)
            {
                r.pending.remove(pos);
            }
            self.mark_dirty();
            world.tell(
                player,
                tr(
                    "quest.dndclasses.rewarded",
                    vec![
                        quest.title.clone(),
                        super::model::describe_rewards(&quest.rewards).color(Color::White),
                    ],
                )
                .color(Color::Gold),
            );
            let n = world.name(player);
            util::log_info("Quests", format!("{}: rewards paid to {n}", quest.id));
            for action in &quest.rewards {
                match action {
                    Action::StartQuest { quest: next } => {
                        self.start_from_action(world, player, next)
                    }
                    a if a.per_instance() => {}
                    a => world.run_action(player, &quest, a),
                }
            }
            world.sound(player, SOUND_LEVELUP, 0.8, 1.2);
            paid.push(quest);
        }
        self.needs_sync.insert(player);
        paid
    }

    /// Runs `actions`: per-instance ones once, the rest for each of `who` who's online; offline
    /// players get them as a pending action.
    #[allow(clippy::too_many_arguments)]
    fn run_actions(
        &mut self,
        world: &mut dyn QuestWorld,
        instance: Option<i32>,
        quest: &Arc<QuestDefinition>,
        actions: &[Action],
        kind: PendingKind,
        stage: i32,
        who: &[PlayerId],
    ) {
        if actions.is_empty() {
            return;
        }
        let mut any = None;
        for p in who {
            if !world.is_online(*p) {
                self.record(*p).pending.push(Pending {
                    quest: quest.id.clone(),
                    kind,
                    stage,
                });
                self.mark_dirty();
                continue;
            }
            any.get_or_insert(*p);
            for a in actions.iter().filter(|a| !a.per_instance()) {
                world.run_action(*p, quest, a);
            }
        }
        for a in actions.iter().filter(|a| a.per_instance()) {
            match a {
                Action::StartQuest { quest: next } => match instance {
                    Some(id) => self.start_follow_up(world, next, who, id),
                    None => {
                        if let Some(p) = any {
                            self.start_from_action(world, p, next);
                        }
                    }
                },
                Action::SetFlag { flag } => {
                    if let Some(i) = instance.and_then(|id| self.instances.get_mut(&id)) {
                        i.flags.insert(flag.clone());
                        self.dirty = true;
                    }
                }
                Action::CompleteStage { stage } => {
                    if let Some(id) = instance {
                        self.complete_stage_from_action(world, id, quest, *stage);
                    }
                }
                _ => {}
            }
        }
    }

    /// Runs actions on an instance from outside (dialogue choices): per-hero ones for `player`,
    /// per-instance ones on the instance.
    pub fn run_dialogue_actions(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        instance: Option<i32>,
        quest: &Arc<QuestDefinition>,
        actions: &[Action],
    ) {
        self.run_actions(
            world,
            instance,
            quest,
            actions,
            PendingKind::Stage,
            0,
            &[player],
        );
    }

    /// On join: runs actions missed while offline and pays out quests with no giver.
    pub fn on_join(&mut self, world: &mut dyn QuestWorld, player: PlayerId) {
        if let Some(record) = self.players.get(&player).cloned() {
            for pending in record.pending {
                let quest = world.quest(&pending.quest);
                if pending.kind == PendingKind::Reward || quest.is_none() {
                    continue;
                }
                let quest = quest.expect("checked above");
                if let Some(r) = self.players.get_mut(&player)
                    && let Some(pos) = r.pending.iter().position(|p| *p == pending)
                {
                    r.pending.remove(pos);
                }
                let actions: &[Action] = match pending.kind {
                    PendingKind::Accept => &quest.on_accept,
                    _ => quest
                        .stages
                        .get(pending.stage as usize)
                        .map_or(&[], |s| &s.on_complete),
                };
                for a in actions.iter().filter(|a| !a.per_instance()) {
                    world.run_action(player, &quest, a);
                }
                self.mark_dirty();
            }
            self.claim_where(world, player, &|q| q.giver.is_none());
        }
        self.needs_sync.insert(player);
    }

    /// Sets a flag on an instance; returns false if it was already set.
    pub fn set_flag(&mut self, id: i32, flag: &str) -> bool {
        let added = self
            .instances
            .get_mut(&id)
            .is_some_and(|i| i.flags.insert(flag.to_owned()));
        if added {
            self.mark_dirty();
        }
        added
    }

    // ------------------------------------------------------------ admin

    /// Jumps a player's instance to `stage` (1-based) with no progress.
    pub fn set_stage(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        quest_id: &str,
        stage: i32,
    ) -> QuestResult<()> {
        let id = self.instance_of(player, quest_id).map(|i| i.id);
        let (Some(id), Some(quest)) = (id, world.quest(quest_id)) else {
            return err("quest.dndclasses.error.not_active", vec![lit(quest_id)]);
        };
        if stage < 1 || stage as usize > quest.stages.len() {
            return err(
                "quest.dndclasses.error.no_stage",
                vec![lit(stage.to_string()), lit(quest.stages.len().to_string())],
            );
        }
        let n = quest.stage(stage as usize - 1).objectives.len();
        if let Some(i) = self.instances.get_mut(&id) {
            i.set_stage(stage as usize - 1, n);
        }
        util::log_info(
            "Quests",
            format!("#{id} {quest_id}: set to stage {stage} by admin"),
        );
        for p in self.online(world, id) {
            self.announce_stage(world, p, &quest, id);
        }
        self.changed(id);
        Ok(())
    }

    /// Finishes a player's instance now (for all its participants); stage actions don't run.
    pub fn complete(
        &mut self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        quest_id: &str,
    ) -> QuestResult<()> {
        let id = self.instance_of(player, quest_id).map(|i| i.id);
        let (Some(id), Some(quest)) = (id, world.quest(quest_id)) else {
            return err("quest.dndclasses.error.not_active", vec![lit(quest_id)]);
        };
        self.changed(id);
        self.finish(world, id, &quest);
        Ok(())
    }

    /// Forgets everything about a quest for a player.
    pub fn reset(&mut self, player: PlayerId, quest_id: &str) {
        if let Some(id) = self.instance_of(player, quest_id).map(|i| i.id) {
            self.changed(id);
            self.remove_participant(id, player);
        }
        let record = self.record(player);
        record.finished.retain(|(q, _)| q != quest_id);
        record.pending.retain(|p| p.quest != quest_id);
        self.needs_sync.insert(player);
        self.mark_dirty();
    }

    // ------------------------------------------------------------ messages

    fn announce_stage(
        &self,
        world: &mut dyn QuestWorld,
        player: PlayerId,
        quest: &QuestDefinition,
        id: i32,
    ) {
        let Some(instance) = self.instances.get(&id) else {
            return;
        };
        let stage = quest.stage(instance.stage);
        world.tell(
            player,
            lit("  ").append(stage.text.clone()).color(Color::Gray),
        );
        for (i, o) in stage.objectives.iter().enumerate() {
            world.tell(player, objective_line(o, instance.progress(i)));
        }
    }

    fn online(&self, world: &mut dyn QuestWorld, id: i32) -> Vec<PlayerId> {
        let Some(i) = self.instances.get(&id) else {
            return Vec::new();
        };
        i.participants
            .clone()
            .into_iter()
            .filter(|p| world.is_online(*p))
            .collect()
    }

    fn names(&self, world: &mut dyn QuestWorld, id: i32) -> Vec<String> {
        let ps = self
            .instances
            .get(&id)
            .map(|i| i.participants.clone())
            .unwrap_or_default();
        ps.into_iter().map(|p| world.name(p)).collect()
    }

    fn changed(&mut self, id: i32) {
        if let Some(i) = self.instances.get(&id) {
            self.needs_sync.extend(i.participants.iter().copied());
        }
        self.mark_dirty();
    }

    pub fn all_instances(&self) -> impl Iterator<Item = &QuestInstance> {
        self.instances.values()
    }

    // ------------------------------------------------------------ saving

    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        c.insert("NextId".into(), Tag::Int(self.next_id));
        let instances = self
            .instances
            .values()
            .map(|i| {
                let mut n = Compound::new();
                n.insert("Id".into(), Tag::Int(i.id));
                n.insert("Quest".into(), Tag::String(i.quest.as_str().into()));
                n.insert("Stage".into(), Tag::Int(i.stage as i32));
                n.insert("Progress".into(), Tag::IntArray(i.progress.clone()));
                n.insert(
                    "Flags".into(),
                    Tag::List(
                        i.flags
                            .iter()
                            .map(|f| Tag::String(f.as_str().into()))
                            .collect(),
                    ),
                );
                n.insert(
                    "Participants".into(),
                    Tag::List(
                        i.participants
                            .iter()
                            .map(|p| Tag::String(util::uuid_string(*p).as_str().into()))
                            .collect(),
                    ),
                );
                n.insert("Started".into(), Tag::Long(i.started_day));
                Tag::Compound(n)
            })
            .collect();
        c.insert("Instances".into(), Tag::List(instances));
        let players = self
            .players
            .iter()
            .map(|(uuid, r)| {
                let mut n = Compound::new();
                n.insert(
                    "Id".into(),
                    Tag::String(util::uuid_string(*uuid).as_str().into()),
                );
                n.insert(
                    "Finished".into(),
                    Tag::List(
                        r.finished
                            .iter()
                            .map(|(q, d)| {
                                let mut f = Compound::new();
                                f.insert("Quest".into(), Tag::String(q.as_str().into()));
                                f.insert("Day".into(), Tag::Long(*d));
                                Tag::Compound(f)
                            })
                            .collect(),
                    ),
                );
                n.insert(
                    "Pending".into(),
                    Tag::List(
                        r.pending
                            .iter()
                            .map(|p| {
                                let mut f = Compound::new();
                                f.insert("Quest".into(), Tag::String(p.quest.as_str().into()));
                                f.insert("Kind".into(), Tag::String(p.kind.name().into()));
                                f.insert("Stage".into(), Tag::Int(p.stage));
                                Tag::Compound(f)
                            })
                            .collect(),
                    ),
                );
                n.insert("Tracked".into(), Tag::Int(r.tracked));
                Tag::Compound(n)
            })
            .collect();
        c.insert("Players".into(), Tag::List(players));
        c
    }

    pub fn from_nbt(c: &Compound) -> Self {
        use crate::core::nbt::{int_or, string};
        let mut m = QuestManager::new();
        let list = |c: &Compound, key: &str| -> Vec<Tag> {
            match c.get(&key.into()) {
                Some(Tag::List(l)) => l.clone(),
                _ => Vec::new(),
            }
        };
        let long = |c: &Compound, key: &str| match c.get(&key.into()) {
            Some(Tag::Long(v)) => *v,
            Some(Tag::Int(v)) => i64::from(*v),
            _ => 0,
        };
        let str_of = |t: &Tag| match t {
            Tag::String(s) => Some(s.to_string_lossy()),
            _ => None,
        };
        for t in list(c, "Instances") {
            let Tag::Compound(n) = t else { continue };
            let participants: Vec<PlayerId> = list(&n, "Participants")
                .iter()
                .filter_map(|t| str_of(t).and_then(|s| util::parse_uuid(&s)))
                .collect();
            if participants.is_empty() {
                continue;
            }
            let progress = match n.get(&"Progress".into()) {
                Some(Tag::IntArray(a)) => a.clone(),
                _ => Vec::new(),
            };
            let i = QuestInstance {
                id: int_or(&n, "Id", 0),
                quest: string(&n, "Quest").unwrap_or_default(),
                stage: int_or(&n, "Stage", 0).max(0) as usize,
                progress,
                flags: list(&n, "Flags").iter().filter_map(str_of).collect(),
                participants,
                started_day: long(&n, "Started"),
            };
            m.instances.insert(i.id, i);
        }
        let max_id = m.instances.keys().copied().max().unwrap_or(0);
        m.next_id = int_or(c, "NextId", 1).max(max_id + 1);
        for t in list(c, "Players") {
            let Tag::Compound(n) = t else { continue };
            let Some(uuid) = string(&n, "Id").and_then(|s| util::parse_uuid(&s)) else {
                continue;
            };
            let mut r = PlayerRecord::default();
            for f in list(&n, "Finished") {
                if let Tag::Compound(f) = f {
                    r.finished
                        .push((string(&f, "Quest").unwrap_or_default(), long(&f, "Day")));
                }
            }
            for p in list(&n, "Pending") {
                if let Tag::Compound(p) = p {
                    let Some(kind) = string(&p, "Kind").and_then(|k| PendingKind::by_name(&k))
                    else {
                        continue;
                    };
                    r.pending.push(Pending {
                        quest: string(&p, "Quest").unwrap_or_default(),
                        kind,
                        stage: int_or(&p, "Stage", 0),
                    });
                }
            }
            r.tracked = int_or(&n, "Tracked", -1);
            m.players.insert(uuid, r);
        }
        m
    }
}

pub fn objective_line(objective: &Objective, progress: i32) -> Text {
    let done = progress >= objective.count();
    let mut line = lit(if done { "  ✔ " } else { "  • " }).append(objective.description());
    if objective.count() > 1 {
        line = line.append(lit(format!(
            " {}/{}",
            progress.min(objective.count()),
            objective.count()
        )));
    }
    line.color(if done { Color::DarkGreen } else { Color::White })
}

pub fn join_link(id: i32) -> Text {
    let command = format!("/quest join {id}");
    tr("quest.dndclasses.join_button", vec![])
        .color(Color::Green)
        .on_click_run(command.clone())
        .hover(lit(command))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::model::QuestDefinition;
    use mod_api::serde_json::json;

    #[derive(Default)]
    struct World {
        quests: HashMap<String, Arc<QuestDefinition>>,
        offline: HashSet<PlayerId>,
        party: Vec<PlayerId>,
        items: HashMap<(PlayerId, String), i32>,
        told: Vec<(PlayerId, String)>,
        actions: Vec<(PlayerId, Action)>,
        day: i64,
    }

    impl QuestWorld for World {
        fn quest(&self, id: &str) -> Option<Arc<QuestDefinition>> {
            self.quests.get(id).cloned()
        }
        fn is_online(&mut self, p: PlayerId) -> bool {
            !self.offline.contains(&p)
        }
        fn is_ignored(&mut self, _: PlayerId) -> bool {
            false
        }
        fn day(&mut self) -> i64 {
            self.day
        }
        fn tier(&mut self, _: PlayerId, _: &str) -> Option<ReputationTier> {
            Some(ReputationTier::Neutral)
        }
        fn faction_name(&mut self, f: &str) -> Text {
            lit(f)
        }
        fn count_items(&mut self, p: PlayerId, item: &IdOrTag) -> i32 {
            self.items
                .get(&(p, item.id().to_owned()))
                .copied()
                .unwrap_or(0)
        }
        fn take_items(&mut self, p: PlayerId, item: &IdOrTag, amount: i32) -> i32 {
            let have = self.items.entry((p, item.id().to_owned())).or_default();
            let n = (*have).min(amount);
            *have -= n;
            n
        }
        fn nearby_party(&mut self, p: PlayerId) -> Vec<PlayerId> {
            if self.party.contains(&p) {
                self.party
                    .iter()
                    .copied()
                    .filter(|m| *m != p && !self.offline.contains(m))
                    .collect()
            } else {
                vec![]
            }
        }
        fn party(&mut self, p: PlayerId) -> Option<Vec<PlayerId>> {
            self.party.contains(&p).then(|| self.party.clone())
        }
        fn name(&mut self, p: PlayerId) -> String {
            format!("P{p}")
        }
        fn tell(&mut self, p: PlayerId, t: Text) {
            self.told.push((p, t.plain()));
        }
        fn action_bar(&mut self, _: PlayerId, _: Text) {}
        fn sound(&mut self, _: PlayerId, _: &str, _: f32, _: f32) {}
        fn run_action(&mut self, p: PlayerId, _: &QuestDefinition, a: &Action) {
            self.actions.push((p, a.clone()));
        }
    }

    fn world() -> World {
        let mut w = World::default();
        let q1 = QuestDefinition::parse(
            "dndclasses:goblin_menace/1",
            json!({
                "title": "Trouble", "giver": "innkeeper",
                "stages": [
                    {"text": "a", "objectives": [{"type": "kill", "entity": "#dndclasses:goblins", "count": 2}],
                     "on_complete": [{"type": "xp", "amount": 5}]},
                    {"text": "b", "objectives": [{"type": "deliver", "item": "minecraft:gold_ingot", "count": 3, "role": "dwarf_king"}]}
                ],
                "rewards": [{"type": "emeralds", "count": 5}, {"type": "start_quest", "quest": "dndclasses:goblin_menace/2"}]
            })
            .as_object()
            .unwrap(),
        )
        .unwrap();
        let q2 = QuestDefinition::parse(
            "dndclasses:goblin_menace/2",
            json!({"title": "Trail", "requires": {"quests": ["dndclasses:goblin_menace/1"]},
                   "stages": [{"text": "c", "objectives": [{"type": "check", "skill": "persuasion"}],
                               "on_complete": [{"type": "set_flag", "flag": "ally"}]},
                              {"text": "d", "objectives": [{"type": "talk", "role": "innkeeper"}]}]})
            .as_object()
            .unwrap(),
        )
        .unwrap();
        w.quests.insert(q1.id.clone(), Arc::new(q1));
        w.quests.insert(q2.id.clone(), Arc::new(q2));
        w
    }

    const A: PlayerId = 1;
    const B: PlayerId = 2;

    fn goblin(tag: &str) -> bool {
        tag == "dndclasses:goblins"
    }

    #[test]
    fn full_chain_with_party_and_rewards() {
        let mut w = world();
        w.party = vec![A, B];
        let mut m = QuestManager::new();
        let q1 = w.quest("dndclasses:goblin_menace/1").unwrap();
        let id = m.start(&mut w, A, &q1, false).unwrap();
        assert_eq!(m.instance(id).unwrap().participants, vec![A, B]);
        // Requirements block the follow-up.
        let q2 = w.quest("dndclasses:goblin_menace/2").unwrap();
        assert!(m.why_cant_start(&mut w, A, &q2).is_some());
        // B's kills count for both.
        m.on_kill(&mut w, B, "dndclasses:goblin", &goblin, &|_| true);
        m.on_kill(&mut w, B, "minecraft:zombie", &|_| false, &|_| true);
        assert_eq!(m.instance(id).unwrap().progress(0), 1);
        m.on_kill(&mut w, A, "dndclasses:goblin", &goblin, &|_| true);
        assert_eq!(m.instance(id).unwrap().stage, 1);
        // on_complete ran per hero.
        assert_eq!(
            w.actions
                .iter()
                .filter(|(_, a)| matches!(a, Action::Xp { amount: 5 }))
                .count(),
            2
        );
        // Deliver a few at a time.
        w.items.insert((A, "minecraft:gold_ingot".into()), 2);
        assert!(m.has_business_with(&mut w, A, "dwarf_king"));
        let r = m.talked_to(&mut w, A, "dwarf_king");
        assert_eq!(r.hand_ins, 1);
        assert_eq!(m.instance(id).unwrap().progress(0), 2);
        assert!(!m.has_business_with(&mut w, A, "dwarf_king"));
        w.items.insert((B, "minecraft:gold_ingot".into()), 5);
        m.talked_to(&mut w, B, "dwarf_king");
        assert_eq!(w.items[&(B, "minecraft:gold_ingot".to_owned())], 4);
        // Finished: rewards wait at the innkeeper for both.
        assert!(m.instance(id).is_none());
        assert!(m.has_finished(A, "dndclasses:goblin_menace/1"));
        assert_eq!(
            m.unclaimed(B),
            vec!["dndclasses:goblin_menace/1".to_owned()]
        );
        let r = m.talked_to(&mut w, A, "innkeeper");
        assert_eq!(r.rewarded.len(), 1);
        // The reward's start_quest started the follow-up for A (and nearby B).
        let id2 = m.instance_of(A, "dndclasses:goblin_menace/2").unwrap().id;
        m.check_passed(&mut w, B, "persuasion");
        assert!(m.instance(id2).unwrap().flags.contains("ally"));
        assert_eq!(m.instance(id2).unwrap().stage, 1);
    }

    #[test]
    fn offline_participants_get_pending_actions() {
        let mut w = world();
        w.party = vec![A, B];
        let mut m = QuestManager::new();
        let q1 = w.quest("dndclasses:goblin_menace/1").unwrap();
        let id = m.start(&mut w, A, &q1, false).unwrap();
        w.offline.insert(B);
        m.on_kill(&mut w, A, "dndclasses:goblin", &goblin, &|_| true);
        m.on_kill(&mut w, A, "dndclasses:goblin", &goblin, &|_| true);
        assert_eq!(m.instance(id).unwrap().stage, 1);
        assert_eq!(w.actions.len(), 1);
        w.offline.clear();
        m.on_join(&mut w, B);
        assert_eq!(w.actions.len(), 2);
    }

    #[test]
    fn party_leave_forks_and_saves_round_trip() {
        let mut w = world();
        w.party = vec![A, B];
        let mut m = QuestManager::new();
        let q1 = w.quest("dndclasses:goblin_menace/1").unwrap();
        let id = m.start(&mut w, A, &q1, false).unwrap();
        m.on_kill(&mut w, A, "dndclasses:goblin", &goblin, &|_| true);
        m.on_party_left(&mut w, B);
        let fork = m.instance_of(B, "dndclasses:goblin_menace/1").unwrap();
        assert_ne!(fork.id, id);
        assert_eq!(fork.progress(0), 1);
        assert_eq!(m.tracked(B), fork.id);
        let back = QuestManager::from_nbt(&m.to_nbt());
        assert_eq!(back.instances, m.instances);
        assert_eq!(back.players, m.players);
        assert_eq!(back.next_id, m.next_id);
        // Abandon leaves only the player.
        m.abandon(&mut w, A, "dndclasses:goblin_menace/1").unwrap();
        assert!(m.instance(id).is_none());
        assert!(m.instance_of(B, "dndclasses:goblin_menace/1").is_some());
    }

    #[test]
    fn limits_and_cooldowns() {
        let mut w = world();
        let mut m = QuestManager::new();
        let q1 = w.quest("dndclasses:goblin_menace/1").unwrap();
        m.start(&mut w, A, &q1, false).unwrap();
        assert!(m.start(&mut w, A, &q1, false).is_err());
        m.complete(&mut w, A, &q1.id).unwrap();
        let why = m.why_cant_start(&mut w, A, &q1).unwrap();
        assert_eq!(
            why,
            tr(
                "quest.dndclasses.error.already_done",
                vec![q1.title.clone()]
            )
        );
        m.reset(A, &q1.id);
        assert!(m.why_cant_start(&mut w, A, &q1).is_none());
    }
}
