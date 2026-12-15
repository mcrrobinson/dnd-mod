//! Dungeon traps (Java `TrapTriggerBlockEntity`, `TrapKind`): one trigger block entity per trap holds its
//! state; the trap's other blocks (dart launchers, flame vents, spike strips, crumbling floor, loose ceiling)
//! are linked to it. A trap goes off when something steps on its tiles, stays spent until the dungeon
//! resets, then re-arms itself (a spike strip outside a dungeon resets on its own after 10 s).
//!
//! A Rogue (or Artificer) disarms one by sneak-using its tiles with an empty hand (`d20::traps`, Java
//! `TrapDisarm`); a failed lockpick or smashed lock sets off a needle trap under the chest.
//!
//! Not ported here (TODO(merge)): Perception outlines and the Search key's spotted/searched lists (d20; a
//! trap counts as spotted by passive trap sense only), and kobold and drow traps' faction rules (entities).

use mod_api::{BlockEntityTickEvent, BlockEntityTickReply, BlockEntityTicksEvent, Compound, EntityRef, Host, LevelRef, ServerHost, SoundSource, Tag};

use super::access::{self, TrapSave};
use super::ward::tag_pos;
use crate::core::{Ability, nbt};
use crate::quest::util::{self, TextExt, tr};

pub const TRAP_TRIGGER: &str = "dndclasses:trap_trigger";
pub const DART_LAUNCHER: &str = "dndclasses:dart_launcher";
pub const FLAME_VENT: &str = "dndclasses:flame_vent";
pub const SPIKE_TRAP: &str = "dndclasses:spike_trap";
pub const CRUMBLING_FLOOR: &str = "dndclasses:crumbling_floor";
pub const LOOSE_CEILING: &str = "dndclasses:loose_ceiling";
pub const KOBOLD_TRIPLINE: &str = "dndclasses:kobold_tripline";
pub const COLLAPSED_RUBBLE: &str = "dndclasses:collapsed_rubble";
pub const DART_TAG: &str = "dndclasses.trap_dart";
pub const DARTS: i32 = 3;
const DART_INTERVAL: i64 = 5;
const POISON_DART_TICKS: i32 = 4 * 20;
const FLAME_TICKS: i64 = 20;
const FIRE_SECONDS: i32 = 3;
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
/// A spent spike strip outside a dungeon resets itself this long after it went off.
pub const SPIKE_RESET_TICKS: i64 = 200;

/// What a trap does when it's set off.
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
    pub const ALL: [TrapKind; 6] = [TrapKind::Dart, TrapKind::Flame, TrapKind::Pit, TrapKind::Needle, TrapKind::Rockfall, TrapKind::Spikes];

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

    pub fn by_id(id: &str) -> TrapKind {
        TrapKind::ALL.into_iter().find(|k| k.id() == id).unwrap_or(TrapKind::Dart)
    }
}

/// A trap's saved state (the Java's keys).
#[derive(Clone, Debug, PartialEq)]
pub struct Trap {
    pub kind: TrapKind,
    pub start_key: i64,
    pub tier: i32,
    pub armed: bool,
    pub disarmed: bool,
    pub spent_at: i32,
    /// One past the dungeon reset its disarm reward was last claimed in.
    pub rewarded_at: i32,
    pub linked: Vec<[i32; 3]>,
    pub crumbles: Vec<[i32; 3]>,
    pub ladder: Option<[i32; 3]>,
    pub ladder_facing: String,
    pub darts_left: i32,
    pub next_dart: i64,
    pub poison_darts: bool,
    pub dart_target: Option<u128>,
    pub flame_until: i64,
    pub crumble_at: i64,
    pub rockfall_at: i64,
    pub impact_at: i64,
    pub spikes_until: i64,
    pub spent_time: i64,
    pub buried: bool,
    pub covering: String,
    pub rubble: Vec<[i32; 3]>,
}

fn int_positions(c: &Compound, key: &str) -> Vec<[i32; 3]> {
    super::ward::positions(c, key)
}

fn put_int_positions(c: &mut Compound, key: &str, list: &[[i32; 3]]) {
    c.insert(key.into(), Tag::List(list.iter().map(|p| Tag::IntArray(p.to_vec())).collect()));
}

/// Java `BlockPos.fromLong`.
pub fn pos_from_long(l: i64) -> [i32; 3] {
    [(l >> 38) as i32, ((l << 52) >> 52) as i32, ((l << 26) >> 38) as i32]
}

