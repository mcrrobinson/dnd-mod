//! Dungeon and kobold traps at runtime (Java `TrapTriggerBlockEntity`, the trap half of `TrapDisarm`).
//!
//! A trap's state lives in its trigger tile's block entity, under the Java's NBT keys (written by the layouts,
//! [`crate::world::layout::warren::traps::setup`]).
//!
//! - **Set off** by anything standing on the trigger or one of its pressure tiles (vents, spikes, crumbling floor,
//!   the tile under a tripline), by an arrow hitting a tile, or by a failed disarm. It fires once and is spent.
//! - **Spotted**: every 10 ticks, players within [`SPOT_RANGE`] whom `d20::perception::spots_trap` lets see it get
//!   its tiles marked, only for them. A Search finds it too (a perception provider).
//! - **Disarmed** by a Rogue (`d20::traps`, through the [`Trap`] implementation here).
//! - **Re-armed**: spike strips after [`SPIKE_RESET_TICKS`], kobold traps after [`KOBOLD_REARM_TICKS`] with a kobold
//!   near, a neighbour on a fumbled disarm.
//!
//! Horizon's block entity tick has no level and runs with the entity out of the world, so the tick only notes the
//! position; the trap is run at the end of the server tick ([`server_tick`]), where it can be read and written.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::{
    ActiveEffect, BlockEntityTickEvent, BlockEntityTickReply, BlockEntityTicksEvent, Compound,
    EntityRef, EntityUuid, Falling, Host, InteractionResult, LevelRef, ParticleKey,
    ParticleOptions, PlayerRef, Registrar, ServerHost, SoundSource, Tag, Text, UseWithoutItemEvent,
};

use crate::core::Ability;
use crate::d20::Creature;
use crate::d20::conditions::{self, Condition};
use crate::d20::perception::{self, Mark, Perceivable};
use crate::d20::saves;

pub const TRAP_TRIGGER: &str = "dndclasses:trap_trigger";
const FLAME_VENT: &str = "dndclasses:flame_vent";
const SPIKE_TRAP: &str = "dndclasses:spike_trap";
const CRUMBLING_FLOOR: &str = "dndclasses:crumbling_floor";
const KOBOLD_TRIPLINE: &str = "dndclasses:kobold_tripline";
const LOOSE_CEILING: &str = "dndclasses:loose_ceiling";
const DART_LAUNCHER: &str = "dndclasses:dart_launcher";
const COLLAPSED_RUBBLE: &str = "dndclasses:collapsed_rubble";
const KOBOLDS: &str = "dndclasses:kobolds";
/// The tag on a trap's darts, so they don't set traps off.
pub const DART_TAG: &str = "dndclasses.trap_dart";
const DAMAGE: &str = "dndclasses:trap";

pub const SPOT_RANGE: f64 = 6.0;
pub const DARTS: i32 = 3;
const DART_INTERVAL: i64 = 5;
const POISON_DART_TICKS: i32 = 4 * 20;
const FLAME_TICKS: i64 = 20;
const FIRE_TICKS: i32 = 3 * 20;
/// Between stepping on a pit and it giving way.
const CRUMBLE_DELAY: i64 = 10;
const NEEDLE_DAMAGE: f32 = 2.0;
const NEEDLE_POISON_TICKS: i32 = 6 * 20;
/// A rockfall rumbles this long before the rocks drop...
pub const ROCKFALL_DELAY: i64 = 10;
/// ...and they reach the floor this long after.
const ROCKFALL_IMPACT: i64 = 6;
pub const ROCKFALL_PRONE_TICKS: i32 = 40;
/// Spikes stay out this long.
pub const SPIKE_TICKS: i64 = 40;
pub const SPIKE_SLOW_TICKS: i32 = 60;
/// A spent spike strip resets itself this long after it went off (unless disarmed).
pub const SPIKE_RESET_TICKS: i64 = 200;
/// A spent kobold trap re-arms itself this long after it went off, if a kobold is near (2 minutes).
pub const KOBOLD_REARM_TICKS: i64 = 2400;
pub const KOBOLD_REARM_RANGE: f64 = 16.0;
/// How long a spotter's marks last (refreshed every 10 ticks).
const MARK_TICKS: i32 = 12;
/// A trap not ticked for this long is in an unloaded chunk.
const FORGET_TICKS: u64 = 40;

// ---- kinds and saved state -----------------------------------------------------------------

/// `TrapKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    Dart,
    Flame,
    Pit,
    Needle,
    Rockfall,
    Spikes,
}

impl TrapKind {
    pub const ALL: [TrapKind; 6] = [
        TrapKind::Dart,
        TrapKind::Flame,
        TrapKind::Pit,
        TrapKind::Needle,
        TrapKind::Rockfall,
        TrapKind::Spikes,
    ];

    pub fn id(self) -> &'static str {
        match self {
            TrapKind::Dart => "dart",
            TrapKind::Flame => "flame",
            TrapKind::Pit => "pit",
            TrapKind::Needle => "needle",
            TrapKind::Rockfall => "rockfall",
            TrapKind::Spikes => "spikes",
        }
    }

    /// Unknown ids are darts, as in the Java.
    pub fn by_id(id: &str) -> TrapKind {
        Self::ALL
            .into_iter()
            .find(|k| k.id() == id)
            .unwrap_or(TrapKind::Dart)
    }

    pub fn translation_key(self) -> String {
        format!("trap.dndclasses.{}", self.id())
    }

    /// The disarm DC by tier: 12 / 13 / 15 / 17.
    pub fn dc(tier: i32) -> i32 {
        match tier.clamp(1, 4) {
            1 => 12,
            2 => 13,
            3 => 15,
            _ => 17,
        }
    }
}

/// What the trigger's block entity saves (Java `writeNbt`/`readNbt`).
#[derive(Clone, Debug, PartialEq)]
pub struct TrapData {
    pub kind: TrapKind,
    pub start_key: i64,
    pub tier: i32,
    pub armed: bool,
    pub disarmed: bool,
    pub spent_at: i32,
    pub rewarded_at: i32,
    pub linked: Vec<[i32; 3]>,
    pub crumbles: Vec<[i32; 3]>,
    pub ladder: Option<[i32; 3]>,
    pub ladder_facing: String,
    pub darts_left: i32,
    pub next_dart: i64,
    pub poison_darts: bool,
    pub drow_poison: bool,
    pub dart_target: Option<u128>,
    pub flame_until: i64,
    pub crumble_at: i64,
    pub rockfall_at: i64,
    pub impact_at: i64,
    pub spikes_until: i64,
    pub spent_time: i64,
    pub faction: Option<String>,
    pub buried: bool,
    pub covering: String,
    pub rubble: Vec<[i32; 3]>,
}

fn get<'a>(c: &'a Compound, key: &str) -> Option<&'a Tag> {
    c.get(&key.into())
}

fn int(c: &Compound, key: &str) -> Option<i32> {
    match get(c, key)? {
        Tag::Int(v) => Some(*v),
        Tag::Short(v) => Some(i32::from(*v)),
        Tag::Byte(v) => Some(i32::from(*v)),
        _ => None,
    }
}

fn long(c: &Compound, key: &str) -> Option<i64> {
    match get(c, key)? {
        Tag::Long(v) => Some(*v),
        Tag::Int(v) => Some(i64::from(*v)),
        _ => None,
    }
}

fn flag(c: &Compound, key: &str) -> Option<bool> {
    match get(c, key)? {
        Tag::Byte(v) => Some(*v != 0),
        Tag::Int(v) => Some(*v != 0),
        _ => None,
    }
}

fn text(c: &Compound, key: &str) -> Option<String> {
    match get(c, key)? {
        Tag::String(s) => Some(s.to_string_lossy()),
        _ => None,
    }
}

