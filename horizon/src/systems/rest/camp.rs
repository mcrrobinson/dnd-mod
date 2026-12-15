//! Party camps (Java `PartyCamp` and `CampWatch`): a long rest at night by a lit campfire, made
//! with a Bedroll. Party members have 10 s to join; after that the best Perception rolls the
//! watch (DC 12), and a failed watch brings an ambush the campers must beat before sitting back
//! down. A minute of camping gives everyone a long rest.

use std::sync::{Mutex, OnceLock, RwLock};

use mod_api::{
    ActiveEffect, BlockFace, DimensionKey, Identifier, ItemStack, LevelRef, ParticleKey,
    ParticleOptions, PlayerRef, Registrar, ServerHost, SpawnReason, StructureSearch, SupportType,
    Text,
};

use super::{
    RestKind, RestSource, bed, can_long_rest, can_long_rest_on, clear_session, complete_with, day,
    refusal, session, set_session, time_of_day,
};
use crate::systems::downed::saves::{Advantage, Outcome, d20};
use crate::systems::{downed, log, party, util};

/// A minute by the fire.
pub const CAMP_TICKS: i32 = 60 * 20;
/// Party members can join for the first 10 s.
pub const JOIN_TICKS: i32 = 10 * 20;
pub const RADIUS: f64 = 8.0;
/// Camps are made at night: time of day 12542 (beds work) to 23460.
pub const NIGHT_START: i64 = 12542;
pub const NIGHT_END: i64 = 23460;
const CHECK_EVERY: i32 = 10;
const HUD_EVERY: i32 = 5;

pub const WATCH_DC: i32 = 12;
pub const AMBUSH_EARLIEST: i32 = 15 * 20;
pub const AMBUSH_LATEST: i32 = 45 * 20;
pub const SPAWN_MIN: f64 = 16.0;
pub const SPAWN_MAX: f64 = 24.0;
pub const AMBUSH_RADIUS: f64 = 48.0;
pub const GOBLIN_RANGE: i32 = 400;
pub const AMBUSHER_TAG: &str = "dndclasses.camp_ambusher";
pub const TAG_WATCH: &str = "watch";
pub const TAG_UNDERGROUND: &str = "underground";
const GOBLIN_CAMP: &str = "dndclasses:goblin_camp";
const GOBLIN_WARRIOR: &str = "dndclasses:goblin_warrior";
const AMBUSHERS: [&str; 11] = [
    "minecraft:zombie",
    "minecraft:husk",
    "minecraft:zombie_villager",
    "minecraft:skeleton",
    "minecraft:stray",
    "minecraft:spider",
    "minecraft:cave_spider",
    "minecraft:wither_skeleton",
    "minecraft:hoglin",
    "minecraft:blaze",
    "minecraft:piglin_brute",
];
const DEFAULT: [&str; 3] = ["minecraft:zombie", "minecraft:skeleton", "minecraft:spider"];
const NETHER_DEFAULT: [&str; 2] = ["minecraft:wither_skeleton", "minecraft:hoglin"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Camping,
    Ambush,
}

#[derive(Clone, Debug)]
struct Camp {
    id: u64,
    dimension: Option<Identifier>,
    campfire: [i32; 3],
    started_day: i64,
    /// Camper -> sitting by the fire (false while fighting an ambush).
    campers: Vec<(u128, bool)>,
    phase: Phase,
    progress: i32,
    watched: bool,
    ambush_at: i32,
    big_ambush: bool,
    /// Ambusher entity ids.
    ambushers: Vec<u32>,
    told_clear: bool,
}

impl Camp {
    fn sitting(&self) -> usize {
        self.campers.iter().filter(|(_, s)| *s).count()
    }
}

#[derive(Default)]
struct Camps {
    next_id: u64,
    camps: Vec<Camp>,
}

