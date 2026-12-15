//! Helpers every class file shares: the player's class, effects, attribute modifiers, item checks,
//! action-bar messages, and the stubs for state other packages own (ranks, passives, subclasses).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock, RwLock};

use mod_api::text::{TextContent, TextStyle};
use mod_api::{
    ActiveEffect, AttributeModifier, AttributeOperation, EntityRef, EquipmentSlot, Hand, Holder,
    Host, Identifier, ItemStack, LivingRef, ModifierLifetime, PlayerRef, ServerHost, Text,
};

use crate::core::{CHARACTER, DndClass, DndRace};
use crate::systems::progression;

/// Ticks in a second.
pub const SECOND: i32 = 20;

/// The player's class (`DndClass::None` when unknown or not picked).
pub fn class_of(host: &mut dyn ServerHost, player: u128) -> DndClass {
    CHARACTER
        .get(host, Holder::Player(player))
        .map(|c| c.class)
        .unwrap_or_default()
}

/// The race whose traits apply (`None` while the `dnd_races` rule is off).
pub fn race_of(host: &mut dyn ServerHost, player: u128) -> DndRace {
    match host.player(player) {
        Some(p) => crate::systems::lifecycle::active_race_of(host, p),
        None => CHARACTER
            .get(host, Holder::Player(player))
            .map(|c| c.race)
            .unwrap_or_default(),
    }
}

/// The player's rank in their class's root special, 1 to its max.
pub fn rank(host: &mut dyn ServerHost, player: u128, class: DndClass) -> u8 {
    let Some(root) = progression::tree::root(class) else {
        return 1;
    };
    let rank = progression::get(host, player, class).rank(&root.id);
    u8::try_from(rank.max(1)).unwrap_or(u8::MAX)
}

/// Whether the player has the skill-tree passive `id` (`"cleric.deep_delver"`) equipped.
pub fn has_passive(host: &mut dyn ServerHost, player: u128, id: &str) -> bool {
    progression::has_passive(host, player, id)
}

/// Whether the player chose the subclass `id` (`"barbarian.berserker"`).
pub fn has_subclass(host: &mut dyn ServerHost, player: u128, id: &str) -> bool {
    progression::current(host, player).has_subclass(id)
}

/// The player's class level, 0 to 10.
pub fn class_level(host: &mut dyn ServerHost, player: u128) -> u8 {
    if class_of(host, player) == DndClass::None {
        return 0;
    }
    u8::try_from(progression::current(host, player).level().clamp(0, 255)).unwrap_or(0)
}

/// The value for `rank` (1-based) from a per-rank table, clamped to the table.
pub fn per_rank<T: Copy>(table: &[T], rank: u8) -> T {
    let i = usize::from(rank.max(1)) - 1;
    table[i.min(table.len() - 1)]
}

/// Seconds to ticks, as the Java `Ranks.ticks` rounds them.
pub fn ticks(seconds: f64) -> i32 {
    (seconds * f64::from(SECOND)).round() as i32
}

// ---- Players and living handles ----

pub fn player(host: &mut dyn ServerHost, uuid: u128) -> Option<PlayerRef> {
    host.player(uuid)
}

pub fn living_of(host: &mut dyn ServerHost, entity: EntityRef) -> Option<LivingRef> {
    host.living(entity)
}

pub fn player_living(host: &mut dyn ServerHost, uuid: u128) -> Option<LivingRef> {
    let p = host.player(uuid)?;
    host.living(p.entity())
}

/// Creative or spectator.
pub fn is_creative_or_spectator(host: &dyn Host, p: PlayerRef) -> bool {
    p.is_creative(host).unwrap_or(false) || p.is_spectator(host).unwrap_or(false)
}

pub fn is_alive(host: &dyn Host, living: LivingRef) -> bool {
    living.alive(host).unwrap_or(false)
}

// ---- Effects ----

