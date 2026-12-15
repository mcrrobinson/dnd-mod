//! Procedural dungeons at run time (Java `dungeon/`): the per-dimension registry of dungeons and their
//! rooms, the room wards that run each room's fight, encounters scaled to the party, loot tiers and the
//! Hoard Coffer, repopulation, the rune puzzle, class-check gates and traps. Generation is the world
//! package's (`world::layout::dungeon`); what it hands over is the block entity data of each ward, coffer
//! and trap trigger, under the Java's NBT keys.

pub mod access;
pub mod champion;
pub mod command;
pub mod encounters;
pub mod gates;
pub mod loot;
pub mod puzzle;
pub mod state;
pub mod ward;

use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex};

use mod_api::{AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, LevelRef, PlayerRef, ServerHost, Tag};

use crate::quest::util::{self, PlayerId, TextExt, tr};
pub use state::{BlockBox, CofferClaim, DungeonState, Room, RoomRole, RoomState, Theme};

/// A cleared dungeon repopulates after 7 in-game days...
pub const REPOPULATE_TICKS: i64 = 7 * 24_000;
/// ...once nobody has been inside for 30 s.
pub const REPOPULATE_EMPTY_TICKS: i64 = 600;
const REPOPULATE_CHECK_INTERVAL: i64 = 100;
/// The advancement for clearing a dungeon.
pub const DELVER: &str = "dndclasses:delver";
/// The `#dndclasses:dungeons` structure tag.
pub const DUNGEONS_TAG: &str = "#dndclasses:dungeons";

/// One dimension's dungeons, by start key.
#[derive(Default)]
pub struct Dungeons {
    loaded: bool,
    map: BTreeMap<i64, DungeonState>,
}

static REGISTRY: LazyLock<Mutex<HashMap<String, Dungeons>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn with_dim<R>(dim: &str, f: impl FnOnce(&mut Dungeons) -> R) -> R {
    let mut all = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    f(all.entry(dim.to_owned()).or_default())
}

pub fn dim_of(host: &dyn ServerHost, level: LevelRef) -> String {
    level.dimension().id(host).unwrap_or_default()
}

/// Whether the dimension's registry has been read from its save (wards wait for it).
pub fn is_loaded(dim: &str) -> bool {
    with_dim(dim, |d| d.loaded)
}

pub fn get(dim: &str, start_key: i64) -> Option<DungeonState> {
    with_dim(dim, |d| d.map.get(&start_key).cloned())
}

/// The reset count and current tier of the dungeon with this start key, in whichever dimension knows it
/// (`world::traps`: a dungeon trap re-arms when its dungeon resets and uses the dungeon's current tier).
pub fn resets_and_tier(start_key: i64) -> Option<(i32, i32)> {
    if start_key == 0 {
        return None;
    }
    let all = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    all.values().find_map(|d| d.map.get(&start_key)).map(|s| (s.resets(), s.tier()))
}

pub fn all(dim: &str) -> Vec<DungeonState> {
    with_dim(dim, |d| d.map.values().cloned().collect())
}

/// Changes a dungeon in place; None if it isn't known.
pub fn edit<R>(dim: &str, start_key: i64, f: impl FnOnce(&mut DungeonState) -> R) -> Option<R> {
    with_dim(dim, |d| d.map.get_mut(&start_key).map(f))
}

/// Adds a dungeon from a full summary (a ward's `Dungeon` compound), keeping one already known.
pub fn get_or_create(dim: &str, summary: &Compound) -> DungeonState {
    let state = DungeonState::from_nbt(summary);
    with_dim(dim, |d| {
        d.map
            .entry(state.start_key)
            .or_insert_with(|| {
                let mut s = state;
                s.dirty = true;
                s
            })
            .clone()
    })
}

