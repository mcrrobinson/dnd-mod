//! A room's encounter when the party walks in (Java `EncounterBuilder`, `DungeonEncounterPools`): a threat
//! budget from the room, the dungeon's tier, the party's size and class levels, filled with weighted picks
//! from the theme's pool in `data/<namespace>/dungeon_encounters/<theme>.json`; some picks become Veterans.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use mod_api::serde_json::{Map, Value};
use mod_api::{ActiveEffect, AttributeModifier, AttributeOperation, EntityRef, Identifier, LevelRef, ModifierLifetime, PlayerRef, ServerHost, SoundSource};

use super::access;
use super::state::{DungeonState, Room, RoomRole, Theme};
use crate::dm::encounter::{Encounter, Spawn};
use crate::entities::boss::structures::BossType;
use crate::quest::util::{self, ParseResult};

pub const FOLDER: &str = "dungeon_encounters";
/// Every dungeon encounter mob (and boss, champion and phylactery).
pub const TAG: &str = "dndclasses.dungeon";
/// Followed by `<startKey>/<roomId>`: which room a mob belongs to.
pub const ROOM_TAG_PREFIX: &str = "dndclasses.dungeon=";
/// Veterans: one extra loot roll each.
pub const ELITE_TAG: &str = "dndclasses.dungeon_elite";
pub const TIER_MULT: [f64; 4] = [1.0, 1.4, 1.9, 2.5];
pub const ELITE_SHARE: [f64; 4] = [0.0, 0.10, 0.25, 0.40];
pub const ELITE_COST: f64 = 1.5;
pub const ELITE_HEALTH: f64 = 0.5;
pub const ELITE_DAMAGE: f64 = 0.25;
pub const ELITE_GLOW_TICKS: i32 = 40;
pub const MAX_MOBS: usize = 12;
pub const MAX_MOBS_CHAMPION_ROOM: usize = 16;
pub const MAX_PARTY: usize = 8;
const ELITE_HEALTH_ID: &str = "dndclasses:veteran_health";
const ELITE_DAMAGE_ID: &str = "dndclasses:veteran_damage";

/// How much of a room's budget one mob uses up, when its pool entry doesn't say. Anything else costs 1.
pub fn default_threat(entity: &str) -> f64 {
    match entity {
        "minecraft:skeleton" | "minecraft:stray" => 1.5,
        "minecraft:witch" => 2.0,
        "minecraft:wither_skeleton" | "minecraft:vindicator" | "dndclasses:goblin_warrior" | "dndclasses:mimic"
        | "dndclasses:rust_monster" => 3.0,
        "dndclasses:gelatinous_cube" => 4.0,
        "dndclasses:owlbear" => 6.0,
        "dndclasses:mind_flayer" => 8.0,
        _ => 1.0,
    }
}

/// One monster a room can pick: what to spawn, how likely, and what it costs.
#[derive(Clone, Debug)]
pub struct Entry {
    pub spawn: Spawn,
    pub weight: i32,
    pub threat: f64,
}

/// The mid-boss: an ordinary mob made into a champion (see `champion`).
#[derive(Clone, Debug)]
pub struct Champion {
    pub entity: String,
    pub name_key: String,
    pub absorbed_loot: Option<String>,
    pub absorbed_stacks: i32,
    pub chained: bool,
    pub base_health: f64,
    pub gallery: bool,
}

/// One theme's pool.
#[derive(Clone, Debug)]
pub struct Pool {
    pub tiers: BTreeMap<i32, Vec<Entry>>,
    pub champion: Option<Champion>,
    pub boss: BossType,
}

impl Pool {
    /// The tier's list, or the nearest lower tier's; empty if there's none.
    pub fn for_tier(&self, tier: i32) -> &[Entry] {
        (1..=tier).rev().find_map(|t| self.tiers.get(&t).filter(|l| !l.is_empty())).map_or(&[], Vec::as_slice)
    }

