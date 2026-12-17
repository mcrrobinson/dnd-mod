//! The mid-boss room's champion (Java `DungeonChampion`): an ordinary mob from the theme's pool made
//! tougher, with its own boss bar. The Warren's Grimclaw starts chained and breaks free a moment later or
//! once hurt.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use mod_api::{
    BossBarColor, BossBarOverlay, BossBarRef, EntityRef, LevelRef, ServerHost, SoundSource, Text,
};

use super::access;
use super::encounters::{self, Champion, MAX_PARTY};
use crate::quest::util;

pub const TAG: &str = "dndclasses.dungeon_champion";
/// The dungeon's boss (and its phylactery): its true death clears the dungeon.
pub const BOSS_TAG: &str = "dndclasses.dungeon_boss";
pub const HEALTH_SOLO: f64 = 3.0;
pub const HEALTH_PER_EXTRA_PLAYER: f64 = 0.3;
pub const DAMAGE_BONUS: f64 = 0.25;
pub const KNOCKBACK_RESISTANCE: f64 = 0.3;
pub const BAR_RANGE: f64 = 32.0;
pub const CHAIN_TICKS: i64 = 60;
pub const CHAINED_TAG: &str = "dndclasses.dungeon_champion_chained";
/// Tag for the Ruin's Mimic Matriarch, hiding among the gallery's chests (`tick_matriarch`).
pub const MATRIARCH_TAG: &str = "dndclasses.dungeon_champion_matriarch";
/// A player this close to the sleeping Matriarch wakes it.
pub const MATRIARCH_WAKE_RANGE: f64 = 2.5;
/// Mimics of the Matriarch's room this close to it wake with it.
const MATRIARCH_KIN_RANGE: f64 = 24.0;
/// The Ossuary Cube splits once, at this share of its health, shedding `SPLIT_COUNT` plain cubes
/// (`SPLIT_COUNT_SOLO` for a party of one).
pub const SPLIT_AT: f32 = 0.5;
pub const SPLIT_COUNT: usize = 2;
pub const SPLIT_COUNT_SOLO: usize = 1;
const SPLIT_TAG: &str = "dndclasses.dungeon_champion_split";
// The champion's attribute modifier ids.
const HEALTH_ID: &str = "dndclasses:champion_health";
const DAMAGE_ID: &str = "dndclasses:champion_damage";
const KNOCKBACK_ID: &str = "dndclasses:champion_knockback";

#[derive(Default)]
struct Live {
    chained_until: HashMap<u32, i64>,
    bars: HashMap<u32, BossBarRef>,
}

static LIVE: LazyLock<Mutex<Live>> = LazyLock::new(|| Mutex::new(Live::default()));

