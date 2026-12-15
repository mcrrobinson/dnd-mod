//! Locked loot chests (Java `Lockpicking`, `LootRuin`, `LockDcHolder`).
//!
//! Dungeon and lair loot chests start locked: any chest still holding an unrolled `chests/...` loot table (except
//! village, hobbit and bonus chests). Only a Rogue can open one, with a Thieves' Tools check against DC 10, or 15
//! for the richest hoards (dungeon chests use their tier's DC). Anyone can break the chest open instead, which
//! ruins some of the loot. A picked chest swings open once the roll has shown on the HUD; opening it rolls the
//! loot, so it is unlocked for good.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, RwLock};

use mod_api::{Compound, LevelRef, PlayerRef, ServerHost, SoundSource};

use crate::core::DndClass;

use super::dice::{self, LOCKPICKING, Outcome, Roll};
use super::label::Label;
use super::scores::Skill;
use super::{Creature, checks, hud, log, sheet};

pub const DC: i32 = 10;
pub const HARD_DC: i32 = 15;
/// For vault chests (offered to dungeons; no table uses it yet).
pub const VAULT_DC: i32 = 20;
/// Chance that each stack in a locked chest is ruined when it's broken open.
pub const RUIN_CHANCE: f32 = 0.4;
pub const FAIL_COOLDOWN_TICKS: i64 = 30;
pub const FUMBLE_COOLDOWN_TICKS: i64 = 100;
/// Long enough for the HUD's die to land and the result to be read.
pub const OPEN_DELAY_TICKS: i64 = 26;
/// The NBT key of a chest's lock DC override (`/dm loot plant ... dc <n>`).
pub const NBT_KEY: &str = "DndLockDc";

/// The best-guarded hoards.
pub const HARD_TABLES: [&str; 19] = [
    "dndclasses:chests/dragon_lair",
    "dndclasses:chests/frost_lair",
    "dndclasses:chests/ancient_red_hoard",
    "dndclasses:chests/ancient_red_hoard_coffer",
    "dndclasses:chests/dwarven_fortress_treasury",
    "dndclasses:chests/elven_enclave_heart",
    "dndclasses:chests/dragon_temple_reliquary",
    "dndclasses:chests/orc_stronghold_hoard",
    "dndclasses:chests/brimstone_sanctum_altar",
    "dndclasses:chests/cogsdeep_vault",
    "dndclasses:chests/drow_shrine",
    "dndclasses:chests/duergar_strongbox",
    "minecraft:chests/end_city_treasure",
    "minecraft:chests/bastion_treasure",
    "minecraft:chests/ancient_city",
    "minecraft:chests/woodland_mansion",
    "minecraft:chests/stronghold_corridor",
    "minecraft:chests/stronghold_crossing",
    "minecraft:chests/stronghold_library",
];

const OPEN_TABLES: [&str; 7] = [
    "chests/elven_enclave_talan",
    "chests/dragon_temple_cell",
    "chests/orc_stronghold_yurt",
    "chests/brimstone_sanctum_refuge",
    "chests/cogsdeep_workshop",
    "chests/cogsdeep_commons",
    "chests/spawn_bonus_chest",
];

/// A dungeon chest's lock DC by its table (the world package's `DungeonLoot.lockDc`), or None.
pub type DungeonDc = fn(&str) -> Option<i32>;
static DUNGEON_DC: RwLock<Option<DungeonDc>> = RwLock::new(None);

pub fn set_dungeon_dc(f: DungeonDc) {
    if let Ok(mut d) = DUNGEON_DC.write() {
        *d = Some(f);
    }
}

/// Something to tell when a picked chest opens (settlement grudges in the entities package).
pub type OpenedHook = fn(&mut dyn ServerHost, PlayerRef, [i32; 3]);
static OPENED: RwLock<Vec<OpenedHook>> = RwLock::new(Vec::new());

pub fn on_opened(f: OpenedHook) {
    if let Ok(mut v) = OPENED.write() {
        v.push(f);
    }
}

/// Fired when a pick slips or a lock is smashed (the poison needle under a trapped chest), with the chest halves.
pub type SpringHook = fn(&mut dyn ServerHost, PlayerRef, LevelRef, [i32; 3], Option<[i32; 3]>);
static SPRING: RwLock<Vec<SpringHook>> = RwLock::new(Vec::new());

pub fn on_spring(f: SpringHook) {
    if let Ok(mut v) = SPRING.write() {
        v.push(f);
    }
}