    pub fn parse(json: &Map<String, Value>) -> ParseResult<Self> {
        let tiers_json = util::object(json.get("tiers"), "tiers")?;
        let mut tiers = BTreeMap::new();
        for (key, list) in tiers_json {
            let t: i32 = key.parse().map_err(|_| format!("tier keys are 1-4, not {key}"))?;
            let Value::Array(list) = list else { return Err(format!("tier {t} must be a list")) };
            let mut entries = Vec::new();
            for v in list {
                let spawn = Spawn::parse(v)?;
                let o = util::object(Some(v), "entry")?;
                let threat = util::number(o, "threat", default_threat(&spawn.entity), f64::MIN, f64::MAX)?.max(0.1);
                let weight = util::integer(o, "weight", 1, i32::MIN, i32::MAX)?.max(1);
                entries.push(Entry { spawn, weight, threat });
            }
            tiers.insert(t, entries);
        }
        let champion = match json.get("champion") {
            None => None,
            Some(v) => {
                let c = util::object(Some(v), "champion")?;
                let entity = util::id_field(c, "entity")?;
                let fallback = util::registry_name_key("entity", &entity);
                Some(Champion {
                    name_key: util::string_or(c, "name", &fallback)?,
                    absorbed_loot: util::opt_string(c, "absorbed_loot")?,
                    absorbed_stacks: util::integer(c, "absorbed_stacks", 0, 0, i32::MAX)?,
                    chained: util::boolean(c, "chained", false)?,
                    base_health: util::number(c, "base_health", 0.0, 0.0, f64::MAX)?,
                    gallery: util::boolean(c, "gallery", false)?,
                    entity,
                })
            }
        };
        let boss = BossType::by_name(&util::string_or(json, "boss", "lich")?);
        Ok(Self { tiers, champion, boss })
    }
}

static POOLS: RwLock<BTreeMap<String, Arc<Pool>>> = RwLock::new(BTreeMap::new());

/// The reload listener's prepare step: parse every pool file (`<namespace>:<theme>`).
pub fn reload(files: Vec<(String, Vec<u8>)>) -> Box<dyn FnOnce() + Send> {
    let mut loaded = BTreeMap::new();
    for (id, bytes) in files {
        let theme = util::split_id(&id).1.to_owned();
        match util::parse_object(&bytes).and_then(|o| Pool::parse(&o)) {
            Ok(pool) => {
                loaded.insert(theme, Arc::new(pool));
            }
            Err(e) => util::log_warn("Dungeon", format!("couldn't load encounter pool {id}: {e}")),
        }
    }
    Box::new(move || {
        util::log_info("Dungeon", format!("loaded encounter pools for {:?}", loaded.keys().collect::<Vec<_>>()));
        *POOLS.write().unwrap_or_else(|e| e.into_inner()) = loaded;
    })
}

pub fn get(theme: Theme) -> Option<Arc<Pool>> {
    POOLS.read().unwrap_or_else(|e| e.into_inner()).get(theme.id()).cloned()
}

pub fn forget() {}

// ------------------------------------------------------------------ the numbers

/// A room's base threat before scaling: small 6, large 10, the mid-boss room's minions 5.
pub fn room_base(role: RoomRole) -> f64 {
    match role {
        RoomRole::EncounterLarge => 10.0,
        RoomRole::Champion => 5.0,
        _ => 6.0,
    }
}

/// 1 player 1.0, 2: 1.6, 3: 2.1, 4: 2.6, then +0.4 each (8: 4.2).
pub fn party_mult(n: usize) -> f64 {
    match n.clamp(1, MAX_PARTY) {
        1 => 1.0,
        2 => 1.6,
        3 => 2.1,
        n => 2.6 + 0.4 * (n as f64 - 4.0),
    }
}

/// 0.8 + 0.05 per average class level (level 1: 0.85, 10: 1.3).
pub fn level_mult(average_level: f64) -> f64 {
    0.8 + 0.05 * average_level
}

pub fn difficulty_mult(difficulty: &str) -> f64 {
    match difficulty {
        "peaceful" => 0.0,
        "easy" => 0.75,
        "hard" => 1.25,
        _ => 1.0,
    }
}

pub fn budget(role: RoomRole, tier: i32, party_size: usize, average_level: f64, difficulty: &str) -> f64 {
    room_base(role) * TIER_MULT[(tier.clamp(1, 4) - 1) as usize] * party_mult(party_size) * level_mult(average_level)
        * difficulty_mult(difficulty)
}

/// A planned pick: which entry, and whether it's a Veteran.
#[derive(Clone, Debug)]
pub struct Pick {
    pub entry: usize,
    pub elite: bool,
    pub cost: f64,
}

