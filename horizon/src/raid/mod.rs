//! Goblin raids (Java `entity/raid`): war parties of goblins attacking hobbit villages, dwarven fortresses,
//! elven enclaves and dragon temples. This module is the manager (Java `GoblinRaids`): it starts raids, ticks
//! them and saves them with the world.
//!
//! At night, every 600 ticks, each player in or near a settlement has a 1 in 20 chance (1 in 10 when Marked by
//! the goblins) of a war party setting out for it, unless that settlement was raided in the last three days or
//! lies in a quiet zone round a cleared Goblin Warren. Turn natural raids off with
//! `/gamerule dndclasses:dnd_goblin_raids false`; start one by hand with `/goblinraid start`.

pub mod command;
pub mod health;
pub mod settlement;
pub mod war;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BoolGameRuleKey, Compound, EntityRef, Holder,
    LevelRef, PlayerRef, Registrar, ServerHost, Tag,
};

use crate::core::nbt;
use crate::dungeon::state::DungeonState;
use crate::quest::util::{Color, TextExt, tr};
use settlement::Settlement;
use war::Raid;

const CHECK_INTERVAL: i64 = 600;
const RAID_CHANCE: i32 = 20;
const TICKS_PER_DAY: i64 = 24000;
/// Three in-game days between raids on the same settlement.
const SETTLEMENT_COOLDOWN: i64 = 3 * TICKS_PER_DAY;
/// How close (blocks outside its bounds) a player must be for their settlement to be raided.
const NEAR_SETTLEMENT: i32 = 32;
/// Clearing a Goblin Warren calls off raids and quiets settlements within this many blocks of it...
pub const WARREN_RADIUS: i32 = 256;
/// ...for this long: the same three days as a raid's own cooldown.
pub const WARREN_QUIET: i64 = SETTLEMENT_COOLDOWN;

/// A place goblins won't raid near until `until` (game time): `radius` blocks round `center` (horizontally).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuietZone {
    pub center: [i32; 3],
    pub radius: i32,
    pub until: i64,
}

impl QuietZone {
    pub fn covers(&self, pos: [i32; 3]) -> bool {
        let dx = f64::from(pos[0] - self.center[0]);
        let dz = f64::from(pos[2] - self.center[2]);
        dx * dx + dz * dz <= f64::from(self.radius) * f64::from(self.radius)
    }
}

#[derive(Default)]
pub struct Manager {
    pub raids: Vec<Raid>,
    /// Settlement key -> game time its last raid started.
    last_raid: BTreeMap<i64, i64>,
    pub quiet: Vec<QuietZone>,
    next_id: i32,
}

impl Manager {
    pub fn encode(&self) -> Compound {
        let mut c = Compound::new();
        nbt::put_int(&mut c, "NextId", self.next_id);
        c.insert(
            "Raids".into(),
            Tag::List(
                self.raids
                    .iter()
                    .map(|r| Tag::Compound(r.encode()))
                    .collect(),
            ),
        );
        let last = self
            .last_raid
            .iter()
            .map(|(k, t)| {
                let mut e = Compound::new();
                e.insert("Settlement".into(), Tag::Long(*k));
                e.insert("Time".into(), Tag::Long(*t));
                Tag::Compound(e)
            })
            .collect();
        c.insert("LastRaids".into(), Tag::List(last));
        let quiet = self
            .quiet
            .iter()
            .map(|z| {
                let mut e = Compound::new();
                e.insert(
                    "Center".into(),
                    Tag::Long(crate::dungeon::ward::pos_as_long(z.center)),
                );
                nbt::put_int(&mut e, "Radius", z.radius);
                e.insert("Until".into(), Tag::Long(z.until));
                Tag::Compound(e)
            })
            .collect();
        c.insert("Quiet".into(), Tag::List(quiet));
        c
    }