fn spring(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    other: Option<[i32; 3]>,
) {
    let hooks = SPRING.read().map(|v| v.clone()).unwrap_or_default();
    for f in hooks {
        f(host, player, level, pos, other);
    }
}

struct PendingOpen {
    player: u128,
    level: LevelRef,
    pos: [i32; 3],
    open_at: i64,
}

static PENDING_OPEN: Mutex<Vec<PendingOpen>> = Mutex::new(Vec::new());
/// Player UUID to the game time their hands are steady enough to try again.
static RETRY_AT: Mutex<Option<HashMap<u128, i64>>> = Mutex::new(None);
/// Chests picked but not yet opened (the loot rolls when the menu opens).
type BlockAt = (LevelRef, [i32; 3]);
static PICKED: Mutex<Option<HashSet<BlockAt>>> = Mutex::new(None);

/// Whether this loot table belongs to a locked chest.
pub fn is_locked_table(table: &str) -> bool {
    let path = table.split_once(':').map_or(table, |(_, p)| p);
    path.starts_with("chests/")
        && !path.contains("village")
        && !path.starts_with("chests/hobbit_")
        && !OPEN_TABLES.contains(&path)
}

/// Dungeon chests use their tier's DC; the hard hoards 15; everything else 10.
pub fn dc_for(table: &str) -> i32 {
    if let Some(dc) = DUNGEON_DC
        .read()
        .ok()
        .and_then(|d| *d)
        .and_then(|f| f(table))
    {
        return dc;
    }
    if HARD_TABLES.contains(&table) {
        HARD_DC
    } else {
        DC
    }
}