fn positions(c: &Compound, key: &str) -> Vec<[i32; 3]> {
    match get(c, key) {
        Some(Tag::List(list)) => list
            .iter()
            .filter_map(|t| match t {
                Tag::IntArray(a) if a.len() == 3 => Some([a[0], a[1], a[2]]),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn put_positions(c: &mut Compound, key: &str, list: &[[i32; 3]]) {
    c.insert(
        key.into(),
        Tag::List(list.iter().map(|p| Tag::IntArray(p.to_vec())).collect()),
    );
}

/// `BlockPos.asLong`.
pub fn pos_as_long([x, y, z]: [i32; 3]) -> i64 {
    ((i64::from(x) & 0x3FF_FFFF) << 38)
        | ((i64::from(z) & 0x3FF_FFFF) << 12)
        | (i64::from(y) & 0xFFF)
}

/// `BlockPos.fromLong`.
pub fn pos_from_long(l: i64) -> [i32; 3] {
    [
        (l >> 38) as i32,
        ((l << 52) >> 52) as i32,
        ((l << 26) >> 38) as i32,
    ]
}

/// `NbtHelper` UUIDs: four ints, most significant first.
fn uuid_tag(u: u128) -> Tag {
    Tag::IntArray(vec![
        (u >> 96) as i32,
        (u >> 64) as i32,
        (u >> 32) as i32,
        u as i32,
    ])
}

fn uuid_of(t: &Tag) -> Option<u128> {
    match t {
        Tag::IntArray(a) if a.len() == 4 => Some(
            a.iter()
                .fold(0u128, |acc, &v| (acc << 32) | u128::from(v as u32)),
        ),
        _ => None,
    }
}

impl TrapData {
    pub fn decode(c: &Compound) -> TrapData {
        // The Java keeps the ladder as a `BlockPos.asLong`; older dungeon pieces wrote an int array.
        let ladder = match get(c, "Ladder") {
            Some(Tag::Long(l)) => Some(pos_from_long(*l)),
            Some(Tag::IntArray(a)) if a.len() == 3 => Some([a[0], a[1], a[2]]),
            _ => None,
        };
        let facing = text(c, "LadderFacing")
            .filter(|f| matches!(f.as_str(), "north" | "south" | "east" | "west"));
        TrapData {
            kind: TrapKind::by_id(&text(c, "Kind").unwrap_or_default()),
            start_key: long(c, "StartKey").unwrap_or(0),
            // The dungeon's current tier (an admin may have changed it), else the one the trap was built with.
            tier: crate::dungeon::resets_and_tier(long(c, "StartKey").unwrap_or(0))
                .map_or_else(|| int(c, "Tier").unwrap_or(1), |(_, tier)| tier),
            armed: flag(c, "Armed").unwrap_or(true),
            disarmed: flag(c, "Disarmed").unwrap_or(false),
            spent_at: int(c, "SpentAt").unwrap_or(0),
            rewarded_at: int(c, "RewardedAt").unwrap_or(0),
            linked: positions(c, "Linked"),
            crumbles: positions(c, "Crumbles"),
            ladder,
            ladder_facing: facing.unwrap_or_else(|| "north".into()),
            darts_left: int(c, "DartsLeft").unwrap_or(0),
            next_dart: long(c, "NextDart").unwrap_or(0),
            poison_darts: flag(c, "PoisonDarts").unwrap_or(false),
            drow_poison: flag(c, "DrowPoison").unwrap_or(false),
            dart_target: get(c, "DartTarget").and_then(uuid_of),
            flame_until: long(c, "FlameUntil").unwrap_or(-1),
            crumble_at: long(c, "CrumbleAt").unwrap_or(-1),
            rockfall_at: long(c, "RockfallAt").unwrap_or(-1),
            impact_at: long(c, "ImpactAt").unwrap_or(-1),
            spikes_until: long(c, "SpikesUntil").unwrap_or(-1),
            spent_time: long(c, "SpentTime").unwrap_or(-1),
            faction: text(c, "Faction"),
            buried: flag(c, "Buried").unwrap_or(false),
            covering: text(c, "Covering")
                .filter(|s| s == "straw")
                .unwrap_or_else(|| "stone".into()),
            rubble: positions(c, "Rubble"),
        }
    }

    /// Writes the fields over `c`, keeping anything else it holds (the id, position).
    pub fn encode(&self, c: &mut Compound) {
        let b = |v: bool| Tag::Byte(i8::from(v));
        c.insert("Kind".into(), Tag::String(self.kind.id().into()));
        c.insert("StartKey".into(), Tag::Long(self.start_key));
        c.insert("Tier".into(), Tag::Int(self.tier));
        c.insert("Armed".into(), b(self.armed));
        c.insert("Disarmed".into(), b(self.disarmed));
        c.insert("SpentAt".into(), Tag::Int(self.spent_at));
        c.insert("RewardedAt".into(), Tag::Int(self.rewarded_at));
        put_positions(c, "Linked", &self.linked);
        put_positions(c, "Crumbles", &self.crumbles);
        match self.ladder {
            Some(l) => {
                c.insert("Ladder".into(), Tag::Long(pos_as_long(l)));
                c.insert(
                    "LadderFacing".into(),
                    Tag::String(self.ladder_facing.as_str().into()),
                );
            }
            None => {
                c.remove(&"Ladder".into());
                c.remove(&"LadderFacing".into());
            }
        }
        c.insert("DartsLeft".into(), Tag::Int(self.darts_left));
        c.insert("NextDart".into(), Tag::Long(self.next_dart));
        c.insert("PoisonDarts".into(), b(self.poison_darts));
        if self.drow_poison {
            c.insert("DrowPoison".into(), b(true));
        }
        match self.dart_target {
            Some(u) => c.insert("DartTarget".into(), uuid_tag(u)),
            None => c.remove(&"DartTarget".into()),
        };
        c.insert("FlameUntil".into(), Tag::Long(self.flame_until));
        c.insert("CrumbleAt".into(), Tag::Long(self.crumble_at));
        c.insert("RockfallAt".into(), Tag::Long(self.rockfall_at));
        c.insert("ImpactAt".into(), Tag::Long(self.impact_at));
        c.insert("SpikesUntil".into(), Tag::Long(self.spikes_until));
        c.insert("SpentTime".into(), Tag::Long(self.spent_time));
        if let Some(f) = &self.faction {
            c.insert("Faction".into(), Tag::String(f.as_str().into()));
        }
        if self.buried {
            c.insert("Buried".into(), b(true));
        }
        if self.covering != "stone" {
            c.insert(
                "Covering".into(),
                Tag::String(self.covering.as_str().into()),
            );
        }
        if !self.rubble.is_empty() {
            put_positions(c, "Rubble", &self.rubble);
        }
    }

    /// No effect still running (darts, flames, a crumbling pit, falling rocks, spikes).
    pub fn idle(&self) -> bool {
        self.darts_left <= 0
            && self.crumble_at < 0
            && self.flame_until < 0
            && self.rockfall_at < 0
            && self.impact_at < 0
            && self.spikes_until < 0
    }

    /// A Kobold Tribes trap outside any dungeon.
    pub fn is_kobold_trap(&self) -> bool {
        self.start_key == 0 && self.faction.as_deref() == Some(KOBOLDS)
    }

    /// Whether `pos` is one of this trap's blocks (besides the trigger).
    pub fn owns(&self, pos: [i32; 3]) -> bool {
        self.linked.contains(&pos) || self.crumbles.contains(&pos)
    }

    /// The dungeon's reset count (its own spend count outside a known dungeon, so it doesn't re-arm).
    pub fn resets(&self) -> i32 {
        crate::dungeon::resets_and_tier(self.start_key).map_or(self.spent_at, |(resets, _)| resets)
    }

    pub fn dc(&self) -> i32 {
        TrapKind::dc(self.tier)
    }
}

/// `state` (as `/setblock` writes it) with property `key` set to `value`, if it has it.
pub fn with_prop(state: &str, key: &str, value: &str) -> Option<String> {
    let (name, props) = state.split_once('[')?;
    let props = props.strip_suffix(']')?;
    let mut found = false;
    let out: Vec<String> = props
        .split(',')
        .map(|kv| match kv.split_once('=') {
            Some((k, _)) if k == key => {
                found = true;
                format!("{k}={value}")
            }
            _ => kv.to_string(),
        })
        .collect();
    found.then(|| format!("{name}[{}]", out.join(",")))
}

/// Property `key` of `state`.
pub fn prop<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    let props = state.split_once('[')?.1.strip_suffix(']')?;
    props.split(',').find_map(|kv| {
        kv.split_once('=')
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v)
    })
}

/// The box over `tiles`, `height` tall, from their tops.
fn above(tiles: &[[i32; 3]], height: f64) -> Option<([f64; 3], [f64; 3])> {
    let mut b: Option<([f64; 3], [f64; 3])> = None;
    for p in tiles {
        let lo = [f64::from(p[0]), f64::from(p[1] + 1), f64::from(p[2])];
        let hi = [lo[0] + 1.0, lo[1] + height, lo[2] + 1.0];
        b = Some(match b {
            None => (lo, hi),
            Some((a, z)) => (
                [a[0].min(lo[0]), a[1].min(lo[1]), a[2].min(lo[2])],
                [z[0].max(hi[0]), z[1].max(hi[1]), z[2].max(hi[2])],
            ),
        });
    }
    b
}

fn grow((lo, hi): ([f64; 3], [f64; 3]), xz: f64) -> ([f64; 3], [f64; 3]) {
    (
        [lo[0] - xz, lo[1], lo[2] - xz],
        [hi[0] + xz, hi[1], hi[2] + xz],
    )
}

fn centre(p: [i32; 3]) -> [f64; 3] {
    [
        f64::from(p[0]) + 0.5,
        f64::from(p[1]) + 0.5,
        f64::from(p[2]) + 0.5,
    ]
}

// ---- registration and the tick -------------------------------------------------------------

static TICKED: Mutex<Vec<[i32; 3]>> = Mutex::new(Vec::new());
/// Traps in loaded chunks: (dimension, pos) and the server tick they last ticked.
type ByTrap<V> = Mutex<Option<HashMap<(String, [i32; 3]), V>>>;

static KNOWN: ByTrap<u64> = Mutex::new(None);

/// Who has spotted or searched out each trap since it was last armed (not saved, as in the Java).
#[derive(Default)]
struct Seen {
    spotted: HashSet<u128>,
    searched: HashSet<u128>,
}

static SEEN: ByTrap<Seen> = Mutex::new(None);

fn seen<R>(dim: &str, pos: [i32; 3], f: impl FnOnce(&mut Seen) -> R) -> R {
    let mut all = SEEN.lock().unwrap();
    f(all
        .get_or_insert_with(HashMap::new)
        .entry((dim.to_string(), pos))
        .or_default())
}

fn forget_seen(dim: &str, pos: [i32; 3]) {
    if let Some(all) = SEEN.lock().unwrap().as_mut() {
        all.remove(&(dim.to_string(), pos));
    }
}

struct Particles {
    block: ParticleKey,
    falling_dust: ParticleKey,
    flame: ParticleKey,
}

static PARTICLES: OnceLock<Particles> = OnceLock::new();

/// The trigger's block entity type, its tick and the use part of every trap tile (from `Hooks::register`).
pub fn register(r: &mut dyn Registrar) {
    let kind = r
        .block_entity_type(TRAP_TRIGGER)
        .blocks(&[TRAP_TRIGGER])
        .build();
    let _ = r.block_entity_part(&kind, TrapTicker);
    for id in [TRAP_TRIGGER, FLAME_VENT, CRUMBLING_FLOOR, SPIKE_TRAP] {
        crate::blocks::on_block(r, id, TrapTile);
    }
    let _ = PARTICLES.set(Particles {
        block: r.particle_key("minecraft:block"),
        falling_dust: r.particle_key("minecraft:falling_dust"),
        flame: r.particle_key("minecraft:flame"),
    });
    crate::d20::lockpicking::set_dungeon_dc(lock_dc);
    crate::d20::lockpicking::on_spring(needle_spring);
    perception::register_provider(provider);
}

struct TrapTicker;

#[mod_api::horizon_part]
impl mod_api::BlockPart for TrapTicker {}

#[mod_api::horizon_part]
impl mod_api::BlockEntityPart for TrapTicker {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, _host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        TICKED.lock().unwrap().push(event.pos);
        *event.reply = BlockEntityTickReply::Unchanged;
    }
}

/// Sneak-use with an empty hand on any of a trap's tiles (`TrapDisarm.onUse`).
struct TrapTile;

#[mod_api::horizon_part]
impl mod_api::BlockPart for TrapTile {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        if click.side != mod_api::LogicalSide::Server || click.hand != mod_api::Hand::Main {
            return None;
        }
        let player = host.player(click.player)?;
        let e = player.entity();
        if player.is_spectator(host) == Some(true) || e.is_shift_key_down(host) != Some(true) {
            return None;
        }
        let level = e.level(host)?;
        let owner = owner_of(host, level, click.pos)?;
        let trap = Disarmable::load(host, owner)?;
        if trap.kind == TrapKind::Needle {
            return None;
        }
        crate::d20::traps::on_use(host, player, &trap).then_some(InteractionResult::Consume)
    }
}