    pub fn decode(c: &Compound) -> Self {
        let long = |c: &Compound, k: &str| crate::dungeon::state::long(c, k, 0);
        let compounds = |k: &str| -> Vec<Compound> {
            match c.get(&k.into()) {
                Some(Tag::List(l)) => l
                    .iter()
                    .filter_map(|t| match t {
                        Tag::Compound(c) => Some(c.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            }
        };
        Manager {
            next_id: nbt::int_or(c, "NextId", 1).max(1),
            raids: compounds("Raids").iter().map(Raid::decode).collect(),
            last_raid: compounds("LastRaids")
                .iter()
                .map(|e| (long(e, "Settlement"), long(e, "Time")))
                .collect(),
            quiet: compounds("Quiet")
                .iter()
                .map(|e| QuietZone {
                    center: crate::world::traps::pos_from_long(long(e, "Center")),
                    radius: nbt::int_or(e, "Radius", 0),
                    until: long(e, "Until"),
                })
                .collect(),
        }
    }

    fn is_quiet(&self, now: i64, pos: [i32; 3]) -> bool {
        self.quiet.iter().any(|z| now < z.until && z.covers(pos))
    }

    fn is_raided(&self, key: i64) -> bool {
        self.raids.iter().any(|r| r.settlement_key == key)
    }

    fn can_raid(&self, now: i64, s: &Settlement) -> bool {
        !self.is_raided(s.key)
            && !self.is_quiet(now, s.rally)
            && self
                .last_raid
                .get(&s.key)
                .is_none_or(|t| now - t >= SETTLEMENT_COOLDOWN)
    }

    /// Drops settlements off cooldown and expired quiet zones.
    fn forget_old(&mut self, now: i64) {
        self.last_raid.retain(|_, t| now - *t < SETTLEMENT_COOLDOWN);
        self.quiet.retain(|z| now < z.until);
    }
}

/// Saved with the overworld (Java `PersistentState` `dndclasses_goblin_raids`).
pub static SAVED: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "goblin_raids",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok::<_, AttachmentError>(c.clone()),
    }),
    copy_on_death: false,
    sync: false,
};

static MANAGER: Mutex<Option<Manager>> = Mutex::new(None);
static LOADED: AtomicBool = AtomicBool::new(false);
static DIRTY: AtomicBool = AtomicBool::new(false);
static RULE: OnceLock<BoolGameRuleKey> = OnceLock::new();
/// Raiders of ended raids that loaded this tick.
static LEFTOVERS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub fn with<R>(f: impl FnOnce(&mut Manager) -> R) -> R {
    let mut guard = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| Manager {
        next_id: 1,
        ..Manager::default()
    }))
}

fn mark_dirty() {
    DIRTY.store(true, Ordering::Relaxed);
}

/// Declares the `dndclasses:dnd_goblin_raids` game rule (Java `dndGoblinRaids`).
pub fn register(r: &mut dyn Registrar) {
    match r.game_rule_bool(
        "dnd_goblin_raids",
        crate::systems::lifecycle::RULE_CATEGORY,
        true,
    ) {
        Ok(key) => {
            let _ = RULE.set(key);
        }
        Err(e) => log::error!("dnd_goblin_raids game rule: {e:?}"),
    }
}

fn natural_raids(host: &dyn ServerHost, level: LevelRef) -> bool {
    RULE.get()
        .and_then(|k| level.game_rule_bool(host, *k))
        .unwrap_or(true)
}

fn now(host: &dyn ServerHost, level: LevelRef) -> i64 {
    level.game_time(host).unwrap_or(0)
}

/// Every server tick: sends away leftover raiders that loaded last tick.
pub fn server_tick(host: &mut dyn ServerHost) {
    let leftovers = std::mem::take(&mut *LEFTOVERS.lock().unwrap_or_else(|e| e.into_inner()));
    for id in leftovers {
        if let Some(e) = host
            .entity(id)
            .filter(|e| crate::entities::common::is_alive(host, *e))
        {
            let at = e.block_position(host).unwrap_or_default();
            log::info!(
                "[GoblinRaid] sent away a raider left over from an ended raid at {}, {}, {}",
                at[0],
                at[1],
                at[2]
            );
            war::send_away(host, e);
        }
    }
}

/// `level_tick_post`: loads the raids (overworld, once), starts natural raids and ticks this dimension's raids.
pub fn level_tick(host: &mut dyn ServerHost, level: LevelRef) {
    let dim = crate::dungeon::dim_of(host, level);
    let overworld = dim == "minecraft:overworld";
    if overworld && !LOADED.swap(true, Ordering::Relaxed) {
        let saved = SAVED.get(host, Holder::Level).unwrap_or_default();
        *MANAGER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Manager::decode(&saved));
    }
    if !LOADED.load(Ordering::Relaxed) {
        return;
    }
    let time = now(host, level);
    if overworld && time % CHECK_INTERVAL == 0 {
        with(|m| m.forget_old(time));
        mark_dirty();
        maybe_start_raids(host, level, time);
    }
    // Ticked outside the lock: raids call into factions, quests and music.
    let mut mine = with(|m| {
        let (mine, rest) = std::mem::take(&mut m.raids)
            .into_iter()
            .partition::<Vec<_>, _>(|r| r.dim == dim);
        m.raids = rest;
        mine
    });
    if !mine.is_empty() {
        for raid in &mut mine {
            raid.tick(host, level);
        }
        mine.retain(|r| !r.is_over());
        mark_dirty();
    }
    with(|m| m.raids.extend(mine));
    if overworld && DIRTY.swap(false, Ordering::Relaxed) {
        let saved = with(|m| m.encode());
        let _ = SAVED.set(host, Holder::Level, saved);
    }
}

