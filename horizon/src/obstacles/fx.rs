//! Shared helpers for the obstacle kinds: particles, sounds, effects and damage, randomness, and the two queues
//! that stand in for vanilla block callbacks (`scheduleBlockTick` and `neighborUpdate` on the server thread).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use mod_api::{
    ActiveEffect, BlockKey, BlockState, EntityRef, HostBlockStates, LevelRef, ParticleKey,
    ParticleOptions, PlayerRef, Registrar, ServerHost, SoundSource,
};

use crate::d20::label::Label;

use super::{At, by_id, type_at};

/// Every particle the obstacles send, requested at registration (keys can only be made then).
pub const PARTICLE_IDS: &[&str] = &[
    "minecraft:witch",
    "minecraft:enchant",
    "minecraft:portal",
    "minecraft:block",
    "minecraft:falling_dust",
    "minecraft:cloud",
    "minecraft:end_rod",
    "minecraft:glow",
    "minecraft:heart",
    "minecraft:soul_fire_flame",
    "minecraft:soul",
    "minecraft:large_smoke",
    "minecraft:smoke",
    "minecraft:wax_off",
    "minecraft:sculk_soul",
    "minecraft:dripping_lava",
    "minecraft:dripping_honey",
    "minecraft:falling_honey",
    "minecraft:electric_spark",
    "minecraft:crit",
    "minecraft:sneeze",
    "minecraft:dust",
    "minecraft:flame",
    "minecraft:note",
    "minecraft:angry_villager",
    "minecraft:happy_villager",
];

static PARTICLES: OnceLock<BTreeMap<&'static str, ParticleKey>> = OnceLock::new();

pub(crate) fn register(r: &mut dyn Registrar) {
    let mut map = BTreeMap::new();
    for id in PARTICLE_IDS {
        map.insert(*id, r.particle_key(id));
    }
    let _ = PARTICLES.set(map);
}

pub fn particle(id: &str) -> Option<ParticleKey> {
    PARTICLES.get().and_then(|m| m.get(id).copied())
}

pub fn centre(pos: [i32; 3]) -> [f64; 3] {
    [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ]
}

pub fn offset(pos: [i32; 3], d: [i32; 3]) -> [i32; 3] {
    [pos[0] + d[0], pos[1] + d[1], pos[2] + d[2]]
}

pub const DIRECTIONS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

pub fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

/// A block position's squared distance to another, from their corners (Java `BlockPos.getSquaredDistance`).
pub fn block_dist_sq(a: [i32; 3], b: [i32; 3]) -> f64 {
    (0..3).map(|i| f64::from(a[i] - b[i]).powi(2)).sum()
}

/// The vanilla block's default state.
pub fn block_state(host: &dyn mod_api::Host, id: &str) -> Option<BlockState> {
    let key = host.block_key(id)?;
    BlockState::of(&host.block_states(), key, &[]).ok()
}

/// A simple particle burst.
#[allow(clippy::too_many_arguments)]
pub fn burst(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [f64; 3],
    id: &str,
    count: i32,
    spread: [f64; 3],
    speed: f64,
) {
    if let Some(p) = particle(id) {
        level.send_particles(
            host,
            &ParticleOptions::simple(p),
            None,
            at,
            spread,
            speed,
            count,
        );
    }
}

/// A block-state particle (`minecraft:block`, `minecraft:falling_dust`) of a vanilla block.
#[allow(clippy::too_many_arguments)]
pub fn block_burst(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [f64; 3],
    id: &str,
    block: &str,
    count: i32,
    spread: [f64; 3],
    speed: f64,
) {
    let (Some(p), Some(state)) = (particle(id), block_state(host, block)) else {
        return;
    };
    level.send_particles(
        host,
        &ParticleOptions::simple(p),
        Some(state),
        at,
        spread,
        speed,
        count,
    );
}

/// Coloured dust.
#[allow(clippy::too_many_arguments)]
pub fn dust(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [f64; 3],
    rgb: [f32; 3],
    scale: f32,
    count: i32,
    spread: [f64; 3],
    speed: f64,
) {
    if let Some(p) = particle("minecraft:dust") {
        level.send_particles(
            host,
            &ParticleOptions::dust(p, rgb, scale),
            None,
            at,
            spread,
            speed,
            count,
        );
    }
}