static CAMPS: Mutex<Option<Camps>> = Mutex::new(None);
static COSY_SMOKE: OnceLock<ParticleKey> = OnceLock::new();
static LARGE_SMOKE: OnceLock<ParticleKey> = OnceLock::new();
static BEDROLLS: RwLock<Vec<&'static str>> = RwLock::new(Vec::new());
/// The watcher's Perception check bonus, given the check's tags.
pub type Perception = fn(&mut dyn ServerHost, PlayerRef, &[&str]) -> i32;

static PERCEPTION: RwLock<Option<Perception>> = RwLock::new(None);

fn with<R>(f: impl FnOnce(&mut Camps) -> R) -> R {
    f(CAMPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Camps::default))
}

fn camp_of(player: u128) -> Option<Camp> {
    with(|c| {
        c.camps
            .iter()
            .find(|camp| camp.campers.iter().any(|(u, _)| *u == player))
            .cloned()
    })
}

fn edit<R>(id: u64, f: impl FnOnce(&mut Camp) -> R) -> Option<R> {
    with(|c| c.camps.iter_mut().find(|camp| camp.id == id).map(f))
}

pub fn register(r: &mut dyn Registrar) {
    let _ = COSY_SMOKE.set(r.particle_key("minecraft:campfire_cosy_smoke"));
    let _ = LARGE_SMOKE.set(r.particle_key("minecraft:large_smoke"));
}

/// Another Bedroll colour that makes camp (the items package; `dndclasses:bedroll` always does).
pub fn add_bedroll(item_id: &'static str) {
    BEDROLLS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(item_id);
}

