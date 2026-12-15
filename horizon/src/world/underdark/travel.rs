//! Moving players into and out of the Underdark (Java `UnderdarkTravel` and the tick half of `UnderdarkRifts`).
//!
//! - The command half is `/underdark go` and `back` ([`descend`], [`back`]).
//! - The rift half is [`rift_down`] (a Rift Veil touched for [`VEIL_TICKS`]) and [`rift_up`] (a Rift Anchor's
//!   [`ANCHOR_TICKS`] pull), with [`COOLDOWN_TICKS`] between rift trips.
//!
//! Down lands on the east side of the anchor of a rift landing that starts in this chunk or one of the 8 round it.
//! With no landing it uses a floor [`landing::find_or_make`] finds (with an anchor put beside it) or carves.
//!
//! Up lands on the rubble ledge of an Overworld rift starting in this chunk or the 8 round it. With no rift it
//! uses the Overworld's surface at the same x and z: the nearest dry column within [`DRY_SEARCH`] blocks.
//!
//! Going down remembers where the player came from, under `dndUnderdark.Return` in their persistent data, so
//! [`back`] can return them there.
//!
//! The Java reads the target chunks straight away (`getChunk` generates them). Horizon's block reads see loaded
//! chunks only, so a trip asks for the chunks round the target ([`ChunkRequestTicket`]s). It is finished in
//! [`server_tick`] once they're loaded, usually a few ticks later.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    ActiveEffect, ChunkRef, ChunkRequestTicket, ChunkTicketState, Compound, EntityRef, Heightmap,
    LevelRef, ParticleKey, ParticleOptions, PlayerRef, Registrar, ServerHost, SoundSource,
    StructureSearch, Tag, Text, TicketController,
};

use super::landing::{self, LandingWorld, Spot};
use super::rift::{self, chasm::ChasmPiece};
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::Pos;

/// Persistent-data compound holding the Underdark travel state.
pub const DATA: &str = "dndUnderdark";
/// Where the player was before going down: `Dim`, `X`, `Y`, `Z`, `Yaw`, `Pitch`.
pub const RETURN: &str = "Return";
/// The Overworld time (ticks) until which rift travel is on cooldown.
pub const COOLDOWN: &str = "Cooldown";
pub const COOLDOWN_TICKS: i64 = 100;
/// How far from a wet surface column [`rift_up`] looks for dry ground.
pub const DRY_SEARCH: i32 = 16;
/// Ticks in a Rift Veil before it drops you (creative players: 1).
pub const VEIL_TICKS: i32 = 20;
/// Ticks a Rift Anchor's pull takes.
pub const ANCHOR_TICKS: i32 = 60;
/// How far (squared) you can drift during a pull before it breaks.
const ANCHOR_DRIFT_SQ: f64 = 1.0;
/// How long a trip waits for its chunks before giving up.
const TRIP_TIMEOUT: u32 = 600;

pub const OVERWORLD: &str = "minecraft:overworld";
const RIFT: &str = "dndclasses:underdark_rift";
const RIFT_LANDING: &str = "dndclasses:rift_landing";
const ANCHOR: &str = landing::RIFT_ANCHOR;
const VEIL: &str = "dndclasses:rift_veil";

static CONTROLLER: OnceLock<TicketController> = OnceLock::new();
static POOF: OnceLock<[ParticleKey; 2]> = OnceLock::new();

/// Registers the ticket controller trips hold their chunks with, and the veil's particles (from
/// `Hooks::register`).
pub fn register(registrar: &mut dyn Registrar) {
    let _ = CONTROLLER.set(registrar.register_ticket_controller("underdark_travel", false));
    let _ = POOF.set([
        registrar.particle_key("minecraft:poof"),
        registrar.particle_key("minecraft:portal"),
    ]);
}

// ---- the return spot and cooldown ----------------------------------------------------------

/// Where `/underdark back` returns someone to.
#[derive(Clone, Debug, PartialEq)]
pub struct ReturnSpot {
    pub dim: String,
    pub pos: Pos,
    pub yaw: f32,
    pub pitch: f32,
}

impl ReturnSpot {
    pub fn to_tag(&self) -> Compound {
        let mut c = Compound::new();
        c.insert("Dim".into(), Tag::String(self.dim.as_str().into()));
        c.insert("X".into(), Tag::Int(self.pos[0]));
        c.insert("Y".into(), Tag::Int(self.pos[1]));
        c.insert("Z".into(), Tag::Int(self.pos[2]));
        c.insert("Yaw".into(), Tag::Float(self.yaw.to_bits()));
        c.insert("Pitch".into(), Tag::Float(self.pitch.to_bits()));
        c
    }