/// Learns a room from its ward when the ward carries no summary: the dungeon is built up room by room
/// from its wards (theme, tier and floor from the ward, bounds from the rooms seen so far, the entrance
/// from the stair room's top).
pub fn learn_room(dim: &str, start_key: i64, theme: Theme, tier: i32, floor_y: i32, room: Room) -> DungeonState {
    with_dim(dim, |d| {
        let state = d.map.entry(start_key).or_insert_with(|| {
            DungeonState::new(start_key, theme, tier, room.bbox, room.bbox.center(), floor_y, Vec::new())
        });
        if state.room(room.id).is_none() {
            let b = &mut state.bounds;
            for i in 0..3 {
                b.min[i] = b.min[i].min(room.bbox.min[i]);
                b.max[i] = b.max[i].max(room.bbox.max[i]);
            }
            if room.role == RoomRole::Entrance {
                // The stair's box reaches 7 blocks over the surface it opens onto.
                let c = room.bbox.center();
                state.entrance = [c[0], room.bbox.max[1] - 7, c[2]];
            }
            let mut room = room;
            if state.is_cleared() {
                room.state = RoomState::Cleared;
            }
            state.rooms.push(room);
            state.rooms.sort_by_key(|r| r.id);
            state.dirty = true;
        }
        state.clone()
    })
}

pub fn containing(dim: &str, pos: [i32; 3]) -> Option<DungeonState> {
    with_dim(dim, |d| d.map.values().find(|s| s.contains(pos)).cloned())
}

pub fn room_at(dim: &str, pos: [i32; 3]) -> Option<(DungeonState, Room)> {
    let dungeon = containing(dim, pos)?;
    let room = dungeon.room_at(pos)?.clone();
    Some((dungeon, room))
}

pub fn is_inside_uncleared(dim: &str, pos: [i32; 3]) -> bool {
    containing(dim, pos).is_some_and(|s| !s.is_cleared())
}

/// The closest known dungeon by entrance (horizontally), of a theme if given.
pub fn nearest(dim: &str, pos: [i32; 3], theme: Option<Theme>, uncleared_only: bool, max_distance: f64) -> Option<DungeonState> {
    with_dim(dim, |d| {
        let mut best = None;
        let mut best_dist = max_distance * max_distance;
        for s in d.map.values() {
            if theme.is_some_and(|t| t != s.theme) || (uncleared_only && s.is_cleared()) {
                continue;
            }
            let dx = f64::from(s.entrance[0] - pos[0]);
            let dz = f64::from(s.entrance[2] - pos[2]);
            let dist = dx * dx + dz * dz;
            if dist <= best_dist {
                best_dist = dist;
                best = Some(s.clone());
            }
        }
        best
    })
}

/// The dungeon at or nearest to `pos` (within 256 blocks), for `/dungeon` commands.
pub fn find(dim: &str, pos: [i32; 3]) -> Option<DungeonState> {
    containing(dim, pos).or_else(|| nearest(dim, pos, None, false, 256.0))
}

/// Survival and adventure players inside the dungeon's bounds.
pub fn players_inside(host: &mut dyn ServerHost, level: LevelRef, state: &DungeonState) -> Vec<PlayerRef> {
    access::players_in(host, level, &[state.bounds])
}

// ------------------------------------------------------------------ persistence

fn encode_c(c: &Compound) -> Result<Compound, AttachmentError> {
    Ok(c.clone())
}

fn decode_c(c: &Compound) -> Result<Compound, AttachmentError> {
    Ok(c.clone())
}

// TODO(horizon-api): no world SavedData; each level keeps its dungeons in a Level attachment.
pub static SAVED: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "dungeons",
    default: Compound::new,
    codec: Some(AttachmentCodec { encode: encode_c, decode: decode_c }),
    copy_on_death: false,
    sync: false,
};