/// The abilities package's Perception check bonus for the watch roll (with its tags).
pub fn set_perception(f: Perception) {
    *PERCEPTION.write().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

pub fn is_bedroll(host: &dyn ServerHost, stack: &ItemStack) -> bool {
    // TODO(merge): items — `AdventuringBlocks.BEDROLL_ITEM` and its colours.
    let mut ids = vec!["dndclasses:bedroll"];
    ids.extend(BEDROLLS.read().unwrap_or_else(|e| e.into_inner()).iter());
    ids.iter().any(|id| {
        Identifier::parse(id).ok().and_then(|id| host.item_key(&id)) == Some(stack.item())
    })
}

pub fn in_camp(player: u128) -> bool {
    camp_of(player).is_some()
}

pub fn ambushed(player: u128) -> bool {
    camp_of(player).is_some_and(|c| c.phase == Phase::Ambush)
}

pub fn is_night(host: &dyn ServerHost) -> bool {
    (NIGHT_START..=NIGHT_END).contains(&time_of_day(host))
}

fn position(host: &dyn ServerHost, player: PlayerRef) -> Option<[f64; 3]> {
    player.entity().position(host)
}

fn centre(pos: [i32; 3]) -> [f64; 3] {
    [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ]
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn red(text: Text) -> Text {
    util::style(text, |s| s.color = Some("red".into()))
}

/// A Bedroll used on a lit campfire, or a camper sneak-using their fire (Java `PartyCamp.use`):
/// makes or joins a camp, sits back down after an ambush, or leaves.
pub fn use_campfire(host: &mut dyn ServerHost, player: PlayerRef, fire: [i32; 3]) {
    if let Some(own) = camp_of(player.uuid()) {
        click(host, player, own, fire);
        return;
    }
    if let Some(reason) = camp_refusal(host, player) {
        log::info!(
            "[Camp] {} camp refused: {}",
            util::name(host, player),
            reason.plain()
        );
        util::action_bar(host, player, red(reason));
        return;
    }
    if let Some(join) = party_camp_near(host, player, fire) {
        if join.progress >= JOIN_TICKS || join.watched {
            let line = "Your party has already settled in: you're too late to join their camp.";
            util::action_bar(host, player, util::colored(line, "red"));
            return;
        }
        add(host, join.id, join.progress, player);
        let name = util::name(host, player);
        log::info!(
            "[Camp] {name} joined camp {} at {:?}",
            join.id,
            join.campfire
        );
        broadcast(
            host,
            join.id,
            util::colored(format!("{name} joins the camp."), "gold"),
            false,
        );
        return;
    }
    let started_day = day(host);
    let dimension = player.dimension(host);
    let id = with(|c| {
        c.next_id += 1;
        let id = c.next_id;
        c.camps.push(Camp {
            id,
            dimension,
            campfire: fire,
            started_day,
            campers: Vec::new(),
            phase: Phase::Camping,
            progress: 0,
            watched: false,
            ambush_at: -1,
            big_ambush: false,
            ambushers: Vec::new(),
            told_clear: false,
        });
        id
    });
    add(host, id, 0, player);
    log::info!(
        "[Camp] {} made camp {id} at {fire:?} (day {started_day})",
        util::name(host, player)
    );
    let line = format!(
        "You make camp. Party members have {} s to join you by the fire.",
        JOIN_TICKS / 20
    );
    util::tell(host, player, util::colored(line, "gold"));
}

fn camp_refusal(host: &mut dyn ServerHost, player: PlayerRef) -> Option<Text> {
    if !is_night(host) {
        return Some(Text::literal("You can only make camp at night."));
    }
    let sleeping = util::living(host, player)
        .and_then(|l| l.is_sleeping(host))
        .unwrap_or(false);
    if bed::is_resting(player.uuid()) || sleeping {
        return Some(Text::literal("You're already resting."));
    }
    if let Some(reason) = can_long_rest(host, player) {
        return Some(reason);
    }
    session::danger(host, player).map(|d| Text::literal("You can't make camp now: ").append(d))
}

/// Leaves the player's camp; `reason` is shown with "No long rest." (Java `PartyCamp.leave`).
pub fn leave(host: &mut dyn ServerHost, player: PlayerRef, reason: Option<&str>) {
    let Some(camp) = camp_of(player.uuid()) else {
        return;
    };
    remove(camp.id, player.uuid());
    clear_session(host, player);
    log::info!(
        "[Camp] {} left camp {}: {:?}",
        util::name(host, player),
        camp.id,
        reason
    );
    if let Some(reason) = reason {
        util::action_bar(
            host,
            player,
            util::colored(format!("You break camp: {reason}. No long rest."), "red"),
        );
    }
}

pub fn forget(player: u128) {
    if let Some(camp) = camp_of(player) {
        remove(camp.id, player);
    }
}

pub fn reset() {
    with(|c| c.camps.clear());
}

fn party_camp_near(host: &mut dyn ServerHost, player: PlayerRef, fire: [i32; 3]) -> Option<Camp> {
    let dimension = player.dimension(host);
    let camps = with(|c| c.camps.clone());
    camps.into_iter().find(|camp| {
        camp.dimension == dimension
            && dist_sq(centre(camp.campfire), centre(fire)) <= RADIUS * RADIUS
            && camp
                .campers
                .iter()
                .any(|(u, _)| party::same_party(host, player.uuid(), *u))
    })
}

fn add(host: &mut dyn ServerHost, id: u64, progress: i32, player: PlayerRef) {
    edit(id, |c| c.campers.push((player.uuid(), true)));
    set_session(host, player, RestKind::Long, progress, CAMP_TICKS);
    let line = format!("Camping {} / {} s", progress / 20, CAMP_TICKS / 20);
    util::action_bar(host, player, util::colored(line, "aqua"));
}

fn remove(id: u64, player: u128) {
    with(|c| {
        if let Some(camp) = c.camps.iter_mut().find(|camp| camp.id == id) {
            camp.campers.retain(|(u, _)| *u != player);
        }
        c.camps.retain(|camp| !camp.campers.is_empty());
    });
}

fn end(id: u64) {
    with(|c| c.camps.retain(|camp| camp.id != id));
}

fn click(host: &mut dyn ServerHost, player: PlayerRef, camp: Camp, fire: [i32; 3]) {
    if camp.phase != Phase::Ambush {
        leave(host, player, Some("you got up"));
        return;
    }
    if dist_sq(centre(fire), centre(camp.campfire)) > RADIUS * RADIUS {
        util::action_bar(
            host,
            player,
            util::colored("That's not your camp's fire.", "red"),
        );
        return;
    }
    if !camp.ambushers.is_empty() {
        util::action_bar(
            host,
            player,
            util::colored("You can't settle down with ambushers about.", "red"),
        );
        return;
    }
    if camp.campers.iter().any(|(u, s)| *u == player.uuid() && *s) {
        return;
    }
    let (sitting, total) = edit(camp.id, |c| {
        if let Some(entry) = c.campers.iter_mut().find(|(u, _)| *u == player.uuid()) {
            entry.1 = true;
        }
        (c.sitting(), c.campers.len())
    })
    .unwrap_or_default();
    let name = util::name(host, player);
    log::info!("[Camp] {name} sits back down at camp {}", camp.id);
    set_session(host, player, RestKind::Long, camp.progress, CAMP_TICKS);
    let line = format!("{name} sits back down by the fire ({sitting} / {total})");
    broadcast(host, camp.id, util::colored(line, "gold"), true);
}

pub fn tick(host: &mut dyn ServerHost, tick: u64) {
    let ids: Vec<u64> = with(|c| c.camps.iter().map(|camp| camp.id).collect());
    for id in ids {
        tick_camp(host, id, tick);
    }
}

fn level_of(host: &dyn ServerHost, camp: &Camp) -> Option<LevelRef> {
    camp.dimension
        .as_ref()
        .and_then(|d| host.level(&d.to_string()))
}

fn tick_camp(host: &mut dyn ServerHost, id: u64, tick: u64) {
    let Some(camp) = with(|c| c.camps.iter().find(|camp| camp.id == id).cloned()) else {
        return;
    };
    let Some(level) = level_of(host, &camp) else {
        end(id);
        return;
    };
    for (uuid, _) in &camp.campers {
        let alive = host
            .player(*uuid)
            .and_then(|p| util::living(host, p))
            .and_then(|l| l.alive(host))
            .unwrap_or(false);
        let Some(player) = host.player(*uuid) else {
            remove(id, *uuid);
            continue;
        };
        if !alive {
            clear_session(host, player);
            remove(id, *uuid);
            continue;
        }
        if let Some(reason) = check(host, player, &camp) {
            leave(host, player, Some(&reason));
        }
    }
    let Some(mut camp) = with(|c| c.camps.iter().find(|camp| camp.id == id).cloned()) else {
        return;
    };
    let Some(first) = campers(host, &camp).first().copied() else {
        return;
    };
    if !session::is_lit_campfire(host, first, camp.campfire) {
        end_all(host, &camp, "the campfire went out");
        return;
    }
    if !is_night(host) {
        end_all(host, &camp, "dawn came before you'd rested");
        return;
    }
    if camp.phase == Phase::Ambush {
        tick_ambush(host, camp, level, tick);
        return;
    }
    camp.progress += 1;
    let progress = camp.progress;
    edit(id, |c| c.progress = progress);
    if !camp.watched && progress >= JOIN_TICKS {
        edit(id, |c| c.watched = true);
        roll_watch(host, id);
        camp = with(|c| c.camps.iter().find(|camp| camp.id == id).cloned()).unwrap_or(camp);
    }
    if camp.ambush_at >= 0 && progress >= camp.ambush_at {
        edit(id, |c| c.ambush_at = -1);
        start_ambush(host, id, level);
        return;
    }
    if progress >= CAMP_TICKS {
        finish(host, &camp);
        return;
    }
    for player in campers(host, &camp) {
        if progress % HUD_EVERY == 0 {
            set_session(host, player, RestKind::Long, progress, CAMP_TICKS);
        }
        if progress % 20 == 0 {
            let line = format!("Camping {} / {} s", progress / 20, CAMP_TICKS / 20);
            util::action_bar(host, player, util::colored(line, "aqua"));
        }
    }
    if progress % 40 == 0
        && let Some(key) = COSY_SMOKE.get()
    {
        let at = [
            f64::from(camp.campfire[0]) + 0.5,
            f64::from(camp.campfire[1]) + 1.0,
            f64::from(camp.campfire[2]) + 0.5,
        ];
        level.send_particles(
            host,
            &ParticleOptions::simple(*key),
            None,
            at,
            [0.1, 0.2, 0.1],
            0.01,
            1,
        );
    }
}

fn check(host: &mut dyn ServerHost, player: PlayerRef, camp: &Camp) -> Option<String> {
    if player.dimension(host) != camp.dimension {
        return Some("you left".into());
    }
    let limit = if camp.phase == Phase::Ambush {
        AMBUSH_RADIUS
    } else {
        RADIUS
    };
    if position(host, player).is_some_and(|p| dist_sq(p, centre(camp.campfire)) > limit * limit) {
        return Some("you wandered off".into());
    }
    if camp.phase != Phase::Ambush
        && (camp.progress + 1) % CHECK_EVERY == 0
        && let Some(veto) = refusal(host, player, RestKind::Long)
    {
        return Some(veto.plain());
    }
    None
}

fn campers(host: &dyn ServerHost, camp: &Camp) -> Vec<PlayerRef> {
    camp.campers
        .iter()
        .filter_map(|(u, _)| host.player(*u))
        .collect()
}

fn broadcast(host: &mut dyn ServerHost, id: u64, line: Text, action_bar: bool) {
    let Some(camp) = with(|c| c.camps.iter().find(|camp| camp.id == id).cloned()) else {
        return;
    };
    for player in campers(host, &camp) {
        if action_bar {
            util::action_bar(host, player, line.clone());
        } else {
            util::tell(host, player, line.clone());
        }
    }
}

fn start_ambush(host: &mut dyn ServerHost, id: u64, level: LevelRef) {
    let Some(camp) = with(|c| c.camps.iter().find(|camp| camp.id == id).cloned()) else {
        return;
    };
    let players = campers(host, &camp);
    let spawned = spawn_ambush(host, level, camp.campfire, &players, camp.big_ambush);
    if spawned.is_empty() {
        log::info!("[Camp] camp {id}: no room for an ambush, the night stays quiet");
        return;
    }
    let count = spawned.len();
    edit(id, |c| {
        c.phase = Phase::Ambush;
        c.told_clear = false;
        c.ambushers.extend(spawned);
        for entry in &mut c.campers {
            entry.1 = false;
        }
    });
    for player in players {
        clear_session(host, player);
        let line = util::style(util::colored("Ambush! ", "red"), |s| s.bold = Some(true)).append(
            util::colored(format!("{count} shapes rush out of the dark."), "red"),
        );
        util::tell(host, player, line);
    }
}

fn tick_ambush(host: &mut dyn ServerHost, camp: Camp, level: LevelRef, tick: u64) {
    let fire = centre(camp.campfire);
    let ambushers: Vec<u32> = camp
        .ambushers
        .iter()
        .copied()
        .filter(|id| {
            host.entity(*id).is_some_and(|e| {
                host.living(e).and_then(|l| l.alive(host)).unwrap_or(false)
                    && e.position(host)
                        .is_some_and(|p| dist_sq(p, fire) <= AMBUSH_RADIUS * AMBUSH_RADIUS)
            })
        })
        .collect();
    let clear = ambushers.is_empty();
    edit(camp.id, |c| c.ambushers = ambushers.clone());
    let players = campers(host, &camp);
    let sitting = camp.sitting();
    let total = camp.campers.len();
    if clear && !camp.told_clear {
        edit(camp.id, |c| c.told_clear = true);
        log::info!("[Camp] camp {}: the ambush is over", camp.id);
        let line = "The ambushers are gone. Sneak + right-click the campfire to sit back down.";
        broadcast(host, camp.id, util::colored(line, "gold"), false);
    }
    if clear && sitting == total {
        edit(camp.id, |c| c.phase = Phase::Camping);
        log::info!(
            "[Camp] camp {} resumes at {} / {CAMP_TICKS} ticks",
            camp.id,
            camp.progress
        );
        for player in players {
            if let Some(veto) = refusal(host, player, RestKind::Long) {
                leave(host, player, Some(&veto.plain()));
                continue;
            }
            set_session(host, player, RestKind::Long, camp.progress, CAMP_TICKS);
            util::action_bar(
                host,
                player,
                util::colored("The camp settles down again.", "gold"),
            );
        }
        return;
    }
    let _ = level;
    if tick.is_multiple_of(20) {
        let bar = if clear {
            util::colored(
                format!("Sit back down by the fire ({sitting} / {total})"),
                "gold",
            )
        } else {
            util::colored(format!("Ambush! {} left", ambushers.len()), "red")
        };
        for player in players {
            let seated = camp.campers.iter().any(|(u, s)| *u == player.uuid() && *s);
            if !seated || clear {
                util::action_bar(host, player, bar.clone());
            }
        }
    }
}

fn finish(host: &mut dyn ServerHost, camp: &Camp) {
    let players = campers(host, camp);
    end(camp.id);
    let names: Vec<String> = players.iter().map(|p| util::name(host, *p)).collect();
    log::info!("[Camp] camp {} finished with {names:?}", camp.id);
    for player in &players {
        clear_session(host, *player);
        if let Some(reason) = can_long_rest_on(host, *player, camp.started_day) {
            util::action_bar(host, *player, red(reason));
            continue;
        }
        complete_with(
            host,
            *player,
            RestKind::Long,
            RestSource::Camp,
            &players,
            camp.started_day,
        );
        util::action_bar(
            host,
            *player,
            util::colored("You wake rested by the embers.", "gold"),
        );
    }
}

fn end_all(host: &mut dyn ServerHost, camp: &Camp, reason: &str) {
    for player in campers(host, camp) {
        leave(host, player, Some(reason));
    }
    end(camp.id);
}

/// Forces an ambush on every watch (Java system property `dndclasses.debug.forceAmbush`).
fn force_ambush() -> bool {
    std::env::var("DNDCLASSES_FORCE_AMBUSH").is_ok_and(|v| v == "true")
}

// ---- The watch (Java CampWatch) ----

fn perception(host: &mut dyn ServerHost, player: PlayerRef, tags: &[&str]) -> i32 {
    // TODO(merge): abilities — `AbilityScores.sheet(p).check(Skill.PERCEPTION)` and
    // `SkillCheck` (tags `watch`, `underground`); 0 until it calls `set_perception`.
    let f = *PERCEPTION.read().unwrap_or_else(|e| e.into_inner());
    f.map_or(0, |f| f(host, player, tags))
}

fn roll_watch(host: &mut dyn ServerHost, id: u64) {
    let Some(camp) = with(|c| c.camps.iter().find(|camp| camp.id == id).cloned()) else {
        return;
    };
    let players = campers(host, &camp);
    if players.is_empty() {
        return;
    }
    let solo = players.len() == 1;
    let above = [camp.campfire[0], camp.campfire[1] + 1, camp.campfire[2]];
    let underground = !level_of(host, &camp)
        .and_then(|l| l.can_see_sky(host, above))
        .unwrap_or(true);
    let tags: &[&str] = if underground {
        &[TAG_WATCH, TAG_UNDERGROUND]
    } else {
        &[TAG_WATCH]
    };
    let mut best = (players[0], i32::MIN);
    for p in &players {
        let bonus = perception(host, *p, tags);
        if bonus > best.1 {
            best = (*p, bonus);
        }
    }
    let (watcher, bonus) = best;
    let natural = d20(
        if solo {
            Advantage::Disadvantage
        } else {
            Advantage::Normal
        },
        || util::roll(20),
    );
    let outcome = Outcome::of(natural, bonus, WATCH_DC);
    let nat1 = outcome == Outcome::Fumble;
    let failed = !outcome.succeeded() || force_ambush();
    let name = util::name(host, watcher);
    let who = if solo {
        "solo, disadvantage".to_owned()
    } else {
        format!("{} campers", players.len())
    };
    let under = if underground { ", underground" } else { "" };
    let total = natural + bonus;
    let detail = if failed {
        let at = AMBUSH_EARLIEST
            + ((util::random_float() * (AMBUSH_LATEST - AMBUSH_EARLIEST + 1) as f32) as i32);
        edit(id, |c| {
            c.ambush_at = at;
            c.big_ambush = nat1;
        });
        log::info!(
            "[Camp] watch by {name} ({who}{under}) failed: {natural} + {bonus} = {total} vs DC {WATCH_DC}, ambush{} at tick {at}",
            if nat1 { " (natural 1, elite)" } else { "" }
        );
        util::tr_colored(
            if nat1 {
                "camp.dndclasses.watch.fumble"
            } else {
                "camp.dndclasses.watch.fail"
            },
            vec![],
            "red",
        )
    } else {
        log::info!(
            "[Camp] watch by {name} ({who}{under}) passed: {natural} + {bonus} = {total} vs DC {WATCH_DC}"
        );
        util::tr_colored("camp.dndclasses.watch.success", vec![], "green")
    };
    // TODO(merge): d20 — `D20.show` (the d20 HUD); the action bar shows the roll meanwhile.
    let line = Text::translate("skill.dndclasses.watch", vec![Text::literal(name)])
        .append(Text::literal(format!(
            ": {natural} {} {} = {total} vs DC {WATCH_DC} ",
            if bonus < 0 { "-" } else { "+" },
            bonus.abs()
        )))
        .append(detail);
    for p in players {
        util::action_bar(host, p, line.clone());
    }
}

/// Spawns an ambush 16-24 blocks from `centre` (Java `CampWatch.spawnAmbush`): 2-4 mobs, or
/// 4-6 led by an elite for a big one. Goblins near a goblin camp. Returns their entity ids.
pub fn spawn_ambush(
    host: &mut dyn ServerHost,
    level: LevelRef,
    centre: [i32; 3],
    targets: &[PlayerRef],
    big: bool,
) -> Vec<u32> {
    let count = if big {
        4 + (util::roll(3) - 1)
    } else {
        2 + (util::roll(3) - 1)
    };
    let goblins = near_goblin_camp(host, level, centre);
    let base_angle = f64::from(util::random_float()) * std::f64::consts::TAU;
    let mut spawned = Vec::new();
    for _ in 0..count {
        let kind = if goblins {
            GOBLIN_WARRIOR.to_owned()
        } else {
            pick(host, level, centre)
        };
        let Some(spot) = find_spot(host, level, centre, base_angle) else {
            continue;
        };
        let at = [
            f64::from(spot[0]) + 0.5,
            f64::from(spot[1]),
            f64::from(spot[2]) + 0.5,
        ];
        let Some(mob) = level.spawn_mob(host, &kind, at, SpawnReason::Event) else {
            continue;
        };
        mob.add_tag(host, AMBUSHER_TAG);
        if big && spawned.is_empty() {
            if let (Some(living), Some(key)) =
                (host.living(mob), host.effect_key("minecraft:strength"))
            {
                let _ = living.add_effect(host, &ActiveEffect::new(key, -1, 0, false, true, true));
            }
            let (ns, path) = kind.split_once(':').unwrap_or(("minecraft", &kind));
            let name = Text::translate(
                "camp.dndclasses.elite",
                vec![Text::translate(format!("entity.{ns}.{path}"), vec![])],
            );
            let _ = mob.set_custom_name(host, Some(red(name)));
            mob.set_custom_name_visible(host, true);
            if let Some(m) = host.mob(mob) {
                m.set_persistence_required(host);
            }
        }
        let nearest = targets
            .iter()
            .filter(|p| {
                !downed::is_downed_now(p.uuid())
                    && util::living(host, **p)
                        .and_then(|l| l.alive(host))
                        .unwrap_or(false)
            })
            .filter_map(|p| position(host, *p).map(|pos| (*p, dist_sq(pos, at))))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, _)| p);
        if let (Some(target), Some(m)) = (nearest, host.mob(mob)) {
            let living = util::living(host, target);
            m.set_target(host, living);
        }
        if let Some(key) = LARGE_SMOKE.get() {
            level.send_particles(
                host,
                &ParticleOptions::simple(*key),
                None,
                [at[0], at[1] + 0.9, at[2]],
                [0.4, 0.6, 0.4],
                0.02,
                8,
            );
        }
        spawned.push(mob.id());
    }
    log::info!(
        "[Camp] ambush at {centre:?}: {} {kind}",
        spawned.len(),
        kind = if goblins { "goblins" } else { "mobs" }
    );
    spawned
}

