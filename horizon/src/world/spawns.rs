//! Natural spawns (Java `world/gen/ModSpawns` and the entities' `canSpawn` rules): which biomes add the mod's
//! mobs to their spawn lists, each type's spawn placement, and the extra per-check rules (depth, caps, settlement
//! only) the Java spawn predicates added on top of vanilla's.

use mod_api::{
    BiomeModifier, BiomeModifierOperation, BiomeModifierSpawner, Heightmap, Host, LevelRef,
    Registrar, SpawnCheck, SpawnLight, SpawnPlacementRule, SpawnPlacementType, SpawnReason,
};

use crate::world::underdark;

/// One `BiomeModifications.addSpawn`: an entity type added to some biomes with a weight and group size.
#[derive(Clone, Copy, Debug)]
pub struct Spawn {
    /// The biome modifier's path (`dndclasses:spawns/<path>`).
    pub path: &'static str,
    pub entity: &'static str,
    pub biomes: &'static [&'static str],
    pub weight: u32,
    pub min: u32,
    pub max: u32,
}

const OVERWORLD: &[&str] = &["#minecraft:is_overworld"];

pub const SPAWNS: &[Spawn] = &[
    // Wyverns, rarely and alone, in the mountains.
    Spawn {
        path: "wyvern",
        entity: "dndclasses:wyvern",
        biomes: &[
            "minecraft:meadow",
            "minecraft:stony_peaks",
            "minecraft:jagged_peaks",
        ],
        weight: 2,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "ember_wyvern",
        entity: "dndclasses:ember_wyvern",
        biomes: &[
            "minecraft:nether_wastes",
            "minecraft:crimson_forest",
            "minecraft:basalt_deltas",
            "minecraft:soul_sand_valley",
        ],
        weight: 4,
        min: 1,
        max: 2,
    },
    Spawn {
        path: "river_pikehorn",
        entity: "dndclasses:river_pikehorn",
        biomes: &[
            "minecraft:river",
            "minecraft:swamp",
            "minecraft:mangrove_swamp",
        ],
        weight: 15,
        min: 2,
        max: 4,
    },
    Spawn {
        path: "magmamuncher",
        entity: "dndclasses:magmamuncher",
        biomes: &["minecraft:basalt_deltas", "minecraft:nether_wastes"],
        weight: 8,
        min: 1,
        max: 3,
    },
    Spawn {
        path: "magmamuncher_alpha",
        entity: "dndclasses:magmamuncher_alpha",
        biomes: &["minecraft:basalt_deltas", "minecraft:nether_wastes"],
        weight: 1,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "owlbear",
        entity: "dndclasses:owlbear",
        biomes: &[
            "minecraft:dark_forest",
            "minecraft:old_growth_birch_forest",
            "minecraft:old_growth_pine_taiga",
            "minecraft:old_growth_spruce_taiga",
        ],
        weight: 12,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "troll",
        entity: "dndclasses:troll",
        biomes: &[
            "minecraft:swamp",
            "minecraft:mangrove_swamp",
            "minecraft:taiga",
            "minecraft:snowy_taiga",
            "minecraft:old_growth_pine_taiga",
            "minecraft:old_growth_spruce_taiga",
            "minecraft:dark_forest",
        ],
        weight: 6,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "gelatinous_cube",
        entity: "dndclasses:gelatinous_cube",
        biomes: OVERWORLD,
        weight: 5,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "basilisk",
        entity: "dndclasses:basilisk",
        biomes: OVERWORLD,
        weight: 2,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "rust_monster",
        entity: "dndclasses:rust_monster",
        biomes: OVERWORLD,
        weight: 4,
        min: 1,
        max: 2,
    },
    Spawn {
        path: "mind_flayer",
        entity: "dndclasses:mind_flayer",
        biomes: OVERWORLD,
        weight: 1,
        min: 1,
        max: 1,
    },
    // The Underdark's monsters, in their habitat biomes.
    Spawn {
        path: "underdark_troll",
        entity: "dndclasses:troll",
        biomes: &[underdark::HABITAT_TROLL],
        weight: 6,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "underdark_basilisk",
        entity: "dndclasses:basilisk",
        biomes: &[underdark::HABITAT_BASILISK],
        weight: 4,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "underdark_mind_flayer",
        entity: "dndclasses:mind_flayer",
        biomes: &[underdark::HABITAT_MIND_FLAYER],
        weight: 3,
        min: 1,
        max: 1,
    },
    Spawn {
        path: "underdark_rust_monster",
        entity: "dndclasses:rust_monster",
        biomes: &[underdark::HABITAT_RUST_MONSTER],
        weight: 6,
        min: 1,
        max: 2,
    },
];