fn live<R>(f: impl FnOnce(&mut Live) -> R) -> R {
    f(&mut LIVE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// x3 max health solo, +0.3 per extra player (x5.1 for 8).
pub fn health_mult(party_size: usize) -> f64 {
    HEALTH_SOLO + HEALTH_PER_EXTRA_PLAYER * (party_size.clamp(1, MAX_PARTY) as f64 - 1.0)
}

/// Makes `mob` the room's champion: health for the party, +25% damage, knockback resistance, its name, and
/// the Grimclaw's chains.
pub fn make(
    host: &mut dyn ServerHost,
    level: LevelRef,
    mob: EntityRef,
    champion: &Champion,
    party_size: usize,
) {
    let Some(living) = host.living(mob) else {
        return;
    };
    if champion.base_health > 0.0 {
        living.set_attribute_base(host, "minecraft:max_health", champion.base_health);
    }
    encounters::add_modifier(
        host,
        mob,
        "minecraft:max_health",
        HEALTH_ID,
        health_mult(party_size) - 1.0,
    );
    encounters::add_modifier(
        host,
        mob,
        "minecraft:attack_damage",
        DAMAGE_ID,
        DAMAGE_BONUS,
    );
    add_flat(
        host,
        mob,
        "minecraft:knockback_resistance",
        KNOCKBACK_ID,
        KNOCKBACK_RESISTANCE,
    );
    if let Some(max) = living.max_health(host) {
        living.set_health(host, max);
    }
    let _ = mob.set_custom_name(host, Some(util::tr(champion.name_key.clone(), vec![])));
    mob.set_custom_name_visible(host, false);
    mob.add_tag(host, TAG);
    if mob.kind(host).map(|k| k.id(host)).as_deref() == Some("dndclasses:owlbear") {
        mob.add_tag(host, crate::entities::beasts::owlbear::FURY_TAG);
    }
    if champion.chained {
        if let Some(m) = host.mob(mob) {
            m.set_no_ai(host, true);
        }
        mob.add_tag(host, CHAINED_TAG);
        let until = level.game_time(host).unwrap_or(0) + CHAIN_TICKS;
        live(|l| l.chained_until.insert(mob.id(), until));
        if let Some(p) = mob.position(host) {
            access::sound(
                host,
                level,
                p,
                "minecraft:block.chain.place",
                SoundSource::Hostile,
                2.0,
                0.6,
            );
        }
    }
    // The Ossuary Cube starts with a few things already inside it, which it drops when it dies.
    let cube = mob.kind(host).map(|k| k.id(host)).as_deref()
        == Some(crate::entities::beasts::gelatinous_cube::ID);
    if let (true, Some(table), Some(at)) =
        (cube, champion.absorbed_loot.as_deref(), mob.position(host))
        && champion.absorbed_stacks > 0
    {
        let stacks = level
            .roll_loot(host, table, at, None, None)
            .ok()
            .flatten()
            .unwrap_or_default();
        for stack in stacks.into_iter().take(champion.absorbed_stacks as usize) {
            let _ = crate::entities::beasts::gelatinous_cube::absorb(host, mob, stack);
        }
    }
}

fn add_flat(host: &mut dyn ServerHost, mob: EntityRef, attribute: &str, id: &str, amount: f64) {
    let (Some(living), Ok(id)) = (host.living(mob), mod_api::Identifier::parse(id)) else {
        return;
    };
    if living
        .attribute_modifiers(host, attribute)
        .is_some_and(|m| m.iter().any(|m| m.id == id))
    {
        return;
    }
    let modifier =
        mod_api::AttributeModifier::new(id, amount, mod_api::AttributeOperation::AddValue);
    living.add_attribute_modifier(
        host,
        attribute,
        modifier,
        mod_api::ModifierLifetime::Permanent,
    );
}

pub fn is_champion(host: &dyn ServerHost, entity: EntityRef) -> bool {
    access::has_tag(host, entity, TAG)
}

/// A chained champion breaks free once `CHAIN_TICKS` have passed or it's hurt.
fn tick_chained(host: &mut dyn ServerHost, level: LevelRef, champion: EntityRef) {
    if !access::has_tag(host, champion, CHAINED_TAG) {
        return;
    }
    let Some(living) = host.living(champion) else {
        return;
    };
    let now = level.game_time(host).unwrap_or(0);
    let until = live(|l| l.chained_until.get(&champion.id()).copied()).unwrap_or(0);
    let hurt = living.health(host).unwrap_or(0.0) < living.max_health(host).unwrap_or(0.0);
    let at = champion.position(host).unwrap_or_default();
    if !hurt && now < until {
        if util::random_int(3) == 0 {
            access::sound(
                host,
                level,
                at,
                "minecraft:block.chain.step",
                SoundSource::Hostile,
                1.5,
                0.5,
            );
        }
        return;
    }
    live(|l| l.chained_until.remove(&champion.id()));
    champion.remove_tag(host, CHAINED_TAG);
    if let Some(m) = host.mob(champion) {
        m.set_no_ai(host, false);
    }
    access::sound(
        host,
        level,
        at,
        "minecraft:block.chain.break",
        SoundSource::Hostile,
        2.0,
        0.6,
    );
    access::sound(
        host,
        level,
        at,
        "minecraft:entity.polar_bear.warning",
        SoundSource::Hostile,
        2.5,
        0.5,
    );
    access::particles(
        host,
        level,
        "minecraft:crit",
        [at[0], at[1] + 1.0, at[2]],
        [0.8, 0.6, 0.8],
        0.2,
        30,
    );
    if mob_kind(host, champion) == "dndclasses:owlbear" {
        let _ = crate::entities::geo::sync::trigger(host, champion, "roar");
    }
    if let (Some(p), Some(m)) = (
        closest_player(host, level, at, BAR_RANGE),
        host.mob(champion),
    ) && let Some(target) = host.living(p.entity())
    {
        m.set_target(host, Some(target));
    }
    log::info!(
        "[Dungeon] champion {} broke its chains ({})",
        mob_kind(host, champion),
        if hurt { "hurt" } else { "time" }
    );
}

/// The closest survival or adventure player within `range` of `at` (Java `getClosestPlayer` with
/// `EXCEPT_CREATIVE_OR_SPECTATOR`).
fn closest_player(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [f64; 3],
    range: f64,
) -> Option<mod_api::PlayerRef> {
    let mut best: Option<(f64, mod_api::PlayerRef)> = None;
    for p in level.online_players(host).unwrap_or_default() {
        if !access::counts(host, p) {
            continue;
        }
        let Some(pos) = p.entity().position(host) else {
            continue;
        };
        let d = (pos[0] - at[0]).powi(2) + (pos[1] - at[1]).powi(2) + (pos[2] - at[2]).powi(2);
        if d <= range * range && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, p));
        }
    }
    best.map(|(_, p)| p)
}

