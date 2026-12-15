//! Talking to NPCs with a role (Java `DialogueManager` + `DialogueEvents`): decides whether an NPC
//! has something to say, builds each page on the server and handles the player's choices.
//!
//! The client only ever sees text and answers with an option index (`dialogue_choose`); the server
//! keeps the page it showed and checks the chosen option's requirements again before acting, so a
//! stale or forged choice can't accept a quest or roll a check the player isn't offered.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, EntityRef, Hand, Holder,
    InteractionResult, ItemStack, ServerHost, Text,
};

use super::d20;
use super::model::{DialogueOption, HUB};
use super::net::{self, DialogueClose, DialogueOpen};
use super::rules::{self, Facts, InstanceFacts};
use crate::core::nbt;
use crate::faction::{self, ReputationTier, effects};
use crate::quest::host as qh;
use crate::quest::model::{Action, skill_name};
use crate::quest::util::{self, Color, PlayerId, TextExt, lit, tr};

/// The dialogue ends if the player gets further than this from the NPC.
pub const MAX_DISTANCE: f64 = 8.0;
const OFFER_PREFIX: &str = "offer:";
/// After "Let's trade.", the next right-click on that NPC within this many ticks skips the
/// dialogue so the NPC's own trade screen opens.
const TRADE_PASS_TICKS: u64 = 20 * 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Offer,
    Accept,
    Decline,
    Topic,
    Trade,
    Goodbye,
}

/// One option as shown: what it does, and the label sent to the client.
#[derive(Clone, Debug)]
struct Shown {
    key: String,
    kind: Kind,
    label: Text,
    quest: Option<String>,
    option: Option<DialogueOption>,
}

struct Page {
    speaker: Text,
    lines: Vec<Text>,
    options: Vec<Shown>,
}

struct Session {
    npc: EntityRef,
    role: String,
    node: String,
    shown: Vec<Shown>,
}

static SESSIONS: Mutex<Option<HashMap<PlayerId, Session>>> = Mutex::new(None);
static TRADE_PASS: Mutex<Option<HashMap<PlayerId, (u32, u64)>>> = Mutex::new(None);
static TICK: AtomicU64 = AtomicU64::new(0);

fn sessions<R>(f: impl FnOnce(&mut HashMap<PlayerId, Session>) -> R) -> R {
    let mut guard = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

// ------------------------------------------------------------------ one try per check (outside quests)

#[allow(clippy::ptr_arg)] // the attachment codec signature takes `&T`
fn encode_tried(keys: &Vec<String>) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    nbt::put_string(&mut c, "tried", &keys.join("\n"));
    Ok(c)
}

fn decode_tried(c: &Compound) -> Result<Vec<String>, AttachmentError> {
    Ok(nbt::string(c, "tried")
        .unwrap_or_default()
        .split('\n')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Checks a player has tried outside a quest, one try each (Java persistent data `DndDialogueTried`).
pub static TRIED: AttachmentType<Vec<String>> = AttachmentType {
    namespace: "dndclasses",
    name: "dialogue_tried",
    default: Vec::new,
    codec: Some(AttachmentCodec {
        encode: encode_tried,
        decode: decode_tried,
    }),
    copy_on_death: true,
    sync: false,
};

// ------------------------------------------------------------------ facts from the world

struct HostFacts<'h> {
    host: &'h mut dyn ServerHost,
    player: PlayerId,
}

impl Facts for HostFacts<'_> {
    fn tier(&mut self, faction: &str) -> Option<ReputationTier> {
        let f = faction::get(faction)?;
        Some(faction::tier(self.host, self.player, &f))
    }
    fn class(&mut self) -> String {
        crate::core::CHARACTER
            .get(self.host, Holder::Player(self.player))
            .map(|c| c.class.id().to_owned())
            .unwrap_or_default()
    }
    fn instance(&mut self, quest: &str) -> Option<InstanceFacts> {
        instance_facts(self.player, quest)
    }
    fn has_finished(&mut self, quest: &str) -> bool {
        crate::quest::read_manager(|m| m.has_finished(self.player, quest))
    }
    fn can_start(&mut self, quest: &str) -> bool {
        let Some(q) = crate::quest::get(quest) else {
            return false;
        };
        let player = self.player;
        crate::quest::with_manager(self.host, |m, w| m.why_cant_start(w, player, &q).is_none())
    }
    fn tried_outside(&mut self, key: &str) -> bool {
        TRIED
            .get_existing(self.host, Holder::Player(self.player))
            .ok()
            .flatten()
            .is_some_and(|t| t.iter().any(|k| k == key))
    }
}

