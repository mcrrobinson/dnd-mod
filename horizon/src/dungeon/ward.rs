//! A dungeon room's ward (Java `DungeonWardBlockEntity`): which dungeon and room it belongs to, the room's
//! box and spawn points, all written at worldgen into the block entity's data. Every `CHECK_INTERVAL` ticks
//! it looks for survival or adventure players in the box. The first time it sees each player in the dungeon
//! it shows the dungeon's name and tier.
//!
//! Rooms with no fight count as cleared as soon as someone walks in. Fighting rooms run UNTOUCHED -> ACTIVE
//! -> CLEARED: the first player past the walls (5 blocks in, for the boss room) calls up an encounter scaled
//! to the party, the champion or the boss; the doorways fill with `dndclasses:arcane_seal`; and they open
//! again when every tracked mob is gone.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use mod_api::{
    BlockEntityTickEvent, BlockEntityTickReply, BlockEntityTicksEvent, Compound, EntityRef, Host,
    LevelRef, PlayerRef, ServerHost, SoundSource, Tag,
};

use super::state::{self, BlockBox, DungeonState, Room, RoomRole, RoomState, Theme};
use super::{access, champion, encounters, gates, puzzle};
use crate::core::nbt;
use crate::entities::boss::structures::{self as bosses, BossType};
use crate::quest::util::{self, TextExt, tr};

pub const WARD: &str = "dndclasses:dungeon_ward";
pub const ARCANE_SEAL: &str = "dndclasses:arcane_seal";
pub const CHECK_INTERVAL: i64 = 10;
/// Nobody inside an ACTIVE room for this long (60 s): the fight is abandoned.
pub const ABANDON_TICKS: i64 = 20 * 60;
/// The same for the boss room (30 s): the boss despawns, and comes back fresh next time.
pub const BOSS_ABANDON_TICKS: i64 = 20 * 30;
/// A player has to be this far past the boss room's walls to call up the boss.
pub const BOSS_THRESHOLD: i32 = 5;
pub const BOSS_HEALTH_PER_PLAYER: f64 = 0.35;
pub const BOSS_HEALTH_CAP: f64 = 3.45;
pub const BOSS_TIER_DAMAGE: f64 = 0.2;
pub const BOSS_T4_HEAL: f32 = 0.15;
/// Class XP per player for a cleared room, times the tier.
pub const ROOM_XP_PER_TIER: i32 = 10;
/// Walls are two blocks thick.
const WALL: i32 = 2;
const MISSING_CHECKS: i32 = 4;
const RETRY_TICKS: i64 = 200;
const T4_HEAL_TAG: &str = "dndclasses.dungeon_t4_healed";
const BOSS_DAMAGE_ID: &str = "dndclasses:dungeon_tier_damage";
/// The doorway height of a room (`world::layout::dungeon::piece::DOOR_HEIGHT`).
const DOOR_HEIGHT: i32 = crate::world::layout::dungeon::piece::DOOR_HEIGHT;
/// The Ruin's boss dome's radius (Java `BossRoomPiece.DOME_RADIUS`).
pub const DOME_RADIUS: i32 = 14;

/// x1 for one player, +0.35 per extra player, at most x3.45 (8 players).
pub fn boss_health_mult(party_size: i32) -> f64 {
    BOSS_HEALTH_CAP.min(1.0 + BOSS_HEALTH_PER_PLAYER * f64::from(party_size.max(1) - 1))
}

/// The ward's saved data (the Java's NBT keys).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Ward {
    pub start_key: i64,
    pub room_id: i32,
    pub role: Option<RoomRole>,
    pub bbox: Option<BlockBox>,
    pub spawn_points: Vec<[i32; 3]>,
    /// The whole dungeon as generated, when worldgen handed it over.
    pub summary: Option<Compound>,
    /// The dungeon's theme, tier and floor, for wards with no summary.
    pub theme: Option<Theme>,
    pub tier: i32,
    pub floor_y: Option<i32>,
    pub engaged: bool,
    pub mobs: Vec<u128>,
    pub seals: Vec<[i32; 3]>,
    pub last_seen: i64,
    pub party_size: i32,
    pub puzzle: Option<puzzle::PuzzleState>,
    pub gate: Option<gates::GateState>,
}

pub fn pos_tag(p: [i32; 3]) -> Tag {
    let mut c = Compound::new();
    nbt::put_int(&mut c, "X", p[0]);
    nbt::put_int(&mut c, "Y", p[1]);
    nbt::put_int(&mut c, "Z", p[2]);
    Tag::Compound(c)
}

/// A block position as `NbtHelper` writes it (`{X,Y,Z}`), or as an int array.
pub fn tag_pos(tag: &Tag) -> Option<[i32; 3]> {
    match tag {
        Tag::Compound(c) => Some([nbt::int(c, "X")?, nbt::int(c, "Y")?, nbt::int(c, "Z")?]),
        Tag::IntArray(a) if a.len() == 3 => Some([a[0], a[1], a[2]]),
        _ => None,
    }
}

pub fn positions(c: &Compound, key: &str) -> Vec<[i32; 3]> {
    match c.get(&key.into()) {
        Some(Tag::List(l)) => l.iter().filter_map(tag_pos).collect(),
        _ => Vec::new(),
    }
}

pub fn put_positions(c: &mut Compound, key: &str, list: &[[i32; 3]]) {
    c.insert(
        key.into(),
        Tag::List(list.iter().map(|p| pos_tag(*p)).collect()),
    );
}