pub fn sound(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [f64; 3],
    id: &str,
    source: SoundSource,
    volume: f32,
    pitch: f32,
) {
    level.play_sound(host, id, at, source, volume, pitch);
}

/// A status effect (not ambient, with particles and icon).
pub fn effect(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    id: &str,
    ticks: i32,
    amplifier: i32,
) -> bool {
    effect_full(host, entity, id, ticks, amplifier, false, true)
}

pub fn effect_full(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    id: &str,
    ticks: i32,
    amplifier: i32,
    ambient: bool,
    visible: bool,
) -> bool {
    let (Some(l), Some(key)) = (host.living(entity), host.effect_key(id)) else {
        return false;
    };
    l.add_effect(
        host,
        &ActiveEffect::new(key, ticks, amplifier, ambient, visible, true),
    )
}

pub fn has_effect(host: &dyn mod_api::Host, entity: EntityRef, id: &str) -> bool {
    let (Some(l), Some(key)) = (host.living(entity), host.effect_key(id)) else {
        return false;
    };
    l.effect(host, key).is_some()
}

pub fn hurt(host: &mut dyn ServerHost, entity: EntityRef, damage_type: &str, amount: f32) {
    let _ = entity.hurt(host, damage_type, amount, None, None);
}

pub fn bar(host: &mut dyn ServerHost, player: PlayerRef, line: Label) {
    let _ = player.action_bar(host, line.to_text());
}

pub fn log(line: String) {
    crate::d20::log(line);
}

pub fn name(host: &mut dyn ServerHost, player: PlayerRef) -> String {
    crate::d20::Creature::player(player).name(host)
}

pub fn rand_float(host: &mut dyn ServerHost, level: LevelRef) -> f32 {
    crate::blocks::level_next_float(host, level).unwrap_or(0.5)
}

pub fn rand_int(host: &mut dyn ServerHost, level: LevelRef, bound: i32) -> i32 {
    crate::blocks::level_next_int(host, level, bound.max(1)).unwrap_or(0)
}

/// Inclusive (Java `Random.nextBetween`).
pub fn rand_between(host: &mut dyn ServerHost, level: LevelRef, lo: i32, hi: i32) -> i32 {
    lo + rand_int(host, level, hi - lo + 1)
}

pub fn set_air(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
    if let Some(air) = block_state(host, "minecraft:air") {
        let _ = level.set_block(host, pos, air, crate::blocks::notify_all());
    }
}

pub fn now(host: &dyn mod_api::Host, level: LevelRef) -> i64 {
    level.game_time(host).unwrap_or(0)
}

/// The level's players (not spectators unless `spectators`).
pub fn players(host: &mut dyn ServerHost, level: LevelRef) -> Vec<PlayerRef> {
    level.online_players(host).unwrap_or_default()
}

pub fn pos_of(host: &dyn mod_api::Host, entity: EntityRef) -> [f64; 3] {
    entity.position(host).unwrap_or([0.0; 3])
}

pub fn block_of(p: [f64; 3]) -> [i32; 3] {
    [
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ]
}

/// Alive, not creative, not a spectator: someone obstacles act on.
pub fn affected(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    !player.is_creative(host).unwrap_or(false)
        && !player.is_spectator(host).unwrap_or(false)
        && crate::d20::Creature::player(player).alive(host)
}

/// A player's bounding box (an approximation: 0.6 wide, 1.8 tall).
// TODO(horizon-api): no entity bounding-box read; the player's standing box is assumed.
pub fn player_box(host: &dyn mod_api::Host, player: PlayerRef) -> ([f64; 3], [f64; 3]) {
    let p = pos_of(host, player.entity());
    let h = if player.entity().is_crouching(host) == Some(true) {
        1.5
    } else {
        1.8
    };
    (
        [p[0] - 0.3, p[1], p[2] - 0.3],
        [p[0] + 0.3, p[1] + h, p[2] + 0.3],
    )
}

pub fn boxes_touch(a: ([f64; 3], [f64; 3]), b: ([f64; 3], [f64; 3])) -> bool {
    (0..3).all(|i| a.0[i] < b.1[i] && b.0[i] < a.1[i])
}