/// The Mimic Matriarch (Java `DungeonChampion.tickMatriarch`): while it sleeps (a chest among chests) it
/// wakes when a player comes within `MATRIARCH_WAKE_RANGE` blocks, or when nothing else of its room is still
/// fighting (only sleeping mimics are left). Once it's awake it wakes every mimic of its room. True while
/// it's still asleep (its bar stays hidden).
fn tick_matriarch(host: &mut dyn ServerHost, level: LevelRef, champion: EntityRef) -> bool {
    use crate::entities::beasts::mimic;
    let is_mimic = mob_kind(host, champion) == mimic::ID;
    if !is_mimic || !access::has_tag(host, champion, MATRIARCH_TAG) {
        return false;
    }
    let room = champion.tags(host).and_then(|tags| {
        tags.into_iter()
            .rev()
            .find(|t| t.starts_with(encounters::ROOM_TAG_PREFIX))
    });
    let mut room_mobs = Vec::new();
    if let (Some(room), Some(bb)) = (room.as_deref(), champion.bounding_box(host)) {
        let r = MATRIARCH_KIN_RANGE;
        let min = [bb[0][0] - r, bb[0][1] - r, bb[0][2] - r];
        let max = [bb[1][0] + r, bb[1][1] + r, bb[1][2] + r];
        for e in level.entities_in(host, min, max).unwrap_or_default() {
            if e != champion
                && host.mob(e).is_some()
                && host.living(e).and_then(|l| l.alive(host)).unwrap_or(false)
                && access::has_tag(host, e, room)
            {
                room_mobs.push(e);
            }
        }
    }
    let at = champion.position(host).unwrap_or_default();
    if mimic::hidden(champion.id()) {
        let close = closest_player(host, level, at, MATRIARCH_WAKE_RANGE);
        let alone = room_mobs
            .iter()
            .all(|&e| mob_kind(host, e) == mimic::ID && mimic::hidden(e.id()));
        if close.is_none() && !alone {
            return true;
        }
        let target = close.or_else(|| closest_player(host, level, at, BAR_RANGE));
        mimic::rouse(host, champion, target.map(|p| p.entity()));
        log::info!(
            "[Dungeon] the Mimic Matriarch woke ({})",
            if close.is_some() {
                "a player came close"
            } else {
                "its room was otherwise clear"
            }
        );
    }
    let target = host
        .mob(champion)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    let mut woken = 0;
    for e in room_mobs {
        if mob_kind(host, e) == mimic::ID && mimic::hidden(e.id()) {
            mimic::rouse(host, e, target);
            woken += 1;
        }
    }
    if woken > 0 {
        access::sound(
            host,
            level,
            at,
            "minecraft:block.chest.open",
            SoundSource::Hostile,
            2.0,
            0.5,
        );
        log::info!("[Dungeon] the Mimic Matriarch woke {woken} mimic(s)");
    }
    false
}

fn mob_kind(host: &dyn ServerHost, e: EntityRef) -> String {
    e.kind(host).map(|k| k.id(host)).unwrap_or_default()
}

/// The ward's check on its champion: the chains, the Matriarch's sleep, then the boss bar for players
/// within 32 blocks.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef, champion: EntityRef) {
    tick_chained(host, level, champion);
    if tick_matriarch(host, level, champion) {
        // Still pretending to be a chest: no bar to give it away.
        if let Some(bar) = live(|l| l.bars.get(&champion.id()).copied()) {
            for p in bar.players(host).unwrap_or_default() {
                bar.remove_player(host, p);
            }
        }
        return;
    }
    let Some(living) = host.living(champion) else {
        return;
    };
    let bar = match live(|l| l.bars.get(&champion.id()).copied()) {
        Some(bar) => bar,
        None => {
            let id = format!("dndclasses:champion/e{}", champion.id());
            let name = champion
                .name(host)
                .map(Text::literal)
                .unwrap_or_else(util::empty);
            let Some(bar) = host
                .boss_bar(&id)
                .or_else(|| host.create_boss_bar(&id, name).ok().flatten())
            else {
                return;
            };
            bar.set_color(host, BossBarColor::White);
            bar.set_overlay(host, BossBarOverlay::Notched10);
            bar.set_max(host, 1000);
            live(|l| l.bars.insert(champion.id(), bar));
            bar
        }
    };
    let health = living.health(host).unwrap_or(0.0);
    let max = living.max_health(host).unwrap_or(1.0).max(1.0);
    bar.set_value(host, ((health / max).clamp(0.0, 1.0) * 1000.0) as i32);
    let at = champion.position(host).unwrap_or_default();
    let viewers = bar.players(host).unwrap_or_default();
    for p in level.online_players(host).unwrap_or_default() {
        let near = !p.is_spectator(host).unwrap_or(false)
            && p.entity().position(host).is_some_and(|q| {
                (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2)
                    <= BAR_RANGE * BAR_RANGE
            });
        let shown = viewers.contains(&p);
        if near && !shown {
            bar.add_player(host, p);
        } else if !near && shown {
            bar.remove_player(host, p);
        }
    }
}