/// Runs the traps that ticked (call at the end of each server tick).
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let ticked = std::mem::take(&mut *TICKED.lock().unwrap());
    let levels = host.levels().list_levels();
    let mut run = Vec::new();
    for pos in ticked {
        // The tick doesn't say which level; it's the one where the trigger stands with its entity.
        let found = levels.iter().copied().find(|l| {
            l.block(host, pos)
                .is_some_and(|b| b.id(host) == TRAP_TRIGGER)
                && host.block_entity(*l, pos).is_some()
        });
        let Some(level) = found else { continue };
        let Some(dim) = level.dimension().id(host) else {
            continue;
        };
        KNOWN
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert((dim.clone(), pos), tick);
        run.push(TrapRef { level, dim, pos });
    }
    if let Some(known) = KNOWN.lock().unwrap().as_mut() {
        known.retain(|_, last| tick.saturating_sub(*last) <= FORGET_TICKS);
    }
    for trap in run {
        trap.tick(host);
    }
}

/// The trap at `pos` or owning it (a vent, crumbling tile, launcher or trapped chest's needle).
pub fn owner_of(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<TrapRef> {
    let dim = level.dimension().id(host)?;
    if level
        .block(host, pos)
        .is_some_and(|b| b.id(host) == TRAP_TRIGGER)
    {
        return Some(TrapRef { level, dim, pos });
    }
    for (_, at) in known_near(&dim, pos, [5, 3, 5], [5, 1, 5]) {
        let trap = TrapRef {
            level,
            dim: dim.clone(),
            pos: at,
        };
        if trap.load(host).is_some_and(|d| d.owns(pos)) {
            return Some(trap);
        }
    }
    None
}

/// Known traps of `dim` in the box `pos - below .. pos + above`, nearest first.
fn known_near(dim: &str, pos: [i32; 3], below: [i32; 3], up: [i32; 3]) -> Vec<(i64, [i32; 3])> {
    let known = KNOWN.lock().unwrap();
    let mut out: Vec<(i64, [i32; 3])> = known
        .iter()
        .flat_map(|m| m.keys())
        .filter(|(d, p)| {
            d == dim && (0..3).all(|i| p[i] >= pos[i] - below[i] && p[i] <= pos[i] + up[i])
        })
        .map(|(_, p)| {
            let d2 = (0..3).map(|i| i64::from(p[i] - pos[i]).pow(2)).sum();
            (d2, *p)
        })
        .collect();
    out.sort();
    out
}

// ---- the Trapmaker's job list (Java `KoboldTraps`) ------------------------------------------

/// Spent or disarmed kobold traps outside a dungeon, by dimension: each marks itself once a second while its chunk is
/// loaded, so a Kobold Trapmaker finds the nearest one without scanning blocks. Kept in memory only.
static SPENT: Mutex<Option<HashMap<String, HashSet<[i32; 3]>>>> = Mutex::new(None);

fn mark_spent(dim: &str, pos: [i32; 3]) {
    SPENT
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .entry(dim.to_string())
        .or_default()
        .insert(pos);
}

fn clear_spent(dim: &str, pos: [i32; 3]) {
    if let Some(set) = SPENT.lock().unwrap().as_mut().and_then(|m| m.get_mut(dim)) {
        set.remove(&pos);
    }
}

/// Whether the trap at `pos` ticked lately (its chunk is loaded).
fn loaded(dim: &str, pos: [i32; 3]) -> bool {
    KNOWN
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&(dim.to_string(), pos)))
}

/// Spent or disarmed kobold traps of `level` within `range` blocks of `from` (horizontally; 8 up or down), nearest
/// first (`KoboldTraps.needingRepair`). Loaded positions whose trap is gone or armed again are dropped.
pub fn needing_repair(
    host: &dyn ServerHost,
    level: LevelRef,
    from: [i32; 3],
    range: f64,
) -> Vec<TrapRef> {
    let Some(dim) = level.dimension().id(host) else {
        return Vec::new();
    };
    let positions: Vec<[i32; 3]> = SPENT
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&dim))
        .map(|s| s.iter().copied().collect())
        .unwrap_or_default();
    let mut found = Vec::new();
    for pos in positions {
        if !loaded(&dim, pos) {
            continue;
        }
        let trap = TrapRef {
            level,
            dim: dim.clone(),
            pos,
        };
        match trap.load(host) {
            Some(d) if !d.armed && d.is_kobold_trap() => {}
            _ => {
                clear_spent(&dim, pos);
                continue;
            }
        }
        let (dx, dz) = (f64::from(pos[0] - from[0]), f64::from(pos[2] - from[2]));
        if dx * dx + dz * dz <= range * range && (pos[1] - from[1]).abs() <= 8 {
            found.push(trap);
        }
    }
    let d2 = |p: [i32; 3]| {
        (0..3)
            .map(|i| i64::from(p[i] - from[i]).pow(2))
            .sum::<i64>()
    };
    found.sort_by_key(|t| d2(t.pos));
    found
}

// ---- one trap ------------------------------------------------------------------------------

/// A trap trigger in a level.
#[derive(Clone, Debug)]
pub struct TrapRef {
    pub level: LevelRef,
    pub dim: String,
    pub pos: [i32; 3],
}

impl TrapRef {
    pub fn load(&self, host: &dyn ServerHost) -> Option<TrapData> {
        host.block_entity(self.level, self.pos)?
            .data(host)
            .map(|c| TrapData::decode(&c))
    }

    /// Still a spent or disarmed kobold trap (a Trapmaker's job).
    pub fn needs_repair(&self, host: &dyn ServerHost) -> bool {
        self.load(host)
            .is_some_and(|d| !d.armed && d.is_kobold_trap())
    }