fn instance_facts(player: PlayerId, quest: &str) -> Option<InstanceFacts> {
    crate::quest::read_manager(|m| {
        m.instance_of(player, quest).map(|i| InstanceFacts {
            id: i.id,
            stage: i.stage,
            flags: i.flags.clone(),
        })
    })
}

fn visible(host: &mut dyn ServerHost, player: PlayerId, option: &DialogueOption) -> bool {
    rules::visible(option, &mut HostFacts { host, player })
}

// ------------------------------------------------------------------ roles

/// The entity's roles, from its `dndclasses.role.*` command tags, sorted.
pub fn roles(host: &dyn ServerHost, entity: EntityRef) -> Vec<String> {
    let mut roles = qh::roles_of(&entity.tags(host).unwrap_or_default());
    roles.retain(|r| !r.is_empty());
    roles.sort();
    roles
}

fn npc_name(host: &dyn ServerHost, npc: EntityRef) -> Text {
    lit(npc.name(host).unwrap_or_default())
}

// ------------------------------------------------------------------ opening

/// Hook: a player right-clicked an entity (Java `DialogueEvents`' `UseEntityCallback`). Opens the
/// dialogue when the NPC has something to say; otherwise the NPC's own interaction runs.
pub fn entity_interact(
    host: &mut dyn ServerHost,
    hand: Hand,
    entity: i32,
    stack: Option<&ItemStack>,
) -> Option<InteractionResult> {
    if hand != Hand::Main {
        return None;
    }
    let player = host.players().acting_player()?;
    let npc = host.entity(u32::try_from(entity).ok()?)?;
    if player.entity().is_crouching(host).unwrap_or(false)
        || host
            .living(npc)
            .is_none_or(|l| !l.alive(host).unwrap_or(false))
    {
        return None;
    }
    if !talks_while_holding(host, npc, stack) {
        return None;
    }
    let uuid = player.uuid();
    if take_trade_pass(uuid, npc) {
        return None;
    }
    try_open(host, uuid, npc).then_some(InteractionResult::Success)
}

/// An empty hand talks to every role; the innkeeper also talks while you hold anything but a bounty
/// notice, a name tag or a spawn egg.
fn talks_while_holding(host: &dyn ServerHost, npc: EntityRef, held: Option<&ItemStack>) -> bool {
    let roles = roles(host, npc);
    let Some(held) = held.filter(|s| s.count() > 0) else {
        return !roles.is_empty();
    };
    let id = qh::item_id(host, held);
    // Java `BountyNoticeItem.bounty(held) != null`: a filled notice goes to the board, not the innkeeper.
    roles.iter().any(|r| r == "innkeeper")
        && crate::tavern::notice::bounty_of(host, held).is_none()
        && id != "minecraft:name_tag"
        && !id.ends_with("_spawn_egg")
}

/// `player` right-clicked `npc`: opens the dialogue of the first of its roles that has something to
/// say and returns true; false lets the NPC's own interaction run.
pub fn try_open(host: &mut dyn ServerHost, player: PlayerId, npc: EntityRef) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    if crate::dm::is_dm(host, player) || p.is_spectator(host).unwrap_or(false) {
        return false;
    }
    let Some(role) = roles(host, npc)
        .into_iter()
        .find(|r| something_to_say(host, player, r))
    else {
        return false;
    };
    let name = qh::name(host, player);
    let npc_plain = npc.name(host).unwrap_or_default();
    if effects::tier_with_entity(host, player, npc) == ReputationTier::Hostile {
        let line =
            tr("dialogue.dndclasses.wont_speak", vec![npc_name(host, npc)]).color(Color::Red);
        qh::action_bar(host, player, line);
        npc.play_sound(host, "minecraft:entity.villager.no", 1.0, 0.9);
        util::log_info(
            "Dialogue",
            format!("{name} is Hostile: {npc_plain} ({role}) won't speak"),
        );
        return true;
    }
    util::log_info("Dialogue", format!("{name} talks to {npc_plain} ({role})"));
    let talk = crate::quest::talked_to(host, player, &role);
    let mut prefix = Vec::new();
    if talk.hand_ins > 0 {
        prefix.push(tr("dialogue.dndclasses.handed_in", vec![]).color(Color::DarkGreen));
    }
    for title in talk.rewarded {
        prefix.push(tr("dialogue.dndclasses.rewarded", vec![title]).color(Color::Gold));
    }
    sessions(|s| {
        s.insert(
            player,
            Session {
                npc,
                role,
                node: HUB.to_owned(),
                shown: Vec::new(),
            },
        )
    });
    if let Some(mob) = host.mob(npc) {
        mob.stop(host);
    }
    show(host, player, HUB, prefix);
    true
}