    pub fn from_tag(c: &Compound) -> Option<Self> {
        let int = |k: &str| match c.get(&k.into()) {
            Some(Tag::Int(v)) => Some(*v),
            _ => None,
        };
        let float = |k: &str| match c.get(&k.into()) {
            Some(Tag::Float(v)) => f32::from_bits(*v),
            _ => 0.0,
        };
        let dim = match c.get(&"Dim".into()) {
            Some(Tag::String(s)) => s.to_string_lossy(),
            _ => return None,
        };
        Some(Self {
            dim,
            pos: [int("X")?, int("Y")?, int("Z")?],
            yaw: float("Yaw"),
            pitch: float("Pitch"),
        })
    }
}

fn data(host: &dyn ServerHost, p: PlayerRef) -> Compound {
    match p
        .persistent_data(host)
        .and_then(|d| d.get(&DATA.into()).cloned())
    {
        Some(Tag::Compound(c)) => c,
        _ => Compound::new(),
    }
}

fn save(host: &mut dyn ServerHost, p: PlayerRef, ours: Compound) {
    let mut all = p.persistent_data(host).unwrap_or_default();
    all.insert(DATA.into(), Tag::Compound(ours));
    let _ = p.set_persistent_data(host, all);
}

fn now(host: &dyn ServerHost) -> i64 {
    host.level(OVERWORLD)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

/// Whether `player` went through a rift too recently to go again.
pub fn on_cooldown(host: &dyn ServerHost, player: PlayerRef) -> bool {
    let until = match data(host, player).get(&COOLDOWN.into()) {
        Some(Tag::Long(v)) => *v,
        _ => 0,
    };
    now(host) < until
}

fn start_cooldown(host: &mut dyn ServerHost, player: PlayerRef) {
    let mut d = data(host, player);
    d.insert(COOLDOWN.into(), Tag::Long(now(host) + COOLDOWN_TICKS));
    save(host, player, d);
}

fn remember(host: &mut dyn ServerHost, player: PlayerRef) {
    let e = player.entity();
    let (Some(dim), Some(at)) = (
        player.dimension(host).map(|d| d.to_string()),
        e.position(host),
    ) else {
        return;
    };
    let [yaw, pitch] = e.rotation(host).unwrap_or([0.0; 2]);
    let spot = ReturnSpot {
        dim,
        pos: at.map(|v| v.floor() as i32),
        yaw,
        pitch,
    };
    let mut d = data(host, player);
    d.insert(RETURN.into(), Tag::Compound(spot.to_tag()));
    save(host, player, d);
}

fn forget(host: &mut dyn ServerHost, player: PlayerRef) -> Option<ReturnSpot> {
    let mut d = data(host, player);
    let spot = match d.remove(&RETURN.into()) {
        Some(Tag::Compound(c)) => ReturnSpot::from_tag(&c),
        _ => None,
    };
    save(host, player, d);
    spot
}

fn in_underdark(host: &dyn ServerHost, e: EntityRef) -> bool {
    e.level(host)
        .and_then(|l| l.dimension().id(host))
        .as_deref()
        == Some(super::LEVEL)
}

// ---- trips ---------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Trip {
    /// `/underdark go`: onto a found or carved floor.
    Descend,
    /// Through a veil: the landing below, or a found or carved floor.
    RiftDown,
    /// A Rift Anchor's pull: the rift above, or the surface.
    RiftUp,
    /// `/underdark back` with nowhere remembered: the Overworld's spawn.
    Spawn,
    /// `/underdark biome`: onto a floor at a located spot, looking down the open way.
    Biome,
}

struct Pending {
    entity: EntityRef,
    trip: Trip,
    level: &'static str,
    x: i32,
    z: i32,
    /// Where the rift landing (down) or rift (up) found near the target starts.
    start: Option<[i32; 2]>,
    tickets: Vec<ChunkRequestTicket>,
    waited: u32,
}

static TRIPS: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

