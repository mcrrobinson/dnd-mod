//! The world package's operator commands (permission 2):
//!
//! - `/underdark` (Java `UnderdarkCommand`): go, back, biome, lake and flora.
//! - `/dndhome` (Java `DndHomeCommand`): which racial home a player is in, visit, the desolation override and the
//!   structure surveys.
//!
//! The Java's per-structure teleports (`/dndhome stronghold <spot>`, `rift step <k>`, `visit <structure> <piece>`,
//! ...), `pieces`, the censuses and `templeplace` read a start's pieces. Horizon has no runtime query for those
//! (see GAPS.md), so they aren't ported. `bloodsworn` and `trialreset` belong to the Blood Hunter (classes).

use std::collections::HashSet;

use mod_api::{
    BiomeSearch, Command, CommandArgumentValue, CommandInvocation, CommandSource, Flow, PlayerRef,
    ServerHost, StructureSearch, Text,
};

use super::homes;
use super::layout::desolation::{self, Level};
use super::underdark::{self, landing, travel};
use crate::items::colored;

const LEVEL: u8 = 2;
/// How far past a located biome's edge `/underdark biome` tries to land.
const INSIDE: i32 = 48;
/// `/locate`'s reach, in placement cells (Java `HomeCommandUtil.SEARCH_CHUNKS`).
const SEARCH_CHUNKS: i32 = 100;

pub fn register_commands(commands: &mut Vec<Command>) {
    for usage in [
        "underdark go [player:player]",
        "underdark back [player:player]",
        "underdark biome <biome:word>",
        "underdark lake [radius:integer]",
        "underdark flora [radius:integer]",
        "underdark map <kind:word>",
        "dndhome [player:player]",
        "dndhome visit <structure:id>",
        "dndhome desolation <level:word>",
        "dndhome survey <structure:id> [grid:integer] [spacing:integer]",
        "dndhome templesurvey [grid:integer] [spacing:integer]",
    ] {
        commands.push(Command::op(usage, LEVEL));
    }
}

fn say(host: &mut dyn ServerHost, line: impl Into<String>) {
    let _ = host.commands().feedback(Text::literal(line.into()));
}

fn fail(host: &mut dyn ServerHost, line: impl Into<String>) {
    let _ = host
        .commands()
        .feedback(colored(Text::literal(line.into()), "red"));
}

fn word(cmd: &CommandInvocation, name: &str) -> Option<String> {
    match cmd.argument(name)? {
        CommandArgumentValue::String(s) => Some(s.clone()),
        CommandArgumentValue::Id(id) => Some(id.to_string()),
        _ => None,
    }
}

fn int(cmd: &CommandInvocation, name: &str) -> Option<i32> {
    match cmd.argument(name)? {
        CommandArgumentValue::Integer(n) => Some(*n),
        _ => None,
    }
}

/// The `player` argument, or the player who ran it.
fn target(source: &CommandSource, cmd: &CommandInvocation) -> Option<PlayerRef> {
    match cmd.argument("player") {
        Some(CommandArgumentValue::Player(p)) => Some(*p),
        _ => match source {
            CommandSource::Player { player, .. } => Some(*player),
            _ => None,
        },
    }
}

fn block_of(at: [f64; 3]) -> [i32; 3] {
    at.map(|v| v.floor() as i32)
}

/// Runs `/underdark ...` and `/dndhome ...`; `Cancel` when it was one of ours.
pub fn run(host: &mut dyn ServerHost, source: &CommandSource, cmd: &CommandInvocation) -> Flow {
    let root = cmd
        .literals
        .first()
        .map(|l| l.trim_start_matches('/'))
        .unwrap_or("");
    let sub = cmd.literals.get(1).map(String::as_str).unwrap_or("");
    match root {
        "underdark" => underdark(host, source, cmd, sub),
        "dndhome" => dndhome(host, source, cmd, sub),
        _ => return Flow::Continue,
    }
    Flow::Cancel
}

// ---- /underdark ----------------------------------------------------------------------------

fn missing(host: &mut dyn ServerHost) -> bool {
    if host.level(underdark::LEVEL).is_some() {
        return false;
    }
    fail(
        host,
        "This world has no Underdark (is the mod's data pack disabled?)",
    );
    true
}

