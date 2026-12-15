//! The one server-side path for a player's class and race (Java `ClassLifecycle`,
//! `RaceLifecycle`, `CharacterCreation`):
//!
//! - [`change_class`] picks or switches the class (the picker and `/dndclass set`). Only this
//!   clears effects and sets starting health.
//! - Join, respawn and End exit only re-apply the class's attribute base values, so effects and
//!   health are kept. The class, race, mana and progression attachments copy themselves on death.
//! - Disconnect drops per-player server state through the forget listeners.
//!
//! Other packages hook in with the `add_*_listener` functions instead of editing this file.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, RwLock};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BoolGameRuleKey, Compound, Holder, PlayerRef,
    Registrar, ServerHost, Text, VarInt,
};

use crate::core::{self, CHARACTER, Character, DndClass, DndRace, mana, nbt};

use super::class_info::{self, ClassInfo, DragonAncestry, RaceInfo};
use super::payloads::{self, CharacterState};
use super::{attribute_rules, class_stats, guidebook, progression, specials, util};

// ---- Ancestry ----

fn encode_ancestry(a: &DragonAncestry) -> Result<Compound, AttachmentError> {
    let mut data = Compound::new();
    nbt::put_int(&mut data, "ancestry", a.value());
    Ok(data)
}

fn decode_ancestry(data: &Compound) -> Result<DragonAncestry, AttachmentError> {
    Ok(DragonAncestry::from_value(nbt::int_or(data, "ancestry", 0)).unwrap_or_default())
}

/// A Dragonborn's ancestry (Java NBT `DndAncestry`), beside the core character.
pub static ANCESTRY: AttachmentType<DragonAncestry> = AttachmentType {
    namespace: "dndclasses",
    name: "ancestry",
    default: DragonAncestry::default,
    codec: Some(AttachmentCodec {
        encode: encode_ancestry,
        decode: decode_ancestry,
    }),
    copy_on_death: true,
    sync: true,
};

// ---- Game rules ----

/// The game rule category every dnd rule goes in (`gamerule.category.dndclasses.dnd`).
pub const RULE_CATEGORY: &str = "dndclasses:dnd";

static RACES_ENABLED: OnceLock<BoolGameRuleKey> = OnceLock::new();

/// Declares the shared category and `dndclasses:dnd_races` (Java `dndRaces`). Other packages
/// declare their rules in [`RULE_CATEGORY`].
pub fn register(r: &mut dyn Registrar) {
    if let Err(e) = r.game_rule_category("dnd") {
        crate::systems::log::error!("dnd game rule category: {e:?}");
    }
    match r.game_rule_bool("dnd_races", RULE_CATEGORY, true) {
        Ok(key) => {
            let _ = RACES_ENABLED.set(key);
        }
        Err(e) => crate::systems::log::error!("dnd_races game rule: {e:?}"),
    }
}

// ---- Listeners ----

/// Called after a player's class changed: `(host, player, old, new)`.
pub type ClassChangeListener = fn(&mut dyn ServerHost, PlayerRef, DndClass, DndClass);
/// Called whenever race modifiers should be (re)applied: race change, join, respawn, rule change
/// (Java `RaceStats.apply`, `RaceAbilityBonuses.onChange`, `BreathWeapon.sync`).
pub type RaceListener = fn(&mut dyn ServerHost, PlayerRef);
/// Called when a player leaves: drop per-player state.
pub type ForgetListener = fn(&mut dyn ServerHost, u128);

static CLASS_LISTENERS: RwLock<Vec<ClassChangeListener>> = RwLock::new(Vec::new());
static RACE_LISTENERS: RwLock<Vec<RaceListener>> = RwLock::new(Vec::new());
static FORGET_LISTENERS: RwLock<Vec<ForgetListener>> = RwLock::new(Vec::new());

