//! Every player's `CharacterSheet` (Java `AbilityScores`): the entry point for scores, proficiency, check
//! and save bonuses. Other packages add to sheets by registering a contributor:
//!
//! ```ignore
//! d20::sheet::register("dndclasses:race", false, |host, player, c| {
//!     if race_of(host, player) == DndRace::Elf {
//!         c.add(Ability::Dex, 2, "Elf").proficiency(Skill::Perception, Proficiency::Proficient, "Elf");
//!     }
//! });
//! d20::sheet::invalidate(host, player); // when the input changes
//! ```
//!
//! Sheets are built on the server, cached per player and synced to the owner through the `SHEET`
//! attachment; the client keeps its copy in `client_sheet()`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, ClientHost, Compound, Holder, Host,
    PlayerRef, ServerHost,
};

use crate::core::{Ability, CHARACTER, DndClass};

use super::nbt;
use super::scores::{CharacterSheet, ClassAbilities, Contribution, Skill};

pub const CLASS: &str = "dndclasses:class";
/// Ability score improvements: owned by the systems package (progression keeps the spent points); the
/// slot is reserved here so it sits between the class and the admin override in the breakdown.
pub const ASI: &str = "dndclasses:asi";
pub const ADMIN: &str = "dndclasses:admin";

/// How often sheets with a dynamic contributor are rebuilt.
const DYNAMIC_REFRESH_TICKS: u64 = 20;

/// Adds to a player's sheet. Runs on the server only.
pub type Contributor = Arc<dyn Fn(&mut dyn ServerHost, PlayerRef, &mut Contribution) + Send + Sync>;

struct Registered {
    id: String,
    contributor: Contributor,
    dynamic: bool,
}

static CONTRIBUTORS: RwLock<Vec<Registered>> = RwLock::new(Vec::new());

#[derive(Clone)]
struct Cached {
    sheet: Arc<CharacterSheet>,
    built_at: u64,
}

static CACHE: Mutex<Option<HashMap<u128, Cached>>> = Mutex::new(None);

/// Server ticks since start, advanced by `tick` (the Java code used `player.age` and server ticks).
static TICKS: AtomicU64 = AtomicU64::new(0);

pub fn now_ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub(crate) fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
}

/// Adds a contributor; registration order is breakdown order. Re-registering an id replaces it in place.
/// `dynamic`: it reads state that changes without anyone calling `invalidate` (effects, nearby allies), so
/// sheets are rebuilt at most once a second.
pub fn register(
    id: &str,
    dynamic: bool,
    f: impl Fn(&mut dyn ServerHost, PlayerRef, &mut Contribution) + Send + Sync + 'static,
) {
    let contributor: Contributor = Arc::new(f);
    if let Ok(mut list) = CONTRIBUTORS.write() {
        if let Some(existing) = list.iter_mut().find(|r| r.id == id) {
            existing.contributor = contributor;
            existing.dynamic = dynamic;
        } else {
            list.push(Registered {
                id: id.to_string(),
                contributor,
                dynamic,
            });
        }
    }
    if let Ok(mut cache) = CACHE.lock() {
        *cache = None;
    }
}

fn any_dynamic() -> bool {
    CONTRIBUTORS
        .read()
        .map(|l| l.iter().any(|r| r.dynamic))
        .unwrap_or(false)
}

// ---------------------------------------------------------------- class and level

/// The class level source (the systems package's progression). Until it registers one, a classed player
/// counts as level 1.
pub type LevelSource = fn(&mut dyn ServerHost, u128) -> i32;

// TODO(merge): systems — call `d20::sheet::set_level_source(progression::level)` from systems' register.
static LEVEL_SOURCE: RwLock<Option<LevelSource>> = RwLock::new(None);

pub fn set_level_source(f: LevelSource) {
    if let Ok(mut s) = LEVEL_SOURCE.write() {
        *s = Some(f);
    }
}

pub fn class_of(host: &mut dyn ServerHost, player: u128) -> DndClass {
    CHARACTER
        .get(host, Holder::Player(player))
        .map(|c| c.class)
        .unwrap_or_default()
}