/// Adds `effect` (`minecraft:strength`) for `duration` ticks at `amplifier`, with particles
/// and an icon, as `new StatusEffectInstance(effect, duration, amplifier)` does.
pub fn add_effect(
    host: &mut dyn ServerHost,
    living: LivingRef,
    effect: &str,
    duration: i32,
    amplifier: i32,
) -> bool {
    add_effect_flags(host, living, effect, duration, amplifier, false, true, true)
}

/// `new StatusEffectInstance(effect, duration, amplifier, ambient, visible, showIcon)`.
#[allow(clippy::too_many_arguments)]
pub fn add_effect_flags(
    host: &mut dyn ServerHost,
    living: LivingRef,
    effect: &str,
    duration: i32,
    amplifier: i32,
    ambient: bool,
    visible: bool,
    show_icon: bool,
) -> bool {
    let Some(key) = host.effect_key(effect) else {
        return false;
    };
    living.add_effect(
        host,
        &ActiveEffect::new(key, duration, amplifier, ambient, visible, show_icon),
    )
}

pub fn effect(host: &dyn Host, living: LivingRef, effect: &str) -> Option<ActiveEffect> {
    let key = host.effect_key(effect)?;
    living.effect(host, key)
}

pub fn has_effect(host: &dyn Host, living: LivingRef, effect: &str) -> bool {
    host.effect_key(effect)
        .is_some_and(|key| living.potion_affected(host, key))
}

pub fn remove_effect(host: &mut dyn ServerHost, living: LivingRef, effect: &str) -> bool {
    host.effect_key(effect)
        .is_some_and(|key| living.remove_effect(host, key))
}

// ---- Attribute modifiers ----

pub fn modifier_id(path: &str) -> Identifier {
    Identifier::from_parts(crate::core::MOD_ID, path).expect("static modifier id")
}

/// Keeps a transient modifier `id` on `attribute` at `amount` when `wanted`, and removes it
/// otherwise; returns whether anything changed. The Java `ClassAttributeRules` rules are this.
pub fn keep_modifier(
    host: &mut dyn ServerHost,
    living: LivingRef,
    attribute: &str,
    id: &str,
    amount: f64,
    operation: AttributeOperation,
    wanted: bool,
) -> bool {
    let id = modifier_id(id);
    let current = living
        .attribute_modifiers(host, attribute)
        .unwrap_or_default()
        .into_iter()
        .find(|m| m.id == id);
    match (wanted, current) {
        (true, Some(m)) if m.amount == amount && m.operation == operation => false,
        (true, _) => living.replace_attribute_modifier(
            host,
            attribute,
            AttributeModifier::new(id, amount, operation),
            ModifierLifetime::Transient,
        ),
        (false, Some(_)) => living.remove_attribute_modifier(host, attribute, &id),
        (false, None) => false,
    }
}

pub fn has_modifier(
    host: &mut dyn ServerHost,
    living: LivingRef,
    attribute: &str,
    id: &str,
) -> bool {
    let id = modifier_id(id);
    living
        .attribute_modifiers(host, attribute)
        .unwrap_or_default()
        .iter()
        .any(|m| m.id == id)
}

/// A lower max health doesn't lower current health on its own.
pub fn cap_health(host: &mut dyn ServerHost, living: LivingRef) {
    if let (Some(h), Some(max)) = (living.health(host), living.max_health(host))
        && h > max
    {
        living.set_health(host, max);
    }
}

// ---- Items ----

pub fn item_id(host: &dyn Host, stack: &ItemStack) -> String {
    stack.item().id(host)
}

pub fn is_item(host: &dyn Host, stack: &ItemStack, id: &str) -> bool {
    stack.count() > 0 && item_id(host, stack) == id
}

/// Whether the stack's item is in the item tag `tag` (`minecraft:swords`).
pub fn in_item_tag(host: &dyn Host, stack: &ItemStack, tag: &str) -> bool {
    let Ok(tag_id) = Identifier::parse(tag) else {
        return false;
    };
    let tags = host.tags();
    tags.key(&tag_id)
        .and_then(|key| tags.is_in_tag(stack.item(), key))
        .unwrap_or(false)
}