pub fn add_class_change_listener(f: ClassChangeListener) {
    CLASS_LISTENERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

pub fn add_race_listener(f: RaceListener) {
    RACE_LISTENERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

pub fn add_forget_listener(f: ForgetListener) {
    FORGET_LISTENERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

fn race_changed(host: &mut dyn ServerHost, player: PlayerRef) {
    for f in RACE_LISTENERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        f(host, player);
    }
}

// ---- Reads ----

pub fn character(host: &mut dyn ServerHost, player: u128) -> Character {
    CHARACTER
        .get(host, Holder::Player(player))
        .unwrap_or_default()
}

pub fn class_of(host: &mut dyn ServerHost, player: u128) -> DndClass {
    character(host, player).class
}

/// The saved race, whatever the game rule says.
pub fn race_of(host: &mut dyn ServerHost, player: u128) -> DndRace {
    character(host, player).race
}

pub fn ancestry_of(host: &mut dyn ServerHost, player: u128) -> DragonAncestry {
    ANCESTRY
        .get(host, Holder::Player(player))
        .unwrap_or_default()
}

/// Whether `dnd_races` is on in the player's level (on when it can't be read).
pub fn races_enabled(host: &dyn ServerHost, player: PlayerRef) -> bool {
    match (RACES_ENABLED.get(), player.level(host)) {
        (Some(key), Some(level)) => level.game_rule_bool(host, *key).unwrap_or(true),
        _ => true,
    }
}

/// The race whose traits apply: `None` while `dnd_races` is off. Use this for every trait.
pub fn active_race_of(host: &mut dyn ServerHost, player: PlayerRef) -> DndRace {
    if races_enabled(host, player) {
        race_of(host, player.uuid())
    } else {
        DndRace::None
    }
}

/// Races are on and the player has none.
pub fn needs_race(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    races_enabled(host, player) && race_of(host, player.uuid()) == DndRace::None
}

/// A race (not `None`) with an ancestry exactly when it needs one.
pub fn valid_race_pick(race: DndRace, ancestry: DragonAncestry) -> bool {
    race != DndRace::None && race.has_ancestry() == (ancestry != DragonAncestry::None)
}

// ---- Telling the client ----

/// Sends the class, race and whether to prompt for a race (Java's query and approve packets).
pub fn send_state(host: &mut dyn ServerHost, player: PlayerRef) {
    let c = character(host, player.uuid());
    let ancestry = ancestry_of(host, player.uuid());
    let race_prompt = needs_race(host, player);
    payloads::send_character_state(
        host,
        player,
        CharacterState {
            class: VarInt(c.class.value()),
            race: VarInt(c.race.value()),
            ancestry: VarInt(ancestry.value()),
            race_prompt,
        },
    );
}

// ---- Respawn hints ----

static RESPAWN_HINTS: Mutex<Option<HashMap<u128, String>>> = Mutex::new(None);

/// Leaves a hint shown after the player's next respawn (Java `DnDClasses.respawnMessage`).
pub fn set_respawn_hint(player: u128, message: &str) {
    RESPAWN_HINTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(player, message.to_owned());
}

/// Shows the hint left by a player's last death, if any, once.
pub fn send_respawn_hint(host: &mut dyn ServerHost, player: PlayerRef) {
    let message = RESPAWN_HINTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|m| m.remove(&player.uuid()));
    let Some(message) = message else { return };
    // TODO(horizon-api): no server title/subtitle send; the Java shows "Subtle hint" as a title.
    let title = util::style(util::colored("Subtle hint: ", "gold"), |s| {
        s.bold = Some(true)
    });
    let line = util::style(util::colored(message, "yellow"), |s| s.italic = Some(true));
    util::tell(host, player, title.append(line));
}

// ---- Events ----

/// Join (Java `ClassLifecycle` JOIN, `RaceLifecycle.onJoin`, `DnDClasses` JOIN).
pub fn on_join(host: &mut dyn ServerHost, uuid: u128) {
    let Some(player) = host.player(uuid) else {
        return;
    };
    super::party::on_join(host, uuid);
    super::downed::events::on_join(host, player);
    super::rest::on_join(host, player);
    // Touch the synced attachments so a first-time player gets them.
    let c = character(host, uuid);
    let _ = ancestry_of(host, uuid);
    let _ = mana::get(host, uuid);
    let _ = progression::PROGRESSION.get(host, Holder::Player(uuid));
    if c.class != DndClass::None {
        class_stats::apply(host, player, c.class);
    }
    attribute_rules::apply(host, player);
    // Race first: the client opens the race picker before the class picker.
    race_changed(host, player);
    if needs_race(host, player) && c.class != DndClass::None {
        util::tell(
            host,
            player,
            util::tr_colored("message.dndclasses.race.choose_heritage", vec![], "gold"),
        );
    }
    // NONE makes the client open the picker.
    send_state(host, player);
    guidebook::on_join(host, player);
}

/// End exits waiting for their dimension change (no respawn hook fires for them).
static END_EXITS: Mutex<Option<HashMap<u128, f32>>> = Mutex::new(None);

/// A new player entity (death or End exit). The attachments copy themselves; remember an End
/// exit so the dimension change can finish it like a respawn.
pub fn on_clone(host: &mut dyn ServerHost, event: &mod_api::PlayerCloneEvent<'_>) {
    if !event.was_death {
        let health = event.original.health(host).unwrap_or(20.0);
        END_EXITS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(event.player, health);
    }
}

pub fn on_respawned(host: &mut dyn ServerHost, uuid: u128) {
    if let Some(player) = host.player(uuid) {
        super::downed::events::on_respawned(host, player);
        super::rest::on_respawned(host, player);
    }
    after_respawn(host, uuid, None);
}

pub fn on_changed_dimension(host: &mut dyn ServerHost, uuid: u128) {
    let end_exit = END_EXITS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|m| m.remove(&uuid));
    if let Some(old_health) = end_exit {
        after_respawn(host, uuid, Some(old_health));
        if let Some(player) = host.player(uuid) {
            super::downed::reapply(host, player);
        }
    }
    if let Some(player) = host.player(uuid) {
        // The Paladin's Nether weakness starts and ends with the dimension.
        attribute_rules::apply(host, player);
    }
}