fn underdark(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    sub: &str,
) {
    let Some(player) = target(source, cmd) else {
        return fail(host, "Only a player can do that");
    };
    let who = player.name(host).unwrap_or_default();
    match sub {
        "go" => {
            if missing(host) {
                return;
            }
            if travel::descend(host, player) {
                say(host, format!("{who} descends into the Underdark"));
            }
        }
        "back" => match travel::back(host, player) {
            Some(spot) => {
                let [x, y, z] = spot.pos;
                say(
                    host,
                    format!("{who} returns to {x} {y} {z} in {}", spot.dim),
                );
            }
            None => say(host, format!("{who} returns to the world spawn")),
        },
        "biome" => biome(host, player, &word(cmd, "biome").unwrap_or_default()),
        "lake" => lake(host, player, int(cmd, "radius").unwrap_or(96).clamp(8, 256)),
        "map" => map(host, player, &word(cmd, "kind").unwrap_or_default()),
        "flora" => flora(host, player, int(cmd, "radius").unwrap_or(48).clamp(4, 96)),
        _ => {}
    }
}

/// `/underdark biome <biome>`: to the nearest Underdark biome of that kind, on a safe floor.
fn biome(host: &mut dyn ServerHost, player: PlayerRef, name: &str) {
    if missing(host) {
        return;
    }
    let path = name.split_once(':').map_or(name, |(_, p)| p);
    let Some(key) = underdark::BIOMES
        .iter()
        .copied()
        .find(|b| b.split_once(':').is_some_and(|(_, p)| p == path))
    else {
        return fail(host, format!("Not an Underdark biome: {name}"));
    };
    let Some(level) = host.level(underdark::LEVEL) else {
        return;
    };
    let Some(at) = player.entity().position(host) else {
        return;
    };
    let from = [at[0].floor() as i32, -160, at[2].floor() as i32];
    // The Java searches 6400 blocks every 32. One search is capped at 65,536 samples, so look close in finely
    // first, then far out more coarsely.
    let found = [(2304, 32), (6400, 96)]
        .into_iter()
        .find_map(|(radius, step)| {
            level.find_closest_biome(host, key, BiomeSearch::new(from, radius, step, 64))
        });
    let Some(found) = found else {
        return fail(host, format!("No {path} within 6400 blocks"));
    };
    let [x, _, z] = inside(host, level, key, from, found.position);
    if travel::descend_to(host, player, x, z) {
        let distance = (f64::from(x - from[0]).hypot(f64::from(z - from[2]))).round() as i32;
        say(
            host,
            format!("Nearest {path}: {x} {z} ({distance} blocks away)"),
        );
    }
}

/// `locateBiome` finds a biome's near edge; this steps up to [`INSIDE`] blocks further on, away from `from`, while
/// still in the biome.
fn inside(
    host: &dyn ServerHost,
    level: mod_api::LevelRef,
    key: &str,
    from: [i32; 3],
    edge: [i32; 3],
) -> [i32; 3] {
    let dx = f64::from(edge[0] - from[0]);
    let dz = f64::from(edge[2] - from[2]);
    let length = dx.hypot(dz);
    if length < 1.0 {
        return edge;
    }
    for step in (1..=INSIDE).rev().step_by(16) {
        let deeper = [
            (f64::from(edge[0]) + dx / length * f64::from(step)) as i32,
            edge[1],
            (f64::from(edge[2]) + dz / length * f64::from(step)) as i32,
        ];
        if level.biome_at(host, deeper).as_deref() == Some(key) {
            return deeper;
        }
    }
    edge
}