/// Java `instanceof SwordItem`: the `minecraft:swords` tag, plus the mod's swords tagged there by
/// the assets package.
pub fn is_sword(host: &dyn Host, stack: &ItemStack) -> bool {
    stack.count() > 0 && in_item_tag(host, stack, "minecraft:swords")
}

pub fn main_hand(host: &dyn Host, living: LivingRef) -> Option<ItemStack> {
    living.hand_item(host, Hand::Main).filter(|s| s.count() > 0)
}

pub fn off_hand(host: &dyn Host, living: LivingRef) -> Option<ItemStack> {
    living.hand_item(host, Hand::Off).filter(|s| s.count() > 0)
}

pub fn armor_slots() -> [EquipmentSlot; 4] {
    [
        EquipmentSlot::Head,
        EquipmentSlot::Chest,
        EquipmentSlot::Legs,
        EquipmentSlot::Feet,
    ]
}

// ---- Entities ----

pub fn entity_type(host: &dyn Host, entity: EntityRef) -> Option<String> {
    entity.kind(host).map(|k| k.id(host))
}

/// Java `instanceof Monster`: a hostile mob.
pub fn is_monster(host: &dyn Host, entity: EntityRef) -> bool {
    entity_type(host, entity).is_some_and(|id| host.entity_type_is_enemy(&id))
}

/// Java `EntityGroup.UNDEAD`: the `minecraft:undead` entity type tag.
pub fn is_undead(host: &dyn Host, entity: EntityRef) -> bool {
    entity_type(host, entity).is_some_and(|id| host.entity_type_in_tag(&id, "minecraft:undead"))
}

pub fn is_player(host: &dyn Host, entity: EntityRef) -> bool {
    entity_type(host, entity).is_some_and(|id| id == "minecraft:player")
}

/// The player behind an entity handle, if it is one.
pub fn player_uuid_of(host: &dyn Host, entity: EntityRef) -> Option<u128> {
    if !is_player(host, entity) {
        return None;
    }
    entity.known_uuid(host)
}

/// Living entities whose bounding box meets the box `min..max`.
pub fn living_in_box(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    min: [f64; 3],
    max: [f64; 3],
) -> Vec<LivingRef> {
    let Some(level) = entity.level(host) else {
        return Vec::new();
    };
    level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| host.living(e))
        .collect()
}

/// Living entities within `radius` of `center` (a box query, then a distance check).
pub fn living_within(
    host: &mut dyn ServerHost,
    around: EntityRef,
    center: [f64; 3],
    radius: f64,
) -> Vec<LivingRef> {
    let min = [center[0] - radius, center[1] - radius, center[2] - radius];
    let max = [center[0] + radius, center[1] + radius, center[2] + radius];
    living_in_box(host, around, min, max)
        .into_iter()
        .filter(|l| {
            l.entity()
                .distance_to_sqr(host, center)
                .is_some_and(|d| d <= radius * radius)
        })
        .collect()
}

/// Whether `entity` is a pet owned by `owner`.
pub fn is_pet_of(host: &dyn Host, living: LivingRef, owner: u128) -> bool {
    living.owner(host) == Some(owner)
}

/// Party membership.
pub fn same_party(host: &mut dyn ServerHost, player: u128, other: EntityRef) -> bool {
    player_uuid_of(host, other).is_some_and(|o| crate::systems::party::same_party(host, player, o))
}

/// Party members within `reach` of the player, the player excluded.
pub fn nearby_party_members(host: &mut dyn ServerHost, player: u128, reach: f64) -> Vec<u128> {
    let Some(p) = host.player(player) else {
        return Vec::new();
    };
    crate::systems::party::nearby_members(host, p, reach)
        .into_iter()
        .map(|m| m.uuid())
        .collect()
}