pub fn uuid_tag(u: u128) -> Tag {
    Tag::IntArray(vec![
        (u >> 96) as i32,
        (u >> 64) as i32,
        (u >> 32) as i32,
        u as i32,
    ])
}

pub fn tag_uuid(t: &Tag) -> Option<u128> {
    match t {
        Tag::IntArray(a) if a.len() == 4 => Some(
            a.iter()
                .fold(0u128, |acc, v| (acc << 32) | u128::from(*v as u32)),
        ),
        _ => None,
    }
}

impl Ward {
    pub fn role(&self) -> RoomRole {
        self.role.unwrap_or(RoomRole::EncounterSmall)
    }

    pub fn from_nbt(c: &Compound) -> Self {
        let summary = match c.get(&"Dungeon".into()) {
            Some(Tag::Compound(d)) => Some(d.clone()),
            _ => None,
        };
        Self {
            start_key: state::long(c, "StartKey", 0),
            room_id: nbt::int(c, "RoomId").unwrap_or(-1),
            role: nbt::string(c, "Role").map(|r| RoomRole::by_name(&r)),
            bbox: c.get(&"Box".into()).map(|t| BlockBox::from_tag(Some(t))),
            spawn_points: positions(c, "SpawnPoints"),
            summary,
            theme: nbt::string(c, "Theme").map(|t| Theme::by_id(&t)),
            tier: nbt::int_or(c, "Tier", 1),
            floor_y: nbt::int(c, "FloorY"),
            engaged: nbt::int_or(c, "Engaged", 0) != 0,
            mobs: match c.get(&"Mobs".into()) {
                Some(Tag::List(l)) => l.iter().filter_map(tag_uuid).collect(),
                _ => Vec::new(),
            },
            seals: positions(c, "Seals"),
            last_seen: state::long(c, "LastSeen", 0),
            party_size: nbt::int_or(c, "PartySize", 1).max(1),
            puzzle: match c.get(&"Puzzle".into()) {
                Some(Tag::Compound(p)) => Some(puzzle::PuzzleState::from_nbt(p)),
                _ => None,
            },
            gate: match c.get(&"Gate".into()) {
                Some(Tag::Compound(g)) => Some(gates::GateState::from_nbt(g)),
                _ => None,
            },
        }
    }

    /// Writes the run-time fields over `into` (the rest of the data, such as the plan, is kept).
    pub fn write(&self, into: &mut Compound) {
        nbt::put_int(into, "Engaged", i32::from(self.engaged));
        into.insert(
            "Mobs".into(),
            Tag::List(self.mobs.iter().map(|u| uuid_tag(*u)).collect()),
        );
        put_positions(into, "Seals", &self.seals);
        into.insert("LastSeen".into(), Tag::Long(self.last_seen));
        nbt::put_int(into, "PartySize", self.party_size);
        if let Some(p) = &self.puzzle {
            into.insert("Puzzle".into(), Tag::Compound(p.to_nbt()));
        }
        if let Some(g) = &self.gate {
            into.insert("Gate".into(), Tag::Compound(g.to_nbt()));
        }
    }

    /// The ward's dungeon: known, from its summary, or learned from this ward's own room.
    pub fn dungeon(&self, dim: &str) -> Option<DungeonState> {
        if let Some(d) = super::get(dim, self.start_key) {
            if d.room(self.room_id).is_some() || self.bbox.is_none() {
                return Some(d);
            }
        } else if let Some(summary) = &self.summary {
            return Some(super::get_or_create(dim, summary));
        }
        let bbox = self.bbox?;
        let floor_y = self.floor_y.unwrap_or(bbox.min[1] + 1);
        let room = Room {
            id: self.room_id,
            role: self.role(),
            bbox,
            state: RoomState::Untouched,
        };
        Some(super::learn_room(
            dim,
            self.start_key,
            self.theme.unwrap_or(Theme::Crypt),
            self.tier,
            floor_y,
            room,
        ))
    }
}

// ------------------------------------------------------------------ run-time tables

/// Not saved: checks each tracked mob has been missing for, when a failed start may retry, which tracked
/// mobs died, and where each room's ward is.
#[derive(Default)]
struct Runtime {
    missing: HashMap<u128, i32>,
    next_try: HashMap<(String, [i32; 3]), i64>,
    died: HashSet<u128>,
    wards: HashMap<(String, i64, i32), [i32; 3]>,
}

static RUNTIME: LazyLock<Mutex<Runtime>> = LazyLock::new(|| Mutex::new(Runtime::default()));