fn pick(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> String {
    let entries: Vec<(String, u32)> = level
        .biome_at(host, pos)
        .and_then(|biome| level.biome_spawners(host, &biome))
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.category == "monster")
        .flat_map(|s| s.entries)
        .filter(|e| AMBUSHERS.contains(&e.entity.as_str()) && e.weight > 0)
        .map(|e| (e.entity, e.weight))
        .collect();
    let total: u32 = entries.iter().map(|(_, w)| w).sum();
    if total > 0 {
        let mut n = (util::random_float() * total as f32) as u32;
        for (entity, weight) in &entries {
            if n < *weight {
                return entity.clone();
            }
            n -= weight;
        }
    }
    let nether = level.dimension() == DimensionKey::NETHER;
    let fallback: &[&str] = if nether { &NETHER_DEFAULT } else { &DEFAULT };
    fallback[((util::random_float() * fallback.len() as f32) as usize).min(fallback.len() - 1)]
        .to_owned()
}

fn near_goblin_camp(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    if level.dimension() != DimensionKey::OVERWORLD {
        return false;
    }
    // Goblin camps are spaced 28 chunks apart, so a radius of 1 placement cell covers 400 blocks.
    let Some(found) = level.find_nearest_structure(host, GOBLIN_CAMP, StructureSearch::new(pos, 1))
    else {
        return false;
    };
    let dx = i64::from(found.position[0] - pos[0]);
    let dz = i64::from(found.position[2] - pos[2]);
    dx * dx + dz * dz <= i64::from(GOBLIN_RANGE) * i64::from(GOBLIN_RANGE)
}