/// `/underdark lake [radius]`: to the nearest dry shore of a Darklake lake, looking out over it.
fn lake(host: &mut dyn ServerHost, player: PlayerRef, radius: i32) {
    if missing(host) {
        return;
    }
    let e = player.entity();
    let Some(level) = e.level(host) else { return };
    if level.dimension().id(host).as_deref() != Some(underdark::LEVEL) {
        return fail(host, "Go down first (/underdark biome darklake)");
    }
    let Some(at) = e.position(host) else { return };
    let [x0, _, z0] = block_of(at);
    let surface = level.sea_level(host).unwrap_or(-128) - 1;
    for r in (0..=radius).step_by(2) {
        for dx in (-r..=r).step_by(2) {
            for dz in (-r..=r).step_by(2) {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                let water = [x0 + dx, surface, z0 + dz];
                let still = level
                    .fluid_state(host, water)
                    .is_some_and(|f| f.is_source() && f.fluid.id(host) == "minecraft:water");
                let open = level
                    .block(host, [water[0], surface + 1, water[2]])
                    .is_some_and(|b| b.id(host).ends_with(":air"));
                if !still
                    || !open
                    || level.biome_at(host, water).as_deref() != Some(underdark::DARKLAKE)
                {
                    continue;
                }
                for (sx, sz, yaw) in [(0, -1, 0.0), (1, 0, 90.0), (0, 1, 180.0), (-1, 0, 270.0)] {
                    for k in 1..=3 {
                        let feet = [water[0] + sx * k, surface + 1, water[2] + sz * k];
                        let mut w = LevelReader {
                            host: &mut *host,
                            level,
                        };
                        if landing::standable(&mut w, feet) {
                            travel::send_to(host, player, feet, yaw, 20.0);
                            log::info!("[Underdark] lake shore at {feet:?}");
                            return say(
                                host,
                                format!("Lake shore: {} {} {}", feet[0], feet[1], feet[2]),
                            );
                        }
                    }
                }
            }
        }
    }
    fail(host, format!("No Darklake shore within {radius} blocks"));
}

/// Read-only block access for the landing checks (writes are refused).
struct LevelReader<'a> {
    host: &'a mut dyn ServerHost,
    level: mod_api::LevelRef,
}

impl landing::LandingWorld for LevelReader<'_> {
    fn is_air(&mut self, pos: [i32; 3]) -> bool {
        self.name(pos).is_some_and(|n| n.ends_with(":air"))
    }
    fn is_fluid(&mut self, pos: [i32; 3]) -> bool {
        self.level
            .fluid_state(self.host, pos)
            .is_some_and(|f| !f.is_empty())
    }
    fn solid(&mut self, pos: [i32; 3]) -> Option<String> {
        if self.level.is_redstone_conductor(self.host, pos) == Some(true) {
            self.name(pos)
        } else {
            None
        }
    }
    fn name(&mut self, pos: [i32; 3]) -> Option<String> {
        self.level.block(self.host, pos).map(|b| b.id(self.host))
    }
    fn set(&mut self, _pos: [i32; 3], _state: super::layout::block::BlockSpec) {}
}

/// `/underdark map <kind>`: an Underdark explorer map to the nearest such place.
fn map(host: &mut dyn ServerHost, player: PlayerRef, id: &str) {
    let Some(kind) = underdark::maps::Kind::by_id(id) else {
        return fail(host, format!("Not an Underdark map: {id}"));
    };
    let e = player.entity();
    let (Some(level), Some(at)) = (e.level(host), e.position(host)) else {
        return;
    };
    let Some(stack) = underdark::maps::create(host, level, block_of(at), kind) else {
        return fail(host, format!("No {id} to map near here"));
    };
    if player.give_stack(host, stack.clone()).is_err() {
        let _ = player.drop_stack(host, stack, false);
    }
    let who = player.name(host).unwrap_or_default();
    say(host, format!("Gave {who} a map to the {id}"));
}

/// The flora `/underdark flora` counts, by block id and its name in the line.
const FLORA: [(&str, &str); 12] = [
    ("dndclasses:zurkhwood_stem", "zurkhwood_stem"),
    ("dndclasses:zurkhwood_cap", "zurkhwood_cap"),
    ("dndclasses:zurkhwood_gills", "zurkhwood_gills"),
    ("dndclasses:nightlight_cap", "nightlight_cap"),
    ("dndclasses:spore_drip", "spore_drip"),
    ("dndclasses:ripplebark", "ripplebark"),
    ("dndclasses:barrelstalk", "barrelstalk"),
    ("dndclasses:waterorb", "waterorb"),
    ("minecraft:seagrass", "seagrass"),
    ("dndclasses:faerie_lichen", "faerie_lichen"),
    ("dndclasses:pearl_clam", "pearl_clam"),
    ("minecraft:clay", "clay"),
];

