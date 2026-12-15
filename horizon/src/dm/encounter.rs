//! Premade mob groups from `data/<namespace>/encounters/<id>.json` (Java `dm/encounter/Encounter`,
//! `Encounters`, `EncounterSpawner`). Used by `/dm encounter` and anything else that drops a group of mobs.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use mod_api::serde_json::{Map, Value};
use mod_api::{BlockFace, Compound, EntityRef, LevelRef, ServerHost, SupportType, Tag};

use super::snbt;
use crate::quest::util::{self, ParseResult};

pub const FOLDER: &str = "encounters";
pub const DEFAULT_SPREAD: i32 = 3;
/// Mobs from `"loot": false` encounters: no drops or XP, and no class XP or bounty credit.
pub const NO_LOOT_TAG: &str = crate::entities::boss::minions::NO_LOOT_TAG;

const ATTEMPTS: usize = 16;
const VERTICAL: i32 = 4;

/// One line of `spawns`.
#[derive(Clone, Debug)]
pub struct Spawn {
    pub entity: String,
    pub min: i32,
    pub max: i32,
    pub chance: f64,
    pub nbt: Compound,
    pub initialize: bool,
    pub tags: Vec<String>,
}

impl Spawn {
    /// How many to place this time: 0 if the `chance` roll fails.
    pub fn roll(
        &self,
        mut next_float: impl FnMut() -> f64,
        mut next_int: impl FnMut(i32) -> i32,
    ) -> i32 {
        if self.chance < 1.0 && next_float() >= self.chance {
            return 0;
        }
        self.min
            + if self.max > self.min {
                next_int(self.max - self.min + 1)
            } else {
                0
            }
    }

    pub(crate) fn parse(value: &Value) -> ParseResult<Self> {
        let json = util::object(Some(value), "spawn")?;
        let entity = util::id_field(json, "entity")?;
        let (min, max) = match json.get("count") {
            None => (1, 1),
            Some(Value::Array(range)) => {
                let min = range.first().and_then(Value::as_i64).ok_or("bad count")? as i32;
                let max = range
                    .get(1)
                    .and_then(Value::as_i64)
                    .map_or(min, |v| v as i32);
                (min, max)
            }
            Some(v) => {
                let n = v.as_i64().ok_or("bad count")? as i32;
                (n, n)
            }
        };
        if min < 0 || max < min {
            return Err(format!("bad count for {entity}"));
        }
        let chance = util::number(json, "chance", 1.0, f64::MIN, f64::MAX)?;
        let nbt = match json.get("nbt") {
            None => Compound::new(),
            Some(Value::String(s)) => {
                snbt::parse_compound(s).map_err(|e| format!("bad nbt: {e}"))?
            }
            Some(v) => snbt::json_compound(v)?,
        };
        let initialize = util::boolean(json, "initialize", true)?;
        let tags = util::list(json, "tags", |v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "tag must be a string".to_owned())
        })?;
        Ok(Self {
            entity,
            min,
            max,
            chance,
            nbt,
            initialize,
            tags,
        })
    }
}

/// One line of `chests`: chests with an un-rolled loot table (so Lockpicking treats them as locked).
#[derive(Clone, Debug)]
pub struct Chest {
    pub loot_table: String,
    pub count: i32,
}

#[derive(Clone, Debug)]
pub struct Encounter {
    pub id: String,
    pub name: String,
    pub difficulty: String,
    pub spread: i32,
    pub loot: bool,
    pub spawns: Vec<Spawn>,
    pub chests: Vec<Chest>,
}

impl Encounter {
    pub fn parse(id: &str, json: &Map<String, Value>) -> ParseResult<Self> {
        let path = util::split_id(id).1;
        let name = util::string_or(json, "name", path)?;
        let difficulty = util::string_or(json, "difficulty", "medium")?;
        let spread = util::integer(json, "spread", DEFAULT_SPREAD, i32::MIN, i32::MAX)?.max(0);
        let loot = util::boolean(json, "loot", true)?;
        if !json.contains_key("spawns") {
            return Err("missing field \"spawns\"".to_owned());
        }
        let spawns = util::list(json, "spawns", Spawn::parse)?;
        if spawns.is_empty() {
            return Err("encounter has no spawns".to_owned());
        }
        let chests = util::list(json, "chests", |v| {
            let chest = util::object(Some(v), "chest")?;
            Ok(Chest {
                loot_table: util::id_field(chest, "loot_table")?,
                count: util::integer(chest, "count", 1, 1, i32::MAX)?,
            })
        })?;
        Ok(Self {
            id: id.to_owned(),
            name,
            difficulty,
            spread,
            loot,
            spawns,
            chests,
        })
    }