fn something_to_say(host: &mut dyn ServerHost, player: PlayerId, role: &str) -> bool {
    if crate::quest::has_business_with(host, player, role) || !offers(host, player, role).is_empty()
    {
        return true;
    }
    super::get(role).is_some_and(|d| d.topics.iter().any(|t| visible(host, player, t)))
}

/// Quests this role gives that the player could start now.
fn offers(
    host: &mut dyn ServerHost,
    player: PlayerId,
    role: &str,
) -> Vec<std::sync::Arc<crate::quest::model::QuestDefinition>> {
    let quests: Vec<_> = crate::quest::all()
        .into_iter()
        .filter(|q| q.giver.as_deref() == Some(role))
        .collect();
    if quests.is_empty() {
        return quests;
    }
    crate::quest::with_manager(host, |m, w| {
        quests
            .into_iter()
            .filter(|q| m.why_cant_start(w, player, q).is_none())
            .collect()
    })
}

// ------------------------------------------------------------------ pages

fn show(host: &mut dyn ServerHost, player: PlayerId, node: &str, prefix: Vec<Text>) {
    let Some((npc, role)) = sessions(|s| s.get(&player).map(|x| (x.npc, x.role.clone()))) else {
        return;
    };
    let (node, page) = match page(host, player, npc, &role, node) {
        Some(p) => (node.to_owned(), p),
        None => (
            HUB.to_owned(),
            page(host, player, npc, &role, HUB).expect("the hub always builds"),
        ),
    };
    let labels: Vec<String> = page.options.iter().map(|o| o.label.plain()).collect();
    let open = DialogueOpen {
        speaker: net::text_out(&page.speaker),
        lines: prefix
            .iter()
            .chain(&page.lines)
            .map(net::text_out)
            .collect(),
        options: page
            .options
            .iter()
            .map(|o| net::text_out(&o.label))
            .collect(),
    };
    sessions(|s| {
        if let Some(x) = s.get_mut(&player) {
            x.node = node.clone();
            x.shown = page.options;
        }
    });
    if let (Some(token), Some(p)) = (net::OPEN.get(), host.player(player)) {
        let _ = token.send(host, p, &open);
    }
    util::log_info(
        "Dialogue",
        format!("{} sees {role}/{node}: {labels:?}", qh::name(host, player)),
    );
}