/// How a type's spawn placement is declared: the light it needs and the block tag it stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// `HostileEntity.canSpawnInDark`.
    Dark,
    /// `MobEntity.canMobSpawn` / `canSpawnIgnoreLightLevel`: any light.
    Any,
    /// `AnimalEntity.isValidNaturalSpawn`: on `animals_spawnable_on`, in light.
    Animal,
    /// `GoatEntity.canSpawn`: on `goats_spawnable_on`, in light.
    Goat,
}

/// Every type's `SpawnRestriction.register` (all `ON_GROUND`, `MOTION_BLOCKING_NO_LEAVES`).
pub const PLACEMENTS: &[(&str, Light)] = &[
    ("wyvern", Light::Goat),
    ("ember_wyvern", Light::Any),
    ("river_pikehorn", Light::Animal),
    ("magmamuncher", Light::Any),
    ("magmamuncher_alpha", Light::Any),
    ("owlbear", Light::Dark),
    ("troll", Light::Dark),
    ("goblin_warrior", Light::Dark),
    ("gelatinous_cube", Light::Dark),
    ("basilisk", Light::Dark),
    ("rust_monster", Light::Dark),
    ("mind_flayer", Light::Dark),
    ("lightning_chaser", Light::Any),
    ("frost_drake", Light::Any),
    ("hobbit", Light::Any),
    ("mountain_dwarf", Light::Any),
    ("wood_elf", Light::Any),
    ("elf_warden", Light::Any),
    ("dragonborn_templar", Light::Any),
    ("orc_warrior", Light::Any),
    ("tiefling_exile", Light::Any),
    ("gnome_tinker", Light::Any),
    ("clockwork_sentinel", Light::Any),
    ("beholder", Light::Any),
];

pub fn register(r: &mut dyn Registrar) {
    for spawn in SPAWNS {
        let modifier = BiomeModifier {
            biomes: spawn.biomes.iter().map(|b| b.to_string()).collect(),
            operation: BiomeModifierOperation::AddSpawns {
                spawners: vec![BiomeModifierSpawner {
                    entity: spawn.entity.into(),
                    weight: spawn.weight,
                    min_count: spawn.min,
                    max_count: spawn.max,
                }],
            },
        };
        if let Err(e) = r.declare_biome_modifier(&format!("spawns/{}", spawn.path), modifier) {
            panic!("biome modifier spawns/{}: {e:?}", spawn.path);
        }
    }
    for &(path, light) in PLACEMENTS {
        let (spawnable_on, light) = match light {
            Light::Dark => (None, SpawnLight::Dark),
            Light::Any => (None, SpawnLight::Any),
            Light::Animal => (
                Some("minecraft:animals_spawnable_on".to_string()),
                SpawnLight::Bright,
            ),
            Light::Goat => (
                Some("minecraft:goats_spawnable_on".to_string()),
                SpawnLight::Bright,
            ),
        };
        let rule = SpawnPlacementRule {
            placement: SpawnPlacementType::OnGround,
            heightmap: Heightmap::MotionBlockingNoLeaves,
            spawnable_on,
            light,
            biome_tag: None,
        };
        if let Err(e) = r.declare_spawn_placement(path, rule) {
            panic!("spawn placement {path}: {e:?}");
        }
    }
}

const NETHER_ROOF_Y: i32 = 127;
const BASILISK_MAX_Y: i32 = -16;
const MIND_FLAYER_MAX_Y: i32 = -32;
const MAX_HOBBITS_NEARBY: usize = 16;
const MAX_DWARVES_NEARBY: usize = 24;
const MAX_ELVES_NEARBY: usize = 12;
const MAX_TEMPLARS_NEARBY: usize = 7;
const MAX_ORCS_NEARBY: usize = 12;
const MAX_EXILES_NEARBY: usize = 8;
const MAX_GNOMES_NEARBY: usize = 10;
const MAX_ALPHA_DISTANCE: f64 = 96.0;

