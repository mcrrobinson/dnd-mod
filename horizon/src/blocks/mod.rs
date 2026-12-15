//! Block behaviour: custom block parts and block entities (Java `classes/Blocks/`).
//!
//! Purely decorative blocks (shapes only) have no part here: their shapes, sounds and properties are
//! the declarations'. Shared plumbing lives in this file:
//!
//! - a per-dimension clock (`day_time`, `game_time`), refreshed by [`server_tick_end`], since the
//!   level hosts block ticks get have no time of day;
//! - a deferred block-tick queue ([`defer_tick`]), saved with the world, for the hooks that only get
//!   a `ServerHost` (block use, item placement) and so can't `schedule_block_tick`;
//! - state, facing and item-exchange helpers.

pub mod adventuring;
pub mod cogwork;
pub mod crypt;
pub mod dwarven;
pub mod elven;
pub mod hobbit;
pub mod lair;
pub mod orc;
pub mod temple;
pub mod underdark;

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockState, BlockUpdateFlags, Compound,
    Direction, Hand, Holder, ItemKey, ItemStack, LevelDimension, LevelHost, LevelRandomHost,
    LevelRef, PlayerRef, RandomSource, ServerHost, Tag, Text,
};

/// Attach `part` to block `id`; its key.
pub fn on_block<P: mod_api::BlockPart>(
    r: &mut dyn mod_api::Registrar,
    id: &str,
    part: P,
) -> mod_api::BlockKey {
    let key = r.block_key(id);
    r.block_part(key, part);
    key
}

/// Attach `part` to item `id` (a block's item, for placement follow-ups).
pub fn on_item<P: mod_api::ItemPart>(r: &mut dyn mod_api::Registrar, id: &str, part: P) {
    let key = r.item_key(id);
    r.item_part(key, part);
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    adventuring::register(r);
    cogwork::register(r);
    crypt::register(r);
    dwarven::register(r);
    elven::register(r);
    hobbit::register(r);
    lair::register(r);
    orc::register(r);
    temple::register(r);
    underdark::register(r);
}

/// Server tick end: refresh the clock cache and run due deferred ticks. Needs the lib.rs line
/// `blocks::server_tick_end(host);` in `server_tick`'s `ServerTickEnd` arm.
pub fn server_tick_end(host: &mut dyn ServerHost) {
    let levels = host.levels().list_levels();
    {
        let mut clocks = CLOCKS.lock().unwrap();
        for level in &levels {
            let Some(id) = level.dimension().id(host) else {
                continue;
            };
            let day = level.day_time(host).unwrap_or(0);
            let game = level.game_time(host).unwrap_or(0);
            clocks.insert(id, (day, game));
        }
    }
    run_deferred(host);
}

// ---- clock -------------------------------------------------------------------------------

/// (day time, game time) per dimension id, as of the last server tick.
static CLOCKS: LazyLock<Mutex<HashMap<String, (i64, i64)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn dim_id(dimension: LevelDimension) -> String {
    dimension.key().to_string()
}

/// The dimension's time of day (`World.getTimeOfDay`), None before the first server tick.
pub fn day_time(dimension: &str) -> Option<i64> {
    CLOCKS.lock().unwrap().get(dimension).map(|c| c.0)
}

/// The dimension's game time (`World.getTime`), None before the first server tick.
pub fn game_time(dimension: &str) -> Option<i64> {
    CLOCKS.lock().unwrap().get(dimension).map(|c| c.1)
}

// ---- deferred ticks ----------------------------------------------------------------------

/// A block tick asked for from a hook without a tick scheduler: when `ticks` runs out the block at
/// `pos` gets its scheduled tick (`LevelRef::block_tick`), if it is still `block`.
#[derive(Clone, Debug, PartialEq)]
pub struct Deferred {
    pub dimension: String,
    pub pos: [i32; 3],
    pub block: String,
    pub ticks: i32,
}

static DEFERRED: Mutex<Option<Vec<Deferred>>> = Mutex::new(None);