    /// Where a Trapmaker stands to fix it: the middle of its rubble, else of the tiles over its spike strips, else
    /// over the trigger (`KoboldRearmGoal.workSpot`).
    pub fn work_spot(&self, host: &dyn ServerHost, d: &TrapData) -> [f64; 3] {
        let mut tiles = d.rubble.clone();
        if tiles.is_empty() {
            tiles = d
                .linked
                .iter()
                .filter(|&&p| self.block(host, p) == SPIKE_TRAP)
                .map(|p| [p[0], p[1] + 1, p[2]])
                .collect();
        }
        if tiles.is_empty() {
            tiles.push([self.pos[0], self.pos[1] + 1, self.pos[2]]);
        }
        let n = tiles.len() as f64;
        let sum = tiles.iter().fold([0.0; 3], |a, p| {
            [
                a[0] + f64::from(p[0]) + 0.5,
                a[1] + f64::from(p[1]),
                a[2] + f64::from(p[2]) + 0.5,
            ]
        });
        [sum[0] / n, sum[1] / n, sum[2] / n]
    }

    fn save(&self, host: &mut dyn ServerHost, data: &TrapData) {
        let Some(be) = host.block_entity(self.level, self.pos) else {
            return;
        };
        let Some(mut c) = be.data(host) else { return };
        data.encode(&mut c);
        let _ = be.replace_data(host, c);
    }

    fn now(&self, host: &dyn ServerHost) -> i64 {
        self.level.game_time(host).unwrap_or(0)
    }

    fn block(&self, host: &dyn ServerHost, pos: [i32; 3]) -> String {
        self.level
            .block(host, pos)
            .map(|b| b.id(host))
            .unwrap_or_default()
    }

    fn state(&self, host: &dyn ServerHost, pos: [i32; 3]) -> Option<String> {
        self.level
            .block_state(host, pos)
            .and_then(|s| host.block_state_string(s))
    }

    fn set(&self, host: &mut dyn ServerHost, pos: [i32; 3], state: &str) {
        if let Some(s) = host.block_state_id(state) {
            let _ = self
                .level
                .set_block(host, pos, s, crate::blocks::notify_all());
        }
    }

    fn set_prop(&self, host: &mut dyn ServerHost, pos: [i32; 3], key: &str, value: &str) {
        if let Some(state) = self.state(host, pos)
            && prop(&state, key) != Some(value)
            && let Some(new) = with_prop(&state, key, value)
        {
            self.set(host, pos, &new);
        }
    }

    fn sound(&self, host: &mut dyn ServerHost, at: [i32; 3], sound: &str, volume: f32, pitch: f32) {
        self.level
            .play_sound(host, sound, centre(at), SoundSource::Blocks, volume, pitch);
    }

    fn particles(
        &self,
        host: &mut dyn ServerHost,
        key: Option<ParticleKey>,
        state: Option<&str>,
        at: [f64; 3],
        spread: [f64; 3],
        count: i32,
    ) {
        let Some(key) = key else { return };
        let state = state.and_then(|s| host.block_state_id(s));
        self.level.send_particles(
            host,
            &ParticleOptions::simple(key),
            state,
            at,
            spread,
            0.0,
            count,
        );
    }

    fn tick(&self, host: &mut dyn ServerHost) {
        let Some(mut d) = self.load(host) else { return };
        let before = d.clone();
        let now = self.now(host);
        self.run_effects(host, &mut d, now);
        if d.armed {
            if d.kind != TrapKind::Needle && now % 2 == 0 {
                self.check_pressure(host, &mut d);
            }
            if now % 10 == 0 {
                self.show_to_spotters(host, &d);
            }
        } else if now % 20 == 0 && d.idle() {
            if d.resets() != d.spent_at {
                self.rearm(host, &mut d, "dungeon reset");
            } else if d.start_key == 0 {
                self.rearm_outside_dungeon(host, &mut d, now);
            }
        }
        if d != before {
            self.save(host, &d);
        }
    }

    /// A spent or disarmed trap outside a dungeon: spike strips reset themselves; kobold traps re-arm when a kobold
    /// is near.
    fn rearm_outside_dungeon(&self, host: &mut dyn ServerHost, d: &mut TrapData, now: i64) {
        if d.spent_time < 0 {
            d.spent_time = now;
        }
        let since = now - d.spent_time;
        if !d.disarmed && d.kind == TrapKind::Spikes && since >= SPIKE_RESET_TICKS {
            self.rearm(host, d, "the spikes reset");
            return;
        }
        if !d.is_kobold_trap() {
            return;
        }
        mark_spent(&self.dim, self.pos);
        if !d.disarmed && since >= KOBOLD_REARM_TICKS && self.kobold_near(host) {
            log::info!(
                "[Trap] kobold rearm {} at {:?} (kobolds nearby)",
                d.kind.id(),
                self.pos
            );
            self.rearm(host, d, "kobolds nearby");
        }
    }

    fn kobold_near(&self, host: &dyn ServerHost) -> bool {
        let c = centre(self.pos);
        let r = KOBOLD_REARM_RANGE;
        let min = [c[0] - r, c[1] - r, c[2] - r];
        let max = [c[0] + r, c[1] + r, c[2] + r];
        self.level
            .entities_in(host, min, max)
            .unwrap_or_default()
            .into_iter()
            .any(|e| {
                is_kobold(host, e) && host.living(e).and_then(|l| l.alive(host)).unwrap_or(false)
            })
    }

    /// The trigger and every tile that sets it off.
    fn pressure_tiles(&self, host: &dyn ServerHost, d: &TrapData) -> Vec<[i32; 3]> {
        let mut tiles = Vec::new();
        if !d.buried {
            tiles.push(self.pos);
        }
        for &p in &d.linked {
            match self.block(host, p).as_str() {
                FLAME_VENT | SPIKE_TRAP => tiles.push(p),
                KOBOLD_TRIPLINE => tiles.push([p[0], p[1] - 1, p[2]]),
                _ => {}
            }
        }
        for &p in &d.crumbles {
            if self.block(host, p) == CRUMBLING_FLOOR {
                tiles.push(p);
            }
        }
        tiles
    }

    fn check_pressure(&self, host: &mut dyn ServerHost, d: &mut TrapData) {
        let tiles = self.pressure_tiles(host, d);
        let Some((min, max)) = above(&tiles, 0.5) else {
            return;
        };
        for e in self.level.entities_in(host, min, max).unwrap_or_default() {
            if !can_set_off(host, e) || spares(host, d, e) {
                continue;
            }
            let Some(at) = e.position(host) else { continue };
            let under = [
                at[0].floor() as i32,
                (at[1] - 0.05).floor() as i32,
                at[2].floor() as i32,
            ];
            let grounded =
                e.on_ground(host) == Some(true) || at[1] - f64::from(under[1] + 1) < 0.05;
            if tiles.contains(&under) && grounded {
                self.trigger(host, d, Some(e));
                return;
            }
        }
    }