const ELVES: &[&str] = &[
    "dndclasses:wood_elf",
    "dndclasses:elf_warden",
    "dndclasses:elf_fletcher",
    "dndclasses:elf_speaker",
];
const ORCS: &[&str] = &[
    "dndclasses:orc_warrior",
    "dndclasses:orc_archer",
    "dndclasses:orc_champion",
    "dndclasses:orc_quartermaster",
    "dndclasses:orc_war_chief",
];
const TIEFLINGS: &[&str] = &[
    "dndclasses:tiefling_exile",
    "dndclasses:tiefling_pactbroker",
];
const GNOMES: &[&str] = &["dndclasses:gnome_tinker", "dndclasses:clockwork_sentinel"];

/// A spot's roll in [0, 1), the same for the same spot and salt (spawn checks must be pure; the Java drew from the
/// world's random).
pub fn spot_roll(pos: [i32; 3], salt: i64) -> f32 {
    let h = crate::world::underdark::piece::mc_hash(pos[0], pos[1], pos[2])
        ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64);
    let mut h = h as u64;
    h = (h ^ (h >> 33)).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h = (h ^ (h >> 33)).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u32 << 24) as f32
}

/// The extra rules a type adds on top of its placement, for one check (Java spawn predicates). `None` keeps the
/// game's answer.
pub fn check(
    host: &dyn Host,
    level: LevelRef,
    dimension: &str,
    kind: &str,
    reason: SpawnReason,
    pos: [i32; 3],
) -> Option<bool> {
    let natural = matches!(reason, SpawnReason::Natural);
    let natural_or_generation = natural || matches!(reason, SpawnReason::ChunkGeneration);
    let peaceful = || level.difficulty(host) == Some("peaceful");
    let sky = || level.can_see_sky(host, pos).unwrap_or(true);
    let near = |kinds: &[&str], range: f64| count_near(host, level, pos, kinds, range);
    let in_piece = |structure: &str| in_structure(host, level, pos, structure, true);
    let path = kind.strip_prefix("dndclasses:")?;
    Some(match path {
        "wyvern" => !peaceful(),
        "ember_wyvern" => !peaceful() && (!natural || pos[1] < NETHER_ROOF_Y),
        "magmamuncher" => matches!(reason, SpawnReason::Spawner) || pos[1] < NETHER_ROOF_Y,
        "magmamuncher_alpha" => {
            !peaceful()
                && (!natural
                    || (spot_roll(pos, 4) < 0.25
                        && near(&["dndclasses:magmamuncher_alpha"], MAX_ALPHA_DISTANCE) == 0))
        }
        "gelatinous_cube" => {
            !natural || (pos[1] < level.sea_level(host).unwrap_or(63) - 10 && !sky())
        }
        "basilisk" => !natural || (pos[1] < BASILISK_MAX_Y && !sky()),
        "rust_monster" => !natural || dimension != "minecraft:overworld" || (pos[1] < 0 && !sky()),
        "mind_flayer" => !natural || (pos[1] < MIND_FLAYER_MAX_Y && !sky()),
        "lightning_chaser" | "frost_drake" => {
            let lair = if path == "lightning_chaser" {
                "dndclasses:dragon_lair"
            } else {
                "dndclasses:frost_lair"
            };
            !natural
                || (!peaceful()
                    && in_structure(host, level, pos, lair, false)
                    && !crate::entities::dragons::lair_waiting_near(pos, level.game_time(host).unwrap_or(0), 64.0)
                    && near(&[kind], 64.0) == 0)
        }
        "hobbit" => {
            !natural
                || (in_piece("dndclasses:hobbit_village")
                    && near(&[kind], 48.0) < MAX_HOBBITS_NEARBY)
        }
        "mountain_dwarf" => !natural || near(&[kind], 64.0) < MAX_DWARVES_NEARBY,
        "wood_elf" | "elf_warden" => {
            !natural_or_generation
                || (in_piece("dndclasses:elven_enclave") && near(ELVES, 48.0) < MAX_ELVES_NEARBY)
        }
        "dragonborn_templar" => {
            !natural_or_generation
                || (in_piece("dndclasses:dragon_temple")
                    && near(&[kind], 48.0) < MAX_TEMPLARS_NEARBY)
        }
        // TODO(horizon-api): the Java kept orcs inside the palisade (22 from the start's centre) and exiles on the
        // sanctum's platform inside its wall; `structures_at` gives no start centre, so any piece counts.
        "orc_warrior" => {
            !natural_or_generation
                || (!peaceful()
                    && in_piece("dndclasses:orc_stronghold")
                    && near(ORCS, 48.0) < MAX_ORCS_NEARBY)
        }
        "tiefling_exile" => {
            !natural_or_generation
                || (in_piece("dndclasses:brimstone_sanctum")
                    && near(TIEFLINGS, 48.0) < MAX_EXILES_NEARBY)
        }
        "gnome_tinker" | "clockwork_sentinel" => {
            !natural_or_generation
                || (in_piece("dndclasses:cogsdeep") && near(GNOMES, 48.0) < MAX_GNOMES_NEARBY)
        }
        "beholder" => {
            !peaceful()
                && (!natural || (spot_roll(pos, 20) < 0.05 && !sky() && near(&[kind], 64.0) == 0))
        }
        _ => return None,
    })
}