/// Builds a page; `None` if the node doesn't exist.
fn page(
    host: &mut dyn ServerHost,
    player: PlayerId,
    npc: EntityRef,
    role: &str,
    node: &str,
) -> Option<Page> {
    let dialogue = super::get(role);
    let speaker = dialogue
        .as_ref()
        .and_then(|d| d.speaker.clone())
        .unwrap_or_else(|| npc_name(host, npc));
    let mut options = Vec::new();
    if node == HUB {
        let tier = effects::tier_with_entity(host, player, npc);
        let greeting = dialogue
            .as_ref()
            .and_then(|d| d.greeting(tier).cloned())
            .unwrap_or_else(|| {
                tr(
                    format!("dialogue.dndclasses.greeting.{}", tier.id()),
                    vec![lit(qh::name(host, player))],
                )
            });
        for q in offers(host, player, role) {
            options.push(Shown {
                key: format!("{OFFER_PREFIX}{}", q.id),
                kind: Kind::Offer,
                label: tr("dialogue.dndclasses.option.offer", vec![q.title.clone()])
                    .color(Color::Gold),
                quest: Some(q.id.clone()),
                option: None,
            });
        }
        if let Some(d) = &dialogue {
            add_visible(host, player, npc, &d.topics, &mut options);
        }
        if host.merchant(npc).is_some() {
            options.push(Shown {
                key: "trade".into(),
                kind: Kind::Trade,
                label: tr("dialogue.dndclasses.option.trade", vec![]).color(Color::Green),
                quest: None,
                option: None,
            });
        }
        options.push(goodbye());
        return Some(Page {
            speaker,
            lines: vec![greeting],
            options,
        });
    }
    if let Some(id) = node.strip_prefix(OFFER_PREFIX) {
        let q = crate::quest::get(id)?;
        let mut title = q.title.clone().color(Color::Gold);
        title.style.bold = Some(true);
        let lines = vec![
            title,
            q.description
                .clone()
                .unwrap_or_else(|| q.stage(0).text.clone()),
        ];
        options.push(Shown {
            key: format!("accept:{}", q.id),
            kind: Kind::Accept,
            label: tr("dialogue.dndclasses.option.accept", vec![]).color(Color::Gold),
            quest: Some(q.id.clone()),
            option: None,
        });
        options.push(Shown {
            key: "decline".into(),
            kind: Kind::Decline,
            label: tr("dialogue.dndclasses.option.decline", vec![]),
            quest: None,
            option: None,
        });
        return Some(Page {
            speaker,
            lines,
            options,
        });
    }
    let page = dialogue.as_ref()?.nodes.get(node)?.clone();
    add_visible(host, player, npc, &page.options, &mut options);
    options.push(goodbye());
    Some(Page {
        speaker: page.speaker.unwrap_or(speaker),
        lines: page.lines,
        options,
    })
}

fn goodbye() -> Shown {
    Shown {
        key: "goodbye".into(),
        kind: Kind::Goodbye,
        label: tr("dialogue.dndclasses.option.goodbye", vec![]).color(Color::Gray),
        quest: None,
        option: None,
    }
}

fn add_visible(
    host: &mut dyn ServerHost,
    player: PlayerId,
    npc: EntityRef,
    from: &[DialogueOption],
    into: &mut Vec<Shown>,
) {
    for option in from {
        if !visible(host, player, option) {
            continue;
        }
        let label = match &option.check {
            Some(check) => {
                let dc =
                    effects::shifted_dc(check.dc, effects::tier_with_entity(host, player, npc));
                let mut label = tr(
                    "dialogue.dndclasses.option.check",
                    vec![skill_name(&check.skill), lit(dc.to_string())],
                )
                .color(Color::Aqua);
                label.children.push(lit(" "));
                label.children.push(option.text.clone().color(Color::White));
                label
            }
            None if option.accept.is_some() => option.text.clone().color(Color::Gold),
            None => option.text.clone(),
        };
        into.push(Shown {
            key: option.key.clone(),
            kind: Kind::Topic,
            label,
            quest: None,
            option: Some(option.clone()),
        });
    }
}

// ------------------------------------------------------------------ choosing