#[allow(clippy::ptr_arg)] // the codec signature is `fn(&T)` with T = Vec<Deferred>
fn encode_deferred(list: &Vec<Deferred>) -> Result<Compound, AttachmentError> {
    let tags = list
        .iter()
        .map(|d| {
            let mut c = Compound::new();
            c.insert("Dimension".into(), Tag::String(d.dimension.as_str().into()));
            c.insert("Pos".into(), Tag::IntArray(d.pos.to_vec()));
            c.insert("Block".into(), Tag::String(d.block.as_str().into()));
            c.insert("Ticks".into(), Tag::Int(d.ticks));
            Tag::Compound(c)
        })
        .collect();
    let mut root = Compound::new();
    root.insert("Ticks".into(), Tag::List(tags));
    Ok(root)
}

fn decode_deferred(root: &Compound) -> Result<Vec<Deferred>, AttachmentError> {
    use crate::items::stack::{get_int, get_string};
    let Some(Tag::List(list)) = root.get(&"Ticks".into()) else {
        return Ok(Vec::new());
    };
    Ok(list
        .iter()
        .filter_map(|t| {
            let Tag::Compound(c) = t else { return None };
            let Some(Tag::IntArray(p)) = c.get(&"Pos".into()) else {
                return None;
            };
            (p.len() == 3).then_some(())?;
            Some(Deferred {
                dimension: get_string(c, "Dimension")?,
                pos: [p[0], p[1], p[2]],
                block: get_string(c, "Block")?,
                ticks: get_int(c, "Ticks").unwrap_or(1),
            })
        })
        .collect())
}

pub static DEFERRED_TICKS: AttachmentType<Vec<Deferred>> = AttachmentType {
    namespace: "dndclasses",
    name: "deferred_block_ticks",
    default: Vec::new,
    codec: Some(AttachmentCodec {
        encode: encode_deferred,
        decode: decode_deferred,
    }),
    copy_on_death: false,
    sync: false,
};

fn with_deferred<T>(host: &mut dyn ServerHost, edit: impl FnOnce(&mut Vec<Deferred>) -> T) -> T {
    let mut guard = DEFERRED.lock().unwrap();
    let list =
        guard.get_or_insert_with(|| DEFERRED_TICKS.get(host, Holder::Level).unwrap_or_default());
    edit(list)
}

/// Give the block at `pos` a scheduled tick in `delay` ticks (Java `world.scheduleBlockTick`), from
/// a hook that only has a `ServerHost`. Like vanilla's queue, one already pending for the same
/// block and position keeps its earlier time.
pub fn defer_tick(
    host: &mut dyn ServerHost,
    dimension: &str,
    pos: [i32; 3],
    block: &str,
    delay: i32,
) {
    let changed = with_deferred(host, |list| {
        if list
            .iter()
            .any(|d| d.dimension == dimension && d.pos == pos && d.block == block)
        {
            return None;
        }
        list.push(Deferred {
            dimension: dimension.into(),
            pos,
            block: block.into(),
            ticks: delay.max(1),
        });
        Some(list.clone())
    });
    if let Some(list) = changed {
        let _ = DEFERRED_TICKS.set(host, Holder::Level, list);
    }
}

fn run_deferred(host: &mut dyn ServerHost) {
    let due = with_deferred(host, |list| {
        if list.is_empty() {
            return None;
        }
        list.iter_mut().for_each(|d| d.ticks -= 1);
        let (due, rest): (Vec<_>, Vec<_>) = list.drain(..).partition(|d| d.ticks <= 0);
        *list = rest;
        Some((due, list.clone()))
    });
    let Some((due, rest)) = due else { return };
    if !due.is_empty() {
        let _ = DEFERRED_TICKS.set(host, Holder::Level, rest);
    }
    for d in due {
        let Some(level) = host.level(&d.dimension) else {
            continue;
        };
        let still = level
            .block(host, d.pos)
            .map(|b| b.id(host))
            .is_some_and(|id| id == d.block);
        if still {
            level.block_tick(host, d.pos);
        }
    }
}

// ---- states ------------------------------------------------------------------------------

