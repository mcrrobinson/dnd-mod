//! Bard instruments (Java `Items/InstrumentItem`, docs/items/bard-instruments.md): the lute, war
//! drum and flute. Anyone can play one; a Bard's song gives every player within 16 blocks 30 s of
//! the instrument's buff (lute Regeneration, drum Strength, flute Speed), then a 10 s cooldown
//! shared by every instrument. Anyone else just plays the tune and waits out the 4 s song.
//!
//! The buff is a plain status effect from the Bard, not a potion: whoever owns potion immunity
//! must not treat it as one.

use std::sync::OnceLock;

use mod_api::{
    ActiveEffect, HostSide, InteractionResult, ItemPart, ParticleKey, ParticleOptions, PlayerRef,
    ServerHost, SoundSource, Text, TooltipEvent, UseItemEvent,
};

use crate::core::DndClass;

pub const LUTE: &str = "dndclasses:lute";
pub const DRUM: &str = "dndclasses:drum";
pub const FLUTE: &str = "dndclasses:flute";
/// The Doss Lute (magic items) shares the cooldown and plays through [`play_as_bard`].
pub const DOSS_LUTE: &str = "dndclasses:doss_lute";

/// Every instrument whose cooldown a song starts (Java `InstrumentItem.setCooldown`).
pub const SHARED_COOLDOWN: [&str; 4] = [LUTE, DRUM, FLUTE, DOSS_LUTE];

pub const BUFF_RADIUS: f64 = 16.0;
pub const BUFF_TICKS: i32 = 30 * 20;
pub const BARD_COOLDOWN_TICKS: i32 = 10 * 20;
/// Java `InstrumentSongs.SONG_TICKS`: anyone else can play again once the song has finished.
pub const OTHER_COOLDOWN_TICKS: i32 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instrument {
    pub item: &'static str,
    /// `dndclasses:instrument.lute`
    pub song: &'static str,
    /// `minecraft:regeneration`
    pub buff: &'static str,
}

impl Instrument {
    /// The lute (and the Doss Lute), whose song is also the Bard's Countercharm.
    pub fn is_lute(&self) -> bool {
        self.song == "dndclasses:instrument.lute"
    }

    /// The buff's name key, `effect.minecraft.regeneration` (Java `StatusEffect.getTranslationKey`).
    pub fn buff_key(&self) -> String {
        effect_translation_key(self.buff)
    }
}

pub const INSTRUMENTS: [Instrument; 3] = [
    Instrument {
        item: LUTE,
        song: "dndclasses:instrument.lute",
        buff: "minecraft:regeneration",
    },
    Instrument {
        item: DRUM,
        song: "dndclasses:instrument.drum",
        buff: "minecraft:strength",
    },
    Instrument {
        item: FLUTE,
        song: "dndclasses:instrument.flute",
        buff: "minecraft:speed",
    },
];

/// The instrument registered as `item`.
pub fn instrument(item: &str) -> Option<&'static Instrument> {
    INSTRUMENTS.iter().find(|i| i.item == item)
}

/// `minecraft:speed` -> `effect.minecraft.speed`.
pub fn effect_translation_key(effect: &str) -> String {
    let (ns, path) = effect.split_once(':').unwrap_or(("minecraft", effect));
    format!("effect.{ns}.{path}")
}

/// Whether a listener at squared distance `dist_sq` hears the song (Java: alive, not a spectator,
/// within the sphere).
pub fn hears(dist_sq: f64, radius: f64, alive: bool, spectator: bool) -> bool {
    alive && !spectator && dist_sq <= radius * radius
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

struct Particles {
    note: ParticleKey,
    happy: ParticleKey,
}

static PARTICLES: OnceLock<Particles> = OnceLock::new();

/// Java `InstrumentSongs.HEARING_RANGE` and `SONG_TICKS`: who hears a song duck their music, and for how long.
pub const SONG_HEARING_RANGE: f64 = 32.0;
pub const SONG_DUCK_TICKS: i32 = 80;

pub fn is_bard(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::systems::lifecycle::class_of(host, player.uuid()) == DndClass::Bard
}

/// Starts `ticks` of cooldown on every instrument.
pub fn set_cooldown(host: &mut dyn ServerHost, player: PlayerRef, ticks: i32) {
    for id in SHARED_COOLDOWN {
        // An item's default cooldown group is its id. TODO(assets): a shared `use_cooldown` group
        // on the four declarations would make this one call.
        player.set_item_cooldown(host, id, ticks);
    }
}

/// The song itself: the sound, music ducking and note particles (Java `playSong`).
pub fn play_song(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    instrument: &Instrument,
    bard: bool,
) {
    let entity = player.entity();
    let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) else {
        return;
    };
    level.play_sound(host, instrument.song, pos, SoundSource::Records, 2.0, 1.0);
    // Java `InstrumentSongs.sendDuck`: campaign music ducks for everyone within earshot.
    for listener in level.online_players(host).unwrap_or_default() {
        if listener
            .entity()
            .position(host)
            .is_some_and(|at| dist_sq(at, pos) <= SONG_HEARING_RANGE * SONG_HEARING_RANGE)
        {
            crate::music::duck(host, listener.uuid(), SONG_DUCK_TICKS);
        }
    }
    if let Some(p) = PARTICLES.get() {
        let count = if bard { 8 } else { 3 };
        level.send_particles(
            host,
            &ParticleOptions::simple(p.note),
            None,
            [pos[0], pos[1] + 2.2, pos[2]],
            [0.6, 0.3, 0.6],
            1.0,
            count,
        );
    }
}