/// The chunks a trip to (x, z) reads: the search square, and the found structure's start chunk.
fn trip_chunks(x: i32, z: i32, reach: i32, start: Option<[i32; 2]>) -> Vec<[i32; 2]> {
    let mut out = Vec::new();
    for cx in (x - reach) >> 4..=(x + reach) >> 4 {
        for cz in (z - reach) >> 4..=(z + reach) >> 4 {
            out.push([cx, cz]);
        }
    }
    if let Some([sx, sz]) = start {
        let c = [sx >> 4, sz >> 4];
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The start (chunk corner) of a `structure` starting in the chunk of (x, z) or one of the 8 round it.
fn nearby_start(
    host: &dyn ServerHost,
    level: LevelRef,
    structure: &str,
    x: i32,
    z: i32,
) -> Option<[i32; 2]> {
    let found =
        level.find_nearest_structure(host, structure, StructureSearch::new([x, 0, z], 1))?;
    let [sx, _, sz] = found.position;
    ((sx >> 4) - (x >> 4))
        .abs()
        .max(((sz >> 4) - (z >> 4)).abs())
        .le(&1)
        .then_some([sx, sz])
}

fn queue(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    trip: Trip,
    level: &'static str,
    x: i32,
    z: i32,
) -> bool {
    let Some(target) = host.level(level) else {
        return false;
    };
    let (structure, reach) = match trip {
        Trip::Descend | Trip::Biome => (None, landing::SEARCH_RADIUS),
        Trip::RiftDown => (
            Some(RIFT_LANDING),
            landing::SEARCH_RADIUS.max(landing::ANCHOR_SEARCH + 2),
        ),
        Trip::RiftUp => (Some(RIFT), DRY_SEARCH),
        Trip::Spawn => (None, 0),
    };
    let start = structure.and_then(|s| nearby_start(host, target, s, x, z));
    let mut tickets = Vec::new();
    if let Some(&controller) = CONTROLLER.get() {
        for c in trip_chunks(x, z, reach, start) {
            if let Some(t) = target.request_chunk(host, c, controller, true) {
                tickets.push(t);
            }
        }
    }
    let mut trips = TRIPS.lock().unwrap();
    trips.retain(|p| p.entity != entity);
    trips.push(Pending {
        entity,
        trip,
        level,
        x,
        z,
        start,
        tickets,
        waited: 0,
    });
    true
}

/// Sends `player` down into the Underdark at their x and z (onto a found floor, or a carved pocket), remembering
/// where they came from unless they're already down there. False if this world has no Underdark.
pub fn descend(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    if host.level(super::LEVEL).is_none() {
        return false;
    }
    let e = player.entity();
    let Some(at) = e.position(host) else {
        return false;
    };
    if !in_underdark(host, e) {
        remember(host, player);
    }
    queue(
        host,
        e,
        Trip::Descend,
        super::LEVEL,
        at[0].floor() as i32,
        at[2].floor() as i32,
    )
}

/// Sends `player` to a floor found or carved at (x, z) in the Underdark, facing the most open way and looking a
/// little down (`/underdark biome`), remembering where they came from.
pub fn descend_to(host: &mut dyn ServerHost, player: PlayerRef, x: i32, z: i32) -> bool {
    let e = player.entity();
    if !in_underdark(host, e) {
        remember(host, player);
    }
    queue(host, e, Trip::Biome, super::LEVEL, x, z)
}

/// Moves `player` to `feet` in the Underdark facing (yaw, pitch), remembering where they came from.
pub fn send_to(host: &mut dyn ServerHost, player: PlayerRef, feet: Pos, yaw: f32, pitch: f32) {
    if !in_underdark(host, player.entity()) {
        remember(host, player);
    }
    teleport(host, player.entity(), super::LEVEL, feet, yaw, pitch);
}

/// Takes `player` back where they were before going down, or to the Overworld's spawn if nothing is remembered
/// (or the remembered level is gone). Returns where they go, when it's known now.
pub fn back(host: &mut dyn ServerHost, player: PlayerRef) -> Option<ReturnSpot> {
    let e = player.entity();
    match forget(host, player) {
        Some(spot) if host.level(&spot.dim).is_some() => {
            teleport(host, e, &spot.dim, spot.pos, spot.yaw, spot.pitch);
            log::info!(
                "[Underdark] {} returns to {:?} in {}",
                name(host, e),
                spot.pos,
                spot.dim
            );
            Some(spot)
        }
        _ => {
            let spawn = host
                .level(OVERWORLD)
                .and_then(|l| l.respawn_data(host))
                .map(|r| r.pos);
            let [x, _, z] = spawn.unwrap_or([0, 0, 0]);
            queue(host, e, Trip::Spawn, OVERWORLD, x, z);
            None
        }
    }
}

/// Teleports `entity` to the middle of the block `feet` in `dimension`.
pub fn teleport(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    dimension: &str,
    feet: Pos,
    yaw: f32,
    pitch: f32,
) {
    let _ = entity.reset_fall_distance(host);
    let at = [
        f64::from(feet[0]) + 0.5,
        f64::from(feet[1]),
        f64::from(feet[2]) + 0.5,
    ];
    entity.teleport_to_level(host, dimension, at, Some([yaw, pitch]));
    // TODO(merge): systems — Java fires `UnderdarkTravel.AFTER_TRAVEL` here when the level changed, which the
    // Hirelings ticket listens to so hirelings follow their player down and up.
}

/// Sends whatever fell into a Rift Veil down: players remember where they came from and get the cooldown,
/// effects and title on arrival.
pub fn rift_down(host: &mut dyn ServerHost, entity: EntityRef) -> bool {
    if host.level(super::LEVEL).is_none() {
        return false;
    }
    let Some(at) = entity.position(host) else {
        return false;
    };
    if let Some(player) = player_of(host, entity)
        && !in_underdark(host, entity)
    {
        remember(host, player);
    }
    queue(
        host,
        entity,
        Trip::RiftDown,
        super::LEVEL,
        at[0].floor() as i32,
        at[2].floor() as i32,
    )
}

/// Pulls `player` up out of the Underdark: to the rift above, or the surface. Forgets the `/underdark back` spot.
pub fn rift_up(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let e = player.entity();
    let Some(at) = e.position(host) else {
        return false;
    };
    forget(host, player);
    queue(
        host,
        e,
        Trip::RiftUp,
        OVERWORLD,
        at[0].floor() as i32,
        at[2].floor() as i32,
    )
}

fn player_of(host: &mut dyn ServerHost, e: EntityRef) -> Option<PlayerRef> {
    if e.kind(host).map(|k| k.id(host)).as_deref() != Some("minecraft:player") {
        return None;
    }
    let uuid = e.uuid(host)?;
    host.player(uuid)
}

fn name(host: &dyn ServerHost, e: EntityRef) -> String {
    e.name(host).unwrap_or_else(|| "?".into())
}

/// The block-reading view of a loaded level that the landing search and the anchor use.
struct Live<'a> {
    host: &'a mut dyn ServerHost,
    level: LevelRef,
}

impl LandingWorld for Live<'_> {
    fn is_air(&mut self, pos: Pos) -> bool {
        self.name(pos).is_some_and(|n| {
            matches!(
                n.as_str(),
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
            )
        })
    }
    fn is_fluid(&mut self, pos: Pos) -> bool {
        self.level
            .fluid_state(self.host, pos)
            .is_some_and(|f| !f.is_empty())
    }
    fn solid(&mut self, pos: Pos) -> Option<String> {
        if self.level.is_redstone_conductor(self.host, pos) == Some(true) {
            self.name(pos)
        } else {
            None
        }
    }
    fn name(&mut self, pos: Pos) -> Option<String> {
        self.level.block(self.host, pos).map(|b| b.id(self.host))
    }
    fn set(&mut self, pos: Pos, state: BlockSpec) {
        if let Some(s) = self.host.block_state_id(&state_string(state)) {
            let _ = self
                .level
                .set_block(self.host, pos, s, crate::blocks::notify_all());
        }
    }
}