pub fn prop(level: &dyn LevelHost, state: BlockState, key: &str) -> Option<String> {
    level.state_property(state, key).map(str::to_owned)
}

pub fn prop_bool(level: &dyn LevelHost, state: BlockState, key: &str) -> bool {
    level.state_property(state, key) == Some("true")
}

pub fn prop_int(level: &dyn LevelHost, state: BlockState, key: &str) -> Option<i32> {
    level.state_property(state, key)?.parse().ok()
}

pub fn with(
    level: &dyn LevelHost,
    state: BlockState,
    key: &str,
    value: &str,
) -> Option<BlockState> {
    level.state_with_property(state, key, value)
}

pub fn is_block(level: &dyn LevelHost, state: BlockState, id: &str) -> bool {
    level.state_block(state) == Some(id)
}

/// A property value from `minecraft:x[a=b,c=d]` (`block_state_string`), for hosts with no
/// property read.
pub fn prop_in_string(state: &str, key: &str) -> Option<String> {
    let inner = state.split_once('[')?.1.strip_suffix(']')?;
    inner.split(',').find_map(|kv| {
        kv.split_once('=')
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v.to_owned())
    })
}

/// Air, which placement may build into (Java `canReplace` for the second half of a two-block
/// block; the placement host has no replaceable test, so only air counts).
pub fn is_air(level: &dyn LevelHost, state: BlockState) -> bool {
    matches!(
        level.state_block(state),
        Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
    )
}

pub fn air(level: &dyn LevelHost) -> Option<BlockState> {
    level.block_state_id("minecraft:air")
}

/// `Block.NOTIFY_ALL`.
pub fn notify_all() -> BlockUpdateFlags {
    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS
}

/// `Block.NOTIFY_LISTENERS`.
pub fn notify_listeners() -> BlockUpdateFlags {
    BlockUpdateFlags::CLIENTS
}

/// `SoundCategory.BLOCKS` for `LevelWriteHost::play_sound`, which takes the source's index.
pub const BLOCKS_SOURCE: usize = mod_api::SoundSource::Blocks as usize;

pub fn centre(pos: [i32; 3]) -> [f64; 3] {
    [
        pos[0] as f64 + 0.5,
        pos[1] as f64 + 0.5,
        pos[2] as f64 + 0.5,
    ]
}

/// A draw from the level random, `random.nextInt(bound)`.
pub fn next_int(level: &mut dyn LevelRandomHost, bound: i32) -> Option<i32> {
    let mut random = level.random()?;
    let n = random.next_int_bound(bound).ok()?;
    level.set_random(random);
    Some(n)
}

pub fn level_next_int(host: &mut dyn ServerHost, level: LevelRef, bound: i32) -> Option<i32> {
    level
        .with_random(host, |r| r.next_int_bound(bound).ok())
        .flatten()
}

pub fn level_next_float(host: &mut dyn ServerHost, level: LevelRef) -> Option<f32> {
    level.with_random(host, |r| r.next_float())
}

// ---- facing ------------------------------------------------------------------------------

/// `ctx.getHorizontalPlayerFacing()` (`Direction.fromRotation(yaw)`).
pub fn horizontal_facing(yaw: f32) -> Direction {
    match ((yaw as f64 / 90.0 + 0.5).floor() as i64).rem_euclid(4) {
        0 => Direction::South,
        1 => Direction::West,
        2 => Direction::North,
        _ => Direction::East,
    }
}