impl Trap {
    pub fn from_nbt(c: &Compound) -> Self {
        let long_or = |k: &str, d: i64| super::state::long(c, k, d);
        Self {
            kind: TrapKind::by_id(&nbt::string(c, "Kind").unwrap_or_default()),
            start_key: long_or("StartKey", 0),
            tier: nbt::int_or(c, "Tier", 1),
            armed: nbt::int(c, "Armed").is_none_or(|a| a != 0),
            disarmed: nbt::int_or(c, "Disarmed", 0) != 0,
            spent_at: nbt::int_or(c, "SpentAt", 0),
            rewarded_at: nbt::int_or(c, "RewardedAt", 0),
            linked: int_positions(c, "Linked"),
            crumbles: int_positions(c, "Crumbles"),
            ladder: match c.get(&"Ladder".into()) {
                Some(Tag::Long(l)) => Some(pos_from_long(*l)),
                Some(t) => tag_pos(t),
                None => None,
            },
            ladder_facing: nbt::string(c, "LadderFacing").unwrap_or_else(|| "north".to_owned()),
            darts_left: nbt::int_or(c, "DartsLeft", 0),
            next_dart: long_or("NextDart", 0),
            poison_darts: nbt::int_or(c, "PoisonDarts", 0) != 0,
            dart_target: c.get(&"DartTarget".into()).and_then(super::ward::tag_uuid),
            flame_until: long_or("FlameUntil", -1),
            crumble_at: long_or("CrumbleAt", -1),
            rockfall_at: long_or("RockfallAt", -1),
            impact_at: long_or("ImpactAt", -1),
            spikes_until: long_or("SpikesUntil", -1),
            spent_time: long_or("SpentTime", -1),
            buried: nbt::int_or(c, "Buried", 0) != 0,
            covering: nbt::string(c, "Covering").unwrap_or_else(|| "stone".to_owned()),
            rubble: int_positions(c, "Rubble"),
        }
    }

    pub fn write(&self, c: &mut Compound) {
        nbt::put_string(c, "Kind", self.kind.id());
        c.insert("StartKey".into(), Tag::Long(self.start_key));
        nbt::put_int(c, "Tier", self.tier);
        c.insert("Armed".into(), Tag::Byte(i8::from(self.armed)));
        c.insert("Disarmed".into(), Tag::Byte(i8::from(self.disarmed)));
        nbt::put_int(c, "SpentAt", self.spent_at);
        nbt::put_int(c, "RewardedAt", self.rewarded_at);
        put_int_positions(c, "Linked", &self.linked);
        put_int_positions(c, "Crumbles", &self.crumbles);
        nbt::put_int(c, "DartsLeft", self.darts_left);
        c.insert("NextDart".into(), Tag::Long(self.next_dart));
        c.insert("PoisonDarts".into(), Tag::Byte(i8::from(self.poison_darts)));
        match self.dart_target {
            Some(u) => {
                c.insert("DartTarget".into(), super::ward::uuid_tag(u));
            }
            None => {
                c.remove(&"DartTarget".into());
            }
        }
        for (k, v) in [
            ("FlameUntil", self.flame_until),
            ("CrumbleAt", self.crumble_at),
            ("RockfallAt", self.rockfall_at),
            ("ImpactAt", self.impact_at),
            ("SpikesUntil", self.spikes_until),
            ("SpentTime", self.spent_time),
        ] {
            c.insert(k.into(), Tag::Long(v));
        }
    }

    /// No effect still running (darts, flames, a crumbling pit, falling rocks, spikes).
    fn idle(&self) -> bool {
        self.darts_left <= 0 && self.crumble_at < 0 && self.flame_until < 0 && self.rockfall_at < 0 && self.impact_at < 0 && self.spikes_until < 0
    }
}

/// The dungeon's current tier (an admin may have changed it), else the one the trap was built with.
fn tier(dim: &str, trap: &Trap) -> i32 {
    if trap.start_key != 0 {
        super::get(dim, trap.start_key).map_or(trap.tier, |s| s.tier())
    } else {
        trap.tier
    }
}

fn resets(dim: &str, trap: &Trap) -> i32 {
    super::get(dim, trap.start_key).map_or(trap.spent_at, |s| s.resets())
}

// ------------------------------------------------------------------ ticking

struct TrapPart;

#[mod_api::horizon_part]
impl mod_api::BlockPart for TrapPart {}

#[mod_api::horizon_part]
impl mod_api::BlockEntityPart for TrapPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        if event.block == TRAP_TRIGGER {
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
    let kind = r.block_entity_type("trap_trigger").blocks(&["trap_trigger"]).build();
    if let Err(e) = r.block_entity_part(&kind, TrapPart) {
        log::warn!("[Trap] trap part refused: {e:?}");
    }
    crate::d20::lockpicking::on_spring(lock_sprung);
}

/// Java `TrapDisarm.lockFailed/lockForced`: a slipped pick or a smashed lock sets off an armed needle trap
/// under either half of the chest.
fn lock_sprung(host: &mut dyn ServerHost, player: mod_api::PlayerRef, level: LevelRef, chest: [i32; 3], other: Option<[i32; 3]>) {
    for half in std::iter::once(chest).chain(other) {
        let below = [half[0], half[1] - 1, half[2]];
        let Some(data) = host.block_entity(level, below).and_then(|be| be.data(host)) else { continue };
        let trap = Trap::from_nbt(&data);
        if data.contains_key(&"Kind".into()) && trap.kind == TrapKind::Needle && trap.armed {
            trigger_at(host, level, below, Some(player.entity()));
            return;
        }
    }
}