    /// Sets the trap off (`cause` stepped on it, shot it or failed to disarm it). Nothing if it isn't armed.
    pub fn trigger(&self, host: &mut dyn ServerHost, d: &mut TrapData, cause: Option<EntityRef>) {
        if !d.armed {
            return;
        }
        let now = self.now(host);
        self.spend(host, d, false, now);
        let who = cause
            .and_then(|e| e.name(host))
            .unwrap_or_else(|| "nothing".into());
        log::info!(
            "[Trap] {} trap at {:?} set off by {who} (tier {}, DC {})",
            d.kind.id(),
            self.pos,
            d.tier,
            d.dc()
        );
        self.sound(
            host,
            self.pos,
            "minecraft:block.stone_pressure_plate.click_on",
            0.8,
            0.6,
        );
        match d.kind {
            TrapKind::Dart => self.start_darts(host, d, cause, now),
            TrapKind::Flame => self.flames(host, d, now),
            TrapKind::Pit => {
                d.crumble_at = now + CRUMBLE_DELAY;
                self.sound(
                    host,
                    self.pos,
                    "minecraft:block.pointed_dripstone.break",
                    1.0,
                    0.6,
                );
                let key = PARTICLES.get().map(|p| p.block);
                for &p in &d.crumbles {
                    let state = self.state(host, p);
                    let at = [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]) + 1.0,
                        f64::from(p[2]) + 0.5,
                    ];
                    self.particles(host, key, state.as_deref(), at, [0.3, 0.05, 0.3], 6);
                }
            }
            TrapKind::Needle => {
                if let Some(victim) = cause.filter(|e| host.living(*e).is_some()) {
                    self.needle(host, d, victim);
                }
            }
            TrapKind::Rockfall => {
                d.rockfall_at = now + ROCKFALL_DELAY;
                self.sound(host, self.pos, "minecraft:block.gravel.break", 1.5, 0.5);
                self.sound(host, self.pos, "minecraft:block.grindstone.use", 0.8, 0.4);
            }
            TrapKind::Spikes => self.spikes(host, d, now),
        }
    }

    /// Spent (false) or disarmed (true): no longer armed until it re-arms.
    fn spend(&self, host: &mut dyn ServerHost, d: &mut TrapData, disarm: bool, now: i64) {
        d.armed = false;
        d.disarmed = disarm;
        d.spent_at = d.resets();
        d.spent_time = now;
        self.set_prop(host, self.pos, "armed", "false");
        forget_seen(&self.dim, self.pos);
    }

    /// Loads it, arms it again ([`TrapRef::rearm`]) and saves it.
    pub fn rearm_saved(&self, host: &mut dyn ServerHost, why: &str) {
        if let Some(mut d) = self.load(host) {
            self.rearm(host, &mut d, why);
            self.save(host, &d);
        }
    }

    /// Arms it again: puts back a pit's floor, clears a rockfall's rubble, puts out the vents.
    pub fn rearm(&self, host: &mut dyn ServerHost, d: &mut TrapData, why: &str) {
        d.armed = true;
        d.disarmed = false;
        d.darts_left = 0;
        d.crumble_at = -1;
        d.flame_until = -1;
        d.rockfall_at = -1;
        d.impact_at = -1;
        d.spikes_until = -1;
        forget_seen(&self.dim, self.pos);
        let floor = format!("{CRUMBLING_FLOOR}[covering={}]", d.covering);
        for &p in &d.crumbles {
            if self.block(host, p) != CRUMBLING_FLOOR {
                self.set(host, p, &floor);
            }
        }
        for &p in &d.rubble {
            if self.block(host, p) == COLLAPSED_RUBBLE {
                self.set(host, p, "minecraft:air");
            }
        }
        self.set_linked(host, d, FLAME_VENT, "lit", "false");
        self.set_linked(host, d, SPIKE_TRAP, "extended", "false");
        clear_spent(&self.dim, self.pos);
        self.set_prop(host, self.pos, "armed", "true");
        log::info!(
            "[Trap] {} trap at {:?} re-armed ({why})",
            d.kind.id(),
            self.pos
        );
    }

    fn set_linked(
        &self,
        host: &mut dyn ServerHost,
        d: &TrapData,
        block: &str,
        key: &str,
        value: &str,
    ) {
        for &p in &d.linked {
            if self.block(host, p) == block {
                self.set_prop(host, p, key, value);
            }
        }
    }

    fn run_effects(&self, host: &mut dyn ServerHost, d: &mut TrapData, now: i64) {
        if d.rockfall_at >= 0 {
            if now >= d.rockfall_at {
                d.rockfall_at = -1;
                self.drop_rocks(host, d);
                d.impact_at = now + ROCKFALL_IMPACT;
            } else {
                self.rumble(host, d);
            }
        }
        if d.impact_at >= 0 && now >= d.impact_at {
            d.impact_at = -1;
            self.rockfall(host, d, now);
        }
        if d.spikes_until >= 0 && now >= d.spikes_until {
            d.spikes_until = -1;
            self.set_linked(host, d, SPIKE_TRAP, "extended", "false");
            self.sound(host, self.pos, "minecraft:block.piston.contract", 0.6, 1.4);
        }
        if d.darts_left > 0 && now >= d.next_dart {
            self.fire_dart(host, d);
            d.darts_left -= 1;
            d.next_dart = now + DART_INTERVAL;
        }
        if d.flame_until >= 0 {
            if now >= d.flame_until {
                d.flame_until = -1;
                self.set_linked(host, d, FLAME_VENT, "lit", "false");
            } else if now % 2 == 0 {
                let key = PARTICLES.get().map(|p| p.flame);
                for &p in &d.linked {
                    if self.block(host, p) == FLAME_VENT {
                        let at = [
                            f64::from(p[0]) + 0.5,
                            f64::from(p[1]) + 1.2,
                            f64::from(p[2]) + 0.5,
                        ];
                        self.particles(host, key, None, at, [0.2, 0.5, 0.2], 8);
                    }
                }
            }
        }
        if d.crumble_at >= 0 && now >= d.crumble_at {
            d.crumble_at = -1;
            self.open_pit(host, d);
        }
    }

    /// The living things in a box that a trap's effect can reach.
    fn victims(
        &self,
        host: &mut dyn ServerHost,
        d: &TrapData,
        b: ([f64; 3], [f64; 3]),
        spare_kobolds: bool,
    ) -> Vec<EntityRef> {
        let mut out = Vec::new();
        for e in self.level.entities_in(host, b.0, b.1).unwrap_or_default() {
            let Some(living) = host.living(e) else {
                continue;
            };
            if !living.alive(host).unwrap_or(false) || creative_or_spectator(host, e) {
                continue;
            }
            if spare_kobolds && d.faction.as_deref() == Some(KOBOLDS) && is_kobold(host, e) {
                continue;
            }
            out.push(e);
        }
        out
    }

    fn save_vs(
        &self,
        host: &mut dyn ServerHost,
        d: &TrapData,
        victim: EntityRef,
        ability: Ability,
        what: &str,
        halves: bool,
    ) -> saves::SaveResult {
        let creature = Creature::of(host, victim);
        let mut b = saves::of(creature, ability, d.dc())
            .label(format!("save.dndclasses.trap.{what}"))
            .exposure(&exposure_key(self.pos), what, 40)
            .tags(if what == "needle" {
                &["trap", "poison"][..]
            } else {
                &["trap"][..]
            });
        if halves {
            b = b.halves_damage();
        }
        // The flame save has no messages of its own (the Java's).
        if what != "flame" {
            b = b
                .on_success(format!("save.dndclasses.trap.{what}.success"))
                .on_failure(format!("save.dndclasses.trap.{what}.failure"));
        }
        b.roll(host)
    }

    // ---- darts

    fn start_darts(
        &self,
        host: &mut dyn ServerHost,
        d: &mut TrapData,
        cause: Option<EntityRef>,
        now: i64,
    ) {
        let mut target = cause.filter(|e| host.living(*e).is_some());
        if target.is_none() {
            let c = [
                f64::from(self.pos[0]) + 0.5,
                f64::from(self.pos[1]) + 1.0,
                f64::from(self.pos[2]) + 0.5,
            ];
            let min = [
                f64::from(self.pos[0]) - 4.0,
                f64::from(self.pos[1]) - 4.0,
                f64::from(self.pos[2]) - 4.0,
            ];
            let max = [min[0] + 9.0, min[1] + 9.0, min[2] + 9.0];
            let mut best: Option<(f64, EntityRef)> = None;
            for e in self.level.entities_in(host, min, max).unwrap_or_default() {
                if host.living(e).and_then(|l| l.alive(host)) != Some(true) {
                    continue;
                }
                let Some(at) = e.position(host) else { continue };
                let d2 = (0..3).map(|i| (at[i] - c[i]).powi(2)).sum::<f64>();
                if best.is_none_or(|(b, _)| d2 < b) {
                    best = Some((d2, e));
                }
            }
            target = best.map(|(_, e)| e);
        }
        d.dart_target = target.and_then(|e| e.uuid(host));
        d.poison_darts = true;
        if let Some(t) = target {
            if d.drow_poison {
                // `DrowPoison.afflict(target, DrowSaves.DROW_POISON)`: the drow's CON save.
                use crate::entities::underdark::drow;
                drow::afflict(host, t, None, drow::POISON_DC);
                d.poison_darts = false;
            } else {
                d.poison_darts = self
                    .save_vs(host, d, t, Ability::Dex, "dart", false)
                    .failed();
            }
        }
        d.darts_left = DARTS;
        d.next_dart = now;
    }

    fn fire_dart(&self, host: &mut dyn ServerHost, d: &TrapData) {
        let c = centre(self.pos);
        let target = d
            .dart_target
            .and_then(|u| host.entity_by_uuid(EntityUuid(u)));
        let aim = target
            .filter(|e| host.living(*e).and_then(|l| l.alive(host)) == Some(true))
            .and_then(|e| {
                let at = e.position(host)?;
                let height = e.dimensions(host).map_or(1.8, |dims| dims[1]);
                let d2 = (0..3).map(|i| (at[i] - c[i]).powi(2)).sum::<f64>();
                (d2 < 16.0 * 16.0).then_some([at[0], at[1] + height * 0.6, at[2]])
            })
            .unwrap_or([c[0], c[1] + 1.0, c[2]]);
        for &launcher in &d.linked {
            let Some(state) = self.state(host, launcher) else {
                continue;
            };
            if !state.starts_with(DART_LAUNCHER) {
                continue;
            }
            let (fx, fz) = match prop(&state, "facing").unwrap_or("north") {
                "south" => (0.0, 1.0),
                "east" => (1.0, 0.0),
                "west" => (-1.0, 0.0),
                _ => (0.0, -1.0),
            };
            let lc = centre(launcher);
            let from = [lc[0] + fx * 0.7, lc[1], lc[2] + fz * 0.7];
            let motion = dart_motion(from, aim);
            let mut nbt = Compound::new();
            nbt.insert(
                "Motion".into(),
                Tag::List(motion.iter().map(|v| Tag::Double(v.to_bits())).collect()),
            );
            nbt.insert(
                "damage".into(),
                Tag::Double((1.0 + 0.67 * f64::from(d.tier - 1)).to_bits()),
            );
            nbt.insert("pickup".into(), Tag::Byte(0));
            nbt.insert("Tags".into(), Tag::List(vec![Tag::String(DART_TAG.into())]));
            if d.poison_darts {
                let mut poison = Compound::new();
                poison.insert("id".into(), Tag::String("minecraft:poison".into()));
                poison.insert("duration".into(), Tag::Int(POISON_DART_TICKS));
                poison.insert("amplifier".into(), Tag::Byte(0));
                let mut contents = Compound::new();
                contents.insert(
                    "custom_effects".into(),
                    Tag::List(vec![Tag::Compound(poison)]),
                );
                let mut components = Compound::new();
                components.insert("minecraft:potion_contents".into(), Tag::Compound(contents));
                let mut item = Compound::new();
                item.insert("id".into(), Tag::String("minecraft:tipped_arrow".into()));
                item.insert("count".into(), Tag::Int(1));
                item.insert("components".into(), Tag::Compound(components));
                nbt.insert("item".into(), Tag::Compound(item));
            }
            let _ = host.summon(&self.dim, "minecraft:arrow", from, nbt);
            self.sound(host, launcher, "minecraft:block.dispenser.launch", 1.0, 1.4);
        }
    }

    // ---- flames

    fn flames(&self, host: &mut dyn ServerHost, d: &mut TrapData, now: i64) {
        d.flame_until = now + FLAME_TICKS;
        self.set_linked(host, d, FLAME_VENT, "lit", "true");
        self.sound(host, self.pos, "minecraft:item.firecharge.use", 1.2, 0.8);
        let mut row = vec![self.pos];
        row.extend(
            d.linked
                .iter()
                .copied()
                .filter(|p| self.block(host, *p) == FLAME_VENT),
        );
        let base = 4.0 + 2.0 * (d.tier - 1) as f32;
        let Some(b) = above(&row, 2.5) else { return };
        for victim in self.victims(host, d, grow(b, 0.3), false) {
            let save = self.save_vs(host, d, victim, Ability::Dex, "flame", true);
            let damage = save.damage(base);
            log::info!(
                "[Trap] flame hits {} for {damage} ({})",
                name(host, victim),
                if save.succeeded() {
                    "saved, half"
                } else {
                    "failed save, full"
                }
            );
            let _ = victim.hurt(host, DAMAGE, damage, None, None);
            if save.failed() {
                let _ = victim.set_remaining_fire_ticks(host, FIRE_TICKS);
            }
        }
    }

    // ---- pit

    fn open_pit(&self, host: &mut dyn ServerHost, d: &TrapData) {
        let safe = [
            f64::from(self.pos[0]) + 0.5,
            f64::from(self.pos[1] + 1),
            f64::from(self.pos[2]) + 0.5,
        ];
        if let Some(b) = above(&d.crumbles, 1.0) {
            for victim in self.victims(host, d, b, false) {
                if self
                    .save_vs(host, d, victim, Ability::Dex, "pit", false)
                    .succeeded()
                {
                    let rot = victim.rotation(host);
                    victim.teleport_to(host, safe, rot);
                    let _ = victim.reset_fall_distance(host);
                    log::info!("[Trap] {} catches the edge of the pit", name(host, victim));
                } else {
                    log::info!("[Trap] {} falls into the pit", name(host, victim));
                }
            }
        }
        let key = PARTICLES.get().map(|p| p.block);
        for &p in &d.crumbles {
            if self.block(host, p) != CRUMBLING_FLOOR {
                continue;
            }
            let was = self.state(host, p);
            self.particles(host, key, was.as_deref(), centre(p), [0.3; 3], 20);
            let now = if Some(p) == d.ladder {
                format!("minecraft:ladder[facing={}]", d.ladder_facing)
            } else {
                "minecraft:air".to_string()
            };
            self.set(host, p, &now);
        }
        self.sound(host, self.pos, "minecraft:block.gravel.break", 1.2, 0.5);
    }

    // ---- rockfall

    fn ceiling(&self, host: &dyn ServerHost, d: &TrapData) -> Vec<[i32; 3]> {
        d.linked
            .iter()
            .copied()
            .filter(|p| self.block(host, *p) == LOOSE_CEILING)
            .collect()
    }

    /// Dust trickling from the loose ceiling while it rumbles.
    fn rumble(&self, host: &mut dyn ServerHost, d: &TrapData) {
        let key = PARTICLES.get().map(|p| p.falling_dust);
        for p in self.ceiling(host, d) {
            let at = [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]) - 0.05,
                f64::from(p[2]) + 0.5,
            ];
            self.particles(
                host,
                key,
                Some("minecraft:andesite"),
                at,
                [0.4, 0.0, 0.4],
                2,
            );
        }
    }

    /// The rocks break loose: rubble falls from under every loose ceiling block.
    // TODO(horizon-api): no `setDestroyedOnLanding` for a falling block; the rubble lands as a block.
    fn drop_rocks(&self, host: &mut dyn ServerHost, d: &TrapData) {
        let key = PARTICLES.get().map(|p| p.block);
        let rock = host.block_state_id(&format!("{COLLAPSED_RUBBLE}[layers=1]"));
        for p in self.ceiling(host, d) {
            let state = self.state(host, p);
            let at = [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]) - 0.2,
                f64::from(p[2]) + 0.5,
            ];
            self.particles(host, key, state.as_deref(), at, [0.4, 0.1, 0.4], 10);
            let below = [p[0], p[1] - 1, p[2]];
            if self.block(host, below).ends_with(":air")
                && let Some(rock) = rock
            {
                let at = [
                    f64::from(below[0]) + 0.5,
                    f64::from(below[1]),
                    f64::from(below[2]) + 0.5,
                ];
                host.spawn_falling_block(&self.dim, rock, at, [0.0; 3], {
                    let mut f = Falling::default();
                    f.drop_item = false;
                    f
                });
            }
        }
        let up = [self.pos[0], self.pos[1] + 2, self.pos[2]];
        self.sound(host, up, "minecraft:entity.generic.explode", 0.6, 0.6);
        self.sound(host, up, "minecraft:block.stone.break", 1.5, 0.5);
    }

    /// Everyone under the loose ceiling is hit; rubble is left on the floor.
    fn rockfall(&self, host: &mut dyn ServerHost, d: &TrapData, now: i64) {
        let ceiling = self.ceiling(host, d);
        let mut b: Option<([f64; 3], [f64; 3])> = None;
        for t in &d.rubble {
            let top = ceiling
                .iter()
                .find(|c| c[0] == t[0] && c[2] == t[2])
                .map_or(t[1] + 3, |c| c[1]);
            let lo = [f64::from(t[0]), f64::from(t[1]), f64::from(t[2])];
            let hi = [lo[0] + 1.0, f64::from(top), lo[2] + 1.0];
            b = Some(match b {
                None => (lo, hi),
                Some((a, z)) => (
                    [a[0].min(lo[0]), a[1].min(lo[1]), a[2].min(lo[2])],
                    [z[0].max(hi[0]), z[1].max(hi[1]), z[2].max(hi[2])],
                ),
            });
        }
        let base = 4.0 + 2.0 * d.tier as f32;
        if let Some(b) = b {
            for victim in self.victims(host, d, b, true) {
                let save = self.save_vs(host, d, victim, Ability::Dex, "rockfall", true);
                let damage = save.damage(base);
                log::info!("[Trap] rockfall hits {} for {damage}", name(host, victim));
                let _ = victim.hurt(host, DAMAGE, damage, None, None);
                if save.failed() && host.living(victim).and_then(|l| l.alive(host)) == Some(true) {
                    let creature = Creature::of(host, victim);
                    conditions::of(creature, Condition::Prone)
                        .key("rockfall")
                        .source_name_key("trap.dndclasses.rockfall")
                        .ticks(ROCKFALL_PRONE_TICKS)
                        .apply(host);
                }
            }
        }
        for (i, &t) in d.rubble.iter().enumerate() {
            if self.block(host, t).ends_with(":air") {
                let layers = 1
                    + (crate::world::layout::desolation::hash3(t[0], t[1], t[2]) ^ now ^ i as i64)
                        .rem_euclid(3);
                self.set(host, t, &format!("{COLLAPSED_RUBBLE}[layers={layers}]"));
            }
        }
        let up = [self.pos[0], self.pos[1] + 1, self.pos[2]];
        self.sound(host, up, "minecraft:block.gravel.fall", 1.5, 0.6);
    }

    // ---- spikes

    fn spikes(&self, host: &mut dyn ServerHost, d: &mut TrapData, now: i64) {
        d.spikes_until = now + SPIKE_TICKS;
        self.set_linked(host, d, SPIKE_TRAP, "extended", "true");
        self.sound(host, self.pos, "minecraft:block.piston.extend", 1.0, 1.6);
        self.sound(host, self.pos, "minecraft:item.trident.hit", 1.0, 0.8);
        let tiles: Vec<[i32; 3]> = d
            .linked
            .iter()
            .copied()
            .filter(|p| self.block(host, *p) == SPIKE_TRAP)
            .collect();
        let Some(b) = above(&tiles, 1.5) else { return };
        let base = 3.0 + d.tier as f32;
        for victim in self.victims(host, d, grow(b, 0.2), true) {
            let save = self.save_vs(host, d, victim, Ability::Dex, "spikes", true);
            let damage = save.damage(base);
            log::info!("[Trap] spikes hit {} for {damage}", name(host, victim));
            let _ = victim.hurt(host, DAMAGE, damage, None, None);
            if save.failed() {
                effect(host, victim, "minecraft:slowness", SPIKE_SLOW_TICKS, 1);
            }
        }
    }

    // ---- needle

    fn needle(&self, host: &mut dyn ServerHost, d: &TrapData, victim: EntityRef) {
        let save = self.save_vs(host, d, victim, Ability::Con, "needle", false);
        let ticks = if save.succeeded() {
            NEEDLE_POISON_TICKS / 2
        } else {
            NEEDLE_POISON_TICKS
        };
        log::info!(
            "[Trap] needle jabs {} for {NEEDLE_DAMAGE} + Poison II {ticks} ticks",
            name(host, victim)
        );
        let _ = victim.hurt(host, DAMAGE, NEEDLE_DAMAGE, None, None);
        effect(host, victim, "minecraft:poison", ticks, 1);
        self.sound(
            host,
            [self.pos[0], self.pos[1] + 1, self.pos[2]],
            "minecraft:entity.bee.sting",
            1.0,
            1.2,
        );
        if let Some(uuid) = victim.uuid(host)
            && let Some(p) = host.player(uuid)
            && victim.kind(host).map(|k| k.id(host)).as_deref() == Some("minecraft:player")
        {
            let _ = p.action_bar(host, Text::translate("trap.dndclasses.needle.jab", vec![]));
        }
    }

    // ---- spotting

    fn show_to_spotters(&self, host: &mut dyn ServerHost, d: &TrapData) {
        let c = centre(self.pos);
        let outline = if d.kind == TrapKind::Needle {
            d.linked.clone()
        } else {
            self.pressure_tiles(host, d)
        };
        for player in self.level.online_players(host).unwrap_or_default() {
            let e = player.entity();
            if player.is_spectator(host) == Some(true)
                || host.living(e).and_then(|l| l.alive(host)) != Some(true)
            {
                continue;
            }
            let Some(at) = e.position(host) else { continue };
            if (0..3).map(|i| (at[i] - c[i]).powi(2)).sum::<f64>() > SPOT_RANGE * SPOT_RANGE {
                continue;
            }
            if !self.spotted_by(host, d, player) {
                continue;
            }
            for &tile in &outline {
                perception::mark_block(host, player, tile, Mark::Outline, MARK_TICKS);
            }
            if seen(&self.dim, self.pos, |s| s.spotted.insert(player.uuid())) {
                let line = Text::translate(
                    "trap.dndclasses.spotted",
                    vec![Text::translate(d.kind.translation_key(), vec![])],
                );
                let _ = player.action_bar(host, line);
                log::info!(
                    "[Trap] {} spots the {} trap at {:?}",
                    name(host, e),
                    d.kind.id(),
                    self.pos
                );
            }
        }
    }

    /// Found with a Search, noticed by trap sense, or spotted by a party member since it was last armed.
    fn spotted_by(&self, host: &mut dyn ServerHost, d: &TrapData, player: PlayerRef) -> bool {
        let me = player.uuid();
        let (searched, spotters) = seen(&self.dim, self.pos, |s| {
            (s.searched.contains(&me), s.spotted.clone())
        });
        if searched || perception::spots_trap(host, player, d.dc()) {
            return true;
        }
        spotters
            .into_iter()
            .any(|other| other != me && crate::systems::party::same_party(host, me, other))
    }
}