/// A block spec as `/setblock` takes it.
fn state_string(b: BlockSpec) -> String {
    if b.props().is_empty() {
        return b.name.to_string();
    }
    let props: Vec<String> = b.props().iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("{}[{}]", b.name, props.join(","))
}

/// Where a trip arrives: the feet's block, the facing, and how it was chosen (for the log line).
#[derive(Clone, Debug, PartialEq)]
pub struct Arrival {
    pub feet: Pos,
    pub yaw: f32,
    pub kind: &'static str,
}

/// Where a rift drops something at (x, z): the landing below, or a found or carved floor.
fn down_target(
    w: &mut Live<'_>,
    x: i32,
    z: i32,
    landing_start: Option<[i32; 2]>,
    rift: bool,
) -> Arrival {
    if let Some([sx, sz]) = landing_start {
        let (cx, cz) = (sx + 8, sz + 8);
        // The anchor's bottom block is a block over the landing's floor, with the arrival on its east side.
        let anchor = (rift::landing::SCAN_BOTTOM..=rift::landing::SCAN_TOP + 1)
            .rev()
            .find(|&y| {
                w.name([cx, y, cz]).as_deref() == Some(ANCHOR)
                    && w.name([cx, y - 1, cz]).as_deref() != Some(ANCHOR)
            });
        if let Some(y) = anchor {
            return Arrival {
                feet: [cx + 1, y, cz],
                yaw: 270.0,
                kind: "landing",
            };
        }
    }
    let Spot { feet, kind } = landing::find_or_make(w, x, z);
    if rift && kind == landing::Kind::Found {
        landing::ensure_anchor_near(w, feet);
    }
    Arrival {
        feet,
        yaw: landing::open_yaw(w, feet),
        kind: kind.id(),
    }
}