/// The first living entity the player looks at within `range` that `accept` takes, not through blocks
/// (Java `ProjectileUtil.raycast` up to the block hit).
pub fn looked_at(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    range: f64,
    accept: &dyn Fn(&mut dyn ServerHost, LivingRef) -> bool,
) -> Option<LivingRef> {
    let e = p.entity();
    let eye = e.eye_position(host)?;
    let look = e.view_vector(host)?;
    let to = [
        eye[0] + look[0] * range,
        eye[1] + look[1] * range,
        eye[2] + look[2] * range,
    ];
    let level = e.level(host)?;
    let mut hits = level.ray_trace_entities(host, eye, to, 1.0, Some(e))?;
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    for hit in hits {
        let Some(living) = host.living(hit.entity) else {
            continue;
        };
        if !is_alive(host, living) || !accept(host, living) {
            continue;
        }
        return level
            .line_of_sight(host, eye, hit.location)
            .unwrap_or(false)
            .then_some(living);
    }
    None
}

/// Java's usual look-target filter: alive, not a player, armor stand or the player's own pet.
pub fn not_player_or_pet(owner: u128) -> impl Fn(&mut dyn ServerHost, LivingRef) -> bool {
    move |host, l| {
        let kind = entity_type(host, l.entity()).unwrap_or_default();
        kind != "minecraft:player"
            && kind != "minecraft:armor_stand"
            && l.owner(host) != Some(owner)
    }
}

// ---- Messages ----

/// A translatable message under `message.dndclasses.<key>`, with the Java's English text as the
/// fallback so it reads right before the lang file has the key, in a named colour.
pub fn msg(key: &str, fallback: &str, color: &str) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    Text::new(TextContent::Translatable {
        key: format!("message.dndclasses.{key}"),
        fallback: Some(fallback.to_owned()),
        arguments: Vec::new(),
    })
    .with_style(style)
}

/// As [`msg`] with `%s` arguments.
pub fn msg_args(key: &str, fallback: &str, color: &str, arguments: Vec<Text>) -> Text {
    let mut text = msg(key, fallback, color);
    if let TextContent::Translatable {
        arguments: args, ..
    } = &mut text.content
    {
        *args = arguments;
    }
    text
}

pub fn action_bar(host: &mut dyn ServerHost, p: PlayerRef, text: Text) {
    let _ = p.action_bar(host, text);
}

// ---- Per-player state the damage hooks read ----

/// What the damage and heal hooks need to know about a player. Those hooks get a level host,
/// which reads neither player attachments nor items, so each player's tick writes this.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub uuid: u128,
    pub class: DndClass,
    pub race: DndRace,
    /// A Dragonborn's ancestry (Draconic Resistance).
    pub ancestry: crate::races::DragonAncestry,
    /// A sword in the main hand (Blood Hunter day/night damage).
    pub sword_in_main_hand: bool,
    /// Night on the player's level clock (always in the Underdark).
    pub night: bool,
    /// Has Poison (Bard poison healing).
    pub poisoned: bool,
    /// Mid Flurry Rush: no damage except what bypasses invulnerability.
    pub flurry_invulnerable: bool,
    /// Wearing a monk staff or nothing in the main hand.
    pub monk_weapon: bool,
    /// A Totem Warrior raging (Bear Totem Spirit).
    pub bear_totem: bool,
}

fn snapshots() -> &'static RwLock<HashMap<u32, Snapshot>> {
    static S: OnceLock<RwLock<HashMap<u32, Snapshot>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

pub fn store_snapshot(entity_id: u32, snapshot: Snapshot) {
    if let Ok(mut map) = snapshots().write() {
        map.insert(entity_id, snapshot);
    }
}

pub fn forget_snapshot(uuid: u128) {
    if let Ok(mut map) = snapshots().write() {
        map.retain(|_, s| s.uuid != uuid);
    }
}

/// The snapshot of the player with network id `entity_id`, if that is a player.
pub fn snapshot(entity_id: i32) -> Option<Snapshot> {
    let id = u32::try_from(entity_id).ok()?;
    snapshots().read().ok()?.get(&id).copied()
}