fn maybe_start_raids(host: &mut dyn ServerHost, level: LevelRef, time: i64) {
    let night = level
        .day_time(host)
        .is_some_and(|t| (13000..23000).contains(&t.rem_euclid(24000)));
    if level.difficulty(host) == Some("peaceful") || !natural_raids(host, level) || !night {
        return;
    }
    let goblins = crate::faction::get(crate::faction::ids::GOBLINS);
    for player in level.online_players(host).unwrap_or_default() {
        let uuid = player.uuid();
        if player.is_spectator(host).unwrap_or(false)
            || player.is_creative(host).unwrap_or(false)
            || crate::dm::is_dm(host, uuid)
        {
            continue;
        }
        // Players Marked by the goblins draw raids twice as often.
        let marked = goblins
            .as_ref()
            .is_some_and(|f| crate::faction::effects::is_marked(host, uuid, f));
        if crate::entities::common::rand_int(crate::faction::effects::raid_chance(
            marked,
            RAID_CHANCE,
        )) != 0
        {
            continue;
        }
        let Some(pos) = player.entity().block_position(host) else {
            continue;
        };
        if let Some(s) = settlement::find(host, level, pos, NEAR_SETTLEMENT)
            && with(|m| m.can_raid(time, &s))
        {
            start(host, level, &s);
        }
    }
}

/// Sends a war party against `settlement`; None if one is already attacking it.
pub fn start(
    host: &mut dyn ServerHost,
    level: LevelRef,
    settlement: &Settlement,
) -> Option<(i32, i32)> {
    let dim = crate::dungeon::dim_of(host, level);
    let difficulty = level.difficulty(host).unwrap_or("normal").to_owned();
    let time = now(host, level);
    let started = with(|m| {
        if m.is_raided(settlement.key) {
            return None;
        }
        let raid = Raid::new(m.next_id, &dim, settlement, &difficulty);
        m.next_id += 1;
        let out = (raid.id, raid.total_waves);
        m.raids.push(raid);
        m.last_raid.insert(settlement.key, time);
        Some(out)
    })?;
    mark_dirty();
    let r = settlement.rally;
    log::info!(
        "[GoblinRaid] raid {} on {} at {}, {}, {}",
        started.0,
        settlement.kind.id(),
        r[0],
        r[1],
        r[2]
    );
    Some(started)
}

