//! Event music (Java `Music/DungeonMusic`, `entity/boss/BossMusic`, `Client/Music/EventMusic`,
//! `Client/Music/MusicStings`).
//!
//! The server works out, every 40 ticks, whether each player is in a dungeon (and which theme) or near a
//! Nether Fortress, and keeps the fight tracks of the boss bars the player sees. All of it travels in the
//! synced player attachment [`MUSIC`] instead of the Java's packets; the client's `music` hook
//! ([`client::music`]) picks the event and the track, and ducks the music under stings.
//!
//! Contracts for other packages:
//! - bosses / raids / DM mood: [`set_bar_track`] (`BossMusic.send`), with [`MOOD_BAR`] for `/dm mood`;
//! - dungeons: [`dungeon_sting`] on room and dungeon clears;
//! - classes: [`special_fired`] when a class special fires;
//! - bard instruments: [`duck`] for everyone in earshot of a song.

pub mod client;
pub mod model;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, LevelRef, ServerHost,
    SoundSource, Tag,
};

use crate::core::nbt;
use crate::quest::host as qh;
use crate::quest::util::{self, PlayerId};

const CHECK_INTERVAL_TICKS: u64 = 40;
const SPAWNER_RANGE: i32 = 16;
const FORTRESS_MARGIN: i32 = 16;
// Fortresses sit buried in netherrack, so count the caves above and below them too.
const FORTRESS_VERTICAL_MARGIN: i32 = 32;
const FORTRESSES: &str = "#dndclasses:music_nether_fortresses";
const DUNGEONS: &str = "#dndclasses:music_dungeons";
const MOD_DUNGEONS: &str = "#dndclasses:dungeons";
/// The fake boss bar the DM's mood track is filed under (Java `BossMusic.MOOD_BAR`).
pub const MOOD_BAR: &str = "dndclasses:dm_mood";

pub const STING_ROOM_CLEARED: u8 = 0;
pub const STING_DUNGEON_CLEARED: u8 = 1;

/// What the client needs to pick its music.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicState {
    pub in_dungeon: bool,
    pub near_fortress: bool,
    pub theme: u8,
    /// Fight track of each boss bar the player sees, in the order they appeared (plus [`MOOD_BAR`]).
    pub bars: Vec<(String, String)>,
    /// Bumped on each duck request; the client ducks for `duck_ticks` when it changes.
    pub duck_seq: i32,
    pub duck_ticks: i32,
}

impl MusicState {
    /// Java `EventMusic.barTrack`: the first real fight's track, else the DM's mood.
    pub fn bar_track(&self) -> Option<&str> {
        self.bars
            .iter()
            .find(|(bar, _)| bar != MOOD_BAR)
            .or_else(|| self.bars.iter().find(|(bar, _)| bar == MOOD_BAR))
            .map(|(_, track)| track.as_str())
    }
}

fn encode(s: &MusicState) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    nbt::put_int(&mut c, "InDungeon", i32::from(s.in_dungeon));
    nbt::put_int(&mut c, "NearFortress", i32::from(s.near_fortress));
    nbt::put_int(&mut c, "Theme", i32::from(s.theme));
    nbt::put_int(&mut c, "DuckSeq", s.duck_seq);
    nbt::put_int(&mut c, "DuckTicks", s.duck_ticks);
    let bars = s
        .bars
        .iter()
        .map(|(bar, track)| {
            let mut b = Compound::new();
            nbt::put_string(&mut b, "Bar", bar);
            nbt::put_string(&mut b, "Track", track);
            Tag::Compound(b)
        })
        .collect();
    c.insert("Bars".into(), Tag::List(bars));
    Ok(c)
}