/// The yaw facing (dx, dz) (Java `Direction.asRotation`).
fn yaw_toward(dx: i32, dz: i32) -> f32 {
    match (dx.signum(), dz.signum()) {
        (0, 1) => 0.0,
        (-1, 0) => 90.0,
        (0, -1) => 180.0,
        _ => 270.0,
    }
}

/// Where an anchor at (x, z) pulls you up to: the rift above, or the Overworld's surface.
fn up_target(w: &mut Live<'_>, x: i32, z: i32, rift_start: Option<[i32; 2]>) -> Arrival {
    if let Some([sx, sz]) = rift_start {
        let center = [sx + 8, rift::FLOOR, sz + 8];
        // The chasm's axis was a coin toss at generation; its veil pool says which way it went.
        for (ux, uz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let chasm = ChasmPiece {
                center,
                ux,
                uz,
                seed: 0,
            };
            if w.name(chasm.pool_center()).as_deref() == Some(VEIL) {
                return Arrival {
                    feet: chasm.ledge(),
                    yaw: yaw_toward(-ux, -uz),
                    kind: "rift",
                };
            }
        }
    }
    for r in 0..=DRY_SEARCH {
        for dx in -r..=r {
            for dz in -r..=r {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                let Some(y) = top(w, x + dx, z + dz) else {
                    continue;
                };
                let feet = [x + dx, y, z + dz];
                if !w.is_fluid([feet[0], y - 1, feet[2]]) && !w.is_fluid(feet) {
                    return Arrival {
                        feet,
                        yaw: 0.0,
                        kind: "surface",
                    };
                }
            }
        }
    }
    let y = top(w, x, z).unwrap_or(64);
    Arrival {
        feet: [x, y, z],
        yaw: 0.0,
        kind: "surface",
    }
}

/// The y over the highest motion-blocking, non-leaf block of the loaded column (x, z).
fn top(w: &mut Live<'_>, x: i32, z: i32) -> Option<i32> {
    let hm = ChunkRef::new(w.level, [x >> 4, z >> 4])
        .heightmap(w.host, Heightmap::MotionBlockingNoLeaves)?;
    hm.get(((x & 15) + (z & 15) * 16) as usize)
        .map(|&y| i32::from(y))
}

/// Finishes the trips whose chunks have loaded (call each server tick).
pub fn server_tick(host: &mut dyn ServerHost) {
    let ready: Vec<Pending> = {
        let mut trips = TRIPS.lock().unwrap();
        if trips.is_empty() {
            return;
        }
        let mut ready = Vec::new();
        let mut i = 0;
        while i < trips.len() {
            let p = &mut trips[i];
            p.waited += 1;
            let loaded = p.tickets.iter().all(|t| {
                matches!(
                    t.state(host),
                    Some(ChunkTicketState::Ready | ChunkTicketState::Absent) | None
                )
            });
            if loaded || p.waited > TRIP_TIMEOUT {
                ready.push(trips.swap_remove(i));
            } else {
                i += 1;
            }
        }
        ready
    };
    for p in ready {
        if p.waited <= TRIP_TIMEOUT {
            arrive(host, &p);
        } else {
            log::info!(
                "[Underdark] {}'s trip gave up waiting for chunks",
                name(host, p.entity)
            );
        }
        for t in p.tickets {
            t.release(host);
        }
    }
    rifts_tick(host);
}