pub fn block_box(pos: [i32; 3], grow: f64) -> ([f64; 3], [f64; 3]) {
    let lo = [
        f64::from(pos[0]) - grow,
        f64::from(pos[1]) - grow,
        f64::from(pos[2]) - grow,
    ];
    (
        [lo[0], lo[1], lo[2]],
        [
            lo[0] + 1.0 + 2.0 * grow,
            lo[1] + 1.0 + 2.0 * grow,
            lo[2] + 1.0 + 2.0 * grow,
        ],
    )
}

/// Whether a player is in creative.
pub fn creative(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    player.is_creative(host).unwrap_or(false)
}

// ---------------------------------------------------------------- scheduled ticks and neighbour changes

#[derive(Default)]
struct Queues {
    /// Obstacle block to the game time its tick is due.
    ticks: HashMap<At, i64>,
    /// (dimension, pos, the block that changed beside it).
    neighbours: Vec<(String, [i32; 3], BlockKey)>,
}

static QUEUES: Mutex<Option<Queues>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Queues) -> R) -> R {
    let mut g = QUEUES.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Queues::default))
}

/// Gives the obstacle block at `at` a tick in `delay` ticks (Java `world.scheduleBlockTick`); one already
/// pending keeps its earlier time.
// TODO(horizon-api): the queue is in memory (a Crumbling Ledge crumbling across a restart reforms on its next
// step); vanilla's scheduled ticks need a `LevelWriteHost`, which the obstacle code doesn't have.
pub fn schedule_tick(host: &dyn mod_api::Host, at: At, delay: i64) {
    let due = now(host, at.level) + delay.max(1);
    with(|q| {
        q.ticks
            .entry(at)
            .and_modify(|t| *t = (*t).min(due))
            .or_insert(due);
    });
}

pub fn is_scheduled(at: At) -> bool {
    with(|q| q.ticks.contains_key(&at))
}

pub(crate) fn queue_neighbor(dimension: String, pos: [i32; 3], changed: BlockKey) {
    with(|q| q.neighbours.push((dimension, pos, changed)));
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    let neighbours = with(|q| std::mem::take(&mut q.neighbours));
    for (dimension, pos, changed) in neighbours {
        let Some(level) = host.level(&dimension) else {
            continue;
        };
        let at = At { level, pos };
        if let Some(t) = type_at(host, at) {
            let id = changed.id(host);
            t.neighbor_changed(host, at, &id);
        }
    }
    let pending: Vec<(At, i64)> = with(|q| q.ticks.iter().map(|(a, t)| (*a, *t)).collect());
    for (at, due) in pending {
        if now(host, at.level) < due {
            continue;
        }
        with(|q| q.ticks.remove(&at));
        if let Some(block) = at.level.block(host, at.pos)
            && let Some(t) = by_id(&block.id(host))
        {
            t.scheduled_tick(host, at);
        }
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut g) = QUEUES.lock() {
        *g = None;
    }
}

// ---------------------------------------------------------------- inventory

/// Uses up `count` of the first stacks `pred` accepts: main hand, off hand, then the inventory. True when it did.
pub fn take(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    mut pred: impl FnMut(&dyn mod_api::Host, &mod_api::ItemStack) -> bool,
) -> bool {
    use crate::magic::inv;
    if creative(host, player) {
        return true;
    }
    let Some(living) = host.living(player.entity()) else {
        return false;
    };
    for hand in [mod_api::Hand::Main, mod_api::Hand::Off] {
        if let Some(held) = living.hand_item(host, hand)
            && pred(host, &held)
        {
            let next = held.shrink(1).filter(|s| s.count() > 0);
            let _ = living.set_hand_item(host, hand, next);
            return true;
        }
    }
    for (slot, stack) in inv::slots(host, player) {
        if pred(host, &stack) {
            if let Some(stack) = stack.shrink(1).filter(|s| s.count() > 0) {
                inv::write(host, player, slot, stack);
            } else {
                inv::clear(host, player, slot);
            }
            return true;
        }
    }
    false
}

/// How many of item `id` the player carries (hands and inventory).
pub fn count(host: &mut dyn ServerHost, player: PlayerRef, id: &str) -> i32 {
    use crate::magic::inv;
    inv::slots(host, player)
        .into_iter()
        .map(|(_, st)| st)
        .filter(|st| st.item().id(host) == id)
        .map(|st| st.count() as i32)
        .sum()
}