fn tick(host: &mut dyn ServerHost, pos: [i32; 3], data: &mut Compound) -> bool {
    let dim = host.dimension().to_owned();
    let Some(level) = host.level(&dim) else { return false };
    if !data.contains_key(&"Kind".into()) {
        return false;
    }
    let mut trap = Trap::from_nbt(data);
    let before = trap.clone();
    let now = level.game_time(host).unwrap_or(0);
    run_effects(host, level, &dim, pos, &mut trap, now);
    if trap.armed {
        if trap.kind != TrapKind::Needle && now % 2 == 0 {
            check_pressure(host, level, &dim, pos, &mut trap, now);
        }
    } else if now % 20 == 0 && trap.idle() {
        if trap.start_key != 0 && super::is_loaded(&dim) && resets(&dim, &trap) != trap.spent_at {
            rearm(host, level, pos, &mut trap, "dungeon reset");
        } else if trap.start_key == 0 {
            if trap.spent_time < 0 {
                trap.spent_time = now;
            }
            if !trap.disarmed && trap.kind == TrapKind::Spikes && now - trap.spent_time >= SPIKE_RESET_TICKS {
                rearm(host, level, pos, &mut trap, "the spikes reset");
            }
        }
    }
    if trap == before {
        return false;
    }
    trap.write(data);
    true
}

/// The trigger and every tile that sets it off.
fn pressure_tiles(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], trap: &Trap) -> Vec<[i32; 3]> {
    let mut tiles = Vec::new();
    if !trap.buried {
        tiles.push(pos);
    }
    for &p in &trap.linked {
        match access::block_id(host, level, p).as_deref() {
            Some(FLAME_VENT | SPIKE_TRAP) => tiles.push(p),
            Some(KOBOLD_TRIPLINE) => tiles.push([p[0], p[1] - 1, p[2]]),
            _ => {}
        }
    }
    for &p in &trap.crumbles {
        if access::is_block(host, level, p, CRUMBLING_FLOOR) {
            tiles.push(p);
        }
    }
    tiles
}

/// Entities over the tiles, up to `height` above them.
fn over(host: &mut dyn ServerHost, level: LevelRef, tiles: &[[i32; 3]], height: f64, grow: f64) -> Vec<EntityRef> {
    let Some(first) = tiles.first() else { return Vec::new() };
    let mut min = [f64::from(first[0]), f64::from(first[1]) + 1.0, f64::from(first[2])];
    let mut max = [min[0] + 1.0, min[1] + height, min[2] + 1.0];
    for t in tiles {
        min[0] = min[0].min(f64::from(t[0]));
        min[1] = min[1].min(f64::from(t[1]) + 1.0);
        min[2] = min[2].min(f64::from(t[2]));
        max[0] = max[0].max(f64::from(t[0]) + 1.0);
        max[1] = max[1].max(f64::from(t[1]) + 1.0 + height);
        max[2] = max[2].max(f64::from(t[2]) + 1.0);
    }
    level
        .entities_in(host, [min[0] - grow, min[1], min[2] - grow], [max[0] + grow, max[1], max[2] + grow])
        .unwrap_or_default()
}

fn alive(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    host.living(e).and_then(|l| l.alive(host)).unwrap_or(false)
}

/// Living things and dropped items set it off; creative and spectator players don't.
fn can_set_off(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    if host.living(e).is_some() {
        return alive(host, e) && access::affected(host, e);
    }
    e.kind(host).is_some_and(|k| k.id(host) == "minecraft:item")
}

fn check_pressure(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &mut Trap, now: i64) {
    let tiles = pressure_tiles(host, level, pos, trap);
    for e in over(host, level, &tiles, 0.5, 0.0) {
        if !can_set_off(host, e) {
            continue;
        }
        let Some(p) = e.position(host) else { continue };
        let under = access::block_of([p[0], p[1] - 0.05, p[2]]);
        if tiles.contains(&under) && (e.on_ground(host).unwrap_or(false) || p[1] - f64::from(under[1] + 1) < 0.05) {
            trigger(host, level, dim, pos, trap, Some(e), now);
            return;
        }
    }
}