fn arrive(host: &mut dyn ServerHost, p: &Pending) {
    let Some(level) = host.level(p.level) else {
        return;
    };
    if !host.entity_is_valid(p.entity) {
        return;
    }
    let player = player_of(host, p.entity);
    let arrival = {
        let mut w = Live {
            host: &mut *host,
            level,
        };
        match p.trip {
            Trip::Descend | Trip::Biome => down_target(&mut w, p.x, p.z, None, false),
            Trip::RiftDown => down_target(&mut w, p.x, p.z, p.start, true),
            Trip::RiftUp => up_target(&mut w, p.x, p.z, p.start),
            Trip::Spawn => up_target(&mut w, p.x, p.z, None),
        }
    };
    let (yaw, pitch) = match p.trip {
        Trip::Descend | Trip::Spawn => {
            let r = p.entity.rotation(host).unwrap_or([0.0; 2]);
            (
                if p.trip == Trip::Descend {
                    r[0]
                } else {
                    arrival.yaw
                },
                r[1],
            )
        }
        Trip::Biome => (arrival.yaw, 10.0),
        _ => (arrival.yaw, 0.0),
    };
    teleport(host, p.entity, p.level, arrival.feet, yaw, pitch);
    let at = [
        f64::from(arrival.feet[0]) + 0.5,
        f64::from(arrival.feet[1]),
        f64::from(arrival.feet[2]) + 0.5,
    ];
    let verb = match p.trip {
        Trip::Descend | Trip::RiftDown | Trip::Biome => "descends at",
        Trip::RiftUp => "ascends to",
        Trip::Spawn => "returns to",
    };
    log::info!(
        "[Underdark] {} {verb} {:?} ({})",
        name(host, p.entity),
        arrival.feet,
        arrival.kind
    );
    match p.trip {
        Trip::RiftDown => {
            let Some(player) = player else { return };
            start_cooldown(host, player);
            effect(host, p.entity, "minecraft:slow_falling", 100, true);
            effect(host, p.entity, "minecraft:darkness", 20, false);
            title(host, player);
            level.play_sound(
                host,
                "minecraft:entity.enderman.teleport",
                at,
                SoundSource::Players,
                0.8,
                0.5,
            );
        }
        Trip::RiftUp => {
            if let Some(player) = player {
                start_cooldown(host, player);
            }
            level.play_sound(
                host,
                "minecraft:block.respawn_anchor.deplete",
                at,
                SoundSource::Players,
                0.8,
                0.7,
            );
        }
        _ => {}
    }
}

fn effect(host: &mut dyn ServerHost, e: EntityRef, id: &str, ticks: i32, icon: bool) {
    let (Some(living), Some(key)) = (host.living(e), host.effect_key(id)) else {
        return;
    };
    living.add_effect(host, &ActiveEffect::new(key, ticks, 0, false, false, icon));
}

/// The "The Underdark" title on arrival (fade 10/60/20).
// TODO(horizon-api): no title call on a player; this goes through `/title` as the console.
fn title(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(who) = player.name(host) else { return };
    let commands = host.commands();
    commands.run_command(&format!("title {who} times 10 60 20"));
    commands.run_command(&format!(
        "title {who} subtitle {{\"translate\":\"underdark.dndclasses.arrive.subtitle\"}}"
    ));
    commands.run_command(&format!(
        "title {who} title {{\"translate\":\"underdark.dndclasses.arrive.title\",\"color\":\"dark_purple\"}}"
    ));
}

// ---- the rifts' veil and anchor (Java `UnderdarkRifts`) --------------------------------------

#[derive(Default)]
struct Contact {
    last: i64,
    ticks: i32,
}

struct Pull {
    anchor: Pos,
    start: [f64; 3],
    started: i64,
    invulnerable: i32,
}

#[derive(Default)]
struct Rifts {
    /// Entities seen inside a veil this tick, from the block hook (which can't move them).
    touching: Vec<(u32, String)>,
    contacts: HashMap<u32, Contact>,
    pulls: HashMap<u128, Pull>,
}

static RIFTS: Mutex<Option<Rifts>> = Mutex::new(None);

fn rifts<R>(f: impl FnOnce(&mut Rifts) -> R) -> R {
    f(RIFTS.lock().unwrap().get_or_insert_with(Rifts::default))
}

/// A Rift Veil's `entity_inside` (Java `UnderdarkRifts.veilContact`): noted, and dealt with in [`server_tick`].
pub fn veil_contact(entity: i32, dimension: &str) {
    if dimension == super::LEVEL {
        return; // a veil only leads down
    }
    rifts(|r| r.touching.push((entity as u32, dimension.to_string())));
}