/// How many plain cubes the Ossuary Cube sheds: two more 4-threat cubes on top of the champion swamp a
/// lone player.
pub fn split_count(party_size: usize) -> usize {
    if party_size <= 1 {
        SPLIT_COUNT_SOLO
    } else {
        SPLIT_COUNT
    }
}

/// The Ossuary Cube's split (Java `DungeonChampion.splitIfHurt`): the first time a Gelatinous Cube champion
/// is at or below `SPLIT_AT` of its health, `split_count` ordinary cubes (no champion buffs, no absorbed
/// loot) burst out of it, tagged with `tags` so the room follows them. Returns the new cubes.
pub fn split_if_hurt(
    host: &mut dyn ServerHost,
    level: LevelRef,
    champion: EntityRef,
    tags: &[String],
    party_size: usize,
) -> Vec<EntityRef> {
    let kind = mob_kind(host, champion);
    if kind != crate::entities::beasts::gelatinous_cube::ID
        || access::has_tag(host, champion, SPLIT_TAG)
    {
        return Vec::new();
    }
    let Some(living) = host.living(champion) else {
        return Vec::new();
    };
    let health = living.health(host).unwrap_or(0.0);
    let max = living.max_health(host).unwrap_or(0.0);
    if !living.alive(host).unwrap_or(false) || health > max * SPLIT_AT {
        return Vec::new();
    }
    champion.add_tag(host, SPLIT_TAG);
    let Some(at) = champion.position(host) else {
        return Vec::new();
    };
    let block = [
        at[0].floor() as i32,
        at[1].floor() as i32,
        at[2].floor() as i32,
    ];
    let spawn = crate::dm::encounter::Spawn {
        entity: kind.clone(),
        min: 1,
        max: 1,
        chance: 1.0,
        nbt: mod_api::Compound::new(),
        initialize: true,
        tags: Vec::new(),
    };
    let spawned: Vec<EntityRef> = (0..split_count(party_size))
        .filter_map(|_| encounters::spawn_one(host, level, &spawn, block, tags))
        .collect();
    access::sound(
        host,
        level,
        at,
        "minecraft:entity.slime.squish",
        SoundSource::Hostile,
        2.0,
        0.5,
    );
    let body = champion
        .bounding_box(host)
        .map_or(at[1], |b| (b[0][1] + b[1][1]) * 0.5);
    access::particles(
        host,
        level,
        "minecraft:item_slime",
        [at[0], body, at[2]],
        [0.8, 0.6, 0.8],
        0.1,
        40,
    );
    log::info!(
        "[Dungeon] champion {kind} split at {health}/{max} health into {} cube(s)",
        spawned.len()
    );
    spawned
}

/// The champion is gone: its bar goes too.
pub fn remove_bar(entity: u32) {
    live(|l| {
        l.chained_until.remove(&entity);
        if let Some(bar) = l.bars.remove(&entity) {
            PENDING_REMOVAL
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(bar);
        }
    });
}

static PENDING_REMOVAL: Mutex<Vec<BossBarRef>> = Mutex::new(Vec::new());

/// Removes the bars of champions that died or were discarded since the last tick, and of champions no
/// longer alive.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    if tick.is_multiple_of(20) {
        let gone: Vec<u32> = live(|l| l.bars.keys().copied().collect::<Vec<u32>>())
            .into_iter()
            .filter(|id| {
                host.entity(*id)
                    .is_none_or(|e| !host.living(e).and_then(|l| l.alive(host)).unwrap_or(false))
            })
            .collect();
        for id in gone {
            remove_bar(id);
        }
    }
    let bars: Vec<BossBarRef> =
        std::mem::take(&mut *PENDING_REMOVAL.lock().unwrap_or_else(|e| e.into_inner()));
    for bar in bars {
        bar.remove(host);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn split_count_is_one_for_a_lone_player() {
        assert_eq!(super::split_count(1), 1);
        assert_eq!(super::split_count(2), 2);
        assert_eq!(super::split_count(6), 2);
    }

    #[test]
    fn health_scales_with_the_party() {
        assert!((super::health_mult(1) - 3.0).abs() < 1e-9);
        assert!((super::health_mult(8) - 5.1).abs() < 1e-9);
        assert!((super::health_mult(20) - 5.1).abs() < 1e-9);
    }
}