/// A Bard plays `instrument`: the song, `amplifier` of the buff for every player within
/// `radius`, the Bard's song features and the shared Bard cooldown (Java `playAsBard`; the Doss
/// Lute passes amplifier 1 or a wider radius). Server side; the caller checks the class.
pub fn play_as_bard(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    instrument: &Instrument,
    amplifier: i32,
    radius: f64,
) {
    play_song(host, player, instrument, true);
    let entity = player.entity();
    let (Some(level), Some(centre)) = (entity.level(host), entity.position(host)) else {
        return;
    };
    let listeners: Vec<PlayerRef> = host
        .players()
        .server_players()
        .into_iter()
        .filter(|p| {
            let e = p.entity();
            if e.level(host) != Some(level) {
                return false;
            }
            let Some(at) = e.position(host) else {
                return false;
            };
            let alive = host.living(e).and_then(|l| l.alive(host)).unwrap_or(false);
            hears(
                dist_sq(at, centre),
                radius,
                alive,
                e.spectator(host) == Some(true),
            )
        })
        .collect();
    let key = host.effect_key(instrument.buff);
    for listener in &listeners {
        let e = listener.entity();
        if let (Some(living), Some(key)) = (host.living(e), key) {
            // TODO(horizon-api): Java passes the Bard as the effect's source entity.
            living.add_effect(
                host,
                &ActiveEffect::new(key, BUFF_TICKS, amplifier, false, true, true),
            );
        }
        if let (Some(at), Some(p)) = (e.position(host), PARTICLES.get()) {
            level.send_particles(
                host,
                &ParticleOptions::simple(p.happy),
                None,
                [at[0], at[1] + 1.0, at[2]],
                [0.4, 0.5, 0.4],
                0.0,
                6,
            );
        }
    }
    let line = Text::translate(
        "message.dndclasses.instrument.bard",
        vec![
            Text::translate(instrument.buff_key(), vec![]),
            Text::literal(listeners.len().to_string()),
        ],
    );
    let _ = player.action_bar(host, line);
    set_cooldown(host, player, BARD_COOLDOWN_TICKS);
    let heard: Vec<u128> = listeners.iter().map(|l| l.uuid()).collect();
    crate::classes::skills::bard::combat_inspiration(host, player.uuid(), &heard, BUFF_TICKS);
    crate::classes::bard::charm_animals(host, player.uuid());
    if instrument.is_lute() {
        crate::d20::conditions::class_features::countercharm(host, player);
    }
}

/// Right click with an instrument (Java `InstrumentItem.use`).
pub fn play(host: &mut dyn ServerHost, player: PlayerRef, instrument: &Instrument) {
    if is_bard(host, player) {
        play_as_bard(host, player, instrument, 0, BUFF_RADIUS);
    } else {
        play_song(host, player, instrument, false);
        let _ = player.action_bar(
            host,
            Text::translate("message.dndclasses.instrument.not_bard", vec![]),
        );
        set_cooldown(host, player, OTHER_COOLDOWN_TICKS);
    }
    // TODO(horizon-api): Java `incrementStat(Stats.USED)`; no stat write.
}

/// The tooltip line: "Bard song: Speed (30s) for players within 16 blocks".
pub fn tooltip_line(instrument: &Instrument) -> Text {
    crate::items::colored(
        Text::translate(
            "item.dndclasses.instrument.tooltip",
            vec![
                Text::translate(instrument.buff_key(), vec![]),
                Text::literal((BUFF_TICKS / 20).to_string()),
                Text::literal((BUFF_RADIUS as i32).to_string()),
            ],
        ),
        "gray",
    )
}

struct InstrumentPart(&'static Instrument);

#[mod_api::horizon_part]
impl ItemPart for InstrumentPart {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        play(host, player, self.0);
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        event.lines.push((tooltip_line(self.0), u32::MAX));
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLES.set(Particles {
        note: r.particle_key("minecraft:note"),
        happy: r.particle_key("minecraft:happy_villager"),
    });
    for instrument in &INSTRUMENTS {
        let key = r.item_key(instrument.item);
        r.item_part(key, InstrumentPart(instrument));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffs_match_java() {
        assert_eq!(instrument(LUTE).unwrap().buff, "minecraft:regeneration");
        assert_eq!(instrument(DRUM).unwrap().buff, "minecraft:strength");
        assert_eq!(instrument(FLUTE).unwrap().buff, "minecraft:speed");
        assert!(instrument(LUTE).unwrap().is_lute());
        assert!(!instrument(DRUM).unwrap().is_lute());
        assert!(instrument("minecraft:stick").is_none());
    }

    #[test]
    fn effect_keys() {
        assert_eq!(
            effect_translation_key("minecraft:speed"),
            "effect.minecraft.speed"
        );
        assert_eq!(
            effect_translation_key("dndclasses:freeze"),
            "effect.dndclasses.freeze"
        );
    }

    #[test]
    fn listeners_in_sphere() {
        assert!(hears(256.0, BUFF_RADIUS, true, false));
        assert!(!hears(256.1, BUFF_RADIUS, true, false));
        assert!(!hears(1.0, BUFF_RADIUS, false, false));
        assert!(!hears(1.0, BUFF_RADIUS, true, true));
    }

    #[test]
    fn timings() {
        assert_eq!(BUFF_TICKS, 600);
        assert_eq!(BARD_COOLDOWN_TICKS, 200);
        assert_eq!(OTHER_COOLDOWN_TICKS, 80);
    }
}
