//! The vanilla temple traps as hidden traps (Java `VanillaTraps`): the desert pyramid's pressure plate over TNT
//! and the jungle temple's tripwires and arrow dispensers. No new blocks: the trigger blocks (plates, tripwire
//! hooks and string) and payload blocks (TNT, dispensers) of each temple are recorded as its chunks generate.
//! - Spotting, every [`SPOT_INTERVAL`] ticks: within [`SPOT_RANGE`] blocks of a trigger, Rogues and Rangers
//!   always see it, anyone else if their passive Perception meets DC [`DC`], and everyone whose party has a member
//!   who spotted it. A spotted trap's triggers are outlined in orange.
//! - Disarming: a Rogue (or an Artificer) sneak + right-clicks a trigger with an empty hand and rolls Thieves'
//!   Tools. Success makes the payload safe (TNT becomes sandstone, dispensers mossy cobblestone, the string comes
//!   away), drops a redstone dust or 2 arrows, and earns Medium class XP. A natural 1 sets it off.
//!
//! Kept in a level attachment (every dimension's traps); who has spotted what is in memory only.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, ItemStack, LevelRef,
    PlayerRef, ServerHost, SoundSource, Tag,
};

use crate::core::DndClass;
use crate::d20::checks::{self, Eligibility};
use crate::d20::dice::{DISARM, Outcome};
use crate::d20::label::Label;
use crate::d20::scores::Skill;
use crate::d20::{Creature, hud, nbt, perception, sheet};

use super::{Tier, auras, fx};

pub const DC: i32 = 13;
pub const SPOT_RANGE: f64 = 6.0;
pub const SPOT_INTERVAL: i64 = 10;
pub const FAIL_COOLDOWN_TICKS: i64 = 30;
pub const FUMBLE_COOLDOWN_TICKS: i64 = 100;
pub const TNT_FUSE: i32 = 40;
pub const TRIPWIRE_ARROWS: u32 = 2;
const OUTLINE: [f32; 3] = [1.0, 0.45, 0.1];
/// Traps found this close to an existing trap of the same kind belong to it (another chunk of one temple).
const SAME_TEMPLE: i32 = 32;
/// The heights scanned in a temple's chunk: the desert pyramid's plate is 11 below the floor.
// TODO(horizon-api): no hook into vanilla structure pieces (the Java mixed into each temple piece's
// `generate` and scanned its box); temple chunks are found with `structures_at` as they load, and scanned
// between these heights.
const SCAN_Y: (i32, i32) = (30, 160);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    PressurePlate,
    Tripwire,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::PressurePlate => "pressure_plate",
            Kind::Tripwire => "tripwire",
        }
    }

    pub fn translation_key(self) -> String {
        format!("trap.dndclasses.{}", self.id())
    }

    fn by_id(id: &str) -> Kind {
        if id == "tripwire" {
            Kind::Tripwire
        } else {
            Kind::PressurePlate
        }
    }

    /// The temple structure that holds this kind.
    fn structure(self) -> &'static str {
        match self {
            Kind::PressurePlate => "minecraft:desert_pyramid",
            Kind::Tripwire => "minecraft:jungle_pyramid",
        }
    }

    fn is_trigger(self, block: &str) -> bool {
        match self {
            Kind::PressurePlate => block == "minecraft:stone_pressure_plate",
            Kind::Tripwire => block == "minecraft:tripwire_hook" || block == "minecraft:tripwire",
        }
    }

    fn is_payload(self, block: &str) -> bool {
        match self {
            Kind::PressurePlate => block == "minecraft:tnt",
            Kind::Tripwire => block == "minecraft:dispenser",
        }
    }
}

/// One temple's traps.
#[derive(Clone, Debug, PartialEq)]
pub struct Trap {
    pub dimension: String,
    pub origin: [i32; 3],
    pub kind: Kind,
    pub triggers: Vec<[i32; 3]>,
    pub payload: Vec<[i32; 3]>,
    pub disarmed: bool,
}