/// Java `AFTER_RESPAWN`; `alive_health` is the old player's health for an End exit.
fn after_respawn(host: &mut dyn ServerHost, uuid: u128, alive_health: Option<f32>) {
    let Some(player) = host.player(uuid) else {
        return;
    };
    let class = class_of(host, uuid);
    // Race modifiers before the health below, so a Dwarf's extra heart counts.
    race_changed(host, player);
    if class != DndClass::None {
        class_stats::apply(host, player, class);
    }
    attribute_rules::apply(host, player);
    if let Some(living) = util::living(host, player) {
        let max = living.max_health(host).unwrap_or(20.0);
        if class != DndClass::None || max != 20.0 {
            // The new entity got its health while it still had vanilla max health.
            living.set_health(host, alive_health.map_or(max, |h| h.min(max)));
        }
    }
    if class != DndClass::None {
        guidebook::give_if_missing(host, player);
        if alive_health.is_none() {
            send_respawn_hint(host, player);
        }
    }
    // The client has a new player entity too. A classless player who died gets the picker.
    if class != DndClass::None || alive_health.is_none() {
        send_state(host, player);
    }
}

pub fn on_logout(host: &mut dyn ServerHost, uuid: u128) {
    super::party::on_logout(host, uuid);
    if let Some(player) = host.player(uuid) {
        super::downed::events::on_logout(host, player);
        super::rest::session::cancel(host, player, None);
        super::rest::on_logout(host, player);
    }
    super::downed::stabilise::forget(uuid);
    progression::actions::forget(uuid);
    for s in specials::all() {
        s.forget(host, uuid);
    }
    for f in FORGET_LISTENERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        f(host, uuid);
    }
    END_EXITS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .map(|m| m.remove(&uuid));
}

// ---- Changing ----