/// `/underdark flora [radius]`: counts the flora in the loaded blocks round you.
fn flora(host: &mut dyn ServerHost, player: PlayerRef, radius: i32) {
    let e = player.entity();
    let (Some(level), Some(at)) = (e.level(host), e.position(host)) else {
        return;
    };
    let [cx, _, cz] = block_of(at);
    let (bottom, top) = level
        .height(host)
        .unwrap_or((underdark::BOTTOM_Y, underdark::TOP_Y));
    let mut counts = [0u32; FLORA.len()];
    for x in cx - radius..=cx + radius {
        for z in cz - radius..=cz + radius {
            if !level.is_loaded(host, [x, 0, z]) {
                continue;
            }
            for y in bottom..top {
                if let Some(b) = level.block(host, [x, y, z]) {
                    let id = b.id(host);
                    if let Some(i) = FLORA.iter().position(|(f, _)| *f == id) {
                        counts[i] += 1;
                    }
                }
            }
        }
    }
    let mut line = format!("flora at {cx} {cz} radius {radius}:");
    for ((_, name), n) in FLORA.iter().zip(counts) {
        line.push_str(&format!(" {name}={n}"));
    }
    log::info!("[Underdark] {line}");
    say(host, line);
}

// ---- /dndhome ------------------------------------------------------------------------------

fn dndhome(host: &mut dyn ServerHost, source: &CommandSource, cmd: &CommandInvocation, sub: &str) {
    match sub {
        "visit" => visit(host, source, &word(cmd, "structure").unwrap_or_default()),
        "desolation" => desolation_level(host, &word(cmd, "level").unwrap_or_default()),
        "survey" => {
            let structure = word(cmd, "structure").unwrap_or_default();
            let grid = int(cmd, "grid").unwrap_or(3).clamp(1, 7);
            let spacing = int(cmd, "spacing").unwrap_or(2000).clamp(256, 20000);
            survey(host, cmd, &structure, grid, spacing, |_, _, _| None);
        }
        "templesurvey" => {
            let grid = int(cmd, "grid").unwrap_or(3).clamp(1, 7);
            let spacing = int(cmd, "spacing").unwrap_or(2000).clamp(256, 20000);
            survey(
                host,
                cmd,
                "#dndclasses:dragon_temples",
                grid,
                spacing,
                temple_check,
            );
        }
        _ => info(host, source, cmd),
    }
}

/// `/dndhome [player]`: which racial home the player stands in, and whether it's their own.
fn info(host: &mut dyn ServerHost, source: &CommandSource, cmd: &CommandInvocation) {
    let Some(player) = target(source, cmd) else {
        return fail(host, "Only a player can do that");
    };
    let who = player.name(host).unwrap_or_default();
    let e = player.entity();
    let (Some(level), Some(at)) = (e.level(host), e.position(host)) else {
        return;
    };
    let Some(home) = homes::home_at(host, level, block_of(at)) else {
        return say(host, format!("[Home] {who} is in no racial home"));
    };
    let race = e
        .uuid(host)
        .and_then(|u| {
            crate::core::CHARACTER
                .get(host, mod_api::Holder::Player(u))
                .ok()
        })
        .map(|c| c.race.id().to_string())
        .unwrap_or_default();
    let own = home.is_home_of(&race);
    // TODO(horizon-api): the start chunk, the piece at the position and the hearth need the start's pieces.
    say(
        host,
        format!(
            "[Home] {who} is in {} (home of {}), own home {own}",
            home.structure, home.race
        ),
    );
}

/// `/dndhome visit <structure>`: 200 blocks over the nearest start of that structure (within 100 cells), for
/// scripted checks that can't read `/locate`'s answer.
fn visit(host: &mut dyn ServerHost, source: &CommandSource, id: &str) {
    let CommandSource::Player { player, .. } = source else {
        return fail(host, "Only a player can do that");
    };
    let e = player.entity();
    let (Some(level), Some(at)) = (e.level(host), e.position(host)) else {
        return;
    };
    let Some(found) =
        level.find_nearest_structure(host, id, StructureSearch::new(block_of(at), SEARCH_CHUNKS))
    else {
        return fail(host, format!("[Home] No {id} within 100 chunks"));
    };
    let [x, _, z] = found.position;
    let Some(dim) = level.dimension().id(host) else {
        return;
    };
    let rot = e.rotation(host);
    e.teleport_to_level(
        host,
        &dim,
        [f64::from(x) + 0.5, 200.0, f64::from(z) + 0.5],
        rot,
    );
    say(host, format!("[Home] {id} at {x} {z}"));
}