/// Fills `budget` with weighted picks: each pick must fit what's left (the first always goes in, so a room
/// has at least one mob), up to `max_mobs`. Each pick may become a Veteran with chance `elite_share`, if the
/// Veteran's 1.5x cost fits too.
pub fn plan(
    pool: &[Entry],
    budget: f64,
    elite_share: f64,
    max_mobs: usize,
    mut next_int: impl FnMut(i32) -> i32,
    mut next_double: impl FnMut() -> f64,
) -> Vec<Pick> {
    let mut picks: Vec<Pick> = Vec::new();
    let mut left = budget;
    while picks.len() < max_mobs {
        let fits: Vec<usize> =
            (0..pool.len()).filter(|&i| picks.is_empty() || pool[i].threat <= left + 1.0e-6).collect();
        if fits.is_empty() {
            break;
        }
        let total: i32 = fits.iter().map(|&i| pool[i].weight).sum();
        let mut roll = next_int(total);
        let mut chosen = *fits.last().unwrap_or(&0);
        for &i in &fits {
            roll -= pool[i].weight;
            if roll < 0 {
                chosen = i;
                break;
            }
        }
        let threat = pool[chosen].threat;
        let elite =
            elite_share > 0.0 && next_double() < elite_share && (picks.is_empty() || threat * ELITE_COST <= left + 1.0e-6);
        let cost = if elite { threat * ELITE_COST } else { threat };
        picks.push(Pick { entry: chosen, elite, cost });
        left -= cost;
    }
    picks
}

// ------------------------------------------------------------------ the party

/// Who a room's fight is scaled for, and how strong they are.
pub struct Party {
    pub players: Vec<PlayerRef>,
    pub size: usize,
    pub average_level: f64,
}

/// The players a fight is for: survival/adventure players inside the dungeon plus the triggering player's
/// party members within 48 blocks (Dungeon Masters and creative players don't count), 1-8 of them, and their
/// average class level (a player with no class counts as level 1).
pub fn party_for(host: &mut dyn ServerHost, level: LevelRef, dungeon: &DungeonState, trigger: PlayerRef) -> Party {
    let mut players = vec![trigger];
    for p in super::players_inside(host, level, dungeon) {
        if !players.contains(&p) && !crate::dm::guard::is_dm(p.uuid()) {
            players.push(p);
        }
    }
    for uuid in crate::quest::contracts::nearby_party_members(host, trigger.uuid(), crate::quest::contracts::SHARE_RADIUS) {
        if let Some(p) = host.player(uuid)
            && !players.contains(&p)
            && access::counts(host, p)
            && !crate::dm::guard::is_dm(uuid)
        {
            players.push(p);
        }
    }
    let levels: f64 = players.iter().map(|p| level_of(host, *p)).sum();
    let average_level = if players.is_empty() { 1.0 } else { levels / players.len() as f64 };
    Party { size: players.len().clamp(1, MAX_PARTY), players, average_level }
}

fn level_of(host: &mut dyn ServerHost, player: PlayerRef) -> f64 {
    if crate::classes::common::class_of(host, player.uuid()) == crate::core::DndClass::None {
        return 1.0;
    }
    f64::from(crate::classes::common::class_level(host, player.uuid()).max(1))
}

// ------------------------------------------------------------------ spawning

pub fn room_tag(start_key: i64, room_id: i32) -> String {
    format!("{ROOM_TAG_PREFIX}{start_key}/{room_id}")
}

pub fn tags(start_key: i64, room_id: i32) -> Vec<String> {
    vec![TAG.to_owned(), room_tag(start_key, room_id)]
}

/// `<startKey>/<roomId>` from a mob's room tag.
pub fn room_of(tags: &[String]) -> Option<(i64, i32)> {
    tags.iter().find_map(|t| {
        let rest = t.strip_prefix(ROOM_TAG_PREFIX)?;
        let (key, room) = rest.split_once('/')?;
        Some((key.parse().ok()?, room.parse().ok()?))
    })
}

/// What a room spawned, for the ward and the log.
pub struct Spawned {
    pub mobs: Vec<EntityRef>,
    pub budget: f64,
    pub spent: f64,
}