pub fn update_snapshot(entity_id: u32, update: impl FnOnce(&mut Snapshot)) {
    if let Ok(mut map) = snapshots().write()
        && let Some(s) = map.get_mut(&entity_id)
    {
        update(s);
    }
}

/// Work the damage hooks can't do with their level host (heals), done on the player's next tick.
#[derive(Clone, Debug, PartialEq)]
pub enum Deferred {
    Heal(f32),
    /// Hellish Rebuke on the attacker with this network id.
    Rebuke(u32),
}

fn deferred() -> &'static Mutex<HashMap<u128, Vec<Deferred>>> {
    static D: OnceLock<Mutex<HashMap<u128, Vec<Deferred>>>> = OnceLock::new();
    D.get_or_init(Default::default)
}

pub fn defer(uuid: u128, work: Deferred) {
    if let Ok(mut map) = deferred().lock() {
        map.entry(uuid).or_default().push(work);
    }
}

pub fn take_deferred(uuid: u128) -> Vec<Deferred> {
    deferred()
        .lock()
        .ok()
        .and_then(|mut m| m.remove(&uuid))
        .unwrap_or_default()
}

// ---- Class by UUID, for hooks with a read-only host ----

fn class_cache() -> &'static RwLock<HashMap<u128, DndClass>> {
    static C: OnceLock<RwLock<HashMap<u128, DndClass>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Remembers a player's class for hooks that can't read attachments (`menu_slot_pickup`,
/// `living_change_target`, client draws). Written by every server player tick and the client tick.
pub fn cache_class(uuid: u128, class: DndClass) {
    if let Ok(mut map) = class_cache().write()
        && map.get(&uuid) != Some(&class)
    {
        map.insert(uuid, class);
    }
}

fn party_cache() -> &'static RwLock<HashMap<u128, Vec<u128>>> {
    static C: OnceLock<RwLock<HashMap<u128, Vec<u128>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Remembers a player's party (members, the player included) for read-only hooks; written each
/// second by the player tick.
pub fn cache_party(host: &mut dyn ServerHost, uuid: u128) {
    let members = crate::systems::party::members(host, uuid);
    if let Ok(mut map) = party_cache().write() {
        map.insert(uuid, members);
    }
}

pub fn cached_party(uuid: u128) -> Vec<u128> {
    party_cache()
        .read()
        .ok()
        .and_then(|m| m.get(&uuid).cloned())
        .unwrap_or_default()
}

pub fn cached_class(uuid: u128) -> DndClass {
    class_cache()
        .read()
        .ok()
        .and_then(|m| m.get(&uuid).copied())
        .unwrap_or_default()
}

/// Action-bar messages a read-only hook wants shown, sent on the player's next server tick, at most
/// one per key every 10 ticks (a click may ask a slot several times, and client prediction asks too).
fn pending_messages() -> &'static Mutex<HashMap<u128, Vec<Text>>> {
    static M: OnceLock<Mutex<HashMap<u128, Vec<Text>>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

pub fn queue_message(uuid: u128, text: Text) {
    if let Ok(mut map) = pending_messages().lock() {
        let list = map.entry(uuid).or_default();
        if !list.contains(&text) {
            list.push(text);
        }
    }
}

pub fn take_messages(uuid: u128) -> Vec<Text> {
    pending_messages()
        .lock()
        .ok()
        .and_then(|mut m| m.remove(&uuid))
        .unwrap_or_default()
}

// ---- Damage type tags ----

/// Damage type tags the damage hooks need, read from the server's registry once (the damage hook's
/// level host can't query tags).
pub const DAMAGE_TAGS: &[&str] = &[
    "minecraft:is_fire",
    "minecraft:is_freezing",
    "minecraft:is_lightning",
    "dndclasses:magic_damage",
    "minecraft:is_projectile",
    "minecraft:is_explosion",
];

type TagSets = RwLock<Option<HashMap<String, HashSet<String>>>>;

fn damage_tags() -> &'static TagSets {
    static F: OnceLock<TagSets> = OnceLock::new();
    F.get_or_init(|| RwLock::new(None))
}