fn count_near(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    kinds: &[&str],
    range: f64,
) -> usize {
    let min = [
        f64::from(pos[0]) - range,
        f64::from(pos[1]) - range,
        f64::from(pos[2]) - range,
    ];
    let max = [
        f64::from(pos[0]) + 1.0 + range,
        f64::from(pos[1]) + 1.0 + range,
        f64::from(pos[2]) + 1.0 + range,
    ];
    level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| {
            e.kind(host)
                .map(|k| k.id(host))
                .is_some_and(|id| kinds.contains(&id.as_str()))
        })
        .count()
}

/// Whether `pos` is in a start of `structure`: in one of its pieces, or anywhere in its box.
fn in_structure(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    structure: &str,
    piece: bool,
) -> bool {
    level
        .structures_at(host, pos)
        .unwrap_or_default()
        .iter()
        .any(|s| s.structure == structure && if piece { s.in_piece } else { s.in_box })
}

/// `mob_spawn_placement_check`: applies [`check`] when the type's own placement passed.
pub fn placement_check(host: &dyn Host, event: &mut mod_api::MobSpawnPlacementCheckEvent<'_>) {
    if !event.default_result {
        return;
    }
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    if let Some(ok) = check(
        host,
        event.level,
        event.dimension,
        event.kind,
        event.reason,
        pos,
    ) && !ok
    {
        *event.result = SpawnCheck::Fail;
    }
}

/// Goblin Warriors joining the Nether Fortress's monster list (Java `SpawnHelperMixin`), weight 6 in groups of 1-3.
pub const FORTRESS_GOBLINS: (&str, u32, u32, u32) = ("dndclasses:goblin_warrior", 6, 1, 3);

/// `potential_spawns`: adds the goblins wherever the game picked the fortress's list (the only monster list with
/// wither skeletons).
pub fn potential_spawns(event: &mut mod_api::PotentialSpawnsEvent<'_>) {
    if event.category != "monster"
        || !event
            .entries
            .iter()
            .any(|e| e.entity == "minecraft:wither_skeleton")
    {
        return;
    }
    let (entity, weight, min, max) = FORTRESS_GOBLINS;
    if event.entries.iter().any(|e| e.entity == entity) {
        return;
    }
    event.entries.push(mod_api::SpawnEntry {
        entity: entity.into(),
        weight,
        min,
        max,
        constant: false,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_tables_are_well_formed() {
        let mut paths: Vec<&str> = SPAWNS.iter().map(|s| s.path).collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), SPAWNS.len(), "biome modifier paths repeat");
        for s in SPAWNS {
            assert!(s.weight > 0 && s.min <= s.max && !s.biomes.is_empty());
        }
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/data/dndclasses/horizon/entity_type"
        );
        for (path, _) in PLACEMENTS {
            assert!(
                std::path::Path::new(&format!("{dir}/{path}.json")).exists(),
                "no entity type {path}"
            );
        }
        for s in SPAWNS {
            let path = s.entity.strip_prefix("dndclasses:").unwrap();
            assert!(
                std::path::Path::new(&format!("{dir}/{path}.json")).exists(),
                "no entity type {path}"
            );
        }
    }

    #[test]
    fn spot_rolls_are_stable_and_spread() {
        assert_eq!(spot_roll([1, 2, 3], 4), spot_roll([1, 2, 3], 4));
        let low = (0..1000)
            .filter(|&i| spot_roll([i, 64, -i], 4) < 0.25)
            .count();
        assert!((150..350).contains(&low), "{low}");
    }
}