/// Switches a player to a class (first pick or admin change). Clears effects and sets the
/// class's starting health; every class only sets base values, so switching never stacks.
/// `intro`: false when character creation prints one intro for race and class together.
pub fn change_class(host: &mut dyn ServerHost, player: PlayerRef, class: DndClass, intro: bool) {
    let uuid = player.uuid();
    for s in specials::all() {
        s.forget(host, uuid);
    }
    if let Some(living) = util::living(host, player) {
        living.remove_all_effects(host);
    }
    for s in specials::all() {
        s.on_class_reset(host, player);
    }
    let old = class_of(host, uuid);
    let mut c = character(host, uuid);
    c.class = class;
    let _ = CHARACTER.set(host, Holder::Player(uuid), c);
    class_stats::apply(host, player, class);
    attribute_rules::apply(host, player);
    // Race modifiers stay through a class change; re-applying is idempotent.
    race_changed(host, player);
    if let (Some(health), Some(living)) =
        (class_stats::pick_health(class), util::living(host, player))
    {
        living.set_health(host, health);
    }
    class_stats::cap_health(host, player);
    if intro && let Some(info) = class_info::class(class) {
        send_intro(host, player, None, DragonAncestry::None, Some(info));
    }
    // Close the picker.
    send_state(host, player);
    if class != DndClass::None {
        guidebook::give_if_missing(host, player);
    }
    for f in CLASS_LISTENERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        f(host, player, old, class);
    }
}

/// Sets a player's race (first pick or admin change). `None` clears it and the client reopens
/// the race picker.
pub fn change_race(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    race: DndRace,
    ancestry: DragonAncestry,
    intro: bool,
) {
    let ancestry = if race.has_ancestry() {
        ancestry
    } else {
        DragonAncestry::None
    };
    let uuid = player.uuid();
    let mut c = character(host, uuid);
    c.race = race;
    let _ = CHARACTER.set(host, Holder::Player(uuid), c);
    let _ = ANCESTRY.set(host, Holder::Player(uuid), ancestry);
    race_changed(host, player);
    if intro && let Some(info) = class_info::race(race) {
        send_intro(host, player, Some(info), ancestry, None);
    }
    crate::systems::log::info!(
        "{} is now race {} {}",
        util::name(host, player),
        race.id(),
        ancestry.id()
    );
    send_state(host, player);
}

/// Called by the races package when `dnd_races` changes (Java `onRuleChanged`).
// TODO(horizon-api): no game rule change notification; the Java re-applied race modifiers for
// everyone when dndRaces flipped. Until then they follow on the next join or respawn.
pub fn on_races_rule_changed(host: &mut dyn ServerHost) {
    for player in util::players(host) {
        race_changed(host, player);
        send_state(host, player);
    }
}

/// The combined pick from the character-creation screen (Java `CharacterCreation.onPick`), also
/// used for race-only and class-only picks: each half only applies while the player needs it.
pub fn on_character_pick(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    race_id: i32,
    ancestry_id: i32,
    class_id: i32,
) {
    let name = util::name(host, player);
    let (Some(race), Some(ancestry), Some(picked)) = (
        DndRace::from_value(race_id),
        DragonAncestry::from_value(ancestry_id),
        DndClass::from_value(class_id),
    ) else {
        crate::systems::log::warning!(
            "{name} sent an unknown character pick {race_id} / {ancestry_id} / {class_id}"
        );
        send_state(host, player);
        return;
    };
    let need_race = needs_race(host, player);
    let need_class = class_of(host, player.uuid()) == DndClass::None;
    let race_ok = !need_race || valid_race_pick(race, ancestry);
    let class_ok = !need_class || picked != DndClass::None;
    // A race-only or class-only pick leaves the other half at NONE; that half is ignored when
    // it isn't needed, and refused when it is.
    if (!need_race && !need_class) || !race_ok || !class_ok {
        crate::systems::log::info!(
            "Ignored character pick {} {} {:?} from {name}",
            race.id(),
            ancestry.id(),
            picked
        );
        send_state(host, player);
        return;
    }
    if need_race {
        change_race(host, player, race, ancestry, false);
    }
    if need_class {
        change_class(host, player, picked, false);
    }
    send_intro(
        host,
        player,
        if need_race {
            class_info::race(race)
        } else {
            None
        },
        ancestry,
        if need_class {
            class_info::class(picked)
        } else {
            None
        },
    );
    if need_class {
        send_respawn_hint(host, player);
    }
    send_state(host, player);
    let now = character(host, player.uuid());
    crate::systems::log::info!(
        "{name} created {} {} {}",
        now.race.id(),
        ancestry_of(host, player.uuid()).id(),
        now.class.id()
    );
}