/// A Rift Anchor used with an empty main hand (Java `UnderdarkRifts.useAnchor`).
pub fn use_anchor(host: &mut dyn ServerHost, player: PlayerRef, pos: Pos) {
    let e = player.entity();
    let say = |host: &mut dyn ServerHost, key: &str| {
        let line = crate::items::colored(
            Text::translate(format!("underdark.dndclasses.{key}"), vec![]),
            "gray",
        );
        let _ = player.action_bar(host, line);
    };
    if !in_underdark(host, e) {
        return say(host, "anchor.still");
    }
    let Some(uuid) = e.uuid(host) else { return };
    if rifts(|r| r.pulls.contains_key(&uuid)) {
        return;
    }
    if on_cooldown(host, player) {
        return say(host, "anchor.cooldown");
    }
    let Some(start) = e.position(host) else {
        return;
    };
    let invulnerable = e.invulnerable_time(host).unwrap_or(0);
    let started = now(host);
    rifts(|r| {
        r.pulls.insert(
            uuid,
            Pull {
                anchor: pos,
                start,
                started,
                invulnerable,
            },
        )
    });
    if let Some(level) = e.level(host) {
        let centre = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 0.5,
            f64::from(pos[2]) + 0.5,
        ];
        level.play_sound(
            host,
            "minecraft:block.respawn_anchor.charge",
            centre,
            SoundSource::Blocks,
            0.8,
            0.6,
        );
    }
    log::info!(
        "[Underdark] {} starts an anchor pull at {pos:?}",
        name(host, e)
    );
    progress(host, player, 0);
}

/// Whether `player` is in the middle of an anchor pull.
pub fn pulling(player: u128) -> bool {
    rifts(|r| r.pulls.contains_key(&player))
}

/// The pull's bar: `filled` of 20 marks.
pub fn bar(elapsed: i32) -> String {
    let filled = (20.0 * elapsed as f32 / ANCHOR_TICKS as f32).round() as usize;
    "|".repeat(filled.min(20)) + &".".repeat(20 - filled.min(20))
}

fn progress(host: &mut dyn ServerHost, player: PlayerRef, elapsed: i32) {
    let line = crate::items::colored(
        Text::translate(
            "underdark.dndclasses.anchor.pull",
            vec![Text::literal(bar(elapsed))],
        ),
        "light_purple",
    );
    let _ = player.action_bar(host, line);
}

/// The contact count after a touch at `now`, given the last touch and count (Java `veilContact`'s rule: touches on
/// consecutive ticks add up, a gap starts again, and a second touch in one tick counts once).
pub fn next_contact(last: i64, ticks: i32, now: i64) -> i32 {
    if last == now && ticks > 0 {
        ticks
    } else if last == now - 1 {
        ticks + 1
    } else {
        1
    }
}

fn rifts_tick(host: &mut dyn ServerHost) {
    let time = now(host);
    let touching = rifts(|r| std::mem::take(&mut r.touching));
    let mut falling = Vec::new();
    for (id, dimension) in touching {
        let Some(e) = host.entity(id) else { continue };
        let kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
        if kind == "minecraft:item" || kind == "minecraft:experience_orb" {
            discard_with_poof(host, e, &dimension);
            continue;
        }
        if host.living(e).is_none()
            || e.is_passenger(host) == Some(true)
            || e.is_vehicle(host) == Some(true)
        {
            continue;
        }
        // TODO(horizon-api): no `canUsePortals` query; bosses and other portal-proof mobs fall through too.
        let player = player_of(host, e);
        if player.is_some_and(|p| p.is_spectator(host) == Some(true)) {
            continue;
        }
        let creative = player.is_some_and(|p| p.is_creative(host) == Some(true));
        let ticks = rifts(|r| {
            let c = r.contacts.entry(id).or_default();
            c.ticks = next_contact(c.last, c.ticks, time);
            c.last = time;
            c.ticks
        });
        if ticks < if creative { 1 } else { VEIL_TICKS } {
            continue;
        }
        if player.is_some_and(|p| on_cooldown(host, p)) {
            continue;
        }
        rifts(|r| r.contacts.remove(&id));
        if !falling.contains(&e) {
            falling.push(e);
        }
    }
    for e in falling {
        rift_down(host, e);
    }
    rifts(|r| r.contacts.retain(|_, c| time - c.last <= 40));

    let pulls: Vec<(u128, Pos, [f64; 3], i64, i32)> = rifts(|r| {
        r.pulls
            .iter()
            .map(|(u, p)| (*u, p.anchor, p.start, p.started, p.invulnerable))
            .collect()
    });
    for (uuid, _anchor, start, started, invulnerable) in pulls {
        let Some(player) = host.player(uuid) else {
            rifts(|r| r.pulls.remove(&uuid));
            continue;
        };
        let e = player.entity();
        let alive = host.living(e).and_then(|l| l.alive(host)).unwrap_or(false);
        if !alive || !in_underdark(host, e) {
            rifts(|r| r.pulls.remove(&uuid));
            continue;
        }
        let at = e.position(host).unwrap_or(start);
        let drift = (0..3).map(|i| (at[i] - start[i]).powi(2)).sum::<f64>();
        // Java watches `hurtTime`; the invulnerability ticks a hit starts rise the same way.
        let inv = e.invulnerable_time(host).unwrap_or(0);
        let why = if drift > ANCHOR_DRIFT_SQ {
            Some("moved")
        } else if inv > invulnerable {
            Some("hurt")
        } else {
            None
        };
        rifts(|r| {
            if let Some(p) = r.pulls.get_mut(&uuid) {
                p.invulnerable = inv;
            }
        });
        if let Some(why) = why {
            rifts(|r| r.pulls.remove(&uuid));
            let line = crate::items::colored(
                Text::translate(format!("underdark.dndclasses.anchor.cancel.{why}"), vec![]),
                "gray",
            );
            let _ = player.action_bar(host, line);
            log::info!(
                "[Underdark] {}'s anchor pull is cancelled ({why})",
                name(host, e)
            );
            continue;
        }
        let elapsed = (time - started) as i32;
        if elapsed >= ANCHOR_TICKS {
            rifts(|r| r.pulls.remove(&uuid));
            rift_up(host, player);
        } else if elapsed % 2 == 0 {
            progress(host, player, elapsed);
        }
    }
}