    /// Total mobs at the top of every count range, for listings ("2-5", or "3" when fixed).
    pub fn size_label(&self) -> String {
        let min: i32 = self
            .spawns
            .iter()
            .filter(|s| s.chance >= 1.0)
            .map(|s| s.min)
            .sum();
        let max: i32 = self.spawns.iter().map(|s| s.max).sum();
        if min == max {
            min.to_string()
        } else {
            format!("{min}-{max}")
        }
    }
}

// ------------------------------------------------------------------ registry

static ENCOUNTERS: RwLock<BTreeMap<String, Arc<Encounter>>> = RwLock::new(BTreeMap::new());

pub fn load(files: &[(String, Vec<u8>)]) -> BTreeMap<String, Arc<Encounter>> {
    let mut loaded = BTreeMap::new();
    for (id, bytes) in files {
        match util::parse_object(bytes).and_then(|json| Encounter::parse(id, &json)) {
            Ok(e) => {
                loaded.insert(id.clone(), Arc::new(e));
            }
            Err(e) => util::log_warn("Encounters", format!("couldn't load {id}: {e}")),
        }
    }
    util::log_info("Encounters", format!("loaded {} encounters", loaded.len()));
    loaded
}

pub fn publish(encounters: BTreeMap<String, Arc<Encounter>>) {
    if let Ok(mut lock) = ENCOUNTERS.write() {
        *lock = encounters;
    }
}

/// Looks an encounter up by id. A bare name (`goblin_patrol`, or `minecraft:goblin_patrol`) falls back to
/// the `dndclasses` namespace.
pub fn get(id: &str) -> Option<Arc<Encounter>> {
    let lock = ENCOUNTERS.read().ok()?;
    let full = if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    };
    lock.get(&full).cloned().or_else(|| {
        let (ns, path) = util::split_id(&full);
        if ns == "minecraft" {
            lock.get(&format!("dndclasses:{path}")).cloned()
        } else {
            None
        }
    })
}

pub fn all() -> Vec<Arc<Encounter>> {
    ENCOUNTERS
        .read()
        .map(|l| l.values().cloned().collect())
        .unwrap_or_default()
}

// ------------------------------------------------------------------ spawning

/// What a spawn placed: the mobs (passengers included) and any chests.
#[derive(Default)]
pub struct SpawnResult {
    pub entities: Vec<EntityRef>,
    pub chests: Vec<[i32; 3]>,
}

/// Places an encounter: each mob on safe ground (solid floor, room to stand, no fluid) within the
/// encounter's `spread` of `center`, persistent, facing the nearest player, with `tags` plus the spawn's own.
pub fn spawn(
    host: &mut dyn ServerHost,
    level: LevelRef,
    encounter: &Encounter,
    center: [i32; 3],
    tags: &[String],
) -> SpawnResult {
    let mut result = SpawnResult::default();
    let Some(dimension) = level.dimension().id(host) else {
        return result;
    };
    for spawn in &encounter.spawns {
        let count = spawn.roll(util::random_f64, util::random_int);
        for _ in 0..count {
            let Some(entity) = spawn_one(host, level, &dimension, encounter, spawn, center) else {
                continue;
            };
            let mut all = vec![entity];
            all.extend(passengers(host, entity));
            for e in all {
                for tag in tags.iter().chain(&spawn.tags) {
                    e.add_tag(host, tag);
                }
                if !encounter.loot {
                    e.add_tag(host, NO_LOOT_TAG);
                }
                result.entities.push(e);
            }
        }
    }
    for chest in &encounter.chests {
        for _ in 0..chest.count {
            let Some(pos) = find_chest_spot(host, level, center, encounter.spread) else {
                continue;
            };
            let facing = ["north", "south", "west", "east"][util::random_int(4) as usize];
            let seed = util::random_u64() as i64;
            // TODO(horizon-api): no block-placement call with block-entity data; placed with /setblock.
            host.commands().run_command(&format!(
                "execute in {dimension} run setblock {} {} {} minecraft:chest[facing={facing}]{{LootTable:\"{}\",LootTableSeed:{seed}L}}",
                pos[0], pos[1], pos[2], chest.loot_table
            ));
            util::log_info(
                "Encounters",
                format!(
                    "{}: chest at {}, {}, {} with loot table {}",
                    encounter.id, pos[0], pos[1], pos[2], chest.loot_table
                ),
            );
            result.chests.push(pos);
        }
    }
    result
}