/// Each level's tick: read its dungeons once, save them when changed, and repopulate the due ones.
pub fn level_tick(host: &mut dyn ServerHost, level: LevelRef) {
    let dim = dim_of(host, level);
    if !is_loaded(&dim) {
        let saved = SAVED.get(host, Holder::Level).unwrap_or_default();
        let list = match saved.get(&"Dungeons".into()) {
            Some(Tag::List(l)) => l.clone(),
            _ => Vec::new(),
        };
        with_dim(&dim, |d| {
            for t in list {
                if let Tag::Compound(c) = t {
                    let s = DungeonState::from_nbt(&c);
                    d.map.insert(s.start_key, s);
                }
            }
            d.loaded = true;
        });
        return;
    }
    let time = level.game_time(host).unwrap_or(0);
    if time % REPOPULATE_CHECK_INTERVAL == 0 {
        repopulate_due(host, level, &dim, time);
    }
    let snapshot = with_dim(&dim, |d| {
        if !d.map.values().any(|s| s.dirty) {
            return None;
        }
        let list = d
            .map
            .values_mut()
            .map(|s| {
                s.dirty = false;
                Tag::Compound(s.to_nbt())
            })
            .collect();
        let mut c = Compound::new();
        c.insert("Dungeons".into(), Tag::List(list));
        Some(c)
    });
    if let Some(c) = snapshot {
        let _ = SAVED.set(host, Holder::Level, c);
    }
}

pub fn server_stopped() {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner()).clear();
    encounters::forget();
}

// ------------------------------------------------------------------ clearing and repopulating

pub fn repopulates_in(host: &mut dyn ServerHost, level: LevelRef, state: &DungeonState) -> i64 {
    let time = level.game_time(host).unwrap_or(0);
    let day = level.day_time(host).unwrap_or(time);
    state.repopulates_in(time, day)
}

fn repopulate_due(host: &mut dyn ServerHost, level: LevelRef, dim: &str, time: i64) {
    let day = level.day_time(host).unwrap_or(time);
    for state in all(dim) {
        if state.is_cleared()
            && state.repopulates_in(time, day) == 0
            && time - state.last_occupied() >= REPOPULATE_EMPTY_TICKS
            && players_inside(host, level, &state).is_empty()
        {
            repopulate(host, level, state.start_key);
        }
    }
}

/// Back to fresh: rooms untouched, the boss back, gates rebuilt and traps re-armed by their own ticks.
pub fn repopulate(host: &mut dyn ServerHost, level: LevelRef, start_key: i64) {
    let dim = dim_of(host, level);
    let Some(clears) = edit(&dim, start_key, |s| {
        s.reset();
        s.clears()
    }) else {
        return;
    };
    log::info!("[Dungeon] {start_key} repopulated (cleared {clears} time(s) so far)");
}

/// Marks the dungeon cleared (the boss is dead, or `/dungeon clear`): every room opens, everyone inside
/// gets the cleared title and the Delver advancement, and the listeners hear of it.
pub fn clear(host: &mut dyn ServerHost, level: LevelRef, start_key: i64) {
    let dim = dim_of(host, level);
    let time = level.game_time(host).unwrap_or(0);
    let day = level.day_time(host).unwrap_or(time);
    let Some(state) = edit(&dim, start_key, |s| {
        s.mark_cleared(time, day);
        s.clone()
    }) else {
        return;
    };
    let participants = players_inside(host, level, &state);
    on_cleared(host, level, &state, &participants);
}

/// Java `DungeonEvents.CLEARED` and its listeners.
fn on_cleared(host: &mut dyn ServerHost, level: LevelRef, state: &DungeonState, participants: &[PlayerRef]) {
    log::info!("[Dungeon] {} cleared ({} time(s)), {} participant(s)", state.start_key, state.clears(), participants.len());
    let ids = access::uuids(host, participants);
    let title = tr("dungeon.dndclasses.cleared", vec![]).color(util::Color::Gold);
    for (player, uuid) in participants.iter().zip(&ids) {
        access::title(host, *uuid, &title, &state.name(), (10, 70, 20));
        crate::entities::boss::grant_advancement(host, *player, DELVER);
    }
    crate::music::dungeon_sting(host, &ids, crate::music::STING_DUNGEON_CLEARED);
    let dim = dim_of(host, level);
    crate::tavern::dungeon::on_cleared(host, &dim, state.start_key, &ids);
    let b = &state.bounds;
    let centre = [(b.min[0] + b.max[0]) / 2, (b.min[1] + b.max[1]) / 2, (b.min[2] + b.max[2]) / 2];
    let ruin = state.theme == Theme::DwarvenRuin;
    crate::entities::settlement::grudges::on_dungeon_cleared(host, level, ruin, centre, participants);
    crate::raid::on_dungeon_cleared(host, level, state, participants);
}