/// Sets the trap off (`cause` is whatever stepped on it; may be None). Does nothing if it isn't armed.
pub fn trigger(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &mut Trap, cause: Option<EntityRef>, now: i64) {
    if !trap.armed {
        return;
    }
    spend(host, level, dim, pos, trap, false, now);
    let tier = tier(dim, trap);
    log::info!("[Trap] {} trap at {pos:?} set off (tier {tier}, DC {})", trap.kind.id(), access::trap_dc(tier));
    let at = access::centre(pos);
    access::sound(host, level, at, "minecraft:block.stone_pressure_plate.click_on", SoundSource::Blocks, 0.8, 0.6);
    match trap.kind {
        TrapKind::Dart => start_darts(host, level, dim, pos, trap, cause, now),
        TrapKind::Flame => flames(host, level, dim, pos, trap, now),
        TrapKind::Pit => {
            trap.crumble_at = now + CRUMBLE_DELAY;
            access::sound(host, level, at, "minecraft:block.pointed_dripstone.break", SoundSource::Blocks, 1.0, 0.6);
        }
        TrapKind::Needle => {
            if let Some(victim) = cause.filter(|e| host.living(*e).is_some()) {
                needle(host, level, dim, pos, trap, victim);
            }
        }
        TrapKind::Rockfall => {
            trap.rockfall_at = now + ROCKFALL_DELAY;
            access::sound(host, level, at, "minecraft:block.gravel.break", SoundSource::Blocks, 1.5, 0.5);
            access::sound(host, level, at, "minecraft:block.grindstone.use", SoundSource::Blocks, 0.8, 0.4);
        }
        TrapKind::Spikes => spikes(host, level, dim, pos, trap, now),
    }
}

/// Spent (false) or disarmed (true): no longer armed until the dungeon resets.
fn spend(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &mut Trap, disarm: bool, now: i64) {
    trap.armed = false;
    trap.disarmed = disarm;
    trap.spent_at = resets(dim, trap);
    trap.spent_time = now;
    access::set_prop(host, level, pos, "armed", "false");
}

/// Arms it again: put back a pit's floor, clear a rockfall's rubble, put out the vents, pull in the spikes.
pub fn rearm(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], trap: &mut Trap, why: &str) {
    trap.armed = true;
    trap.disarmed = false;
    trap.darts_left = 0;
    trap.crumble_at = -1;
    trap.flame_until = -1;
    trap.rockfall_at = -1;
    trap.impact_at = -1;
    trap.spikes_until = -1;
    let floor = format!("{CRUMBLING_FLOOR}[covering={}]", trap.covering);
    for &p in &trap.crumbles {
        if !access::is_block(host, level, p, CRUMBLING_FLOOR) {
            access::set(host, level, p, &floor);
        }
    }
    for &p in &trap.rubble {
        if access::is_block(host, level, p, COLLAPSED_RUBBLE) {
            access::set(host, level, p, "minecraft:air");
        }
    }
    set_linked(host, level, trap, FLAME_VENT, "lit", false);
    set_linked(host, level, trap, SPIKE_TRAP, "extended", false);
    access::set_prop(host, level, pos, "armed", "true");
    log::info!("[Trap] {} trap at {pos:?} re-armed ({why})", trap.kind.id());
}

fn set_linked(host: &mut dyn ServerHost, level: LevelRef, trap: &Trap, block: &str, prop: &str, on: bool) {
    for &p in &trap.linked {
        if access::is_block(host, level, p, block) {
            access::set_prop(host, level, p, prop, if on { "true" } else { "false" });
        }
    }
}

fn linked_of(host: &mut dyn ServerHost, level: LevelRef, trap: &Trap, block: &str) -> Vec<[i32; 3]> {
    trap.linked.iter().copied().filter(|p| access::is_block(host, level, *p, block)).collect()
}

fn run_effects(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &mut Trap, now: i64) {
    if trap.rockfall_at >= 0 {
        if now >= trap.rockfall_at {
            trap.rockfall_at = -1;
            drop_rocks(host, level, pos, trap);
            trap.impact_at = now + ROCKFALL_IMPACT;
        } else {
            for p in linked_of(host, level, trap, LOOSE_CEILING) {
                access::particles(host, level, "minecraft:ash", [f64::from(p[0]) + 0.5, f64::from(p[1]) - 0.05, f64::from(p[2]) + 0.5], [0.4, 0.0, 0.4], 0.0, 2);
            }
        }
    }
    if trap.impact_at >= 0 && now >= trap.impact_at {
        trap.impact_at = -1;
        rockfall(host, level, dim, pos, trap);
    }
    if trap.spikes_until >= 0 && now >= trap.spikes_until {
        trap.spikes_until = -1;
        set_linked(host, level, trap, SPIKE_TRAP, "extended", false);
        access::sound(host, level, access::centre(pos), "minecraft:block.piston.contract", SoundSource::Blocks, 0.6, 1.4);
    }
    if trap.darts_left > 0 && now >= trap.next_dart {
        fire_dart(host, level, dim, pos, trap);
        trap.darts_left -= 1;
        trap.next_dart = now + DART_INTERVAL;
    }
    if trap.flame_until >= 0 {
        if now >= trap.flame_until {
            trap.flame_until = -1;
            set_linked(host, level, trap, FLAME_VENT, "lit", false);
        } else if now % 2 == 0 {
            for p in linked_of(host, level, trap, FLAME_VENT) {
                let c = access::centre(p);
                access::particles(host, level, "minecraft:flame", [c[0], c[1] + 0.7, c[2]], [0.2, 0.5, 0.2], 0.02, 8);
            }
        }
    }
    if trap.crumble_at >= 0 && now >= trap.crumble_at {
        trap.crumble_at = -1;
        open_pit(host, level, dim, pos, trap);
    }
}