fn passengers(host: &dyn ServerHost, entity: EntityRef) -> Vec<EntityRef> {
    let mut out = Vec::new();
    let mut stack = entity.passengers(host).unwrap_or_default();
    while let Some(e) = stack.pop() {
        stack.extend(e.passengers(host).unwrap_or_default());
        out.push(e);
    }
    out
}

fn spawn_one(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dimension: &str,
    encounter: &Encounter,
    spawn: &Spawn,
    center: [i32; 3],
) -> Option<EntityRef> {
    let at = [
        f64::from(center[0]) + 0.5,
        f64::from(center[1]),
        f64::from(center[2]) + 0.5,
    ];
    // `/summon` with NBT skips the mob's spawn setup, so an initialized mob is summoned bare and the
    // NBT merged on afterwards (as the Java spawner calls `initialize` after loading the NBT).
    // TODO(horizon-api): unverified that `summon` with an empty compound runs `finalizeSpawn`.
    let mut persistent = Compound::new();
    persistent.insert("PersistenceRequired".into(), Tag::Byte(1));
    let id = if spawn.initialize {
        let id = host.summon(dimension, &spawn.entity, at, Compound::new())?;
        if let Some(e) = host.entity(id) {
            let mut nbt = spawn.nbt.clone();
            nbt.append(&mut persistent.clone());
            e.merge_nbt(host, nbt);
        }
        id
    } else {
        let mut nbt = spawn.nbt.clone();
        nbt.append(&mut persistent.clone());
        host.summon(dimension, &spawn.entity, at, nbt)?
    };
    let entity = host.entity(id)?;
    let [width, height] = entity.dimensions(host).unwrap_or([0.6, 1.8]);
    let pos = find_spot(host, level, center, encounter.spread, width, height);
    let target = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]),
        f64::from(pos[2]) + 0.5,
    ];
    let yaw = facing_nearest_player(host, level, target)
        .unwrap_or_else(|| (util::random_f64() * 360.0) as f32);
    entity.teleport_to(host, target, Some([yaw, 0.0]));
    Some(entity)
}

fn random_offset(spread: i32) -> i32 {
    if spread == 0 {
        0
    } else {
        util::random_int(spread * 2 + 1) - spread
    }
}

/// A random spot within `spread` with a solid floor, room for the mob and no fluid; else the centre.
fn find_spot(
    host: &dyn ServerHost,
    level: LevelRef,
    center: [i32; 3],
    spread: i32,
    width: f64,
    height: f64,
) -> [i32; 3] {
    for _ in 0..ATTEMPTS {
        let (dx, dz) = (random_offset(spread), random_offset(spread));
        for dy in (-VERTICAL..=VERTICAL).rev() {
            let pos = [center[0] + dx, center[1] + dy, center[2] + dz];
            if is_safe(host, level, pos, width, height) {
                return pos;
            }
        }
    }
    center
}

fn solid_floor(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    level
        .block_face_sturdy(
            host,
            [pos[0], pos[1] - 1, pos[2]],
            BlockFace::Up,
            SupportType::Full,
        )
        .unwrap_or(false)
}

fn has_fluid(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    level.fluid_state(host, pos).is_some_and(|f| f.amount > 0)
}

fn is_safe(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], width: f64, height: f64) -> bool {
    if !solid_floor(host, level, pos) {
        return false;
    }
    let height = height.max(2.0);
    let half = width / 2.0;
    let (x, y, z) = (
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]),
        f64::from(pos[2]) + 0.5,
    );
    let aabb = [x - half, y, z - half, x + half, y + height, z + half];
    if !level
        .collision_boxes(host, aabb)
        .is_some_and(|b| b.is_empty())
    {
        return false;
    }
    // Fluid in any block the box touches.
    let (x0, x1) = ((x - half).floor() as i32, ((x + half).ceil() as i32) - 1);
    let (z0, z1) = ((z - half).floor() as i32, ((z + half).ceil() as i32) - 1);
    let y1 = (y + height).ceil() as i32 - 1;
    for bx in x0..=x1 {
        for bz in z0..=z1 {
            for by in pos[1]..=y1 {
                if has_fluid(host, level, [bx, by, bz]) {
                    return false;
                }
            }
        }
    }
    true
}