fn runtime<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    f(&mut RUNTIME.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A tracked mob died (from the death hook): its ward drops it at its next check.
pub fn forget_mob(_start_key: i64, _room_id: i32, uuid: u128) {
    runtime(|r| r.died.insert(uuid));
}

/// Where the ward of a room is, once it has ticked this session.
pub fn ward_pos(dim: &str, start_key: i64, room_id: i32) -> Option<[i32; 3]> {
    runtime(|r| r.wards.get(&(dim.to_owned(), start_key, room_id)).copied())
}

/// Reads a ward's data from the world.
pub fn read(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<Ward> {
    let be = host.block_entity(level, pos)?;
    Some(Ward::from_nbt(&be.data(host)?))
}

/// Writes a ward's run-time fields back into the world.
pub fn store(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], ward: &Ward) -> bool {
    let Some(be) = host.block_entity(level, pos) else {
        return false;
    };
    let mut data = Compound::new();
    ward.write(&mut data);
    be.merge_data(host, data).unwrap_or(false)
}

pub fn clear_runtime() {
    *RUNTIME.lock().unwrap_or_else(|e| e.into_inner()) = Runtime::default();
}

// ------------------------------------------------------------------ registration

struct WardPart;

#[mod_api::horizon_part]
impl mod_api::BlockPart for WardPart {}

#[mod_api::horizon_part]
impl mod_api::BlockEntityPart for WardPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        if event.block == WARD {
            event.ticks = true;
        }
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let mut data = event.entity.nbt.clone();
        if tick(host, event.pos, &mut data) {
            event.entity.nbt = data;
        } else {
            *event.reply = BlockEntityTickReply::Unchanged;
        }
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let kind = r
        .block_entity_type("dungeon_ward")
        .blocks(&["dungeon_ward"])
        .build();
    if let Err(e) = r.block_entity_part(&kind, WardPart) {
        log::warn!("[Dungeon] ward part refused: {e:?}");
    }
}

/// Java `BlockPos.asLong`.
pub fn pos_as_long(p: [i32; 3]) -> i64 {
    ((i64::from(p[0]) & 0x3FF_FFFF) << 38)
        | (i64::from(p[1]) & 0xFFF)
        | ((i64::from(p[2]) & 0x3FF_FFFF) << 12)
}

/// One tick of a ward; true if its data changed (and was written to the event).
fn tick(host: &mut dyn ServerHost, pos: [i32; 3], data: &mut Compound) -> bool {
    let dim = host.dimension().to_owned();
    let Some(level) = host.level(&dim) else {
        return false;
    };
    if !super::is_loaded(&dim) {
        return false;
    }
    let time = level.game_time(host).unwrap_or(0);
    if (time + pos_as_long(pos)).rem_euclid(CHECK_INTERVAL) != 0 {
        return false;
    }
    let mut ward = Ward::from_nbt(data);
    if ward.room_id < 0 || ward.bbox.is_none() {
        return false;
    }
    runtime(|r| {
        r.wards
            .insert((dim.clone(), ward.start_key, ward.room_id), pos)
    });
    let before = ward.clone();
    run(host, level, &dim, pos, &mut ward, time);
    if ward == before {
        return false;
    }
    ward.write(data);
    true
}

fn run(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dim: &str,
    pos: [i32; 3],
    ward: &mut Ward,
    now: i64,
) {
    let Some(dungeon) = ward.dungeon(dim) else {
        return;
    };
    let area = area(ward, &dungeon);
    let inside = access::players_in(host, level, &area);
    if let Some(mut p) = ward.puzzle.take() {
        puzzle::tick(host, level, dim, ward, &mut p, &dungeon, &inside, now);
        ward.puzzle = Some(p);
    }
    if let Some(mut g) = ward.gate.take() {
        gates::tick(host, level, ward.room_id, &mut g, &dungeon);
        ward.gate = Some(g);
    }
    if inside.is_empty() && !ward.engaged {
        return;
    }
    if !inside.is_empty() {
        let first: Vec<_> = super::edit(dim, ward.start_key, |s| {
            s.set_last_occupied(now);
            inside
                .iter()
                .filter(|p| s.add_visitor(p.uuid()))
                .map(|p| p.uuid())
                .collect()
        })
        .unwrap_or_default();
        for p in first {
            super::on_entered(host, &dungeon, p);
        }
    }
    let Some(dungeon) = super::get(dim, ward.start_key) else {
        return;
    };
    let Some(room) = dungeon.room(ward.room_id).cloned() else {
        return;
    };
    if !ward.role().combat() {
        // Rooms with no fight count as cleared once someone walks in (a puzzle room once it's solved).
        if !inside.is_empty()
            && room.state == RoomState::Untouched
            && ward.puzzle.as_ref().is_none_or(|p| p.solved)
        {
            super::edit(dim, ward.start_key, |s| {
                s.set_room_state(room.id, RoomState::Cleared)
            });
            let ids = access::uuids(host, &inside);
            super::on_room_cleared(host, dungeon.is_cleared(), &ids);
        }
        return;
    }
    tick_combat(host, level, dim, pos, ward, &dungeon, &room, &inside, now);
}

/// The room's box, and for the boss room the boxes of the Crypt's reliquary: a player there still counts
/// as in the fight, the phylactery and the Lich are still followed there, and its doorway isn't sealed.
fn area(ward: &Ward, dungeon: &DungeonState) -> Vec<BlockBox> {
    let Some(bbox) = ward.bbox else {
        return Vec::new();
    };
    let mut area = vec![bbox];
    if ward.role() == RoomRole::Boss {
        area.extend(dungeon.rooms_of(RoomRole::Reliquary).map(|r| r.bbox));
    }
    area
}

/// Players in the boss room and its reliquary.
pub fn players_in_boss_area(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dungeon: &DungeonState,
    boss: &Room,
) -> Vec<PlayerRef> {
    let mut boxes = vec![boss.bbox];
    boxes.extend(dungeon.rooms_of(RoomRole::Reliquary).map(|r| r.bbox));
    access::players_in(host, level, &boxes)
}

fn difficulty_peaceful(host: &mut dyn ServerHost, level: LevelRef) -> bool {
    level.difficulty(host) == Some("peaceful")
}