/// `/dndhome desolation <level|random>`: the level every desolate settlement generated from now on gets.
fn desolation_level(host: &mut dyn ServerHost, name: &str) {
    if name == "random" {
        desolation::force(None);
        return say(host, "[Home] Desolate settlements roll their level");
    }
    match Level::by_id(name) {
        Some(level) => {
            desolation::force(Some(level));
            say(host, format!("[Home] New desolate settlements are {name}"));
        }
        None => fail(host, format!("[Home] No desolation level {name}")),
    }
}

/// One survey line: whether the start passed, and the line.
type Check = fn(&mut dyn ServerHost, mod_api::LevelRef, [i32; 3]) -> Option<(bool, String)>;

/// `HomeCommandUtil.survey`: the nearest start of `structure` from each point of a `grid` x `grid` square
/// `spacing` blocks apart round the source, each start once, checked by `check` (or just listed).
fn survey(
    host: &mut dyn ServerHost,
    cmd: &CommandInvocation,
    structure: &str,
    grid: i32,
    spacing: i32,
    check: Check,
) {
    let Some(level) = cmd.dimension.id(host).and_then(|d| host.level(&d)) else {
        return;
    };
    let centre = block_of(cmd.position);
    let mut seen = HashSet::new();
    let (mut pass, mut fail_count, mut listed) = (0, 0, 0);
    let half = (grid - 1) / 2;
    for gx in -half..=grid - 1 - half {
        for gz in -half..=grid - 1 - half {
            let from = [
                centre[0] + gx * spacing,
                centre[1],
                centre[2] + gz * spacing,
            ];
            let Some(found) = level.find_nearest_structure(
                host,
                structure,
                StructureSearch::new(from, SEARCH_CHUNKS),
            ) else {
                continue;
            };
            let pos = found.position;
            if !seen.insert([pos[0] >> 4, pos[2] >> 4]) {
                continue;
            }
            let line = match check(host, level, pos) {
                Some((ok, line)) => {
                    if ok {
                        pass += 1;
                    } else {
                        fail_count += 1;
                    }
                    line
                }
                None => {
                    listed += 1;
                    format!("[Survey] {} at {} {}", found.structure, pos[0], pos[2])
                }
            };
            log::info!("{line}");
            say(host, line);
        }
    }
    let summary = if listed > 0 {
        format!("[Survey] {listed} starts of {structure}")
    } else {
        format!(
            "[Survey] {} starts of {structure}, {pass} pass, {fail_count} fail",
            pass + fail_count
        )
    };
    log::info!("{summary}");
    say(host, summary);
}

/// Square distance in chunks between two structure positions.
fn chunk_distance(a: [i32; 3], b: [i32; 3]) -> i32 {
    ((a[0] >> 4) - (b[0] >> 4))
        .abs()
        .max(((a[2] >> 4) - (b[2] >> 4)).abs())
}

/// The Dragon Temple's lair rule: a dragon lair or frost lair starts within `LAIR_RADIUS` chunks.
fn temple_check(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    temple: [i32; 3],
) -> Option<(bool, String)> {
    let near = |id: &str| {
        level
            .find_nearest_structure(host, id, StructureSearch::new(temple, 16))
            .map(|f| chunk_distance(temple, f.position))
    };
    let dragon = near("dndclasses:dragon_lair");
    let frost = near("dndclasses:frost_lair");
    let radius = super::layout::temple::LAIR_RADIUS;
    let ok = dragon
        .into_iter()
        .chain(frost)
        .min()
        .is_some_and(|d| d <= radius);
    let show = |d: Option<i32>| d.map_or("none".to_string(), |d| format!("{d} chunks"));
    Some((
        ok,
        format!(
            "[TempleSurvey] temple at {} {}: dragon lair {}, frost lair {}: {}",
            temple[0],
            temple[2],
            show(dragon),
            show(frost),
            if ok { "PASS" } else { "FAIL" }
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_distance_is_square() {
        assert_eq!(chunk_distance([0, 0, 0], [40, 0, -20]), 2);
        assert_eq!(chunk_distance([-1, 0, 0], [0, 0, 0]), 1);
    }

    #[test]
    fn flora_names_match_ids() {
        for (id, name) in FLORA {
            assert!(id.ends_with(name));
        }
    }

    #[test]
    fn every_usage_is_ours() {
        let mut commands = Vec::new();
        register_commands(&mut commands);
        assert_eq!(commands.len(), 11);
    }
}