fn decode(c: &Compound) -> Result<MusicState, AttachmentError> {
    let bars = match c.get(&"Bars".into()) {
        Some(Tag::List(l)) => l
            .iter()
            .filter_map(|t| match t {
                Tag::Compound(b) => Some((nbt::string(b, "Bar")?, nbt::string(b, "Track")?)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Ok(MusicState {
        in_dungeon: nbt::int_or(c, "InDungeon", 0) != 0,
        near_fortress: nbt::int_or(c, "NearFortress", 0) != 0,
        theme: nbt::int_or(c, "Theme", 0).clamp(0, 255) as u8,
        bars,
        duck_seq: nbt::int_or(c, "DuckSeq", 0),
        duck_ticks: nbt::int_or(c, "DuckTicks", 0),
    })
}

/// Synced to the player's own client; not saved past a death (the checks fill it again).
pub static MUSIC: AttachmentType<MusicState> = AttachmentType {
    namespace: "dndclasses",
    name: "music",
    default: MusicState::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: true,
};

fn state(host: &mut dyn ServerHost, player: PlayerId) -> MusicState {
    MUSIC.get(host, Holder::Player(player)).unwrap_or_default()
}

fn update(host: &mut dyn ServerHost, player: PlayerId, f: impl FnOnce(&mut MusicState)) {
    let before = state(host, player);
    let mut after = before.clone();
    f(&mut after);
    if after != before {
        let _ = MUSIC.set(host, Holder::Player(player), after);
    }
}

// ------------------------------------------------------------------ contracts

/// Java `BossMusic.send`: the fight track a boss bar the player sees wants, or None when it's gone.
pub fn set_bar_track(host: &mut dyn ServerHost, player: PlayerId, bar: &str, track: Option<&str>) {
    util::log_info(
        "BossMusic",
        format!("bar {bar} track {}", track.unwrap_or("off")),
    );
    update(host, player, |s| match track {
        Some(t) => {
            if let Some(entry) = s.bars.iter_mut().find(|(b, _)| b == bar) {
                entry.1 = t.to_owned();
            } else {
                s.bars.push((bar.to_owned(), t.to_owned()));
            }
        }
        None => s.bars.retain(|(b, _)| b != bar),
    });
}

/// Turns the player's background music down for `ticks` ticks (a Bard song in earshot, a sting).
pub fn duck(host: &mut dyn ServerHost, player: PlayerId, ticks: i32) {
    update(host, player, |s| {
        s.duck_seq = s.duck_seq.wrapping_add(1);
        s.duck_ticks = ticks;
    });
}

fn play_sting(host: &mut dyn ServerHost, player: PlayerId, sound: &str, ticks: i32) {
    if let Some(p) = host.player(player) {
        // TODO(horizon-api): the Java plays a non-positional client sound instance it can stop (the dungeon
        // fanfare cuts off a ringing room sting); here the server plays it at the player.
        p.play_sound(host, sound, SoundSource::Music, 1.0, 1.0);
    }
    duck(host, player, ticks);
}

/// Java `DungeonMusic.sting`: a room's fight is over, or the whole dungeon is cleared.
pub fn dungeon_sting(host: &mut dyn ServerHost, players: &[PlayerId], sting: u8) {
    let dungeon = sting == STING_DUNGEON_CLEARED;
    let (sound, ticks) = if dungeon {
        (
            "dndclasses:sting.dungeon_cleared",
            model::DUNGEON_CLEARED_TICKS,
        )
    } else {
        ("dndclasses:sting.room_cleared", model::ROOM_CLEARED_TICKS)
    };
    for p in players {
        util::log_info(
            "DungeonMusic",
            format!(
                "sting {} to {}",
                if dungeon {
                    "dungeon_cleared"
                } else {
                    "room_cleared"
                },
                qh::name(host, *p)
            ),
        );
        play_sting(host, *p, sound, ticks);
    }
}

/// Java `MusicStings.onSpecialFired`: the class special fired; `class` is the class id (`barbarian`).
pub fn special_fired(host: &mut dyn ServerHost, player: PlayerId, class: &str) {
    if let Some(sound) = model::class_sting(class) {
        util::log_info("EventMusic", format!("sting {sound} for {class}"));
        play_sting(host, player, sound, model::STING_TICKS);
    }
}

// ------------------------------------------------------------------ server checks

fn structure_matches(host: &dyn ServerHost, structure: &str, tag: &str) -> bool {
    qh::in_tag(
        host,
        "minecraft:worldgen/structure",
        structure,
        tag.trim_start_matches('#'),
    )
}

/// Inside a fortress's overall bounds, or within the margins of them. `structures_at` only answers for one
/// position, so the margins are sampled at their corners and edges.
fn near_fortress(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    for dx in [-FORTRESS_MARGIN, 0, FORTRESS_MARGIN] {
        for dz in [-FORTRESS_MARGIN, 0, FORTRESS_MARGIN] {
            for dy in [-FORTRESS_VERTICAL_MARGIN, 0, FORTRESS_VERTICAL_MARGIN] {
                let at = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                if !level.is_loaded(host, at) {
                    continue;
                }
                let hit = level
                    .structures_at(host, at)
                    .unwrap_or_default()
                    .iter()
                    .any(|s| s.in_box && structure_matches(host, &s.structure, FORTRESSES));
                if hit {
                    return true;
                }
            }
        }
    }
    false
}

/// The theme of the mod dungeon whose pieces hold `pos`, or [`model::GENERIC`]. `/place`d dungeons with no
/// structure start are found through the dungeon registry's bounds (Java `DungeonRegistry.containing`).
fn theme_at(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> u8 {
    level
        .structures_at(host, pos)
        .unwrap_or_default()
        .iter()
        .filter(|s| s.in_piece && structure_matches(host, &s.structure, MOD_DUNGEONS))
        .map(|s| model::theme_of_structure(&s.structure))
        .find(|t| *t != model::GENERIC)
        .or_else(|| {
            let dim = crate::dungeon::dim_of(host, level);
            crate::dungeon::containing(&dim, pos).map(|d| model::theme_of_structure(&format!("dndclasses:{}", d.theme.id())))
        })
        .unwrap_or(model::GENERIC)
}

fn near_spawner(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    let r = SPAWNER_RANGE;
    let min = [pos[0] - r, pos[1] - r, pos[2] - r];
    let max = [pos[0] + r, pos[1] + r, pos[2] + r];
    level
        .block_entities(host, min, max)
        .unwrap_or_default()
        .iter()
        .any(|b| {
            b.id == "minecraft:mob_spawner" && {
                let d = (0..3)
                    .map(|i| f64::from(b.pos[i] - pos[i]).powi(2))
                    .sum::<f64>();
                d < f64::from(r * r)
            }
        })
}

fn in_dungeon(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    near_spawner(host, level, pos)
        || level
            .structures_at(host, pos)
            .unwrap_or_default()
            .iter()
            .any(|s| s.in_piece && structure_matches(host, &s.structure, DUNGEONS))
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    if !tick.is_multiple_of(CHECK_INTERVAL_TICKS) {
        return;
    }
    for p in host.players().server_players() {
        let (Some(level), Some(pos)) = (p.level(host), p.entity().block_position(host)) else {
            continue;
        };
        let fortress = near_fortress(host, level, pos);
        let theme = if fortress {
            model::GENERIC
        } else {
            theme_at(host, level, pos)
        };
        let dungeon = !fortress && (theme != model::GENERIC || in_dungeon(host, level, pos));
        update(host, p.uuid(), |s| {
            s.theme = if dungeon { theme } else { model::GENERIC };
            s.in_dungeon = dungeon;
            s.near_fortress = fortress;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_fights_win_over_the_mood() {
        let mut s = MusicState::default();
        assert_eq!(s.bar_track(), None);
        s.bars
            .push((MOOD_BAR.into(), "dndclasses:music.night".into()));
        assert_eq!(s.bar_track(), Some("dndclasses:music.night"));
        s.bars
            .push(("boss".into(), "dndclasses:music.lich_fight".into()));
        s.bars
            .push(("raid".into(), "dndclasses:music.goblin_raid".into()));
        assert_eq!(s.bar_track(), Some("dndclasses:music.lich_fight"));
        let back = decode(&encode(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }
}