fn find_chest_spot(
    host: &dyn ServerHost,
    level: LevelRef,
    center: [i32; 3],
    spread: i32,
) -> Option<[i32; 3]> {
    for _ in 0..ATTEMPTS {
        let (dx, dz) = (random_offset(spread), random_offset(spread));
        for dy in (-VERTICAL..=VERTICAL).rev() {
            let pos = [center[0] + dx, center[1] + dy, center[2] + dz];
            let air = level
                .block(host, pos)
                .is_some_and(|b| b.id(host).ends_with("air"));
            if air && !has_fluid(host, level, pos) && solid_floor(host, level, pos) {
                return Some(pos);
            }
        }
    }
    None
}

/// The yaw facing the nearest non-spectator, non-veiled player within 64 blocks.
fn facing_nearest_player(host: &mut dyn ServerHost, level: LevelRef, at: [f64; 3]) -> Option<f32> {
    let players = level.online_players(host).unwrap_or_default();
    let mut best: Option<(f64, [f64; 3])> = None;
    for p in players {
        if p.is_spectator(host).unwrap_or(false) || super::is_veiled(host, p.uuid()) {
            continue;
        }
        let Some(pos) = p.entity().position(host) else {
            continue;
        };
        let d = (pos[0] - at[0]).powi(2) + (pos[1] - at[1]).powi(2) + (pos[2] - at[2]).powi(2);
        if d <= 64.0 * 64.0 && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, pos));
        }
    }
    let (_, pos) = best?;
    Some(yaw_towards(at, pos))
}

/// Minecraft yaw from `from` looking at `to`.
pub fn yaw_towards(from: [f64; 3], to: [f64; 3]) -> f32 {
    ((to[2] - from[2]).atan2(to[0] - from[0]).to_degrees() - 90.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> ParseResult<Encounter> {
        Encounter::parse("dndclasses:test", &util::parse_object(json.as_bytes())?)
    }

    #[test]
    fn parses_counts_and_defaults() {
        let e = parse(r#"{"spawns":[{"entity":"dndclasses:goblin_warrior","count":[2,3]},{"entity":"x:y","chance":0.2,"nbt":"{Dormant:0b}"}]}"#).unwrap();
        assert_eq!(e.name, "test");
        assert_eq!(e.difficulty, "medium");
        assert_eq!(e.spread, DEFAULT_SPREAD);
        assert!(e.loot);
        assert_eq!((e.spawns[0].min, e.spawns[0].max), (2, 3));
        assert_eq!((e.spawns[1].min, e.spawns[1].max), (1, 1));
        assert_eq!(e.size_label(), "2-4");
        assert!(parse(r#"{"spawns":[]}"#).is_err());
        assert!(parse(r#"{"spawns":[{"entity":"a:b","count":[3,2]}]}"#).is_err());
    }

    #[test]
    fn roll_respects_chance_and_range() {
        let e = parse(r#"{"spawns":[{"entity":"a:b","count":[2,4],"chance":0.5}]}"#).unwrap();
        let s = &e.spawns[0];
        assert_eq!(s.roll(|| 0.7, |_| 0), 0);
        assert_eq!(s.roll(|| 0.1, |b| b - 1), 4);
        assert_eq!(s.roll(|| 0.1, |_| 0), 2);
    }

    #[test]
    fn yaw_faces_target() {
        assert!((yaw_towards([0.0; 3], [0.0, 0.0, 1.0])).abs() < 1e-4); // south = 0
        assert!((yaw_towards([0.0; 3], [-1.0, 0.0, 0.0]) - 90.0).abs() < 1e-4); // west = 90
    }

    #[test]
    fn shipped_encounters_parse() {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/main/resources/data/dndclasses/encounters"
        );
        let mut n = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            let id = format!("dndclasses:{}", path.file_stem().unwrap().to_string_lossy());
            Encounter::parse(&id, &util::parse_object(&bytes).unwrap())
                .unwrap_or_else(|e| panic!("{id}: {e}"));
            n += 1;
        }
        assert!(n > 0);
    }
}