/// Java `DungeonEvents.ROOM_CLEARED`: the room-cleared sting, unless it's the boss room opening after the kill.
pub fn on_room_cleared(host: &mut dyn ServerHost, dungeon_cleared: bool, players: &[PlayerId]) {
    if !dungeon_cleared {
        crate::music::dungeon_sting(host, players, crate::music::STING_ROOM_CLEARED);
    }
}

/// Java `DungeonEvents.ENTERED`: the first time a player is seen inside, the dungeon's name and tier.
pub fn on_entered(host: &mut dyn ServerHost, state: &DungeonState, player: PlayerId) {
    access::title(host, player, &state.name(), &state.tier_text(), (10, 60, 20));
}

/// Java `DungeonWardBlockEntity.XP_CHANNEL`.
pub const XP_CHANNEL: &str = "dungeon";

/// Class XP for a cleared room, shared from each player there with their party nearby
/// (Java `PartyEvents.shareXp(player, xp, "dungeon", Progression::addXp)`).
pub fn room_xp(host: &mut dyn ServerHost, players: &[PlayerId], tier: i32) {
    let xp = ward::ROOM_XP_PER_TIER * tier;
    for p in players {
        crate::quest::contracts::share_class_xp(host, *p, xp, XP_CHANNEL);
    }
}

/// A mob died: if it was a dungeon mob, its room's ward stops tracking it, a Veteran drops its extra loot,
/// and a boss's true death clears the dungeon.
pub fn on_mob_died(host: &mut dyn ServerHost, entity: u32, killer: u32) {
    let Some(mob) = host.entity(entity) else { return };
    let tags = mob.tags(host).unwrap_or_default();
    if !tags.iter().any(|t| t == encounters::TAG) {
        return;
    }
    champion::remove_bar(mob.id());
    let Some(level) = mob.level(host) else { return };
    let dim = dim_of(host, level);
    if tags.iter().any(|t| t == encounters::ELITE_TAG) {
        loot::drop_elite_loot(host, level, &dim, mob, &tags, killer);
    }
    let Some((start_key, room_id)) = encounters::room_of(&tags) else { return };
    if let Some(uuid) = mob.known_uuid(host) {
        ward::forget_mob(start_key, room_id, uuid);
    }
    let Some(dungeon) = get(&dim, start_key) else { return };
    let Some(room) = dungeon.room(room_id).cloned() else { return };
    if tags.iter().any(|t| t == champion::BOSS_TAG) && is_true_death(host, mob) && !dungeon.is_cleared() {
        let players = ward::players_in_boss_area(host, level, &dungeon, &room);
        log::info!(
            "[Dungeon] boss of {} defeated with {} player(s) in the boss room",
            dungeon.start_key,
            players.len()
        );
        clear(host, level, start_key);
    }
}

/// A Lich whose soul fled to its phylactery isn't dead yet; its phylactery reforming it is.
fn is_true_death(host: &mut dyn ServerHost, mob: mod_api::EntityRef) -> bool {
    !crate::quest::contracts::lich_soul_fled(host, mob)
}

/// The `dndclasses:dungeon_tier` loot condition: the roll's origin is in a recorded dungeon whose tier is
/// between `min` and `max` (outside any dungeon the tier counts as I).
pub fn loot_condition(kind: &str, data: &mod_api::serde_json::Value, ctx: &mod_api::LootContext, holds: &mut bool) {
    if kind != "dndclasses:dungeon_tier" {
        return;
    }
    let min = data.get("min").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
    let max = data.get("max").and_then(|v| v.as_i64()).unwrap_or(4) as i32;
    let tier = ctx
        .place
        .as_ref()
        .and_then(|p| Some((p.origin?, p.level.as_ref()?.dimension.clone())))
        .and_then(|(origin, dim)| containing(&dim, access::block_of(origin)))
        .map_or(1, |s| s.tier());
    *holds = tier >= min && tier <= max;
}

/// Block entity types and block Parts.
pub fn register(r: &mut dyn mod_api::Registrar) {
    access::register_particles(r);
    ward::register(r);
    loot::register(r);
    puzzle::register(r);
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    champion::server_tick(host, tick);
}