pub fn dir_name(d: Direction) -> &'static str {
    match d {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

pub fn parse_dir(s: &str) -> Option<Direction> {
    Some(match s {
        "down" => Direction::Down,
        "up" => Direction::Up,
        "north" => Direction::North,
        "south" => Direction::South,
        "west" => Direction::West,
        "east" => Direction::East,
        _ => return None,
    })
}

pub fn offset(d: Direction) -> [i32; 3] {
    match d {
        Direction::Down => [0, -1, 0],
        Direction::Up => [0, 1, 0],
        Direction::North => [0, 0, -1],
        Direction::South => [0, 0, 1],
        Direction::West => [-1, 0, 0],
        Direction::East => [1, 0, 0],
    }
}

pub fn step(pos: [i32; 3], d: Direction) -> [i32; 3] {
    let o = offset(d);
    [pos[0] + o[0], pos[1] + o[1], pos[2] + o[2]]
}

pub fn opposite(d: Direction) -> Direction {
    match d {
        Direction::Down => Direction::Up,
        Direction::Up => Direction::Down,
        Direction::North => Direction::South,
        Direction::South => Direction::North,
        Direction::West => Direction::East,
        Direction::East => Direction::West,
    }
}

/// `Direction.asRotation()`: the yaw an entity facing `d` has.
pub fn yaw_of(d: Direction) -> f32 {
    match d {
        Direction::South => 0.0,
        Direction::West => 90.0,
        Direction::North => 180.0,
        Direction::East => 270.0,
        _ => 0.0,
    }
}

// ---- players and items -------------------------------------------------------------------

pub fn action_bar(host: &mut dyn ServerHost, player: u128, text: Text) {
    if let Some(p) = host.player(player) {
        let _ = p.action_bar(host, text);
    }
}

pub fn is_creative(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    player.is_creative(host).unwrap_or(false)
}

/// `ItemUsage.exchangeStack`: swap one of `held` for `result`. Creative players keep `held` and
/// get `result` too; a stack of one is replaced; a bigger stack shrinks and `result` goes to the
/// inventory (dropped when full).
pub fn exchange(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    held: &ItemStack,
    result: ItemStack,
) {
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    if is_creative(host, player) {
        let _ = player.give_stack(host, result);
        return;
    }
    if held.count() <= 1 {
        let _ = living.set_hand_item(host, hand, Some(result));
        return;
    }
    let _ = living.set_hand_item(host, hand, held.clone().shrink(1));
    if player.give_stack(host, result.clone()).is_err() {
        let _ = player.drop_stack(host, result, false);
    }
}

pub fn stack_is(host: &dyn mod_api::Host, stack: Option<&ItemStack>, id: &str) -> bool {
    stack.is_some_and(|s| crate::items::stack::is(host, s, id))
}

static ITEM_KEYS: LazyLock<Mutex<HashMap<&'static str, ItemKey>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Request item `id` at registration, so [`new_stack`] can make it later.
pub fn want_item(r: &mut dyn mod_api::Registrar, id: &'static str) {
    let key = r.item_key(id);
    ITEM_KEYS.lock().unwrap().insert(id, key);
}

/// One of item `id`, requested with [`want_item`].
pub fn new_stack(id: &str) -> Option<ItemStack> {
    let key = *ITEM_KEYS.lock().unwrap().get(id)?;
    ItemStack::new(key, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_facing_matches_from_rotation() {
        assert_eq!(horizontal_facing(0.0), Direction::South);
        assert_eq!(horizontal_facing(90.0), Direction::West);
        assert_eq!(horizontal_facing(180.0), Direction::North);
        assert_eq!(horizontal_facing(-90.0), Direction::East);
        assert_eq!(horizontal_facing(44.0), Direction::South);
        assert_eq!(horizontal_facing(46.0), Direction::West);
        assert_eq!(horizontal_facing(-180.0), Direction::North);
    }

    #[test]
    fn prop_from_state_string() {
        let s = "dndclasses:chain_cage[facing=north,locked=false,open=true]";
        assert_eq!(prop_in_string(s, "open").as_deref(), Some("true"));
        assert_eq!(prop_in_string(s, "facing").as_deref(), Some("north"));
        assert_eq!(prop_in_string(s, "missing"), None);
        assert_eq!(prop_in_string("minecraft:stone", "open"), None);
    }

    #[test]
    fn deferred_round_trips() {
        let list = vec![Deferred {
            dimension: "minecraft:overworld".into(),
            pos: [1, -2, 3],
            block: "a:b".into(),
            ticks: 60,
        }];
        assert_eq!(
            decode_deferred(&encode_deferred(&list).unwrap()).unwrap(),
            list
        );
    }
}