// ------------------------------------------------------------------ the effects

fn start_darts(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &mut Trap, cause: Option<EntityRef>, now: i64) {
    let target = cause.filter(|e| host.living(*e).is_some()).or_else(|| {
        let c = access::centre(pos);
        let bbox = super::state::BlockBox::new([pos[0] - 4, pos[1] - 4, pos[2] - 4], [pos[0] + 4, pos[1] + 4, pos[2] + 4]);
        let mut near = access::living_in(host, level, &bbox, 0.0);
        near.sort_by(|a, b| {
            let d = |e: &EntityRef, h: &mut dyn ServerHost| e.position(h).map_or(f64::MAX, |p| (p[0] - c[0]).powi(2) + (p[1] - c[1] - 0.5).powi(2) + (p[2] - c[2]).powi(2));
            d(a, host).total_cmp(&d(b, host))
        });
        near.into_iter().next()
    });
    trap.dart_target = target.and_then(|t| t.uuid(host));
    trap.poison_darts = true;
    // TODO(merge): entities — a drow dart trap's Drow Poison (CON DC 13) instead of the DEX save.
    if let Some(t) = target {
        let exposure = access::trap_exposure(pos);
        let save = TrapSave { ability: Ability::Dex, dc: access::trap_dc(tier(dim, trap)), kind: "dart", exposure: &exposure, halves_damage: false, messages: true, poison: false };
        trap.poison_darts = access::save(host, t, save).failed();
    }
    trap.darts_left = DARTS;
    trap.next_dart = now;
}

fn fire_dart(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &Trap) {
    let centre = access::centre(pos);
    let target = trap.dart_target.and_then(|u| access::by_uuid(host, u)).filter(|e| alive(host, *e));
    let aim = target
        .and_then(|t| {
            let p = t.position(host)?;
            let [_, h] = t.dimensions(host).unwrap_or([0.6, 1.8]);
            let d = (p[0] - centre[0]).powi(2) + (p[1] - centre[1]).powi(2) + (p[2] - centre[2]).powi(2);
            (d < 16.0 * 16.0).then_some([p[0], p[1] + h * 0.6, p[2]])
        })
        .unwrap_or([centre[0], centre[1] + 1.0, centre[2]]);
    let damage = 1.0 + 0.67 * f64::from(tier(dim, trap) - 1);
    for launcher in linked_of(host, level, trap, DART_LAUNCHER) {
        let facing = access::prop(host, level, launcher, "facing").unwrap_or_else(|| "north".to_owned());
        let (fx, fz) = match facing.as_str() {
            "south" => (0.0, 1.0),
            "west" => (-1.0, 0.0),
            "east" => (1.0, 0.0),
            _ => (0.0, -1.0),
        };
        let c = access::centre(launcher);
        let from = [c[0] + fx * 0.7, c[1], c[2] + fz * 0.7];
        let dir = [aim[0] - from[0], aim[1] - from[1], aim[2] - from[2]];
        let horizontal = (dir[0] * dir[0] + dir[2] * dir[2]).sqrt();
        let dir = [dir[0], dir[1] + horizontal * 0.05, dir[2]];
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(1e-6);
        let v = [dir[0] / len * 1.5, dir[1] / len * 1.5, dir[2] / len * 1.5];
        let item = if trap.poison_darts {
            format!("item:{{id:\"minecraft:tipped_arrow\",count:1,components:{{\"minecraft:potion_contents\":{{custom_effects:[{{id:\"minecraft:poison\",duration:{POISON_DART_TICKS},amplifier:0b}}]}}}}}},")
        } else {
            String::new()
        };
        let snbt = format!("{{{item}Motion:[{:.4}d,{:.4}d,{:.4}d],damage:{damage:.3}d,pickup:0b,Tags:[\"{DART_TAG}\"]}}", v[0], v[1], v[2]);
        if let Ok(nbt) = crate::dm::snbt::parse_compound(&snbt) {
            host.summon(dim, "minecraft:arrow", from, nbt);
        }
        access::sound(host, level, c, "minecraft:block.dispenser.launch", SoundSource::Blocks, 1.0, 1.4);
    }
}

fn victims(host: &mut dyn ServerHost, level: LevelRef, tiles: &[[i32; 3]], height: f64, grow: f64) -> Vec<EntityRef> {
    over(host, level, tiles, height, grow)
        .into_iter()
        .filter(|e| host.living(*e).is_some() && alive(host, *e) && access::affected(host, *e))
        .collect()
}

