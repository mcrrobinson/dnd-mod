//! Host glue the campaign systems share: messaging, sounds, inventory counts, tag checks and the
//! game day. Every function tolerates an offline player or a stale handle by doing nothing.

use mod_api::{
    EntityRef, Host, ItemStack, PlayerRef, RegistryEntry, ServerHost, SoundSource, Text,
};

use super::model::IdOrTag;
use super::util::PlayerId;
use crate::core::{CHARACTER, DndRace};
use crate::faction::EntityFacts;

/// Ticks in one in-game day (Java `GameTime.TICKS_PER_DAY`).
pub const TICKS_PER_DAY: i64 = 24000;

pub fn player(host: &dyn ServerHost, uuid: PlayerId) -> Option<PlayerRef> {
    host.player(uuid)
}

pub fn online(host: &dyn ServerHost) -> Vec<PlayerRef> {
    host.players().server_players()
}

pub fn tell(host: &mut dyn ServerHost, uuid: PlayerId, text: Text) {
    if let Some(p) = host.player(uuid) {
        let _ = p.tell(host, text);
    }
}

pub fn action_bar(host: &mut dyn ServerHost, uuid: PlayerId, text: Text) {
    if let Some(p) = host.player(uuid) {
        let _ = p.action_bar(host, text);
    }
}

/// A sound for that player alone, in the PLAYERS category, as `player.playSound` did.
pub fn sound(host: &mut dyn ServerHost, uuid: PlayerId, sound: &str, volume: f32, pitch: f32) {
    if let Some(p) = host.player(uuid) {
        let _ = p.play_sound(host, sound, SoundSource::Players, volume, pitch);
    }
}

pub fn name(host: &dyn ServerHost, uuid: PlayerId) -> String {
    host.player(uuid)
        .and_then(|p| p.name(host))
        .unwrap_or_else(|| super::util::uuid_string(uuid)[..8].to_owned())
}

/// The day number on the overworld clock (Java `GameTime.day(server)`).
pub fn day(host: &dyn ServerHost) -> i64 {
    host.level("minecraft:overworld")
        .and_then(|l| l.day_time(host))
        .unwrap_or(0)
        / TICKS_PER_DAY
}

pub fn race(host: &mut dyn ServerHost, uuid: PlayerId) -> DndRace {
    CHARACTER
        .get(host, mod_api::Holder::Player(uuid))
        .map(|c| c.race)
        .unwrap_or_default()
}

/// The race id `start_by_race` and rep actions use (`dndclasses:dwarf`), or `None` without one.
pub fn race_id(host: &mut dyn ServerHost, uuid: PlayerId) -> Option<String> {
    match race(host, uuid) {
        DndRace::None => None,
        r => Some(format!("dndclasses:{}", r.id())),
    }
}

/// Whether a registry entry is in a tag of that registry, false when the host can't say.
pub fn in_tag(host: &dyn Host, registry: &str, id: &str, tag: &str) -> bool {
    let (Ok(registry_id), Ok(entry_id)) = (
        mod_api::Identifier::parse(registry),
        mod_api::Identifier::parse(id),
    ) else {
        return false;
    };
    let entry = RegistryEntry::new(registry_id, entry_id);
    host.registry_entry_in_tag(&entry, tag).unwrap_or(false)
}

pub fn entity_type_in_tag(host: &dyn Host, kind: &str, tag: &str) -> bool {
    in_tag(host, "minecraft:entity_type", kind, tag)
}

pub fn item_id(host: &dyn Host, stack: &ItemStack) -> String {
    stack.item().id(host).to_string()
}

pub fn item_matches(host: &dyn Host, m: &IdOrTag, stack: &ItemStack) -> bool {
    let id = item_id(host, stack);
    m.matches(&id, |tag| in_tag(host, "minecraft:item", &id, tag))
}

/// How many matching items the player carries (main inventory, armour and off hand).
pub fn count_items(host: &dyn ServerHost, uuid: PlayerId, m: &IdOrTag) -> i32 {
    let Some(p) = host.player(uuid) else { return 0 };
    p.inventory_slots(host)
        .unwrap_or_default()
        .iter()
        .filter(|(_, s)| item_matches(host, m, s))
        .map(|(_, s)| s.count() as i32)
        .sum()
}

/// Removes up to `amount` matching items; returns how many it took.
pub fn take_items(host: &mut dyn ServerHost, uuid: PlayerId, m: &IdOrTag, amount: i32) -> i32 {
    let Some(p) = host.player(uuid) else { return 0 };
    let slots = p.inventory_slots(host).unwrap_or_default();
    let mut taken = 0;
    for (slot, stack) in slots {
        if taken >= amount {
            break;
        }
        if !item_matches(host, m, &stack) {
            continue;
        }
        let n = (stack.count() as i32).min(amount - taken);
        let rest = stack.shrink(n as u32);
        if p.set_inventory_slot(host, slot, rest).is_ok() {
            taken += n;
        }
    }
    taken
}