fn exposure_key(pos: [i32; 3]) -> String {
    format!("trap@{}", pos_as_long(pos))
}

fn name(host: &dyn ServerHost, e: EntityRef) -> String {
    e.name(host).unwrap_or_else(|| "?".into())
}

fn effect(host: &mut dyn ServerHost, e: EntityRef, id: &str, ticks: i32, amplifier: i32) {
    let (Some(living), Some(key)) = (host.living(e), host.effect_key(id)) else {
        return;
    };
    living.add_effect(
        host,
        &ActiveEffect::new(key, ticks, amplifier, false, true, true),
    );
}

/// `setVelocity(dir.x, dir.y + horizontal * 0.05, dir.z, 1.5, ...)` without the random spread.
pub fn dart_motion(from: [f64; 3], aim: [f64; 3]) -> [f64; 3] {
    let d = [aim[0] - from[0], aim[1] - from[1], aim[2] - from[2]];
    let v = [d[0], d[1] + d[0].hypot(d[2]) * 0.05, d[2]];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-6 {
        return [0.0; 3];
    }
    v.map(|c| c / len * 1.5)
}

fn creative_or_spectator(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    if e.kind(host).map(|k| k.id(host)).as_deref() != Some("minecraft:player") {
        return false;
    }
    let Some(p) = e.uuid(host).and_then(|u| host.player(u)) else {
        return false;
    };
    p.is_creative(host) == Some(true) || p.is_spectator(host) == Some(true)
}