#[allow(clippy::too_many_arguments)]
fn tick_combat(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dim: &str,
    pos: [i32; 3],
    ward: &mut Ward,
    dungeon: &DungeonState,
    room: &Room,
    inside: &[PlayerRef],
    now: i64,
) {
    if room.state != RoomState::Active {
        if ward.engaged {
            log::info!(
                "[Dungeon] room #{} {} is {:?} from outside the fight: opening it",
                ward.room_id,
                ward.role().label(),
                room.state
            );
            disengage(host, level, ward, dungeon);
        }
        let next_try = runtime(|r| r.next_try.get(&(dim.to_owned(), pos)).copied().unwrap_or(0));
        if room.state == RoomState::Untouched
            && !difficulty_peaceful(host, level)
            && now >= next_try
            && let Some(trigger) = triggering(host, ward, inside)
        {
            start(host, level, dim, pos, ward, dungeon, room, trigger, now);
        }
        return;
    }
    ward.engaged = true;
    if !inside.is_empty() {
        ward.last_seen = now;
    }
    if difficulty_peaceful(host, level) {
        abandon(host, level, dim, ward, dungeon, room, "Peaceful");
        return;
    }
    adopt(host, level, ward, dungeon);
    prune(host, level, ward, dungeon);
    seal(host, level, ward);
    if ward.mobs.is_empty() {
        if ward.role() == RoomRole::Boss {
            // The boss went without dying: leave the room ready for a fresh one.
            abandon(host, level, dim, ward, dungeon, room, "boss gone");
        } else {
            clear_room(host, level, dim, ward, dungeon, room, inside);
        }
        return;
    }
    let after = if ward.role() == RoomRole::Boss {
        BOSS_ABANDON_TICKS
    } else {
        ABANDON_TICKS
    };
    if inside.is_empty() && now - ward.last_seen >= after {
        abandon(
            host,
            level,
            dim,
            ward,
            dungeon,
            room,
            &format!("nobody inside for {} s", after / 20),
        );
    }
}

/// A player far enough in to start the fight: past the walls, or 5 blocks in for the boss room.
fn triggering(host: &mut dyn ServerHost, ward: &Ward, inside: &[PlayerRef]) -> Option<PlayerRef> {
    let b = ward.bbox?;
    let inset = if ward.role() == RoomRole::Boss {
        WALL + BOSS_THRESHOLD
    } else {
        WALL
    };
    inside.iter().copied().find(|p| {
        p.entity()
            .position(host)
            .map(access::block_of)
            .is_some_and(|q| {
                q[0] >= b.min[0] + inset
                    && q[0] <= b.max[0] - inset
                    && q[2] >= b.min[2] + inset
                    && q[2] <= b.max[2] - inset
            })
    })
}

/// Starts the room's fight for the party of `trigger`: spawns the encounter (or the champion and its
/// minions, or the boss), seals the doorways and marks the room ACTIVE. Also what `/dungeon trigger` calls.
/// Returns how many mobs it spawned.
#[allow(clippy::too_many_arguments)]
pub fn start(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dim: &str,
    pos: [i32; 3],
    ward: &mut Ward,
    dungeon: &DungeonState,
    room: &Room,
    trigger: PlayerRef,
    now: i64,
) -> usize {
    if difficulty_peaceful(host, level) || !ward.role().combat() {
        return 0;
    }
    if ward.engaged {
        disengage(host, level, ward, dungeon);
    }
    let party = encounters::party_for(host, level, dungeon, trigger);
    ward.party_size = party.size as i32;
    let trigger_pos = trigger
        .entity()
        .position(host)
        .map(access::block_of)
        .unwrap_or_default();
    let mut spawned: Vec<EntityRef> = Vec::new();
    let detail;
    if ward.role() == RoomRole::Boss {
        let boss = spawn_boss(host, level, ward, dungeon, trigger_pos);
        detail = format!(
            "boss {} (x{})",
            boss.map_or("none".to_owned(), |b| b
                .kind(host)
                .map(|k| k.id(host))
                .unwrap_or_default()),
            boss_health_mult(ward.party_size)
        );
        spawned.extend(boss);
    } else {
        if ward.role() == RoomRole::Champion {
            spawned.extend(spawn_champion(host, level, ward, dungeon, room));
        }
        let encounter = encounters::spawn(
            host,
            level,
            dungeon,
            room,
            &ward.spawn_points,
            &party,
            trigger_pos,
        );
        detail = format!(
            "budget {:.2}, spent {:.2} on {} mob(s)",
            encounter.budget,
            encounter.spent,
            encounter.mobs.len()
        );
        spawned.extend(encounter.mobs);
    }
    log::info!(
        "[Dungeon] room #{} {} triggered: party {} (avg level {:.1}), tier {}, {detail}",
        ward.room_id,
        ward.role().label(),
        party.size,
        party.average_level,
        dungeon.tier()
    );
    if spawned.is_empty() {
        runtime(|r| r.next_try.insert((dim.to_owned(), pos), now + RETRY_TICKS));
        return 0;
    }
    for mob in &spawned {
        if let Some(u) = mob.uuid(host)
            && !ward.mobs.contains(&u)
        {
            ward.mobs.push(u);
        }
    }
    ward.engaged = true;
    ward.last_seen = now;
    ward.seals = find_doorways(host, level, ward, dungeon);
    super::edit(dim, ward.start_key, |s| {
        s.set_room_state(room.id, RoomState::Active)
    });
    seal(host, level, ward);
    log::info!(
        "[Dungeon] room #{} sealed {} doorway block(s)",
        ward.room_id,
        ward.seals.len()
    );
    let centre = access::centre(room.bbox.center());
    access::sound(
        host,
        level,
        centre,
        "minecraft:block.beacon.activate",
        SoundSource::Blocks,
        1.5,
        0.6,
    );
    let message = tr("dungeon.dndclasses.sealed", vec![]).color(util::Color::LightPurple);
    for p in access::players_in(host, level, &[room.bbox]) {
        crate::quest::host::action_bar(host, p.uuid(), message.clone());
    }
    spawned.len()
}