/// Spawns a room's encounter: plans it, spreads the mobs over the spawn points (furthest from the trigger
/// first), makes the Veterans, and plays the theme's arrival sound.
#[allow(clippy::too_many_arguments)]
pub fn spawn(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dungeon: &DungeonState,
    room: &Room,
    spawn_points: &[[i32; 3]],
    party: &Party,
    trigger: [i32; 3],
) -> Spawned {
    let difficulty = level.difficulty(host).unwrap_or("normal").to_owned();
    let budget = budget(room.role, dungeon.tier(), party.size, party.average_level, &difficulty);
    let Some(pool) = get(dungeon.theme).filter(|_| budget > 0.0) else {
        util::log_warn("Dungeon", format!("no encounter pool for {} (or Peaceful)", dungeon.theme.id()));
        return Spawned { mobs: Vec::new(), budget, spent: 0.0 };
    };
    let max = if room.role == RoomRole::Champion { MAX_MOBS_CHAMPION_ROOM - 1 } else { MAX_MOBS };
    let entries = pool.for_tier(dungeon.tier());
    let picks = plan(entries, budget, ELITE_SHARE[(dungeon.tier() - 1) as usize], max, util::random_int, util::random_f64);
    let mut points = spawn_points.to_vec();
    if points.is_empty() {
        points.push(room.bbox.center());
    }
    points.sort_by_key(|p| std::cmp::Reverse(access::dist_sq(*p, trigger)));
    let tags = tags(dungeon.start_key, room.id);
    let mut mobs = Vec::new();
    let mut spent = 0.0;
    for (i, pick) in picks.iter().enumerate() {
        let Some(mob) = spawn_one(host, level, &entries[pick.entry].spawn, points[i % points.len()], &tags) else {
            continue;
        };
        if pick.elite {
            make_veteran(host, mob);
        }
        rouse(host, level, mob, trigger);
        spent += pick.cost;
        mobs.push(mob);
    }
    arrival_sound(host, level, dungeon.theme, room.bbox.center());
    Spawned { mobs, budget, spent }
}

/// One mob through the DM toolkit's spawner, on safe ground next to `point`, with a puff of smoke.
pub fn spawn_one(host: &mut dyn ServerHost, level: LevelRef, spawn: &Spawn, point: [i32; 3], tags: &[String]) -> Option<EntityRef> {
    let mut one = spawn.clone();
    one.min = 1;
    one.max = 1;
    one.chance = 1.0;
    let encounter = Encounter {
        id: one.entity.clone(),
        name: util::split_id(&one.entity).1.to_owned(),
        difficulty: "medium".to_owned(),
        spread: 1,
        loot: true,
        spawns: vec![one],
        chests: Vec::new(),
    };
    let mob = crate::dm::encounter::spawn(host, level, &encounter, point, tags).entities.into_iter().next()?;
    if let Some(p) = mob.position(host) {
        access::particles(host, level, "minecraft:large_smoke", [p[0], p[1] + 0.9, p[2]], [0.3, 0.5, 0.3], 0.02, 12);
    }
    Some(mob)
}

/// Neutral mobs from a pool (the Warren's wolves) come in angry at the nearest player to the trigger, so
/// they fight like the rest of the encounter.
// TODO(horizon-api): no `Angerable` access; the target alone is set (a hostile mob keeps it anyway).
fn rouse(host: &mut dyn ServerHost, level: LevelRef, mob: EntityRef, trigger: [i32; 3]) {
    let kind = mob.kind(host).map(|k| k.id(host)).unwrap_or_default();
    if !matches!(kind.as_str(), "minecraft:wolf" | "minecraft:spider" | "minecraft:cave_spider") {
        return;
    }
    let at = access::centre(trigger);
    let mut best: Option<(f64, PlayerRef)> = None;
    for p in level.online_players(host).unwrap_or_default() {
        if !access::counts(host, p) {
            continue;
        }
        let Some(pos) = p.entity().position(host) else { continue };
        let d = (pos[0] - at[0]).powi(2) + (pos[1] - at[1]).powi(2) + (pos[2] - at[2]).powi(2);
        if d <= 48.0 * 48.0 && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, p));
        }
    }
    if let (Some((_, player)), Some(m)) = (best, host.mob(mob))
        && let Some(target) = host.living(player.entity())
    {
        m.set_target(host, Some(target));
    }
}