/// Class level: 0 without a class (Java `Progression.current(player).level()`).
pub fn level_of(host: &mut dyn ServerHost, player: u128) -> i32 {
    if class_of(host, player) == DndClass::None {
        return 0;
    }
    match LEVEL_SOURCE.read().ok().and_then(|s| *s) {
        Some(f) => f(host, player),
        None => 1,
    }
}

/// Whether the player has the feature unlocked by reaching `level` in one of these classes.
pub fn has_feature(
    host: &mut dyn ServerHost,
    player: u128,
    level: i32,
    classes: &[DndClass],
) -> bool {
    let class = class_of(host, player);
    classes.contains(&class) && level_of(host, player) >= level
}

// ---------------------------------------------------------------- the sheet

/// The player's sheet, rebuilt when invalidated or (with dynamic contributors) at most once a second.
pub fn sheet(host: &mut dyn ServerHost, player: PlayerRef) -> Arc<CharacterSheet> {
    let uuid = player.uuid();
    let now = now_ticks();
    let cached = CACHE
        .lock()
        .ok()
        .and_then(|c| c.as_ref().and_then(|m| m.get(&uuid).cloned()));
    if let Some(c) = &cached
        && !(any_dynamic() && now.saturating_sub(c.built_at) >= DYNAMIC_REFRESH_TICKS)
        && now >= c.built_at
    {
        return c.sheet.clone();
    }
    let built = Arc::new(build(host, player));
    if let Ok(mut cache) = CACHE.lock() {
        cache.get_or_insert_with(HashMap::new).insert(
            uuid,
            Cached {
                sheet: built.clone(),
                built_at: now,
            },
        );
    }
    if cached.is_some_and(|c| *c.sheet != *built) {
        // A dynamic source changed it (an aura, Rage): keep the client's copy fresh.
        send(host, player, &built);
    }
    built
}

/// The sheet by UUID, if the player is online.
pub fn sheet_of(host: &mut dyn ServerHost, player: u128) -> Option<Arc<CharacterSheet>> {
    let p = host.player(player)?;
    Some(sheet(host, p))
}

/// The last built sheet without a rebuild. For contributors that read another player's sheet (a
/// Paladin's aura reads the Paladin's CHA), where a rebuild could loop back.
pub fn peek(player: u128) -> Option<Arc<CharacterSheet>> {
    CACHE.lock().ok().and_then(|c| {
        c.as_ref()
            .and_then(|m| m.get(&player).map(|c| c.sheet.clone()))
    })
}

pub fn score(host: &mut dyn ServerHost, player: PlayerRef, a: Ability) -> i32 {
    sheet(host, player).score(a)
}

pub fn modifier(host: &mut dyn ServerHost, player: PlayerRef, a: Ability) -> i32 {
    sheet(host, player).modifier(a)
}

pub fn check_bonus(host: &mut dyn ServerHost, player: PlayerRef, s: Skill) -> i32 {
    sheet(host, player).check(s)
}

pub fn save_bonus(host: &mut dyn ServerHost, player: PlayerRef, a: Ability) -> i32 {
    sheet(host, player).save(a)
}

pub fn passive(host: &mut dyn ServerHost, player: PlayerRef, s: Skill) -> i32 {
    let sheet = sheet(host, player);
    sheet.passive(Some(&*host as &dyn Host), s)
}

/// The player's proficiency bonus (+2/+3/+4 by class level).
pub fn proficiency(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    sheet(host, player).proficiency_bonus
}

/// Rebuilds the player's sheet and sends it to their client. Call when a contributor's input changes.
pub fn invalidate(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Ok(mut cache) = CACHE.lock()
        && let Some(m) = cache.as_mut()
    {
        m.remove(&player.uuid());
    }
    let s = sheet(host, player);
    send(host, player, &s);
}

/// Drops the cached sheet; called on disconnect.
pub fn forget(player: u128) {
    if let Ok(mut cache) = CACHE.lock()
        && let Some(m) = cache.as_mut()
    {
        m.remove(&player);
    }
}