/// The client picked option `index` of the page it was shown (-1: closed the screen).
pub fn choose(host: &mut dyn ServerHost, player: PlayerId, index: i32) {
    let Some((npc, role, node, picked_key, shown_len)) = sessions(|s| {
        s.get(&player).map(|x| {
            let key = usize::try_from(index)
                .ok()
                .and_then(|i| x.shown.get(i))
                .map(|o| o.key.clone());
            (x.npc, x.role.clone(), x.node.clone(), key, x.shown.len())
        })
    }) else {
        if index >= 0 {
            send_close(host, player);
        }
        return;
    };
    if index < 0 {
        sessions(|s| s.remove(&player));
        return;
    }
    if !still_valid(host, player, npc) {
        let why = tr("dialogue.dndclasses.too_far", vec![npc_name(host, npc)]);
        end(host, player, Some(why));
        return;
    }
    let Some(picked_key) = picked_key else {
        util::log_warn(
            "Dialogue",
            format!(
                "{} chose option {index} of {shown_len}",
                qh::name(host, player)
            ),
        );
        return;
    };
    // Re-validate: the option must still be on the page, built afresh from the current state.
    let current = page(host, player, npc, &role, &node)
        .and_then(|p| p.options.into_iter().find(|o| o.key == picked_key));
    util::log_info(
        "Dialogue",
        format!(
            "{} chose {picked_key} on {role}/{node}",
            qh::name(host, player)
        ),
    );
    let Some(current) = current else {
        show(
            host,
            player,
            &node,
            vec![tr("dialogue.dndclasses.unavailable", vec![]).color(Color::Gray)],
        );
        return;
    };
    match current.kind {
        Kind::Offer => show(
            host,
            player,
            &format!("{OFFER_PREFIX}{}", current.quest.unwrap_or_default()),
            vec![],
        ),
        Kind::Decline => show(host, player, HUB, vec![]),
        Kind::Goodbye => end(host, player, None),
        Kind::Trade => {
            // TODO(horizon-api): no way to run an entity's own interaction for a player (Java
            // `npc.interact(player, MAIN_HAND)`); the next right-click on the NPC skips the dialogue
            // so its trade screen opens.
            end(
                host,
                player,
                Some(util::tr_or(
                    "dialogue.dndclasses.trade_again",
                    "Right-click again to trade.",
                    vec![],
                )),
            );
            grant_trade_pass(player, npc);
        }
        Kind::Accept => {
            let result = accept(host, player, current.quest.as_deref().unwrap_or_default());
            show(host, player, HUB, vec![result]);
        }
        Kind::Topic => {
            if let Some(option) = current.option {
                topic(host, player, npc, &option);
            }
        }
    }
}

fn accept(host: &mut dyn ServerHost, player: PlayerId, quest_id: &str) -> Text {
    let Some(q) = crate::quest::get(quest_id) else {
        return tr("dialogue.dndclasses.unavailable", vec![]).color(Color::Gray);
    };
    match crate::quest::with_manager(host, |m, w| m.start(w, player, &q, false)) {
        Ok(_) => tr("dialogue.dndclasses.accepted", vec![q.title.clone()]).color(Color::Gold),
        Err(e) => (*e.0).color(Color::Red),
    }
}

fn topic(host: &mut dyn ServerHost, player: PlayerId, npc: EntityRef, option: &DialogueOption) {
    let mut prefix = Vec::new();
    let quest = option.requires.quest.as_deref().and_then(crate::quest::get);
    let instance = quest.as_ref().and_then(|q| instance_facts(player, &q.id));
    if let Some(accept_id) = &option.accept {
        prefix.push(accept(host, player, accept_id));
    }
    run_actions(
        host,
        player,
        quest.as_ref(),
        instance.as_ref(),
        &option.actions,
    );
    let mut next = option.go.clone();
    if let Some(check) = &option.check {
        mark_tried(host, player, instance.as_ref(), option);
        let dc = effects::shifted_dc(check.dc, effects::tier_with_entity(host, player, npc));
        let disadvantage = check.disadvantage_races.contains(&qh::race(host, player));
        let roll = d20::skill_check(host, player, &check.skill, dc, disadvantage);
        let passed = roll.passed;
        let npc_label = crate::d20::Label::literal(npc.name(host).unwrap_or_default());
        let label = crate::d20::Label::tr_args(
            if passed { "dialogue.dndclasses.check.success" } else { "dialogue.dndclasses.check.failure" },
            vec![npc_label],
        );
        d20::show(host, player, &roll, label);
        prefix.push(
            tr(
                if passed {
                    "dialogue.dndclasses.check.passed"
                } else {
                    "dialogue.dndclasses.check.failed"
                },
                vec![
                    skill_name(&check.skill),
                    lit(roll.total.to_string()),
                    lit(dc.to_string()),
                ],
            )
            .color(if passed { Color::Green } else { Color::Red }),
        );
        if passed {
            crate::quest::check_passed(host, player, &check.skill);
        }
        // check_passed may have moved the quest on; actions still belong to the same instance.
        run_actions(
            host,
            player,
            quest.as_ref(),
            instance.as_ref(),
            if passed {
                &check.on_success
            } else {
                &check.on_failure
            },
        );
        if let Some(branch) = if passed {
            &check.success
        } else {
            &check.failure
        } {
            next = Some(branch.clone());
        }
    }
    if option.end {
        end(host, player, None);
        return;
    }
    show(host, player, next.as_deref().unwrap_or(HUB), prefix);
}