/// The chat intro for a race, a class or both: "The Dwarf Barbarian", the race's lines, the
/// class's lines and a pointer to the guidebook.
pub fn send_intro(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    race: Option<&RaceInfo>,
    ancestry: DragonAncestry,
    class: Option<&ClassInfo>,
) {
    for line in intro_lines(race, ancestry, class) {
        util::tell(host, player, line);
    }
}

pub fn intro_lines(
    race: Option<&RaceInfo>,
    ancestry: DragonAncestry,
    class: Option<&ClassInfo>,
) -> Vec<Text> {
    let name = match (race, class) {
        (None, None) => return Vec::new(),
        (None, Some(c)) => c.name.clone(),
        (Some(r), None) => class_info::race_display_name(r, ancestry),
        (Some(r), Some(c)) => format!("{} {}", class_info::race_display_name(r, ancestry), c.name),
    };
    let mut lines = vec![util::style(
        util::colored(format!("The {name}\n"), "gold"),
        |s| s.underlined = Some(true),
    )];
    if let Some(r) = race {
        lines.push(util::colored(format!("{}.", r.summary), "yellow"));
        let stats = r.stats.describe();
        if !stats.is_empty() {
            lines.push(util::colored(
                format!("Body: {}.", stats.join(", ")),
                "green",
            ));
        }
        lines.push(util::colored(
            format!("Ability scores: {}.", r.ability_text()),
            "aqua",
        ));
        lines.push(util::colored(
            format!("Traits: {}", class_info::join_for_game(&r.traits)),
            "dark_purple",
        ));
    }
    if let Some(c) = class {
        lines.push(util::colored(
            format!("Pros: {}", class_info::join_for_game(&c.pros)),
            "green",
        ));
        lines.push(util::colored(
            format!("Cons: {}", class_info::join_for_game(&c.cons)),
            "red",
        ));
        lines.push(util::colored(
            format!("Special: {}", class_info::join_for_game(&c.special)),
            "dark_purple",
        ));
    }
    let footer = match (race, class) {
        (_, None) => "Your heritage is in your Class Guidebook.",
        (None, Some(_)) => "Read your Class Guidebook for the details.",
        (Some(_), Some(_)) => "Your heritage and class are in your Class Guidebook.",
    };
    lines.push(util::style(util::colored(footer, "gray"), |s| {
        s.italic = Some(true)
    }));
    lines
}

/// Mana regeneration (Java `ClassEvents` world tick): one pip every
/// [`MANA_TICKS_PER_INCREMENT`] ticks for every player who isn't Downed.
pub const MANA_FULL_SECONDS: i32 = 18;
pub const MANA_TICKS_PER_INCREMENT: u64 =
    ((MANA_FULL_SECONDS / core::mana::MANA_ICONS) * 20) as u64;

pub fn mana_tick(host: &mut dyn ServerHost, tick: u64) {
    if !tick.is_multiple_of(MANA_TICKS_PER_INCREMENT) {
        return;
    }
    for player in util::players(host) {
        // Downed players don't regain mana.
        if super::downed::is_downed(host, player.uuid()) {
            continue;
        }
        mana::regenerate(host, player.uuid());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mana_interval_matches_java() {
        assert_eq!(MANA_TICKS_PER_INCREMENT, 40);
    }

    #[test]
    fn race_pick_rules() {
        assert!(valid_race_pick(DndRace::Elf, DragonAncestry::None));
        assert!(!valid_race_pick(DndRace::Dragonborn, DragonAncestry::None));
        assert!(valid_race_pick(DndRace::Dragonborn, DragonAncestry::Frost));
        assert!(!valid_race_pick(DndRace::Elf, DragonAncestry::Frost));
        assert!(!valid_race_pick(DndRace::None, DragonAncestry::None));
    }

    #[test]
    fn intro_text() {
        let lines = intro_lines(
            class_info::race(DndRace::Dragonborn),
            DragonAncestry::Frost,
            class_info::class(DndClass::Barbarian),
        );
        assert_eq!(lines[0].plain(), "The Dragonborn (Frost) Barbarian\n");
        assert!(lines.last().unwrap().plain().contains("heritage and class"));
        assert!(intro_lines(None, DragonAncestry::None, None).is_empty());
    }
}
