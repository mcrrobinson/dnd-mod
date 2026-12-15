//! The client half of the event music (Java `EventMusic.tick` / `getMusic`, `MusicStings.tick`):
//! [`tick`] runs once a client tick and works out what should play; the `music` hook ([`music`]) puts
//! it in place of vanilla's choice and ducks the volume under stings.
//!
//! TODO(horizon-api): the Java stops the playing track at an event change (`MusicTracker.stop`) and sets
//! the gap before the next song (a themed dungeon's loop starts within a second; 20 s of quiet after a
//! fight, 5 s after low health, 10 s after leaving a themed dungeon). The `music` hook can only choose the
//! track, so fight, low-health and theme tracks use `replace_current_music` to cut in, and the quiet gaps
//! are kept by choosing no music for that long.

use std::sync::Mutex;

use mod_api::{ClientHost, Holder, MobCategory, Music, MusicEvent};

use super::model::{self, Duck, Event, Facts, LowHealth, Travel};
use super::{MUSIC, MusicState};

#[derive(Default)]
struct Client {
    low_health: LowHealth,
    travel: Travel,
    duck: Duck,
    dimension: Option<String>,
    age: u64,
    duck_seq: Option<i32>,
    current: Option<Event>,
    wanted: Option<Music>,
    silence: i32,
    out: Option<Music>,
    volume: f32,
    active: bool,
}

static CLIENT: Mutex<Option<Client>> = Mutex::new(None);

fn music_eq(a: &Option<Music>, b: &Option<Music>) -> bool {
    a.as_ref().map(|m| &m.sound) == b.as_ref().map(|m| &m.sound)
}

fn monster_nearby(
    host: &dyn ClientHost,
    player: mod_api::EntityRef,
    level: mod_api::LevelRef,
) -> bool {
    let Some(pos) = player.position(host) else {
        return false;
    };
    let r = model::COMBAT_MONSTER_RANGE;
    let min = [pos[0] - r, pos[1] - r, pos[2] - r];
    let max = [pos[0] + r, pos[1] + r + 2.0, pos[2] + r];
    level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .any(|e| {
            // TODO(horizon-api): `classification` is documented server-side; unverified on a client's copy.
            e.classification(host) == Some(MobCategory::Monster)
                && host
                    .living(e)
                    .is_some_and(|l| l.alive(host).unwrap_or(false))
        })
}

/// Once a client tick (`client_tick_post`).
pub fn tick(host: &mut dyn ClientHost) {
    let mut guard = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(player) = host.local_player() else {
        // Logged out: forget everything, or the fight track keeps replacing the menu music.
        *guard = None;
        return;
    };
    let c = guard.get_or_insert_with(Client::default);
    let state: MusicState = MUSIC
        .get_existing(host, Holder::Player(player.uuid()))
        .ok()
        .flatten()
        .unwrap_or_default();
    let entity = player.entity();
    let Some(level) = entity.level(host) else {
        return;
    };
    let dimension = player.dimension(host).map(|d| d.to_string());
    if dimension != c.dimension {
        c.dimension = dimension.clone();
        c.travel.reset();
    }
    c.age += 1;
    if c.age.is_multiple_of(20)
        && let Some(pos) = entity.position(host)
    {
        c.travel.sample([pos[0], pos[2]]);
    }
    let (health, max_health, alive) = host
        .living(entity)
        .map(|l| {
            (
                l.health(host).unwrap_or(1.0),
                l.max_health(host).unwrap_or(1.0),
                l.alive(host).unwrap_or(true),
            )
        })
        .unwrap_or((1.0, 1.0, true));
    let exempt = !alive
        || matches!(
            player.game_mode(host),
            Some(mod_api::GameMode::Creative | mod_api::GameMode::Spectator)
        );
    let monster = c
        .age
        .is_multiple_of(10)
        .then(|| monster_nearby(host, entity, level));
    let was_low = c.low_health.active;
    let low = c.low_health.tick(health, max_health, monster, exempt);
    if low != was_low {
        crate::quest::util::log_info(
            "EventMusic",
            format!("low health {low} ({health}/{max_health})"),
        );
    }

    // Stings and Bard songs.
    if c.duck_seq.is_some_and(|s| s != state.duck_seq) {
        c.duck.duck(state.duck_ticks);
    }
    c.duck_seq = Some(state.duck_seq);
    c.volume = c.duck.tick();

    let dim = dimension.as_deref().unwrap_or("");
    let facts = Facts {
        boss_fight: state.bar_track().is_some(),
        low_health: low,
        in_dungeon: state.in_dungeon,
        near_fortress: state.near_fortress,
        underdark: dim == "dndclasses:underdark",
        overworld: dim == "minecraft:overworld",
        travelling: c.travel.travelling,
        night: level.day_time(host).is_some_and(model::is_night),
    };
    let current = model::pick(facts);
    let wanted = match current {
        Event::BossFight => state.bar_track().map(model::fight_track),
        Event::Dungeon => model::theme_track(state.theme).or_else(|| Event::Dungeon.music()),
        e => e.music(),
    };
    let previous = c.current.replace(current);
    if previous.is_some_and(|p| p != current) {
        crate::quest::util::log_info("EventMusic", format!("{previous:?} -> {current:?}"));
        c.silence = match previous {
            Some(Event::BossFight) => model::AFTER_FIGHT_SILENCE_TICKS,
            Some(Event::LowHealth) => model::AFTER_LOW_HEALTH_SILENCE_TICKS,
            _ => 0,
        };
    }
    // A theme loop doesn't belong outside its dungeon (or in another theme's).
    let left_theme = c
        .wanted
        .as_ref()
        .is_some_and(|m| m.sound.starts_with("dndclasses:music.dungeon_"))
        && !music_eq(&c.wanted, &wanted);
    if left_theme && current != Event::Dungeon {
        c.silence = c.silence.max(model::AFTER_DUNGEON_SILENCE_TICKS);
    }
    c.wanted = wanted.clone();
    // A fight or a mood plays straight over any quiet gap.
    if current == Event::BossFight {
        c.silence = 0;
    }
    if c.silence > 0 {
        c.silence -= 1;
        c.active = true;
        c.out = None;
    } else {
        c.active = current != Event::None;
        c.out = wanted;
    }
}

/// The `music` hook: replaces vanilla's choice while an event applies, keeping vanilla's underwater, menu,
/// credits and End music except during a fight; always applies the duck.
pub fn music(event: &mut MusicEvent<'_>) {
    let guard = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = guard.as_ref() else { return };
    event.volume *= c.volume;
    if !c.active {
        return;
    }
    let special = event
        .music
        .as_ref()
        .is_some_and(|m| model::is_vanilla_special(&m.sound));
    if special && c.current != Some(Event::BossFight) {
        return;
    }
    *event.music = c.out.clone();
}