/// Calls off the raid nearest `pos` in this dimension, sending its goblins away.
pub fn stop_nearest(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<i32> {
    let dim = crate::dungeon::dim_of(host, level);
    let mut raid = with(|m| {
        let i = m
            .raids
            .iter()
            .enumerate()
            .filter(|(_, r)| r.dim == dim)
            .min_by_key(|(_, r)| crate::dungeon::access::dist_sq(r.rally, pos))
            .map(|(i, _)| i)?;
        Some(m.raids.remove(i))
    })?;
    raid.withdraw(host, level, "raid.dndclasses.goblin.withdrew");
    mark_dirty();
    Some(raid.id)
}

/// Calls off every raid whose rally point is within `radius` blocks of `center` (putting its settlement back on
/// cooldown) and keeps natural raids away from there for `ticks`. Returns how many raids were called off.
pub fn quiet(
    host: &mut dyn ServerHost,
    level: LevelRef,
    center: [i32; 3],
    radius: i32,
    ticks: i64,
) -> usize {
    let dim = crate::dungeon::dim_of(host, level);
    let time = now(host, level);
    let zone = QuietZone {
        center,
        radius,
        until: time + ticks,
    };
    let called = with(|m| {
        let (called, rest) = std::mem::take(&mut m.raids)
            .into_iter()
            .partition::<Vec<_>, _>(|r| r.dim == dim && !r.is_over() && zone.covers(r.rally));
        m.raids = rest;
        for r in &called {
            m.last_raid.insert(r.settlement_key, time);
        }
        m.quiet.push(zone);
        called
    });
    let count = called.len();
    for mut raid in called {
        raid.withdraw(host, level, "raid.dndclasses.goblin.routed");
    }
    mark_dirty();
    count
}

/// Java `GoblinRaids.onDungeonCleared`: a cleared Goblin Warren breaks the goblins' nerve round it.
pub fn on_dungeon_cleared(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dungeon: &DungeonState,
    participants: &[PlayerRef],
) {
    if dungeon.theme != crate::dungeon::state::Theme::GoblinWarren {
        return;
    }
    let center = dungeon.bounds.center();
    let called = quiet(host, level, center, WARREN_RADIUS, WARREN_QUIET);
    let until = now(host, level) + WARREN_QUIET;
    log::info!(
        "[GoblinRaid] goblin warren {} cleared at {}, {}, {}: called off {called} raid(s) within {WARREN_RADIUS} blocks; no raids there until day {}",
        dungeon.start_key,
        center[0],
        center[1],
        center[2],
        until / TICKS_PER_DAY
    );
    for p in participants {
        crate::quest::host::tell(
            host,
            p.uuid(),
            tr("raid.dndclasses.goblin.warren_cleared", vec![]).color(Color::Gold),
        );
    }
}

/// Raiders are persistent, so one that was unloaded when its raid ended would otherwise stay by the settlement
/// for good: send it away as soon as it loads (next server tick).
pub fn entity_joined(host: &mut dyn ServerHost, entity: u32) {
    let Some(entity) = host.entity(entity) else {
        return;
    };
    if !entity
        .tags(host)
        .unwrap_or_default()
        .iter()
        .any(|t| t == war::RAIDER_TAG)
    {
        return;
    }
    let Some(uuid) = entity.known_uuid(host) else {
        return;
    };
    if with(|m| {
        m.raids
            .iter()
            .any(|r| !r.is_over() && r.raiders.contains_key(&uuid))
    }) {
        return;
    }
    LEFTOVERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(entity.id());
}

/// A living thing died: settlement folk killed near a raid cost it health.
pub fn mob_died(host: &mut dyn ServerHost, entity: EntityRef) {
    let Some(dim) = entity.level(host).map(|l| crate::dungeon::dim_of(host, l)) else {
        return;
    };
    let mut mine = with(|m| {
        let (mine, rest) = std::mem::take(&mut m.raids)
            .into_iter()
            .partition::<Vec<_>, _>(|r| r.dim == dim);
        m.raids = rest;
        mine
    });
    for raid in &mut mine {
        raid.on_death(host, entity);
    }
    with(|m| m.raids.extend(mine));
}

/// A player broke a block (`BreakBlockEvent` has no dimension; positions are matched in every raid's sample).
pub fn break_block(pos: [i32; 3]) {
    with(|m| {
        for raid in &mut m.raids {
            raid.on_player_break(pos);
        }
    });
}

/// The raids' boss bars are saved with the world (vanilla custom bars) and picked up again on load.
pub fn server_stopped() {
    *MANAGER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    LOADED.store(false, Ordering::Relaxed);
    DIRTY.store(false, Ordering::Relaxed);
    LEFTOVERS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_zones_cover_a_circle() {
        let z = QuietZone {
            center: [0, 64, 0],
            radius: 10,
            until: 100,
        };
        assert!(z.covers([6, 0, 8]));
        assert!(!z.covers([8, 64, 8]));
    }

    #[test]
    fn cooldowns_and_quiet_zones_gate_raids() {
        let s = settlement::wilds([100, 64, 100]);
        let mut m = Manager {
            next_id: 1,
            ..Manager::default()
        };
        assert!(m.can_raid(0, &s));
        m.last_raid.insert(s.key, 0);
        assert!(!m.can_raid(SETTLEMENT_COOLDOWN - 1, &s));
        assert!(m.can_raid(SETTLEMENT_COOLDOWN, &s));
        m.quiet.push(QuietZone {
            center: [0, 64, 0],
            radius: 256,
            until: SETTLEMENT_COOLDOWN + 10,
        });
        assert!(!m.can_raid(SETTLEMENT_COOLDOWN, &s));
        m.forget_old(SETTLEMENT_COOLDOWN + 10);
        assert!(m.last_raid.is_empty() && m.quiet.is_empty());
    }

    #[test]
    fn the_manager_round_trips() {
        let mut m = Manager {
            next_id: 4,
            ..Manager::default()
        };
        m.last_raid.insert(77, 1200);
        m.quiet.push(QuietZone {
            center: [10, 70, -20],
            radius: 256,
            until: 5000,
        });
        m.raids.push(Raid::new(
            3,
            "minecraft:overworld",
            &settlement::wilds([1, 64, 1]),
            "hard",
        ));
        let back = Manager::decode(&m.encode());
        assert_eq!(back.next_id, 4);
        assert_eq!(back.last_raid, m.last_raid);
        assert_eq!(back.quiet, m.quiet);
        assert_eq!(back.raids.len(), 1);
        assert_eq!(back.raids[0].total_waves, 4);
    }
}