/// Living things and dropped items count; creative and spectator players don't.
fn can_set_off(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    if e.kind(host).map(|k| k.id(host)).as_deref() == Some("minecraft:item") {
        return true;
    }
    host.living(e).and_then(|l| l.alive(host)) == Some(true) && !creative_or_spectator(host, e)
}

fn is_kobold(host: &dyn ServerHost, e: EntityRef) -> bool {
    e.kind(host)
        .map(|k| k.id(host))
        .is_some_and(|id| id.starts_with("dndclasses:kobold"))
}

/// Whether `e` walks over this trap without setting it off: drow and their spiders over a drow trap, kobolds and
/// players Honored with the Kobold Tribes over a kobold trap.
fn spares(host: &mut dyn ServerHost, d: &TrapData, e: EntityRef) -> bool {
    let kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
    if d.drow_poison && crate::entities::underdark::drow::is_ally(e.id()) {
        return true;
    }
    if d.faction.as_deref() == Some(KOBOLDS) {
        if kind.starts_with("dndclasses:kobold") {
            return true;
        }
        if kind == "minecraft:player"
            && let Some(uuid) = e.uuid(host)
        {
            return crate::faction::effects::tier_with_id(host, uuid, KOBOLDS)
                >= crate::faction::model::ReputationTier::Honored;
        }
    }
    false
}

// ---- the d20 package's hooks ---------------------------------------------------------------

/// A trap handed to `d20::traps`, with the kind and tier it asks about without a host.
pub struct Disarmable {
    pub trap: TrapRef,
    kind: TrapKind,
    tier: i32,
}

impl Disarmable {
    pub fn load(host: &dyn ServerHost, trap: TrapRef) -> Option<Disarmable> {
        let d = trap.load(host)?;
        Some(Disarmable {
            trap,
            kind: d.kind,
            tier: d.tier,
        })
    }
}