fn build(host: &mut dyn ServerHost, player: PlayerRef) -> CharacterSheet {
    let uuid = player.uuid();
    let class = class_of(host, uuid);
    let level = level_of(host, uuid);
    // Clone the list out first: contributors call the host, which can fire hooks that register or read.
    let contributors: Vec<Contributor> = CONTRIBUTORS
        .read()
        .map(|l| l.iter().map(|r| r.contributor.clone()).collect())
        .unwrap_or_default();
    let mut c = Contribution::new();
    for f in contributors {
        f(host, player, &mut c);
    }
    c.build(class, level)
}

// ---------------------------------------------------------------- sync

pub(crate) fn encode_raw(c: &Compound) -> Result<Compound, AttachmentError> {
    Ok(c.clone())
}

pub(crate) fn decode_raw(c: &Compound) -> Result<Compound, AttachmentError> {
    Ok(c.clone())
}

/// The owner's synced copy, pre-encoded (advantage filters are resolved with the host when sent).
pub static SHEET: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "sheet",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: encode_raw,
        decode: decode_raw,
    }),
    copy_on_death: false,
    sync: true,
};

fn send(host: &mut dyn ServerHost, player: PlayerRef, sheet: &CharacterSheet) {
    let data = sheet.encode(Some(&*host as &dyn Host));
    let _ = SHEET.set(host, Holder::Player(player.uuid()), data);
}

static CLIENT_SHEET: Mutex<Option<Arc<CharacterSheet>>> = Mutex::new(None);

/// The sheet the client last received for its own player (classless before any arrives).
pub fn client_sheet() -> Arc<CharacterSheet> {
    CLIENT_SHEET
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .unwrap_or_else(|| Arc::new(CharacterSheet::classless()))
}

/// Client tick: copy the synced sheet out of the attachment, so draw hooks (which get `&dyn ClientHost`)
/// can read it.
pub(crate) fn client_tick(host: &mut dyn ClientHost) {
    let Some(me) = host.local_player() else {
        return;
    };
    if let Ok(Some(data)) = SHEET.get_existing(host, Holder::Player(me.uuid()))
        && !data.is_empty()
        && let Ok(mut s) = CLIENT_SHEET.lock()
    {
        *s = Some(Arc::new(CharacterSheet::decode(&data)));
    }
}

// ---------------------------------------------------------------- admin overrides

/// `/dndclass score` overrides: ability short key to score. Saved, kept through death.
pub static OVERRIDES: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "ability_overrides",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: encode_raw,
        decode: decode_raw,
    }),
    copy_on_death: true,
    sync: false,
};

pub fn override_of(host: &mut dyn ServerHost, player: u128, a: Ability) -> Option<i32> {
    OVERRIDES
        .get(host, Holder::Player(player))
        .ok()
        .and_then(|c| nbt::int(&c, a.short_key()))
}

/// Sets (or with None, clears) an admin override and resyncs the sheet.
pub fn set_override(host: &mut dyn ServerHost, player: PlayerRef, a: Ability, score: Option<i32>) {
    let holder = Holder::Player(player.uuid());
    let mut c = OVERRIDES.get(host, holder).unwrap_or_default();
    match score {
        Some(s) => nbt::put_int(&mut c, a.short_key(), s),
        None => {
            c.remove(&a.short_key().into());
        }
    }
    let _ = OVERRIDES.set(host, holder, c);
    invalidate(host, player);
}

/// Registers the built-in contributors (class, the ASI slot, admin). Called from `d20::register`.
pub(crate) fn bootstrap() {
    register(CLASS, false, |host, player, c| {
        let class = class_of(host, player.uuid());
        ClassAbilities::contribute(class, c);
    });
    // TODO(merge): systems — replace with the real contributor: `c.add(a, n, "Ability Score Improvement")`
    // for each point spent in the current class (Java `AbilityIncreases.contribute`).
    register(ASI, false, |_, _, _| {});
    register(ADMIN, false, |host, player, c| {
        for a in Ability::ALL {
            if let Some(score) = override_of(host, player.uuid(), a) {
                c.override_score(a, score, "Admin override");
            }
        }
    });
}