/// The Beholder floats in the middle of the Ruin's dome; everyone else stands on the dais. The phylactery
/// waits on the reliquary's altar, or at the spawn point furthest from the way in.
fn spawn_boss(
    host: &mut dyn ServerHost,
    level: LevelRef,
    ward: &Ward,
    dungeon: &DungeonState,
    trigger: [i32; 3],
) -> Option<EntityRef> {
    let b = ward.bbox?;
    let kind = encounters::get(dungeon.theme).map_or(BossType::Lich, |p| p.boss);
    let dome = dome_centre(&b, dungeon.floor_y);
    let c = b.center();
    let stand = if kind == BossType::Beholder {
        dome
    } else {
        standing_spot(host, level, [c[0], dungeon.floor_y + 1, c[2]])
    };
    let reliquary = reliquary_spot(dungeon);
    let phylactery = reliquary
        .or_else(|| {
            ward.spawn_points
                .iter()
                .copied()
                .max_by_key(|p| access::dist_sq(*p, trigger))
        })
        .unwrap_or(stand);
    let mult = boss_health_mult(ward.party_size);
    let yaw = (f64::from(trigger[2] - stand[2])
        .atan2(f64::from(trigger[0] - stand[0]))
        .to_degrees()
        - 90.0) as f32;
    let boss = bosses::spawn_boss(host, level, stand, yaw, kind, mult, Some(phylactery))?;
    for t in encounters::tags(dungeon.start_key, ward.room_id) {
        boss.add_tag(host, &t);
    }
    boss.add_tag(host, champion::BOSS_TAG);
    tier_bonus(host, boss, dungeon.tier());
    match kind {
        // Home is the boss room, and the leash reaches across it and into the reliquary.
        BossType::Lich if reliquary.is_some() => {
            let leash = lair_leash(stand, phylactery);
            crate::entities::lich::set_lair(host, boss, stand, leash);
        }
        // Home is the middle of the dome, and it stays inside it (well clear of the doorways).
        BossType::Beholder => {
            crate::entities::beholder::set_home(host, boss, dome, BEHOLDER_HOME_RADIUS)
        }
        _ => {}
    }
    Some(boss)
}

/// A dungeon Lich's leash round its boss room: the distance to its phylactery plus this, at least
/// [`LAIR_LEASH_MIN`] (Java `DungeonWardBlockEntity.lairLeash`).
pub const LAIR_LEASH_MARGIN: f64 = 8.0;
pub const LAIR_LEASH_MIN: f64 = 28.0;
/// How far from the middle of the Ruin's dome its Beholder may go (the dome's radius, less room for its bulk).
pub const BEHOLDER_HOME_RADIUS: f64 = (DOME_RADIUS - 4) as f64;

pub fn lair_leash(lair: [i32; 3], phylactery: [i32; 3]) -> f64 {
    LAIR_LEASH_MIN.max((access::dist_sq(lair, phylactery) as f64).sqrt() + LAIR_LEASH_MARGIN)
}

/// The middle of the Ruin's dome (Java `BossRoomPiece.domeCentre`).
pub fn dome_centre(b: &BlockBox, floor_y: i32) -> [i32; 3] {
    [
        b.min[0] + (b.max[0] - b.min[0] + 1) / 2,
        floor_y + 5,
        b.min[2] + (b.max[2] - b.min[2] + 1) / 2,
    ]
}

/// The phylactery's place in the dungeon's reliquary (Java `ReliquaryPiece.phylacterySpot`), if it has one.
pub fn reliquary_spot(dungeon: &DungeonState) -> Option<[i32; 3]> {
    let r = dungeon.rooms_of(RoomRole::Reliquary).next()?;
    let b = r.bbox;
    Some([
        b.min[0] + (b.max[0] - b.min[0] + 1) / 2,
        dungeon.floor_y + 2,
        b.min[2] + (b.max[2] - b.min[2] + 1) / 2,
    ])
}

/// The champion (first) and anything that comes with it (the Matriarch's mimics); empty if the theme has
/// none.
fn spawn_champion(
    host: &mut dyn ServerHost,
    level: LevelRef,
    ward: &Ward,
    dungeon: &DungeonState,
    room: &Room,
) -> Vec<EntityRef> {
    let Some(pool) = encounters::get(dungeon.theme) else {
        return Vec::new();
    };
    let Some(c) = pool.champion.clone() else {
        return Vec::new();
    };
    if c.gallery {
        let gallery = spawn_gallery(host, level, ward, dungeon, room, &c);
        if !gallery.is_empty() {
            return gallery;
        }
    }
    let spawn = crate::dm::encounter::Spawn {
        entity: c.entity.clone(),
        min: 1,
        max: 1,
        chance: 1.0,
        nbt: Compound::new(),
        initialize: true,
        tags: Vec::new(),
    };
    let centre = room.bbox.center();
    let tags = encounters::tags(dungeon.start_key, room.id);
    let Some(mob) = encounters::spawn_one(
        host,
        level,
        &spawn,
        [centre[0], dungeon.floor_y + 1, centre[2]],
        &tags,
    ) else {
        return Vec::new();
    };
    if host.mob(mob).is_none() {
        return Vec::new();
    }
    champion::make(host, level, mob, &c, ward.party_size.max(1) as usize);
    vec![mob]
}