fn flames(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &mut Trap, now: i64) {
    trap.flame_until = now + FLAME_TICKS;
    set_linked(host, level, trap, FLAME_VENT, "lit", true);
    access::sound(host, level, access::centre(pos), "minecraft:item.firecharge.use", SoundSource::Blocks, 1.2, 0.8);
    let mut row = vec![pos];
    row.extend(linked_of(host, level, trap, FLAME_VENT));
    let tier = tier(dim, trap);
    let base = 4.0 + 2.0 * (tier - 1) as f32;
    for victim in victims(host, level, &row, 2.5, 0.3) {
        let exposure = access::trap_exposure(pos);
        let save = TrapSave { ability: Ability::Dex, dc: access::trap_dc(tier), kind: "flame", exposure: &exposure, halves_damage: true, messages: false, poison: false };
        let result = access::save(host, victim, save);
        let damage = result.damage(base);
        log::info!("[Trap] flame hits {} for {damage}", victim.name(host).unwrap_or_default());
        access::trap_damage(host, victim, damage);
        if result.failed() {
            victim.set_remaining_fire_ticks(host, FIRE_SECONDS * 20);
        }
    }
}

fn open_pit(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &Trap) {
    let safe = [f64::from(pos[0]) + 0.5, f64::from(pos[1] + 1), f64::from(pos[2]) + 0.5];
    let dc = access::trap_dc(tier(dim, trap));
    for victim in victims(host, level, &trap.crumbles, 1.0, 0.0) {
        let exposure = access::trap_exposure(pos);
        let save = TrapSave { ability: Ability::Dex, dc, kind: "pit", exposure: &exposure, halves_damage: false, messages: true, poison: false };
        if access::save(host, victim, save).succeeded() {
            victim.teleport_to(host, safe, None);
            victim.set_fall_distance(host, 0.0);
        }
    }
    for &p in &trap.crumbles {
        if !access::is_block(host, level, p, CRUMBLING_FLOOR) {
            continue;
        }
        access::particles(host, level, "minecraft:poof", access::centre(p), [0.3, 0.3, 0.3], 0.0, 10);
        let next = if Some(p) == trap.ladder { format!("minecraft:ladder[facing={}]", trap.ladder_facing) } else { "minecraft:air".to_owned() };
        access::set(host, level, p, &next);
    }
    access::sound(host, level, access::centre(pos), "minecraft:block.gravel.break", SoundSource::Blocks, 1.2, 0.5);
}

/// The rocks break loose: rubble falls from under every loose ceiling block (it never lands as a block).
fn drop_rocks(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], trap: &Trap) {
    let dim = super::dim_of(host, level);
    for p in linked_of(host, level, trap, LOOSE_CEILING) {
        let below = [p[0], p[1] - 1, p[2]];
        if access::is_air(host, level, below)
            && let Ok(nbt) = crate::dm::snbt::parse_compound(&format!("{{BlockState:{{Name:\"{COLLAPSED_RUBBLE}\"}},DropItem:0b,CancelDrop:1b,Time:1}}"))
        {
            host.summon(&dim, "minecraft:falling_block", access::centre(below), nbt);
        }
    }
    let up = access::centre([pos[0], pos[1] + 2, pos[2]]);
    access::sound(host, level, up, "minecraft:entity.generic.explode", SoundSource::Blocks, 0.6, 0.6);
    access::sound(host, level, up, "minecraft:block.stone.break", SoundSource::Blocks, 1.5, 0.5);
}

/// Everyone under the loose ceiling is hit; rubble is left on the floor.
fn rockfall(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &Trap) {
    let tier = tier(dim, trap);
    let base = 4.0 + 2.0 * tier as f32;
    let tiles: Vec<[i32; 3]> = trap.rubble.iter().map(|t| [t[0], t[1] - 1, t[2]]).collect();
    for victim in victims(host, level, &tiles, 3.0, 0.0) {
        let exposure = access::trap_exposure(pos);
        let save = TrapSave { ability: Ability::Dex, dc: access::trap_dc(tier), kind: "rockfall", exposure: &exposure, halves_damage: true, messages: true, poison: false };
        let result = access::save(host, victim, save);
        let damage = result.damage(base);
        log::info!("[Trap] rockfall hits {} for {damage}", victim.name(host).unwrap_or_default());
        access::trap_damage(host, victim, damage);
        if result.failed() && alive(host, victim) {
            let creature = crate::d20::Creature::of(host, victim);
            crate::d20::conditions::of(creature, crate::d20::conditions::Condition::Prone)
                .key("rockfall")
                .source_name_key("trap.dndclasses.rockfall")
                .ticks(ROCKFALL_PRONE_TICKS)
                .apply(host);
        }
    }
    for &t in &trap.rubble {
        if access::is_air(host, level, t) {
            let layers = 1 + util::random_int(3);
            access::set(host, level, t, &format!("{COLLAPSED_RUBBLE}[layers={layers}]"));
        }
    }
    access::sound(host, level, access::centre([pos[0], pos[1] + 1, pos[2]]), "minecraft:block.gravel.fall", SoundSource::Blocks, 1.5, 0.6);
}