/// The vanilla members of each tag, used until the server's own tags have been read.
fn vanilla_members(tag: &str) -> &'static [&'static str] {
    match tag {
        "minecraft:is_fire" => &[
            "minecraft:in_fire",
            "minecraft:campfire",
            "minecraft:on_fire",
            "minecraft:lava",
            "minecraft:hot_floor",
            "minecraft:unattributed_fireball",
            "minecraft:fireball",
        ],
        "minecraft:is_freezing" => &["minecraft:freeze"],
        "minecraft:is_lightning" => &["minecraft:lightning_bolt"],
        "dndclasses:magic_damage" => &["minecraft:magic", "minecraft:indirect_magic"],
        "minecraft:is_projectile" => &[
            "minecraft:arrow",
            "minecraft:trident",
            "minecraft:mob_projectile",
            "minecraft:unattributed_fireball",
            "minecraft:fireball",
            "minecraft:wither_skull",
            "minecraft:thrown",
            "minecraft:wind_charge",
            "minecraft:spit",
        ],
        "minecraft:is_explosion" => &[
            "minecraft:explosion",
            "minecraft:player_explosion",
            "minecraft:fireworks",
            "minecraft:fireball",
            "minecraft:unattributed_fireball",
            "minecraft:wither_skull",
            "minecraft:bad_respawn_point",
        ],
        _ => &[],
    }
}

/// Reads the members of [`DAMAGE_TAGS`] from the server's registry, once.
pub fn load_damage_tags(host: &mut dyn ServerHost) {
    if damage_tags().read().map(|f| f.is_some()).unwrap_or(true) {
        return;
    }
    let Some(entries) = host.registry_entries("minecraft:damage_type") else {
        return;
    };
    let mut sets: HashMap<String, HashSet<String>> = HashMap::new();
    for id in entries {
        let name = id.to_string();
        let Some(entry) = host.registry_entry("minecraft:damage_type", &name) else {
            continue;
        };
        for tag in DAMAGE_TAGS {
            if host.registry_entry_in_tag(&entry, tag) == Some(true) {
                sets.entry((*tag).to_owned())
                    .or_default()
                    .insert(name.clone());
            }
        }
    }
    if let Ok(mut f) = damage_tags().write() {
        *f = Some(sets);
    }
}

/// Java `source.isIn(tag)` for one of [`DAMAGE_TAGS`].
pub fn damage_in_tag(damage_type: &str, tag: &str) -> bool {
    match damage_tags()
        .read()
        .ok()
        .as_deref()
        .and_then(Option::as_ref)
    {
        Some(sets) => sets.get(tag).is_some_and(|s| s.contains(damage_type)),
        None => vanilla_members(tag).contains(&damage_type),
    }
}

/// Java `source.isIn(DamageTypeTags.IS_FIRE)`.
pub fn is_fire_damage(damage_type: &str) -> bool {
    damage_in_tag(damage_type, "minecraft:is_fire")
}

/// Damage that `/kill` and the void deal (`#minecraft:bypasses_invulnerability`).
pub fn bypasses_invulnerability(damage_type: &str) -> bool {
    matches!(
        damage_type,
        "minecraft:out_of_world" | "minecraft:generic_kill"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_rank_clamps() {
        let t = [8, 10, 12, 12];
        assert_eq!(per_rank(&t, 0), 8);
        assert_eq!(per_rank(&t, 1), 8);
        assert_eq!(per_rank(&t, 4), 12);
        assert_eq!(per_rank(&t, 9), 12);
    }

    #[test]
    fn seconds_to_ticks() {
        assert_eq!(ticks(6.25), 125);
        assert_eq!(ticks(8.0), 160);
    }

    #[test]
    fn fire_types_fall_back_to_vanilla() {
        assert!(is_fire_damage("minecraft:lava"));
        assert!(!is_fire_damage("minecraft:fall"));
    }
}