fn find_spot(
    host: &dyn ServerHost,
    level: LevelRef,
    centre: [i32; 3],
    base_angle: f64,
) -> Option<[i32; 3]> {
    for attempt in 0..32 {
        let spread = if attempt < 16 {
            0.6
        } else {
            std::f64::consts::PI
        };
        let angle = base_angle + (f64::from(util::random_float()) * 2.0 - 1.0) * spread;
        let distance = SPAWN_MIN + f64::from(util::random_float()) * (SPAWN_MAX - SPAWN_MIN);
        let x = (f64::from(centre[0]) + 0.5 + angle.cos() * distance).floor() as i32;
        let z = (f64::from(centre[2]) + 0.5 + angle.sin() * distance).floor() as i32;
        if !level.is_loaded(host, [x, centre[1], z]) {
            continue;
        }
        for dy in (-8..=8).rev() {
            let pos = [x, centre[1] + dy, z];
            let floor = [x, pos[1] - 1, z];
            let head = [x, pos[1] + 1, z];
            let sturdy = level
                .block_face_sturdy(host, floor, BlockFace::Up, SupportType::Full)
                .unwrap_or(false);
            let dry = |p| level.fluid_state(host, p).is_none_or(|f| f.amount == 0);
            if !sturdy || !dry(pos) || !dry(head) {
                continue;
            }
            // A zombie-sized box (0.6 x 1.95).
            let (fx, fy, fz) = (f64::from(x) + 0.5, f64::from(pos[1]), f64::from(z) + 0.5);
            let aabb = [fx - 0.3, fy, fz - 0.3, fx + 0.3, fy + 1.95, fz + 0.3];
            if !level.has_collisions(host, aabb).unwrap_or(true) {
                return Some(pos);
            }
        }
    }
    None
}