fn spikes(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &mut Trap, now: i64) {
    trap.spikes_until = now + SPIKE_TICKS;
    set_linked(host, level, trap, SPIKE_TRAP, "extended", true);
    let at = access::centre(pos);
    access::sound(host, level, at, "minecraft:block.piston.extend", SoundSource::Blocks, 1.0, 1.6);
    access::sound(host, level, at, "minecraft:item.trident.hit", SoundSource::Blocks, 1.0, 0.8);
    let tiles = linked_of(host, level, trap, SPIKE_TRAP);
    if tiles.is_empty() {
        return;
    }
    let tier = tier(dim, trap);
    let base = 3.0 + tier as f32;
    for victim in victims(host, level, &tiles, 1.5, 0.2) {
        let exposure = access::trap_exposure(pos);
        let save = TrapSave { ability: Ability::Dex, dc: access::trap_dc(tier), kind: "spikes", exposure: &exposure, halves_damage: true, messages: true, poison: false };
        let result = access::save(host, victim, save);
        let damage = result.damage(base);
        access::trap_damage(host, victim, damage);
        if result.failed()
            && let (Some(living), Some(slow)) = (host.living(victim), host.effect_key("minecraft:slowness"))
        {
            living.add_effect(host, &mod_api::ActiveEffect::new(slow, SPIKE_SLOW_TICKS, 1, false, true, true));
        }
    }
}

fn needle(host: &mut dyn ServerHost, level: LevelRef, dim: &str, pos: [i32; 3], trap: &Trap, victim: EntityRef) {
    let exposure = access::trap_exposure(pos);
    let save = TrapSave { ability: Ability::Con, dc: access::trap_dc(tier(dim, trap)), kind: "needle", exposure: &exposure, halves_damage: false, messages: true, poison: true };
    let saved = access::save(host, victim, save).succeeded();
    let ticks = if saved { NEEDLE_POISON_TICKS / 2 } else { NEEDLE_POISON_TICKS };
    access::trap_damage(host, victim, NEEDLE_DAMAGE);
    if let (Some(living), Some(poison)) = (host.living(victim), host.effect_key("minecraft:poison")) {
        living.add_effect(host, &mod_api::ActiveEffect::new(poison, ticks, 1, false, true, true));
    }
    access::sound(host, level, access::centre([pos[0], pos[1] + 1, pos[2]]), "minecraft:entity.bee.sting", SoundSource::Blocks, 1.0, 1.2);
    if let Some(u) = victim.uuid(host).filter(|u| host.player(*u).is_some()) {
        crate::quest::host::action_bar(host, u, tr("trap.dndclasses.needle.jab", vec![]).color(util::Color::Red));
    }
}

/// Sets off the trap whose trigger is at `pos` (a needle trap under a chest whose lock was failed or
/// smashed). For the d20 package's Lockpicking.
pub fn trigger_at(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], cause: Option<EntityRef>) -> bool {
    let Some(be) = host.block_entity(level, pos) else { return false };
    let Some(data) = be.data(host) else { return false };
    let mut trap = Trap::from_nbt(&data);
    if !trap.armed {
        return false;
    }
    let dim = super::dim_of(host, level);
    let now = level.game_time(host).unwrap_or(0);
    trigger(host, level, &dim, pos, &mut trap, cause, now);
    let mut out = Compound::new();
    trap.write(&mut out);
    be.merge_data(host, out).unwrap_or(false)
}