fn discard_with_poof(host: &mut dyn ServerHost, e: EntityRef, dimension: &str) {
    if let (Some(level), Some(at)) = (host.level(dimension), e.position(host)) {
        let at = [at[0], at[1] + 0.2, at[2]];
        if let Some([poof, portal]) = POOF.get() {
            for (particle, count, spread, speed) in [(poof, 4, 0.1, 0.02), (portal, 8, 0.2, 0.3)] {
                level.send_particles(
                    host,
                    &ParticleOptions::simple(*particle),
                    None,
                    at,
                    [spread; 3],
                    speed,
                    count,
                );
            }
        }
        let block = at.map(f64::floor);
        level.play_sound(
            host,
            "minecraft:block.amethyst_block.chime",
            block,
            SoundSource::Blocks,
            0.5,
            0.5,
        );
    }
    e.discard(host);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_spot_round_trips() {
        let spot = ReturnSpot {
            dim: OVERWORLD.into(),
            pos: [12, 70, -3],
            yaw: 45.5,
            pitch: -10.0,
        };
        assert_eq!(ReturnSpot::from_tag(&spot.to_tag()), Some(spot));
        assert_eq!(ReturnSpot::from_tag(&Compound::new()), None);
    }

    #[test]
    fn veil_contact_counts_consecutive_ticks() {
        assert_eq!(next_contact(0, 0, 100), 1);
        assert_eq!(next_contact(100, 1, 101), 2);
        assert_eq!(
            next_contact(101, 2, 101),
            2,
            "a second veil block in the same tick counts once"
        );
        assert_eq!(next_contact(101, 2, 105), 1, "a gap starts again");
    }

    #[test]
    fn pull_bar_fills() {
        assert_eq!(bar(0), ".".repeat(20));
        assert_eq!(bar(30), "|".repeat(10) + &".".repeat(10));
        assert_eq!(bar(ANCHOR_TICKS), "|".repeat(20));
    }

    #[test]
    fn trip_chunks_cover_the_search_and_the_start() {
        let chunks = trip_chunks(4, 4, 4, Some([32, 0]));
        assert_eq!(chunks.len(), 2, "{chunks:?}");
        assert!(chunks.contains(&[0, 0]) && chunks.contains(&[2, 0]));
        assert_eq!(trip_chunks(0, 0, 16, None).len(), 9);
    }

    #[test]
    fn yaw_matches_direction_rotation() {
        assert_eq!(yaw_toward(0, 1), 0.0);
        assert_eq!(yaw_toward(-1, 0), 90.0);
        assert_eq!(yaw_toward(0, -1), 180.0);
        assert_eq!(yaw_toward(1, 0), 270.0);
    }

    #[test]
    fn block_specs_serialise_for_setblock() {
        assert_eq!(
            state_string(BlockSpec::new("minecraft:stone")),
            "minecraft:stone"
        );
        assert_eq!(
            state_string(BlockSpec::new(ANCHOR).flag("top", true)),
            "dndclasses:rift_anchor[top=true]"
        );
    }
}