fn run_actions(
    host: &mut dyn ServerHost,
    player: PlayerId,
    quest: Option<&std::sync::Arc<crate::quest::model::QuestDefinition>>,
    instance: Option<&InstanceFacts>,
    actions: &[Action],
) {
    let Some(quest) = quest else { return };
    if actions.is_empty() {
        return;
    }
    let id = instance.map(|i| i.id);
    crate::quest::with_manager(host, |m, w| {
        m.run_dialogue_actions(w, player, id, quest, actions)
    });
}

fn mark_tried(
    host: &mut dyn ServerHost,
    player: PlayerId,
    instance: Option<&InstanceFacts>,
    option: &DialogueOption,
) {
    if let Some(i) = instance {
        let flag = rules::tried_flag(&option.key);
        crate::quest::with_manager(host, |m, _| m.set_flag(i.id, &flag));
        return;
    }
    let mut tried = TRIED
        .get_existing(host, Holder::Player(player))
        .ok()
        .flatten()
        .unwrap_or_default();
    if !tried.contains(&option.key) {
        tried.push(option.key.clone());
        let _ = TRIED.set(host, Holder::Player(player), tried);
    }
}

// ------------------------------------------------------------------ the trade pass

fn grant_trade_pass(player: PlayerId, npc: EntityRef) {
    let until = TICK.load(Ordering::Relaxed) + TRADE_PASS_TICKS;
    let mut guard = TRADE_PASS.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(HashMap::new)
        .insert(player, (npc.id(), until));
}

fn take_trade_pass(player: PlayerId, npc: EntityRef) -> bool {
    let mut guard = TRADE_PASS.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    match map.get(&player) {
        Some((id, until)) if *id == npc.id() && *until >= TICK.load(Ordering::Relaxed) => {
            map.remove(&player);
            true
        }
        _ => false,
    }
}

// ------------------------------------------------------------------ ending

fn still_valid(host: &dyn ServerHost, player: PlayerId, npc: EntityRef) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let npc_alive = host
        .living(npc)
        .is_none_or(|l| l.alive(host).unwrap_or(false))
        && npc.position(host).is_some();
    let player_alive = host
        .living(p.entity())
        .is_some_and(|l| l.alive(host).unwrap_or(false));
    let same_level = match (npc.level(host), p.entity().level(host)) {
        (Some(a), Some(b)) => a.dimension().id(host) == b.dimension().id(host),
        _ => false,
    };
    let close = p
        .entity()
        .position(host)
        .and_then(|pos| npc.distance_to_sqr(host, pos))
        .is_some_and(|d| d <= MAX_DISTANCE * MAX_DISTANCE);
    npc_alive && player_alive && same_level && close
}

fn end(host: &mut dyn ServerHost, player: PlayerId, why: Option<Text>) {
    sessions(|s| s.remove(&player));
    send_close(host, player);
    if let Some(why) = why {
        qh::action_bar(host, player, why.color(Color::Gray));
    }
}

fn send_close(host: &mut dyn ServerHost, player: PlayerId) {
    if let (Some(token), Some(p)) = (net::CLOSE.get(), host.player(player)) {
        let _ = token.send(host, p, &DialogueClose { closed: true });
    }
}

/// Every tick: NPCs face whoever they're talking to; walking away or the NPC dying ends the talk.
pub fn tick(host: &mut dyn ServerHost) {
    TICK.fetch_add(1, Ordering::Relaxed);
    let talking: Vec<(PlayerId, EntityRef)> =
        sessions(|s| s.iter().map(|(p, x)| (*p, x.npc)).collect());
    for (player, npc) in talking {
        if host.player(player).is_none() {
            sessions(|s| s.remove(&player));
        } else if !still_valid(host, player, npc) {
            let why = tr("dialogue.dndclasses.too_far", vec![npc_name(host, npc)]);
            end(host, player, Some(why));
        } else if let Some(mob) = host.mob(npc) {
            if let Some(eyes) = host
                .player(player)
                .and_then(|p| p.entity().eye_position(host))
            {
                mob.look_at(host, eyes);
            }
            mob.stop(host);
        }
    }
}

/// On disconnect.
pub fn forget(player: PlayerId) {
    sessions(|s| s.remove(&player));
    let mut guard = TRADE_PASS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        map.remove(&player);
    }
}