/// Java `TrapTriggerBlockEntity.ownerOf`: the trap whose trigger or linked/crumbling tile is at `pos`.
fn owner_of(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<([i32; 3], Trap)> {
    let read = |host: &mut dyn ServerHost, p: [i32; 3]| {
        host.block_entity(level, p).and_then(|be| be.data(host)).filter(|d| d.contains_key(&"Kind".into())).map(|d| Trap::from_nbt(&d))
    };
    if let Some(t) = read(host, pos) {
        return Some((pos, t));
    }
    for dx in -5..=5 {
        for dy in -3..=1 {
            for dz in -5..=5 {
                let p = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                if !access::is_block(host, level, p, TRAP_TRIGGER) {
                    continue;
                }
                if let Some(t) = read(host, p).filter(|t| t.linked.contains(&pos) || t.crumbles.contains(&pos)) {
                    return Some((p, t));
                }
            }
        }
    }
    None
}

/// A trap's trigger block entity, for the d20 package's disarm rules (Java `TrapTriggerBlockEntity`).
struct TrapHandle {
    level: LevelRef,
    pos: [i32; 3],
    dim: String,
    trap: Trap,
}

impl TrapHandle {
    fn edit(&self, host: &mut dyn ServerHost, f: impl FnOnce(&mut dyn ServerHost, &mut Trap)) {
        let Some(be) = host.block_entity(self.level, self.pos) else { return };
        let Some(data) = be.data(host) else { return };
        let mut trap = Trap::from_nbt(&data);
        f(host, &mut trap);
        let mut out = Compound::new();
        trap.write(&mut out);
        let _ = be.merge_data(host, out);
    }

    fn current(&self, host: &mut dyn ServerHost) -> Trap {
        host.block_entity(self.level, self.pos).and_then(|be| be.data(host)).map_or_else(|| self.trap.clone(), |d| Trap::from_nbt(&d))
    }
}

impl crate::d20::traps::Trap for TrapHandle {
    fn dc(&self) -> i32 {
        access::trap_dc(tier(&self.dim, &self.trap))
    }

    fn tier(&self) -> i32 {
        tier(&self.dim, &self.trap)
    }

    fn name_key(&self) -> String {
        format!("trap.dndclasses.{}", self.trap.kind.id())
    }

    fn is_dart(&self) -> bool {
        self.trap.kind == TrapKind::Dart
    }

    fn is_armed(&self, host: &mut dyn ServerHost) -> bool {
        self.current(host).armed
    }

    fn is_disarmed(&self, host: &mut dyn ServerHost) -> bool {
        self.current(host).disarmed
    }

    fn spotted_by(&self, host: &mut dyn ServerHost, player: mod_api::PlayerRef) -> bool {
        crate::d20::perception::spots_trap(host, player, self.dc())
    }

    fn disarm(&self, host: &mut dyn ServerHost) {
        let (level, pos, dim) = (self.level, self.pos, self.dim.clone());
        let now = level.game_time(host).unwrap_or(0);
        self.edit(host, |host, trap| {
            if trap.armed {
                spend(host, level, &dim, pos, trap, true, now);
                log::info!("[Trap] {} trap at {pos:?} disarmed", trap.kind.id());
            }
        });
    }

    fn trigger(&self, host: &mut dyn ServerHost, victim: Option<EntityRef>) {
        trigger_at(host, self.level, self.pos, victim);
    }

    fn claim_disarm_reward(&self, host: &mut dyn ServerHost) -> bool {
        let dim = self.dim.clone();
        let mut claimed = false;
        self.edit(host, |_, trap| {
            let resets = resets(&dim, trap);
            if trap.rewarded_at != resets + 1 {
                trap.rewarded_at = resets + 1;
                claimed = true;
            }
        });
        claimed
    }

    fn rearm_nearest_spent(&self, host: &mut dyn ServerHost, reason: &str) -> bool {
        // Java `neighbours(16)`: other floor traps of the same dungeon, nearest first.
        let (p, range) = (self.pos, 16);
        let mut found: Vec<([i32; 3], Trap)> = Vec::new();
        for dx in -range..=range {
            for dy in -1..=1 {
                for dz in -range..=range {
                    let q = [p[0] + dx, p[1] + dy, p[2] + dz];
                    if q == p || !access::is_block(host, self.level, q, TRAP_TRIGGER) {
                        continue;
                    }
                    let Some(d) = host.block_entity(self.level, q).and_then(|be| be.data(host)) else { continue };
                    let t = Trap::from_nbt(&d);
                    if t.kind != TrapKind::Needle && t.start_key == self.trap.start_key {
                        found.push((q, t));
                    }
                }
            }
        }
        found.sort_by_key(|(q, _)| access::dist_sq(*q, p));
        let Some((q, mut t)) = found.into_iter().find(|(_, t)| !t.armed) else { return false };
        rearm(host, self.level, q, &mut t, reason);
        let mut out = Compound::new();
        t.write(&mut out);
        host.block_entity(self.level, q).is_some_and(|be| be.merge_data(host, out).unwrap_or(false))
    }

    fn pos(&self) -> [i32; 3] {
        self.pos
    }
}

/// Java `TrapDisarm.onUse`: sneak-use with an empty main hand on a trap's tile. True when it handled the use.
pub fn on_use(host: &mut dyn ServerHost, player: u128, pos: [i32; 3], main_hand: bool, holding: bool) -> bool {
    if !main_hand || holding {
        return false;
    }
    let Some(p) = host.player(player) else { return false };
    if p.is_spectator(host).unwrap_or(false) || p.entity().is_crouching(host) != Some(true) {
        return false;
    }
    let Some(level) = p.entity().level(host) else { return false };
    let Some((at, trap)) = owner_of(host, level, pos) else { return false };
    if trap.kind == TrapKind::Needle {
        return false;
    }
    let dim = super::dim_of(host, level);
    crate::d20::traps::on_use(host, p, &TrapHandle { level, pos: at, dim, trap })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_from_java_longs() {
        let p = [123, -45, -6789];
        let l = super::super::ward::pos_as_long(p);
        assert_eq!(pos_from_long(l), p);
    }

    #[test]
    fn trap_round_trips() {
        let mut c = Compound::new();
        nbt::put_string(&mut c, "Kind", "rockfall");
        c.insert("Linked".into(), Tag::List(vec![Tag::IntArray(vec![1, 2, 3])]));
        let mut t = Trap::from_nbt(&c);
        assert!(t.armed && t.kind == TrapKind::Rockfall && t.linked == vec![[1, 2, 3]]);
        t.armed = false;
        t.dart_target = Some(77);
        t.write(&mut c);
        assert_eq!(Trap::from_nbt(&c), t);
    }
}