fn chest_data(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<Compound> {
    let be = host.block_entity(level, pos)?;
    be.data(host)
}

/// The lock DC override on the chest at pos, or 0 for none.
// TODO(horizon-api): vanilla chests drop unknown NBT, so `DndLockDc` only survives if a block entity data hook
// keeps it (Java used a mixin). Read here for when it does.
pub fn dc_override_at(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> i32 {
    chest_data(host, level, pos)
        .and_then(|d| crate::core::nbt::int(&d, NBT_KEY))
        .unwrap_or(0)
}

/// The locked loot table of the chest at pos (None if it isn't a locked chest).
fn locked_table_at(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    if PICKED
        .lock()
        .ok()
        .is_some_and(|p| p.as_ref().is_some_and(|p| p.contains(&(level, pos))))
    {
        return None;
    }
    let data = chest_data(host, level, pos)?;
    let table = crate::core::nbt::string(&data, "LootTable")?;
    let dc = crate::core::nbt::int(&data, NBT_KEY).unwrap_or(0);
    (is_locked_table(&table) || dc > 0).then_some(table)
}

pub fn is_locked(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    is_chest(host, level, pos) && locked_table_at(host, level, pos).is_some()
}

fn is_chest(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    level.block(host, pos).is_some_and(|b| {
        matches!(
            b.id(host).as_str(),
            "minecraft:chest" | "minecraft:trapped_chest"
        )
    })
}

/// The other half of a double chest.
fn other_half(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<[i32; 3]> {
    let kind = level.block_property(host, pos, "type")?;
    let facing = level.block_property(host, pos, "facing")?;
    // Vanilla's `ChestBlock.getConnectedDirection`: clockwise of facing for the left half, counter-clockwise for the right.
    let (dx, dz) = match (kind.as_str(), facing.as_str()) {
        ("left", "north") | ("right", "south") => (1, 0),
        ("left", "south") | ("right", "north") => (-1, 0),
        ("left", "east") | ("right", "west") => (0, 1),
        ("left", "west") | ("right", "east") => (0, -1),
        _ => return None,
    };
    Some([pos[0] + dx, pos[1], pos[2] + dz])
}

fn game_time(host: &dyn mod_api::Host, level: LevelRef) -> i64 {
    level.game_time(host).unwrap_or(0)
}

fn centre(pos: [i32; 3]) -> [f64; 3] {
    [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ]
}

fn sound(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    id: &str,
    volume: f32,
    pitch: f32,
) {
    level.play_sound(host, id, centre(pos), SoundSource::Blocks, volume, pitch);
}

/// A right click on a block: a locked chest. True cancels the use. `sneaking_with_item`: placing instead.
pub fn on_use(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    main_hand: bool,
    sneaking_with_item: bool,
) -> bool {
    if player.is_spectator(host).unwrap_or(false)
        || player.is_creative(host).unwrap_or(false)
        || sneaking_with_item
    {
        return false;
    }
    if !is_chest(host, level, pos) {
        return false;
    }
    let other = other_half(host, level, pos);
    let Some(table) = locked_table_at(host, level, pos)
        .or_else(|| other.and_then(|o| locked_table_at(host, level, o)))
    else {
        return false;
    };
    if !main_hand {
        return true;
    }
    if sheet::class_of(host, player.uuid()) != DndClass::Rogue {
        let _ = player.action_bar(
            host,
            Label::tr("skill.dndclasses.lockpicking.locked").to_text(),
        );
        sound(host, level, pos, "minecraft:block.chest.locked", 1.0, 1.0);
        return true;
    }
    let mut dc = dc_override_at(host, level, pos);
    if dc <= 0
        && let Some(o) = other
    {
        dc = dc_override_at(host, level, o);
    }
    if dc <= 0 {
        dc = dc_for(&table);
    }
    if let Some(roll) = attempt(host, player, level, pos, dc) {
        if roll.succeeded() {
            if let Ok(mut p) = PICKED.lock() {
                let p = p.get_or_insert_with(HashSet::new);
                p.insert((level, pos));
                if let Some(o) = other {
                    p.insert((level, o));
                }
            }
            let open_at = game_time(host, level) + OPEN_DELAY_TICKS;
            if let Ok(mut v) = PENDING_OPEN.lock() {
                v.push(PendingOpen {
                    player: player.uuid(),
                    level,
                    pos,
                    open_at,
                });
            }
        } else {
            spring(host, player, level, pos, other);
        }
    }
    true
}

/// Picks a lock that isn't a chest's (a locked Chain Cage): the same Rogue-only roll, HUD, sounds and retry wait,
/// against `dc`. Anyone else gets `locked_message`. The caller unlocks on success.
pub fn pick_lock(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    dc: i32,
    locked_message: &str,
) -> bool {
    if sheet::class_of(host, player.uuid()) != DndClass::Rogue {
        let _ = player.action_bar(host, Label::tr(locked_message).to_text());
        sound(host, level, pos, "minecraft:block.chest.locked", 1.0, 1.0);
        return false;
    }
    attempt(host, player, level, pos, dc).is_some_and(|r| r.succeeded())
}

/// The Thieves' Tools roll with its retry wait; None while the hands aren't steady yet.
fn attempt(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    dc: i32,
) -> Option<Roll> {
    let now = game_time(host, level);
    let retry = RETRY_AT
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(&player.uuid()).copied()));
    if retry.is_some_and(|t| now < t) {
        let _ = player.action_bar(
            host,
            Label::tr("skill.dndclasses.lockpicking.steady").to_text(),
        );
        return None;
    }
    let roll = checks::skill(host, player, Skill::ThievesTools, dc, &["lock"])
        .label(LOCKPICKING)
        .roll(host);
    if roll.succeeded() {
        if let Ok(mut m) = RETRY_AT.lock()
            && let Some(m) = m.as_mut()
        {
            m.remove(&player.uuid());
        }
        let key = if roll.outcome == Outcome::Critical {
            "skill.dndclasses.lockpicking.critical"
        } else {
            "skill.dndclasses.lockpicking.success"
        };
        hud::show(host, player, &roll, Label::tr(key));
        sound(
            host,
            level,
            pos,
            "minecraft:block.iron_trapdoor.open",
            0.6,
            1.6,
        );
    } else {
        let fumble = roll.outcome == Outcome::Fumble;
        if let Ok(mut m) = RETRY_AT.lock() {
            m.get_or_insert_with(HashMap::new).insert(
                player.uuid(),
                now + if fumble {
                    FUMBLE_COOLDOWN_TICKS
                } else {
                    FAIL_COOLDOWN_TICKS
                },
            );
        }
        let key = if fumble {
            "skill.dndclasses.lockpicking.fumble"
        } else {
            "skill.dndclasses.lockpicking.failure"
        };
        hud::show(host, player, &roll, Label::tr(key));
        let (id, pitch) = if fumble {
            ("minecraft:entity.item.break", 1.4)
        } else {
            ("minecraft:block.chest.locked", 1.0)
        };
        sound(host, level, pos, id, 0.8, pitch);
    }
    Some(roll)
}

/// Opens picked chests for their Rogue once the roll has shown.
pub(crate) fn tick(host: &mut dyn ServerHost) {
    let due: Vec<PendingOpen> = match PENDING_OPEN.lock() {
        Ok(mut v) if !v.is_empty() => {
            let (due, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut *v)
                .into_iter()
                .partition(|p| game_time(host, p.level) >= p.open_at);
            *v = wait;
            due
        }
        _ => return,
    };
    for p in due {
        let Some(player) = host.player(p.player) else {
            continue;
        };
        if !Creature::player(player).alive(host) || !is_chest(host, p.level, p.pos) {
            continue;
        }
        let near = player
            .entity()
            .distance_to_sqr(host, centre(p.pos))
            .is_some_and(|d| d <= 64.0);
        // TODO(horizon-api): no "player has another menu open" read; Java skipped the open then.
        if near && let Some(be) = host.block_entity(p.level, p.pos) {
            let _ = player.open_menu(host, be);
            let hooks = OPENED.read().map(|v| v.clone()).unwrap_or_default();
            for f in hooks {
                f(host, player, p.pos);
            }
        }
    }
}

/// Breaking a locked chest open: rolls its loot, ruins some, drops the rest. True when it handled the drops.
pub fn on_break(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
) -> bool {
    if player.is_creative(host).unwrap_or(false) || !is_chest(host, level, pos) {
        return false;
    }
    let Some(table) = locked_table_at(host, level, pos) else {
        return false;
    };
    spring(host, player, level, pos, None);
    let items = level
        .roll_loot(host, &table, centre(pos), None, Some(player.entity()))
        .ok()
        .flatten()
        .unwrap_or_default();
    let (kept, ruined) = ruin(items, || dice::random_below(1_000_000) as f32 / 1_000_000.0);
    // Clear the table so the block's own drops don't roll it again.
    if let Some(be) = host.block_entity(level, pos)
        && let Some(mut data) = be.data(host)
    {
        data.remove(&"LootTable".into());
        data.remove(&"LootTableSeed".into());
        let _ = be.replace_data(host, data);
    }
    for stack in kept {
        let _ = level.pop_resource(host, pos, stack);
    }
    let _ = player.action_bar(
        host,
        Label::tr_args(
            "skill.dndclasses.lockpicking.smashed",
            vec![Label::literal(ruined.to_string())],
        )
        .to_text(),
    );
    sound(host, level, pos, "minecraft:entity.item.break", 1.0, 0.8);
    log(format!(
        "[Lockpicking] {} smashed a locked chest ({table}): {ruined} stacks ruined",
        Creature::player(player).name(host)
    ));
    true
}

/// Loses each stack with chance `RUIN_CHANCE`; returns the survivors and how many were lost.
pub fn ruin<T>(items: Vec<T>, mut chance: impl FnMut() -> f32) -> (Vec<T>, usize) {
    let before = items.len();
    let kept: Vec<T> = items
        .into_iter()
        .filter(|_| chance() >= RUIN_CHANCE)
        .collect();
    let lost = before - kept.len();
    (kept, lost)
}

/// Drops retry waits that are over (a running one survives a relog).
pub fn prune_retries(now: i64) {
    if let Ok(mut m) = RETRY_AT.lock()
        && let Some(m) = m.as_mut()
    {
        m.retain(|_, t| now < *t);
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut v) = PENDING_OPEN.lock() {
        v.clear();
    }
    if let Ok(mut m) = RETRY_AT.lock() {
        *m = None;
    }
    if let Ok(mut p) = PICKED.lock() {
        *p = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_tables() {
        assert!(is_locked_table("minecraft:chests/simple_dungeon"));
        assert!(!is_locked_table(
            "minecraft:chests/village/village_weaponsmith"
        ));
        assert!(!is_locked_table("minecraft:chests/spawn_bonus_chest"));
        assert!(!is_locked_table("dndclasses:chests/hobbit_pantry"));
        assert!(!is_locked_table("minecraft:entities/zombie"));
        assert_eq!(dc_for("minecraft:chests/ancient_city"), HARD_DC);
        assert_eq!(dc_for("minecraft:chests/simple_dungeon"), DC);
    }

    #[test]
    fn ruin_counts_losses() {
        let rolls = [0.1, 0.9, 0.39, 0.4];
        let mut i = 0;
        let (kept, lost) = ruin(vec![1, 2, 3, 4], || {
            i += 1;
            rolls[i - 1]
        });
        assert_eq!(kept, vec![2, 4]);
        assert_eq!(lost, 2);
    }
}