/// A stack of `count` of `item`, or None for an id the world lacks.
pub fn stack(host: &dyn Host, item: &str, count: i32) -> Option<ItemStack> {
    let key = host.item_key(&mod_api::Identifier::parse(item).ok()?)?;
    ItemStack::new(key, count.max(1) as u32)
}

/// Gives items as `/give` does (overflow dropped at the player), splitting into full stacks.
pub fn give(host: &mut dyn ServerHost, uuid: PlayerId, item: &str, count: i32) -> bool {
    let Some(p) = host.player(uuid) else {
        return false;
    };
    let mut left = count;
    while left > 0 {
        let n = left.min(64);
        let Some(s) = stack(host, item, n) else {
            super::util::log_warn("Quests", format!("unknown item {item}"));
            return false;
        };
        let _ = p.give_stack(host, s);
        left -= n;
    }
    true
}

pub fn give_stack(host: &mut dyn ServerHost, uuid: PlayerId, stack: ItemStack) {
    if let Some(p) = host.player(uuid) {
        let _ = p.give_stack(host, stack);
    }
}

/// What a faction or quest matcher needs to know about a live entity.
pub struct LiveEntity<'h> {
    pub host: &'h dyn Host,
    pub kind: String,
    pub tags: Vec<String>,
}

impl<'h> LiveEntity<'h> {
    pub fn of(host: &'h dyn Host, entity: EntityRef) -> Option<Self> {
        let kind = entity.kind(host)?.id(host).to_string();
        Some(LiveEntity {
            host,
            kind,
            tags: entity.tags(host).unwrap_or_default(),
        })
    }
}

impl EntityFacts for LiveEntity<'_> {
    fn kind(&self) -> &str {
        &self.kind
    }
    fn has_command_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }
    fn type_in_tag(&self, tag: &str) -> bool {
        entity_type_in_tag(self.host, &self.kind, tag)
    }
}

/// The NPC role a command tag gives (`dndclasses.role.<role>`), Java `NpcRoles`.
pub fn roles_of(tags: &[String]) -> Vec<String> {
    tags.iter()
        .filter_map(|t| t.strip_prefix("dndclasses.role."))
        .map(str::to_owned)
        .collect()
}

/// Whether `pos` in `level` is inside a structure matching `m` (by its pieces, as
/// `getStructureContaining(...).hasChildren()` asks).
pub fn in_structure(host: &dyn Host, level: mod_api::LevelRef, pos: [i32; 3], m: &IdOrTag) -> bool {
    level
        .structures_at(host, pos)
        .unwrap_or_default()
        .iter()
        .any(|s| {
            s.in_piece
                && m.matches(&s.structure, |tag| {
                    in_tag(host, "minecraft:worldgen/structure", &s.structure, tag)
                })
        })
}

// ------------------------------------------------------------------ commands

/// Answers the command source (`source.sendFeedback`).
pub fn feedback(host: &mut dyn ServerHost, text: Text) {
    let _ = host.commands().feedback(text);
}

/// A failure line in red (`source.sendError`).
pub fn feedback_error(host: &mut dyn ServerHost, text: Text) {
    feedback(
        host,
        super::util::TextExt::color(text, super::util::Color::Red),
    );
}

/// The player who ran the command, if a player did.
pub fn source_player(source: &mod_api::CommandSource) -> Option<PlayerRef> {
    match source {
        mod_api::CommandSource::Player { player, .. } => Some(*player),
        _ => None,
    }
}

/// Whether the command's literal path starts with these words.
pub fn literals_are(command: &mod_api::CommandInvocation, words: &[&str]) -> bool {
    command.literals.len() >= words.len() && command.literals.iter().zip(words).all(|(a, b)| a == b)
}

pub fn arg_string(command: &mod_api::CommandInvocation, name: &str) -> Option<String> {
    match command.argument(name)? {
        mod_api::CommandArgumentValue::String(s) => Some(s.clone()),
        mod_api::CommandArgumentValue::Id(id) => Some(id.to_string()),
        _ => None,
    }
}

pub fn arg_int(command: &mod_api::CommandInvocation, name: &str) -> Option<i32> {
    match command.argument(name)? {
        mod_api::CommandArgumentValue::Integer(i) => Some(*i),
        mod_api::CommandArgumentValue::Number(n) => Some(*n as i32),
        _ => None,
    }
}

pub fn arg_player(command: &mod_api::CommandInvocation, name: &str) -> Option<PlayerRef> {
    match command.argument(name)? {
        mod_api::CommandArgumentValue::Player(p) => Some(*p),
        mod_api::CommandArgumentValue::Players(ps) => ps.first().copied(),
        _ => None,
    }
}

pub fn arg_players(command: &mod_api::CommandInvocation, name: &str) -> Vec<PlayerRef> {
    match command.argument(name) {
        Some(mod_api::CommandArgumentValue::Player(p)) => vec![*p],
        Some(mod_api::CommandArgumentValue::Players(ps)) => ps.clone(),
        _ => Vec::new(),
    }
}