/// The Ruin's gallery (Java `spawnGallery`): the Matriarch and `GALLERY_MIMICS - 1` ordinary mimics, all
/// disguised as chests, in the gallery spots generation left empty, with the gallery's loot. Empty if the
/// room has no free spots (not a gallery), so the champion comes the usual way.
fn spawn_gallery(
    host: &mut dyn ServerHost,
    level: LevelRef,
    ward: &Ward,
    dungeon: &DungeonState,
    room: &Room,
    c: &encounters::Champion,
) -> Vec<EntityRef> {
    use crate::world::layout::dungeon::rooms::{GALLERY_MIMICS, gallery_spots};
    let b = room.bbox;
    let (w, d) = (b.max[0] - b.min[0] + 1, b.max[2] - b.min[2] + 1);
    let mut free: Vec<([i32; 3], f32)> = gallery_spots(w, d)
        .into_iter()
        .map(|(x, z, facing)| {
            (
                [b.min[0] + x, dungeon.floor_y + 1, b.min[2] + z],
                facing.yaw(),
            )
        })
        .filter(|(pos, _)| access::is_air(host, level, *pos))
        .collect();
    if free.is_empty() {
        return Vec::new();
    }
    for i in (1..free.len()).rev() {
        free.swap(i, util::random_int(i as i32 + 1) as usize);
    }
    let count = free.len().min(GALLERY_MIMICS);
    let loot = super::loot::chest_table(dungeon.theme, "gallery", dungeon.tier());
    let tags = encounters::tags(dungeon.start_key, room.id);
    let mut spawned = Vec::new();
    for (i, &(pos, yaw)) in free.iter().take(count).enumerate() {
        let Some(mimic) =
            crate::entities::beasts::mimic::place_disguised(host, level, pos, yaw, &loot)
        else {
            continue;
        };
        for tag in &tags {
            mimic.add_tag(host, tag);
        }
        if i == 0 {
            champion::make(host, level, mimic, c, ward.party_size.max(1) as usize);
            mimic.add_tag(host, champion::MATRIARCH_TAG);
        }
        spawned.push(mimic);
    }
    log::info!(
        "[Dungeon] room #{} gallery: the {} and {} mimic(s) hide among the chests at {:?}",
        ward.room_id,
        c.entity,
        spawned.len().saturating_sub(1),
        free.iter().take(count).map(|(p, _)| *p).collect::<Vec<_>>()
    );
    spawned
}

/// T3+: bosses hit 20% harder.
fn tier_bonus(host: &mut dyn ServerHost, boss: EntityRef, tier: i32) {
    if tier >= 3 {
        encounters::add_modifier(
            host,
            boss,
            "minecraft:attack_damage",
            BOSS_DAMAGE_ID,
            BOSS_TIER_DAMAGE,
        );
    }
}

fn free(host: &mut dyn ServerHost, level: LevelRef, p: [i32; 3]) -> bool {
    let aabb = [
        f64::from(p[0]),
        f64::from(p[1]),
        f64::from(p[2]),
        f64::from(p[0]) + 1.0,
        f64::from(p[1]) + 1.0,
        f64::from(p[2]) + 1.0,
    ];
    level
        .collision_boxes(host, aabb)
        .is_some_and(|b| b.is_empty())
}

/// The first spot going up from `from` with two free blocks over a solid one.
fn standing_spot(host: &mut dyn ServerHost, level: LevelRef, from: [i32; 3]) -> [i32; 3] {
    for i in 0..6 {
        let p = [from[0], from[1] + i, from[2]];
        if free(host, level, p) && free(host, level, [p[0], p[1] + 1, p[2]]) {
            return p;
        }
    }
    from
}

/// Takes in tagged mobs that turned up in the room since (a phylactery, a reformed Lich), and looks after the
/// boss (health for the party, the tier bonus, the T4 heal) and the champion.
fn adopt(host: &mut dyn ServerHost, level: LevelRef, ward: &mut Ward, dungeon: &DungeonState) {
    let tag = encounters::room_tag(dungeon.start_key, ward.room_id);
    let mut found: Vec<EntityRef> = Vec::new();
    for part in area(ward, dungeon) {
        for e in access::living_in(host, level, &part, 1.0) {
            if access::has_tag(host, e, &tag) && !found.contains(&e) {
                found.push(e);
            }
        }
    }
    for entity in found {
        if let Some(u) = entity.uuid(host)
            && !ward.mobs.contains(&u)
        {
            ward.mobs.push(u);
        }
        if access::has_tag(host, entity, champion::BOSS_TAG) {
            bosses::scale_health(host, entity, boss_health_mult(ward.party_size));
            tier_bonus(host, entity, dungeon.tier());
            if let Some(living) = host.living(entity)
                && dungeon.tier() >= 4
                && !access::has_tag(host, entity, T4_HEAL_TAG)
            {
                let max = living.max_health(host).unwrap_or(0.0);
                if living.health(host).unwrap_or(max) < max * 0.5 {
                    entity.add_tag(host, T4_HEAL_TAG);
                    living.heal(host, max * BOSS_T4_HEAL);
                    let at = entity.position(host).unwrap_or_default();
                    access::sound(
                        host,
                        level,
                        at,
                        "minecraft:entity.evoker.cast_spell",
                        SoundSource::Hostile,
                        2.0,
                        0.5,
                    );
                }
            }
        }
        if champion::is_champion(host, entity) {
            champion::tick(host, level, entity);
            let tags = encounters::tags(dungeon.start_key, ward.room_id);
            let party = ward.party_size.max(1) as usize;
            for split in champion::split_if_hurt(host, level, entity, &tags, party) {
                if let Some(u) = split.uuid(host)
                    && !ward.mobs.contains(&u)
                {
                    ward.mobs.push(u);
                }
            }
        }
    }
}