impl crate::d20::traps::Trap for Disarmable {
    fn dc(&self) -> i32 {
        TrapKind::dc(self.tier)
    }
    fn tier(&self) -> i32 {
        self.tier
    }
    fn name_key(&self) -> String {
        self.kind.translation_key()
    }
    fn is_dart(&self) -> bool {
        self.kind == TrapKind::Dart
    }
    fn is_armed(&self, host: &mut dyn ServerHost) -> bool {
        self.trap.load(host).is_some_and(|d| d.armed)
    }
    fn is_disarmed(&self, host: &mut dyn ServerHost) -> bool {
        self.trap.load(host).is_some_and(|d| d.disarmed)
    }
    fn spotted_by(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        self.trap
            .load(host)
            .is_some_and(|d| self.trap.spotted_by(host, &d, player))
    }
    fn disarm(&self, host: &mut dyn ServerHost) {
        let t = &self.trap;
        let Some(mut d) = t.load(host) else { return };
        if !d.armed {
            return;
        }
        let now = t.now(host);
        t.spend(host, &mut d, true, now);
        t.save(host, &d);
        log::info!("[Trap] {} trap at {:?} disarmed", d.kind.id(), t.pos);
    }
    fn trigger(&self, host: &mut dyn ServerHost, victim: Option<EntityRef>) {
        let t = &self.trap;
        let Some(mut d) = t.load(host) else { return };
        t.trigger(host, &mut d, victim);
        t.save(host, &d);
    }
    fn claim_disarm_reward(&self, host: &mut dyn ServerHost) -> bool {
        let t = &self.trap;
        let Some(mut d) = t.load(host) else {
            return false;
        };
        let resets = d.resets();
        if d.rewarded_at == resets + 1 {
            return false;
        }
        d.rewarded_at = resets + 1;
        t.save(host, &d);
        true
    }
    fn rearm_nearest_spent(&self, host: &mut dyn ServerHost, reason: &str) -> bool {
        let t = &self.trap;
        let Some(me) = t.load(host) else { return false };
        for (_, at) in known_near(&t.dim, t.pos, [16, 1, 16], [16, 1, 16]) {
            if at == t.pos {
                continue;
            }
            let other = TrapRef {
                level: t.level,
                dim: t.dim.clone(),
                pos: at,
            };
            let Some(mut d) = other.load(host) else {
                continue;
            };
            if d.kind == TrapKind::Needle || d.start_key != me.start_key || d.armed {
                continue;
            }
            other.rearm(host, &mut d, reason);
            other.save(host, &d);
            other.sound(
                host,
                at,
                "minecraft:block.stone_pressure_plate.click_off",
                1.0,
                0.5,
            );
            return true;
        }
        false
    }
    fn pos(&self) -> [i32; 3] {
        self.trap.pos
    }
}

/// A dungeon chest's lock DC by its loot table (Java `DungeonLoot.lockDc`): `dndclasses:chests/dungeon/...`, by the
/// `_t<tier>` suffix (12/13/15/17), +2 for a side vault.
pub fn lock_dc(table: &str) -> Option<i32> {
    let path = table.strip_prefix("dndclasses:")?;
    if !path.starts_with("chests/dungeon/") {
        return None;
    }
    let tier = path
        .rfind("_t")
        .map(|i| &path[i + 2..])
        .filter(|t| t.len() == 1)
        .and_then(|t| t.parse::<i32>().ok())
        .filter(|t| (1..=4).contains(t))
        .unwrap_or(1);
    let dc = TrapKind::dc(tier);
    Some(if path.contains("side_vault") {
        dc + 2
    } else {
        dc
    })
}

/// A failed pick or a smashed lock: sets off an armed needle under either half of the chest.
fn needle_spring(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    chest: [i32; 3],
    other: Option<[i32; 3]>,
) {
    let Some(dim) = level.dimension().id(host) else {
        return;
    };
    for half in std::iter::once(chest).chain(other) {
        let below = [half[0], half[1] - 1, half[2]];
        if level
            .block(host, below)
            .is_none_or(|b| b.id(host) != TRAP_TRIGGER)
        {
            continue;
        }
        let trap = TrapRef {
            level,
            dim: dim.clone(),
            pos: below,
        };
        if let Some(mut d) = trap.load(host)
            && d.kind == TrapKind::Needle
            && d.armed
        {
            trap.trigger(host, &mut d, Some(player.entity()));
            trap.save(host, &d);
            return;
        }
    }
}

/// An arrow, trident or snowball hitting a trap tile sets the trap off (`TrapDisarm.onProjectileHit`).
pub fn projectile_impact(
    host: &mut dyn ServerHost,
    dimension: &str,
    projectile: u32,
    block: [i32; 3],
) {
    let Some(p) = host.entity(projectile) else {
        return;
    };
    if p.tags(host)
        .unwrap_or_default()
        .iter()
        .any(|t| t == DART_TAG)
    {
        return;
    }
    let Some(level) = host.level(dimension) else {
        return;
    };
    let Some(trap) = owner_of(host, level, block) else {
        return;
    };
    if let Some(mut d) = trap.load(host)
        && d.armed
        && d.kind != TrapKind::Needle
    {
        trap.trigger(host, &mut d, Some(p));
        trap.save(host, &d);
    }
}

/// What a Search can find: armed traps not yet spotted.
struct Perceived {
    trap: TrapRef,
    dc: i32,
}

impl Perceivable for Perceived {
    fn perception_dc(&self) -> i32 {
        self.dc
    }
    fn perception_pos(&self, _host: &mut dyn ServerHost) -> Option<[f64; 3]> {
        Some(centre(self.trap.pos))
    }
    fn hidden_from(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        self.trap
            .load(host)
            .is_some_and(|d| d.armed && !self.trap.spotted_by(host, &d, player))
    }
    fn perceive(&self, host: &mut dyn ServerHost, player: PlayerRef, searched: bool) {
        if searched
            && seen(&self.trap.dim, self.trap.pos, |s| {
                s.searched.insert(player.uuid())
            })
            && let Some(d) = self.trap.load(host)
        {
            self.trap.show_to_spotters(host, &d);
        }
    }
    fn describe(&self) -> String {
        format!("trap at {:?} in {}", self.trap.pos, self.trap.dim)
    }
}

fn provider(host: &mut dyn ServerHost, at: [f64; 3], range: f64) -> Vec<Arc<dyn Perceivable>> {
    let near: Vec<(String, [i32; 3])> = KNOWN
        .lock()
        .unwrap()
        .iter()
        .flat_map(|m| m.keys().cloned())
        .filter(|(_, p)| {
            (0..3).map(|i| (centre(*p)[i] - at[i]).powi(2)).sum::<f64>() <= range * range
        })
        .collect();
    let mut out: Vec<Arc<dyn Perceivable>> = Vec::new();
    for (dim, pos) in near {
        let Some(level) = host.level(&dim) else {
            continue;
        };
        let trap = TrapRef { level, dim, pos };
        if let Some(d) = trap.load(host) {
            out.push(Arc::new(Perceived { dc: d.dc(), trap }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TrapData {
        let mut c = Compound::new();
        c.insert("Kind".into(), Tag::String("pit".into()));
        c.insert("Tier".into(), Tag::Int(3));
        TrapData::decode(&c)
    }

    #[test]
    fn decodes_defaults_like_the_java() {
        let d = sample();
        assert_eq!(d.kind, TrapKind::Pit);
        assert!(d.armed && !d.disarmed);
        assert_eq!(d.flame_until, -1);
        assert_eq!(d.covering, "stone");
        assert_eq!(d.dc(), 15);
        assert!(d.idle());
        assert_eq!(TrapKind::by_id("nonsense"), TrapKind::Dart);
    }

    #[test]
    fn round_trips() {
        let mut d = sample();
        d.linked = vec![[1, 2, 3]];
        d.ladder = Some([-5, -60, 7]);
        d.ladder_facing = "east".into();
        d.dart_target = Some(0x0123_4567_89AB_CDEF_0011_2233_4455_6677);
        d.faction = Some(KOBOLDS.into());
        d.covering = "straw".into();
        d.rubble = vec![[0, 0, 0]];
        let mut c = Compound::new();
        d.encode(&mut c);
        assert_eq!(TrapData::decode(&c), d);
        assert!(d.is_kobold_trap());
    }

    #[test]
    fn block_pos_longs_round_trip() {
        for p in [[0, 0, 0], [-5, -60, 7], [30_000_000 - 1, 300, -29_999_999]] {
            assert_eq!(pos_from_long(pos_as_long(p)), p);
        }
    }

    #[test]
    fn state_props() {
        let s = "dndclasses:spike_trap[extended=false,floor=stone]";
        assert_eq!(prop(s, "extended"), Some("false"));
        assert_eq!(
            with_prop(s, "extended", "true").as_deref(),
            Some("dndclasses:spike_trap[extended=true,floor=stone]")
        );
        assert_eq!(with_prop("minecraft:stone", "lit", "true"), None);
        assert_eq!(with_prop(s, "lit", "true"), None);
    }

    #[test]
    fn lock_dcs() {
        assert_eq!(
            lock_dc("dndclasses:chests/dungeon/crypt_encounter_t3"),
            Some(15)
        );
        assert_eq!(
            lock_dc("dndclasses:chests/dungeon/crypt_side_vault_t4"),
            Some(19)
        );
        assert_eq!(lock_dc("dndclasses:chests/dungeon/vault_salvage"), Some(12));
        assert_eq!(lock_dc("dndclasses:chests/cogsdeep_vault"), None);
        assert_eq!(lock_dc("minecraft:chests/dungeon/x_t2"), None);
    }

    #[test]
    fn boxes_and_darts() {
        let (lo, hi) = above(&[[0, 64, 0], [2, 64, 1]], 0.5).unwrap();
        assert_eq!(lo, [0.0, 65.0, 0.0]);
        assert_eq!(hi, [3.0, 65.5, 2.0]);
        let m = dart_motion([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
        assert!((m.iter().map(|v| v * v).sum::<f64>().sqrt() - 1.5).abs() < 1e-9);
        assert!(m[1] > 0.0, "darts are aimed a little high");
    }
}