/// +50% max health and +25% attack damage (persistent), a "Veteran" name, a brief glow.
pub fn make_veteran(host: &mut dyn ServerHost, mob: EntityRef) {
    let Some(living) = host.living(mob) else { return };
    add_modifier(host, mob, "minecraft:max_health", ELITE_HEALTH_ID, ELITE_HEALTH);
    add_modifier(host, mob, "minecraft:attack_damage", ELITE_DAMAGE_ID, ELITE_DAMAGE);
    if let Some(max) = living.max_health(host) {
        living.set_health(host, max);
    }
    let kind = mob.kind(host).map(|k| k.id(host)).unwrap_or_default();
    let _ = mob.set_custom_name(host, Some(util::tr("dungeon.dndclasses.veteran", vec![util::entity_name(&kind)])));
    if let Some(glowing) = host.effect_key("minecraft:glowing") {
        living.add_effect(host, &ActiveEffect::new(glowing, ELITE_GLOW_TICKS, 0, false, false, false));
    }
    mob.add_tag(host, ELITE_TAG);
}

/// A persistent `MULTIPLY_BASE` modifier, once.
pub fn add_modifier(host: &mut dyn ServerHost, mob: EntityRef, attribute: &str, id: &str, amount: f64) {
    let (Some(living), Ok(id)) = (host.living(mob), Identifier::parse(id)) else { return };
    if living.attribute_modifiers(host, attribute).is_some_and(|m| m.iter().any(|m| m.id == id)) {
        return;
    }
    let modifier = AttributeModifier::new(id, amount, AttributeOperation::AddMultipliedBase);
    living.add_attribute_modifier(host, attribute, modifier, ModifierLifetime::Permanent);
}

pub fn arrival_sound(host: &mut dyn ServerHost, level: LevelRef, theme: Theme, pos: [i32; 3]) {
    let sound = match theme {
        Theme::GoblinWarren => "minecraft:event.raid.horn",
        Theme::DwarvenRuin => "minecraft:block.anvil.land",
        Theme::Crypt => "minecraft:entity.skeleton.ambient",
    };
    let at = access::centre(pos);
    access::sound(host, level, at, sound, SoundSource::Hostile, 2.0, 0.6);
    access::sound(host, level, at, "minecraft:entity.evoker.prepare_summon", SoundSource::Hostile, 1.0, 0.8);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(threat: f64, weight: i32) -> Entry {
        Entry {
            spawn: Spawn {
                entity: "minecraft:zombie".into(),
                min: 1,
                max: 1,
                chance: 1.0,
                nbt: mod_api::Compound::new(),
                initialize: true,
                tags: Vec::new(),
            },
            weight,
            threat,
        }
    }

    #[test]
    fn budget_numbers() {
        assert!((party_mult(8) - 4.2).abs() < 1e-9);
        assert!((party_mult(4) - 2.6).abs() < 1e-9);
        assert!((level_mult(10.0) - 1.3).abs() < 1e-9);
        // A large room at tier 2 for 2 level-1 players on normal: 10 * 1.4 * 1.6 * 0.85.
        assert!((budget(RoomRole::EncounterLarge, 2, 2, 1.0, "normal") - 19.04).abs() < 1e-9);
        assert_eq!(budget(RoomRole::EncounterSmall, 1, 1, 1.0, "peaceful"), 0.0);
    }

    #[test]
    fn plan_fills_the_budget() {
        let pool = vec![entry(1.0, 1), entry(3.0, 1)];
        // Always the first entry, never elite: six 1-threat picks fill a budget of 6.
        let picks = plan(&pool, 6.0, 0.0, 12, |_| 0, || 1.0);
        assert_eq!(picks.len(), 6);
        // The first pick always goes in, even over budget.
        let picks = plan(&[entry(3.0, 1)], 1.0, 0.0, 12, |_| 0, || 1.0);
        assert_eq!(picks.len(), 1);
        // Elite picks cost 1.5x.
        let picks = plan(&pool, 3.0, 1.0, 12, |_| 0, || 0.0);
        assert!(picks.iter().all(|p| p.elite));
        assert_eq!(picks.len(), 2);
    }

    #[test]
    fn room_tags_round_trip() {
        let tags = tags(-123_456_789_012, 7);
        assert_eq!(room_of(&tags), Some((-123_456_789_012, 7)));
    }

    #[test]
    fn shipped_pools_parse() {
        for theme in ["crypt", "goblin_warren", "dwarven_ruin"] {
            let path = format!("{}/data/dndclasses/dungeon_encounters/{theme}.json", env!("CARGO_MANIFEST_DIR"));
            let bytes = std::fs::read(path).unwrap();
            let pool = Pool::parse(&util::parse_object(&bytes).unwrap()).unwrap();
            assert!(!pool.for_tier(4).is_empty(), "{theme}");
        }
    }
}