/// Drops tracked mobs that are gone: dead, or missing from the room for `MISSING_CHECKS` checks running. A
/// boss that blinked out of its room is fetched back instead.
fn prune(host: &mut dyn ServerHost, level: LevelRef, ward: &mut Ward, dungeon: &DungeonState) {
    let area = area(ward, dungeon);
    let Some(b) = ward.bbox else { return };
    let died: Vec<u128> = runtime(|r| {
        ward.mobs
            .iter()
            .filter(|u| r.died.remove(u))
            .copied()
            .collect()
    });
    ward.mobs.retain(|u| !died.contains(u));
    let mut keep = Vec::new();
    for id in ward.mobs.clone() {
        let entity = access::by_uuid(host, id);
        let alive =
            entity.is_some_and(|e| host.living(e).and_then(|l| l.alive(host)).unwrap_or(false));
        let pos = entity.and_then(|e| e.position(host));
        if alive && pos.is_some_and(|p| area.iter().any(|a| a.contains_f(p, 1.0))) {
            runtime(|r| r.missing.remove(&id));
            keep.push(id);
            continue;
        }
        if let Some(e) = entity.filter(|_| alive)
            && access::has_tag(host, e, champion::BOSS_TAG)
        {
            let c = b.center();
            let home = standing_spot(host, level, [c[0], b.min[1] + 2, c[2]]);
            e.teleport_to(
                host,
                [
                    f64::from(home[0]) + 0.5,
                    f64::from(home[1]),
                    f64::from(home[2]) + 0.5,
                ],
                None,
            );
            log::info!(
                "[Dungeon] room #{} boss left its room: brought back to {home:?}",
                ward.room_id
            );
            runtime(|r| r.missing.remove(&id));
            keep.push(id);
            continue;
        }
        let count = runtime(|r| {
            let c = r.missing.entry(id).or_insert(0);
            *c += 1;
            *c
        });
        if (entity.is_some() && !alive) || count >= MISSING_CHECKS {
            runtime(|r| r.missing.remove(&id));
            if let Some(e) = entity {
                champion::remove_bar(e.id());
            }
        } else {
            keep.push(id);
        }
    }
    ward.mobs = keep;
}

fn clear_room(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dim: &str,
    ward: &mut Ward,
    dungeon: &DungeonState,
    room: &Room,
    inside: &[PlayerRef],
) {
    super::edit(dim, ward.start_key, |s| {
        s.set_room_state(room.id, RoomState::Cleared)
    });
    unseal(host, level, ward);
    ward.engaged = false;
    let centre = access::centre(room.bbox.center());
    access::sound(
        host,
        level,
        centre,
        "minecraft:block.beacon.deactivate",
        SoundSource::Blocks,
        1.5,
        1.0,
    );
    let ids = access::uuids(host, inside);
    let message = tr("dungeon.dndclasses.room_cleared", vec![]).color(util::Color::Green);
    for p in &ids {
        crate::quest::host::action_bar(host, *p, message.clone());
    }
    super::room_xp(host, &ids, dungeon.tier());
    log::info!(
        "[Dungeon] room #{} {} cleared, {} player(s) inside",
        ward.room_id,
        ward.role().label(),
        ids.len()
    );
    let cleared = super::get(dim, ward.start_key).is_some_and(|s| s.is_cleared());
    super::on_room_cleared(host, cleared, &ids);
}

/// Nobody stayed to finish it: the mobs (and the boss) go quietly, with no loot, and the room waits again.
fn abandon(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dim: &str,
    ward: &mut Ward,
    dungeon: &DungeonState,
    room: &Room,
    why: &str,
) {
    log::info!(
        "[Dungeon] room #{} {} abandoned ({why}): {} mob(s) removed, back to UNTOUCHED",
        ward.room_id,
        ward.role().label(),
        ward.mobs.len()
    );
    disengage(host, level, ward, dungeon);
    super::edit(dim, ward.start_key, |s| {
        s.set_room_state(room.id, RoomState::Untouched)
    });
}

/// Opens the seals and quietly removes what's left of the fight.
pub fn disengage(
    host: &mut dyn ServerHost,
    level: LevelRef,
    ward: &mut Ward,
    dungeon: &DungeonState,
) {
    for id in std::mem::take(&mut ward.mobs) {
        if let Some(e) = access::by_uuid(host, id) {
            champion::remove_bar(e.id());
            e.discard(host);
        }
        runtime(|r| r.missing.remove(&id));
    }
    if ward.role() == RoomRole::Boss {
        for part in area(ward, dungeon) {
            for e in access::living_in(host, level, &part, 1.0) {
                let player = e.uuid(host).is_some_and(|u| host.player(u).is_some());
                if !player && crate::entities::boss::minions::gives_nothing(host, e) {
                    e.discard(host);
                }
            }
        }
    }
    unseal(host, level, ward);
    ward.engaged = false;
}