impl Trap {
    fn bounds(&self) -> ([i32; 3], [i32; 3]) {
        let mut lo = [i32::MAX; 3];
        let mut hi = [i32::MIN; 3];
        for p in self.triggers.iter().chain(&self.payload) {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        (lo, hi)
    }

    /// Whether `at` is within `range` of the box round its triggers.
    pub fn near(&self, at: [f64; 3], range: f64) -> bool {
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for p in &self.triggers {
            for i in 0..3 {
                lo[i] = lo[i].min(f64::from(p[i]));
                hi[i] = hi[i].max(f64::from(p[i]) + 1.0);
            }
        }
        (0..3).all(|i| at[i] >= lo[i] - range && at[i] <= hi[i] + range)
    }

    /// Whether a position found in another chunk belongs to this temple.
    fn same_temple(&self, dimension: &str, kind: Kind, p: [i32; 3]) -> bool {
        if self.dimension != dimension || self.kind != kind {
            return false;
        }
        let (lo, hi) = self.bounds();
        (0..3).all(|i| p[i] >= lo[i] - SAME_TEMPLE && p[i] <= hi[i] + SAME_TEMPLE)
    }
}

fn pos_tag(p: [i32; 3]) -> Tag {
    Tag::IntArray(p.to_vec())
}

fn read_positions(c: &Compound, key: &str) -> Vec<[i32; 3]> {
    match c.get(&key.into()) {
        Some(Tag::List(list)) => list
            .iter()
            .filter_map(|t| match t {
                Tag::IntArray(v) if v.len() == 3 => Some([v[0], v[1], v[2]]),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[allow(clippy::ptr_arg)] // the codec's signature
fn encode(traps: &Vec<Trap>) -> Result<Compound, AttachmentError> {
    let list = traps
        .iter()
        .map(|t| {
            let mut c = Compound::new();
            crate::core::nbt::put_string(&mut c, "Dimension", &t.dimension);
            c.insert("Origin".into(), pos_tag(t.origin));
            crate::core::nbt::put_string(&mut c, "Kind", t.kind.id());
            c.insert(
                "Triggers".into(),
                Tag::List(t.triggers.iter().map(|p| pos_tag(*p)).collect()),
            );
            c.insert(
                "Payload".into(),
                Tag::List(t.payload.iter().map(|p| pos_tag(*p)).collect()),
            );
            nbt::put_bool(&mut c, "Disarmed", t.disarmed);
            Tag::Compound(c)
        })
        .collect();
    let mut root = Compound::new();
    root.insert("Traps".into(), Tag::List(list));
    Ok(root)
}

fn decode(root: &Compound) -> Result<Vec<Trap>, AttachmentError> {
    Ok(nbt::compounds(root, "Traps")
        .iter()
        .map(|c| Trap {
            dimension: crate::core::nbt::string(c, "Dimension")
                .unwrap_or_else(|| "minecraft:overworld".into()),
            origin: match c.get(&"Origin".into()) {
                Some(Tag::IntArray(v)) if v.len() == 3 => [v[0], v[1], v[2]],
                _ => [0; 3],
            },
            kind: Kind::by_id(&crate::core::nbt::string(c, "Kind").unwrap_or_default()),
            triggers: read_positions(c, "Triggers"),
            payload: read_positions(c, "Payload"),
            disarmed: nbt::bool_or(c, "Disarmed", false),
        })
        .collect())
}

pub static TRAPS: AttachmentType<Vec<Trap>> = AttachmentType {
    namespace: "dndclasses",
    name: "vanilla_traps",
    default: Vec::new,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: false,
};

#[derive(Default)]
struct State {
    /// The saved traps, read once.
    traps: Option<Vec<Trap>>,
    /// (dimension, origin) to who has spotted it.
    spotted: HashMap<(String, [i32; 3]), HashSet<u128>>,
    retry_at: HashMap<u128, i64>,
    /// New chunks to look at for temples: (dimension, chunk).
    new_chunks: Vec<(String, [i32; 2])>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

/// Every recorded trap.
pub fn all(host: &mut dyn ServerHost) -> Vec<Trap> {
    if let Some(t) = with(|s| s.traps.clone()) {
        return t;
    }
    let loaded = TRAPS.get(host, Holder::Level).unwrap_or_default();
    with(|s| s.traps = Some(loaded.clone()));
    loaded
}

fn save(host: &mut dyn ServerHost, traps: Vec<Trap>) {
    let _ = TRAPS.set(host, Holder::Level, traps.clone());
    with(|s| s.traps = Some(traps));
}

/// The trap a trigger block belongs to.
pub fn at(host: &mut dyn ServerHost, dimension: &str, trigger: [i32; 3]) -> Option<Trap> {
    all(host)
        .into_iter()
        .find(|t| t.dimension == dimension && t.triggers.contains(&trigger))
}

fn spotted_by(trap: &Trap) -> HashSet<u128> {
    with(|s| {
        s.spotted
            .get(&(trap.dimension.clone(), trap.origin))
            .cloned()
            .unwrap_or_default()
    })
}

pub fn forget(player: u128) {
    with(|s| s.retry_at.remove(&player));
}

pub(crate) fn server_stopped() {
    if let Ok(mut g) = STATE.lock() {
        *g = None;
    }
}

// ---------------------------------------------------------------- generation

/// From `chunk_load`: a newly generated chunk, looked at for temples next tick.
pub fn chunk_generated(dimension: &str, chunk: [i32; 2]) {
    with(|s| s.new_chunks.push((dimension.to_string(), chunk)));
}

fn scan_new_chunks(host: &mut dyn ServerHost) {
    let chunks = with(|s| std::mem::take(&mut s.new_chunks));
    for (dimension, [cx, cz]) in chunks {
        let Some(level) = host.level(&dimension) else {
            continue;
        };
        let centre = [cx * 16 + 8, 64, cz * 16 + 8];
        let Some(structures) = level.structures_at(host, centre) else {
            continue;
        };
        for kind in [Kind::PressurePlate, Kind::Tripwire] {
            if structures.iter().any(|s| s.structure == kind.structure()) {
                record(host, level, &dimension, [cx, cz], kind);
            }
        }
    }
}

/// Records the trap blocks of one temple chunk.
fn record(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dimension: &str,
    [cx, cz]: [i32; 2],
    kind: Kind,
) {
    let mut triggers = Vec::new();
    let mut payload = Vec::new();
    for x in cx * 16..cx * 16 + 16 {
        for z in cz * 16..cz * 16 + 16 {
            for y in SCAN_Y.0..=SCAN_Y.1 {
                let Some(block) = level.block(host, [x, y, z]) else {
                    continue;
                };
                let id = block.id(host);
                if kind.is_trigger(&id) {
                    triggers.push([x, y, z]);
                } else if kind.is_payload(&id) {
                    payload.push([x, y, z]);
                }
            }
        }
    }
    if triggers.is_empty() && payload.is_empty() {
        return;
    }
    let mut traps = all(host);
    let first = triggers
        .first()
        .or(payload.first())
        .copied()
        .unwrap_or([0; 3]);
    let index = match traps
        .iter()
        .position(|t| t.same_temple(dimension, kind, first))
    {
        Some(i) => i,
        None => {
            traps.push(Trap {
                dimension: dimension.to_string(),
                origin: first,
                kind,
                triggers: Vec::new(),
                payload: Vec::new(),
                disarmed: false,
            });
            traps.len() - 1
        }
    };
    let trap = &mut traps[index];
    for p in triggers {
        if !trap.triggers.contains(&p) {
            trap.triggers.push(p);
        }
    }
    for p in payload {
        if !trap.payload.contains(&p) {
            trap.payload.push(p);
        }
    }
    fx::log(format!(
        "[Trap] Registered {} temple trap at {:?}: {} triggers, {} payload blocks so far",
        kind.id(),
        trap.origin,
        trap.triggers.len(),
        trap.payload.len()
    ));
    save(host, traps);
}

// ---------------------------------------------------------------- spotting

pub(crate) fn tick(host: &mut dyn ServerHost) {
    scan_new_chunks(host);
    let traps = all(host);
    if traps.is_empty() {
        return;
    }
    for level in host.levels().list_levels() {
        if fx::now(host, level) % SPOT_INTERVAL != 0 {
            continue;
        }
        let Some(dimension) = level.dimension().id(host) else {
            continue;
        };
        let players: Vec<PlayerRef> = fx::players(host, level)
            .into_iter()
            .filter(|p| Creature::player(*p).alive(host) && !p.is_spectator(host).unwrap_or(false))
            .collect();
        for &player in &players {
            let at = fx::pos_of(host, player.entity());
            for trap in traps
                .iter()
                .filter(|t| t.dimension == dimension && !t.disarmed && t.near(at, SPOT_RANGE))
            {
                let close: Vec<[i32; 3]> = trap
                    .triggers
                    .iter()
                    .copied()
                    .filter(|p| fx::dist_sq(at, fx::centre(*p)) <= SPOT_RANGE * SPOT_RANGE)
                    .collect();
                if close.is_empty() || !spots(host, player, trap) {
                    continue;
                }
                let key = (trap.dimension.clone(), trap.origin);
                if with(|s| s.spotted.entry(key).or_default().insert(player.uuid())) {
                    fx::bar(
                        host,
                        player,
                        Label::tr_args(
                            "trap.dndclasses.spotted",
                            vec![Label::tr(trap.kind.translation_key())],
                        ),
                    );
                    fx::log(format!(
                        "[Trap] {} spots the {} temple trap at {:?}",
                        fx::name(host, player),
                        trap.kind.id(),
                        close[0]
                    ));
                }
                // TODO(horizon-api): no per-player particles; the outline is drawn only while every player near
                // it has spotted the trap too.
                let centre = fx::centre(close[0]);
                if auras::private_ok(host, &players, centre, |h, p| spots(h, p, trap)) {
                    for trigger in close {
                        outline(host, level, trigger);
                    }
                }
            }
        }
    }
}

/// Rogues and Rangers, a sharp enough passive Perception, or a party member who has spotted it.
fn spots(host: &mut dyn ServerHost, player: PlayerRef, trap: &Trap) -> bool {
    let spotted = spotted_by(trap);
    if spotted.contains(&player.uuid()) {
        return true;
    }
    let class = sheet::class_of(host, player.uuid());
    if class == DndClass::Rogue
        || class == DndClass::Ranger
        || perception::notices_passively(host, player, Skill::Perception, DC)
    {
        return true;
    }
    let party = crate::systems::party::members(host, player.uuid());
    spotted.iter().any(|m| party.contains(m))
}

fn outline(host: &mut dyn ServerHost, level: LevelRef, tile: [i32; 3]) {
    let hook = level
        .block(host, tile)
        .is_some_and(|b| b.id(host) == "minecraft:tripwire_hook");
    let y = f64::from(tile[1]) + if hook { 0.5 } else { 0.12 };
    let (x, z) = (f64::from(tile[0]), f64::from(tile[2]));
    for i in 0..4 {
        let t = f64::from(i) / 4.0;
        for p in [
            [x + t, y, z],
            [x + 1.0, y, z + t],
            [x + 1.0 - t, y, z + 1.0],
            [x, y, z + 1.0 - t],
        ] {
            fx::dust(host, level, p, OUTLINE, 0.9, 1, [0.0; 3], 0.0);
        }
    }
}

// ---------------------------------------------------------------- disarming

/// Rogues are its primary disarmers, Artificers its secondary ones.
pub fn eligibility(class: DndClass) -> Eligibility {
    match class {
        DndClass::Rogue => Eligibility::Primary,
        DndClass::Artificer => Eligibility::Secondary,
        _ => Eligibility::None,
    }
}

/// A server right click on a block: sneak + empty main hand on a recorded trigger tries to disarm it. True
/// cancels the vanilla use.
pub fn on_use(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    main_hand: bool,
    held: Option<&ItemStack>,
) -> bool {
    if !main_hand
        || held.is_some()
        || player.entity().is_crouching(host) != Some(true)
        || player.is_spectator(host).unwrap_or(false)
    {
        return false;
    }
    let Some(dimension) = level.dimension().id(host) else {
        return false;
    };
    let Some(trap) = at(host, &dimension, pos) else {
        return false;
    };
    let name = Label::tr(trap.kind.translation_key());
    if trap.disarmed || !armed(host, level, &trap) {
        fx::bar(
            host,
            player,
            Label::tr(if trap.disarmed {
                "trap.dndclasses.already_disarmed"
            } else {
                "trap.dndclasses.already_spent"
            }),
        );
        return true;
    }
    if !eligibility(sheet::class_of(host, player.uuid())).can_try()
        && !player.is_creative(host).unwrap_or(false)
    {
        if spots(host, player, &trap) {
            fx::bar(host, player, Label::tr("trap.dndclasses.rogue_only"));
            return true;
        }
        return false;
    }
    let now = fx::now(host, level);
    if with(|s| s.retry_at.get(&player.uuid()).is_some_and(|r| now < *r)) {
        fx::bar(
            host,
            player,
            Label::tr("skill.dndclasses.lockpicking.steady"),
        );
        return true;
    }
    let roll = checks::skill(host, player, Skill::ThievesTools, DC, &["trap"])
        .label(DISARM)
        .roll(host);
    fx::log(format!(
        "[Trap] {} disarms the {} temple trap at {pos:?}: {} + {} = {} vs DC {DC} -> {:?}",
        fx::name(host, player),
        trap.kind.id(),
        roll.natural,
        roll.modifier,
        roll.total(),
        roll.outcome
    ));
    if roll.succeeded() {
        with(|s| s.retry_at.remove(&player.uuid()));
        let key = if roll.outcome == Outcome::Critical {
            "skill.dndclasses.disarm.critical"
        } else {
            "skill.dndclasses.disarm.success"
        };
        hud::show(host, player, &roll, Label::tr_args(key, vec![name]));
        disarm(host, level, &trap, player);
        return true;
    }
    let fumble = roll.outcome == Outcome::Fumble;
    with(|s| {
        s.retry_at.insert(
            player.uuid(),
            now + if fumble {
                FUMBLE_COOLDOWN_TICKS
            } else {
                FAIL_COOLDOWN_TICKS
            },
        )
    });
    if fumble {
        hud::show(
            host,
            player,
            &roll,
            Label::tr_args("skill.dndclasses.disarm.failure", vec![name]),
        );
        set_off(host, level, &trap, player);
    } else {
        hud::show(
            host,
            player,
            &roll,
            Label::tr_args("trap.dndclasses.temple.holds", vec![name]),
        );
        fx::sound(
            host,
            level,
            fx::centre(pos),
            "minecraft:block.tripwire.click_on",
            SoundSource::Blocks,
            0.6,
            0.8,
        );
    }
    true
}

fn is_payload(host: &dyn mod_api::Host, level: LevelRef, pos: [i32; 3], kind: Kind) -> bool {
    level
        .block(host, pos)
        .is_some_and(|b| kind.is_payload(&b.id(host)))
}

/// Whether any of its payload (TNT, dispensers) is still there.
pub fn armed(host: &dyn mod_api::Host, level: LevelRef, trap: &Trap) -> bool {
    trap.payload
        .iter()
        .any(|p| is_payload(host, level, *p, trap.kind))
}

fn set_block(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], id: &str) {
    if let Some(state) = fx::block_state(host, id) {
        let _ = level.set_block(host, pos, state, mod_api::BlockUpdateFlags::CLIENTS);
    }
}

/// A successful disarm: the payload is made safe, the trap is gone for good.
fn disarm(host: &mut dyn ServerHost, level: LevelRef, trap: &Trap, player: PlayerRef) {
    let mut removed = 0;
    for &pos in &trap.payload {
        if !is_payload(host, level, pos, trap.kind) {
            continue;
        }
        // TODO(horizon-api): no container clear; the dispenser's arrows go with the block as it's replaced.
        set_block(
            host,
            level,
            pos,
            if trap.kind == Kind::PressurePlate {
                "minecraft:sandstone"
            } else {
                "minecraft:mossy_cobblestone"
            },
        );
        removed += 1;
    }
    if trap.kind == Kind::Tripwire {
        // Hooks first, so taking the string away can't pull the wire
        for want in ["minecraft:tripwire_hook", "minecraft:tripwire"] {
            for &pos in &trap.triggers {
                if level.block(host, pos).is_some_and(|b| b.id(host) == want) {
                    set_block(host, level, pos, "minecraft:air");
                }
            }
        }
    }
    let mut traps = all(host);
    if let Some(t) = traps
        .iter_mut()
        .find(|t| t.dimension == trap.dimension && t.origin == trap.origin)
    {
        t.disarmed = true;
    }
    save(host, traps);
    let (item, count) = if trap.kind == Kind::PressurePlate {
        ("minecraft:redstone", 1)
    } else {
        ("minecraft:arrow", TRIPWIRE_ARROWS)
    };
    give(host, player, item, count);
    let feet = fx::pos_of(host, player.entity());
    fx::sound(
        host,
        level,
        feet,
        "minecraft:block.tripwire.detach",
        SoundSource::Blocks,
        1.0,
        1.2,
    );
    let xp = if player.is_creative(host).unwrap_or(false) {
        0
    } else {
        Tier::Medium.xp()
    };
    if xp > 0 {
        crate::d20::traps::add_xp(host, player, xp);
    }
    fx::log(format!(
        "[Trap] {} disarmed the {} temple trap at {:?}: {removed} payload blocks made safe, +{xp} class XP",
        fx::name(host, player),
        trap.kind.id(),
        trap.origin
    ));
}

fn give(host: &mut dyn ServerHost, player: PlayerRef, item: &str, count: u32) {
    let Ok(id) = mod_api::Identifier::parse(item) else {
        return;
    };
    let Some(key) = host.item_key(&id) else {
        return;
    };
    let Some(stack) = ItemStack::new(key, count) else {
        return;
    };
    // TODO(horizon-api): `give_stack` refuses when the inventory is full; Java dropped the rest at the player's feet.
    let _ = player.give_stack(host, stack);
}

/// A fumbled disarm sets it off on the player.
// TODO(horizon-api): no TNT or arrow spawn (`spawn_entity` makes mobs and declared entities only); they're
// summoned by command, so the TNT has no igniter and the arrows no shooter.
fn set_off(host: &mut dyn ServerHost, level: LevelRef, trap: &Trap, player: PlayerRef) {
    let Some(dimension) = level.dimension().id(host) else {
        return;
    };
    let eye = {
        let p = fx::pos_of(host, player.entity());
        [
            p[0],
            p[1] + player.entity().eye_height(host).unwrap_or(1.62),
            p[2],
        ]
    };
    let mut fired = 0;
    for &pos in &trap.payload {
        if !is_payload(host, level, pos, trap.kind) {
            continue;
        }
        let (x, y, z) = (
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        );
        if trap.kind == Kind::PressurePlate {
            set_block(host, level, pos, "minecraft:air");
            host.commands().run_command(&format!(
                "execute in {dimension} run summon minecraft:tnt {x} {y} {z} {{fuse:{TNT_FUSE}}}"
            ));
        } else {
            let from = [x, y + 0.5, z];
            let motion = arrow_motion(from, eye, 1.6);
            host.commands().run_command(&format!(
                "execute in {dimension} run summon minecraft:arrow {} {} {} {{pickup:0b,Motion:[{:.4}d,{:.4}d,{:.4}d]}}",
                from[0], from[1], from[2], motion[0], motion[1], motion[2]
            ));
            fx::sound(
                host,
                level,
                fx::centre(pos),
                "minecraft:block.dispenser.launch",
                SoundSource::Blocks,
                1.0,
                1.0,
            );
        }
        fired += 1;
    }
    if trap.kind == Kind::PressurePlate {
        let feet = fx::pos_of(host, player.entity());
        fx::sound(
            host,
            level,
            feet,
            "minecraft:entity.tnt.primed",
            SoundSource::Blocks,
            1.0,
            1.0,
        );
    }
    fx::log(format!(
        "[Trap] {} set off the {} temple trap at {:?} ({fired} payload blocks)",
        fx::name(host, player),
        trap.kind.id(),
        trap.origin
    ));
}

/// An arrow's velocity from `from` at `to` and `speed` blocks a tick (Java `setVelocity`, without its spread).
pub fn arrow_motion(from: [f64; 3], to: [f64; 3], speed: f64) -> [f64; 3] {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1e-6 {
        return [0.0; 3];
    }
    [d[0] / len * speed, d[1] / len * speed, d[2] / len * speed]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trap() -> Trap {
        Trap {
            dimension: "minecraft:overworld".into(),
            origin: [0, 60, 0],
            kind: Kind::Tripwire,
            triggers: vec![[0, 60, 0], [3, 60, 0]],
            payload: vec![[5, 61, 0]],
            disarmed: false,
        }
    }

    #[test]
    fn saves_and_loads() {
        let traps = vec![trap()];
        assert_eq!(decode(&encode(&traps).unwrap()).unwrap(), traps);
    }

    #[test]
    fn near_and_same_temple() {
        let t = trap();
        assert!(t.near([2.0, 61.0, 0.5], SPOT_RANGE));
        assert!(!t.near([20.0, 61.0, 0.5], SPOT_RANGE));
        assert!(t.same_temple("minecraft:overworld", Kind::Tripwire, [20, 60, 10]));
        assert!(!t.same_temple("minecraft:overworld", Kind::PressurePlate, [1, 60, 0]));
    }

    #[test]
    fn arrows_fly_at_the_target() {
        let m = arrow_motion([0.0; 3], [3.0, 4.0, 0.0], 1.6);
        assert!((m[0] - 0.96).abs() < 1e-9 && (m[1] - 1.28).abs() < 1e-9);
    }

    #[test]
    fn rogues_lead() {
        assert_eq!(eligibility(DndClass::Rogue), Eligibility::Primary);
        assert_eq!(eligibility(DndClass::Artificer), Eligibility::Secondary);
        assert_eq!(eligibility(DndClass::Fighter), Eligibility::None);
    }
}