// ------------------------------------------------------------------ seals

/// The room's doorways: the blocks of its inner wall ring, up to the doorway height, that are open right
/// through the outer ring too.
fn find_doorways(
    host: &mut dyn ServerHost,
    level: LevelRef,
    ward: &Ward,
    dungeon: &DungeonState,
) -> Vec<[i32; 3]> {
    let Some(b) = ward.bbox else {
        return Vec::new();
    };
    let annex: Vec<BlockBox> = area(ward, dungeon).into_iter().skip(1).collect();
    let mut doorways = Vec::new();
    for x in b.min[0] + 1..=b.max[0] - 1 {
        for z in b.min[2] + 1..=b.max[2] - 1 {
            let west = x == b.min[0] + 1;
            let east = x == b.max[0] - 1;
            let north = z == b.min[2] + 1;
            let south = z == b.max[2] - 1;
            if !(west || east || north || south) || ((west || east) && (north || south)) {
                continue;
            }
            let ox = if west {
                x - 1
            } else if east {
                x + 1
            } else {
                x
            };
            let oz = if north {
                z - 1
            } else if south {
                z + 1
            } else {
                z
            };
            if leads_to_annex(&annex, x, z, ox - x, oz - z, dungeon.floor_y + 1) {
                continue;
            }
            for y in dungeon.floor_y + 1..=dungeon.floor_y + DOOR_HEIGHT {
                let inner = [x, y, z];
                let open = access::is_air(host, level, inner)
                    || access::is_block(host, level, inner, ARCANE_SEAL);
                if open && access::is_air(host, level, [ox, y, oz]) {
                    doorways.push(inner);
                }
            }
        }
    }
    doorways
}

/// True if walking out of the wall at (x, z) in direction (dx, dz) reaches an annex room within a few blocks.
fn leads_to_annex(annex: &[BlockBox], x: i32, z: i32, dx: i32, dz: i32, y: i32) -> bool {
    (1..=6).any(|k| {
        annex
            .iter()
            .any(|a| a.contains([x + dx * k, y, z + dz * k]))
    })
}

/// Fills every doorway with a seal, except where someone's standing (tried again next check).
fn seal(host: &mut dyn ServerHost, level: LevelRef, ward: &Ward) {
    for &p in &ward.seals {
        if !access::loaded(host, level, p)
            || !access::is_air(host, level, p)
            || access::occupied(host, level, p)
        {
            continue;
        }
        access::set(host, level, p, ARCANE_SEAL);
        access::particles(
            host,
            level,
            "minecraft:enchant",
            access::centre(p),
            [0.3, 0.3, 0.3],
            0.5,
            6,
        );
    }
}

fn unseal(host: &mut dyn ServerHost, level: LevelRef, ward: &mut Ward) {
    for p in std::mem::take(&mut ward.seals) {
        if access::loaded(host, level, p) && access::is_block(host, level, p, ARCANE_SEAL) {
            access::set(host, level, p, "minecraft:air");
            access::particles(
                host,
                level,
                "minecraft:reverse_portal",
                access::centre(p),
                [0.3, 0.3, 0.3],
                0.05,
                4,
            );
        }
    }
}

/// `/dungeon trigger`: starts the fight of the combat room the player stands in.
pub fn trigger_at(
    host: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
) -> Result<usize, String> {
    let dim = super::dim_of(host, level);
    let at = player
        .entity()
        .position(host)
        .map(access::block_of)
        .ok_or("no position")?;
    let (dungeon, room) = super::room_at(&dim, at).ok_or("not in a dungeon room")?;
    if !room.role.combat() {
        return Err(format!("{} has no fight", room.role.label()));
    }
    let pos =
        ward_pos(&dim, dungeon.start_key, room.id).ok_or("the room's ward hasn't been seen yet")?;
    let mut ward = read(host, level, pos).ok_or("no ward")?;
    let now = level.game_time(host).unwrap_or(0);
    let n = start(
        host, level, &dim, pos, &mut ward, &dungeon, &room, player, now,
    );
    store(host, level, pos, &ward);
    Ok(n)
}

pub fn tracked(ward: &Ward) -> usize {
    ward.mobs.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boss_health() {
        assert!((boss_health_mult(1) - 1.0).abs() < 1e-9);
        assert!((boss_health_mult(8) - 3.45).abs() < 1e-9);
        assert!((boss_health_mult(20) - 3.45).abs() < 1e-9);
    }

    #[test]
    fn ward_round_trips() {
        let mut c = Compound::new();
        c.insert("StartKey".into(), Tag::Long(42));
        nbt::put_int(&mut c, "RoomId", 3);
        nbt::put_string(&mut c, "Role", "BOSS");
        c.insert(
            "Box".into(),
            BlockBox::new([0, 0, 0], [20, 10, 20]).to_tag(),
        );
        let mut w = Ward::from_nbt(&c);
        assert_eq!(w.role(), RoomRole::Boss);
        w.mobs.push(0x0123_4567_89ab_cdef_0011_2233_4455_6677);
        w.seals.push([1, 2, 3]);
        w.engaged = true;
        w.write(&mut c);
        assert_eq!(Ward::from_nbt(&c), w);
        assert_eq!(pos_as_long([0, 0, 0]), 0);
        assert_eq!(pos_as_long([0, 1, 0]), 1);
    }
}
