//! The pure half of the event music (Java `EventMusic`, `MusicStings`): which event wins, the low-health
//! and travelling state machines, the duck factor and the tracks.

use mod_api::Music;

/// Theme byte for "no theme": vanilla dungeons and other tagged structures play the generic track.
pub const GENERIC: u8 = 0;

// Travelling: covered TRAVEL_START_DISTANCE blocks over the last TRAVEL_WINDOW_SECONDS, and keeps
// counting until that drops below TRAVEL_STOP_DISTANCE.
pub const TRAVEL_WINDOW_SECONDS: usize = 30;
pub const TRAVEL_START_DISTANCE: f64 = 80.0;
pub const TRAVEL_STOP_DISTANCE: f64 = 30.0;
/// A jump bigger than this in one second is a teleport, not travel.
pub const TELEPORT_DISTANCE: f64 = 100.0;
/// Quiet gap after a boss fight ends before other music can start.
pub const AFTER_FIGHT_SILENCE_TICKS: i32 = 400;
// Low health: starts below LOW_HEALTH_START of max health while in combat, and keeps going until health
// is back above LOW_HEALTH_STOP, the player dies, or there's been no combat for a while.
pub const LOW_HEALTH_START: f32 = 0.25;
pub const LOW_HEALTH_STOP: f32 = 0.4;
/// In combat: hurt in the last COMBAT_HURT_TICKS, or a monster within COMBAT_MONSTER_RANGE blocks.
pub const COMBAT_HURT_TICKS: u32 = 200;
pub const COMBAT_MONSTER_RANGE: f64 = 12.0;
pub const LOW_HEALTH_OUT_OF_COMBAT_TICKS: u32 = 600;
/// Quiet gap after the low health music ends before other music can start.
pub const AFTER_LOW_HEALTH_SILENCE_TICKS: i32 = 100;
/// Quiet gap after leaving a themed dungeon (its ambient loop stops at the door).
pub const AFTER_DUNGEON_SILENCE_TICKS: i32 = 200;

// Ducking (Java `MusicStings`).
pub const STING_TICKS: i32 = 80;
pub const ROOM_CLEARED_TICKS: i32 = 40;
pub const DUNGEON_CLEARED_TICKS: i32 = 120;
pub const DUCKED_VOLUME: f32 = 0.3;
pub const DUCK_DOWN_PER_TICK: f32 = 0.14;
pub const DUCK_UP_PER_TICK: f32 = 0.035;

/// Night runs from dusk to dawn (Java `GameTime`).
pub const DUSK: i64 = 13000;
pub const DAWN: i64 = 23000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    /// The boss's own track (or a goblin raid's, or the DM's mood), looped while the fight lasts.
    BossFight,
    LowHealth,
    Dungeon,
    NetherFortress,
    /// Anywhere in the Underdark, which has no day, night or travel music of its own.
    Underdark,
    Travel,
    Night,
}

impl Event {
    /// The event's fixed track (boss fights and themed dungeons pick their own).
    pub fn music(self) -> Option<Music> {
        Some(match self {
            Event::None | Event::BossFight => return None,
            Event::LowHealth => Music::new("dndclasses:music.low_health", 0, 0, true),
            Event::Dungeon => Music::new("dndclasses:music.dungeon", 600, 2400, false),
            Event::NetherFortress => {
                Music::new("dndclasses:music.nether_fortress", 200, 1200, false)
            }
            Event::Underdark => Music::new("dndclasses:music.underdark", 1200, 4800, false),
            Event::Travel => Music::new("dndclasses:music.travel", 1200, 6000, false),
            Event::Night => Music::new("dndclasses:music.night", 1200, 6000, false),
        })
    }
}

/// A boss or raid track: straight away, looping.
pub fn fight_track(sound: &str) -> Music {
    Music::new(sound, 0, 0, true)
}

/// Theme loops by theme byte (1 crypt, 2 goblin warren, 3 dwarven ruin). They replace whatever is playing
/// and come back 5-20 s after each pass.
pub fn theme_track(theme: u8) -> Option<Music> {
    let sound = match theme {
        1 => "dndclasses:music.dungeon_crypt",
        2 => "dndclasses:music.dungeon_warren",
        3 => "dndclasses:music.dungeon_ruin",
        _ => return None,
    };
    Some(Music::new(sound, 100, 400, true))
}

/// The theme byte of a mod dungeon structure (Java `DungeonMusic.themeId`: ordinal + 1).
pub fn theme_of_structure(structure: &str) -> u8 {
    match structure {
        "dndclasses:crypt" => 1,
        "dndclasses:goblin_warren" => 2,
        "dndclasses:dwarven_ruin" => 3,
        _ => GENERIC,
    }
}

/// What the client knows when it picks an event.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    pub boss_fight: bool,
    pub low_health: bool,
    pub in_dungeon: bool,
    pub near_fortress: bool,
    pub underdark: bool,
    pub overworld: bool,
    pub travelling: bool,
    pub night: bool,
}

/// Java `EventMusic.pick`: the first event that applies wins.
pub fn pick(f: Facts) -> Event {
    if f.boss_fight {
        Event::BossFight
    } else if f.low_health {
        Event::LowHealth
    } else if f.in_dungeon {
        Event::Dungeon
    } else if f.near_fortress {
        Event::NetherFortress
    } else if f.underdark {
        Event::Underdark
    } else if !f.overworld {
        Event::None
    } else if f.travelling {
        Event::Travel
    } else if f.night {
        Event::Night
    } else {
        Event::None
    }
}

pub fn is_night(day_time: i64) -> bool {
    let t = day_time.rem_euclid(24000);
    (DUSK..DAWN).contains(&t)
}

/// Vanilla's underwater, menu, credits and End music, which win over everything but a fight.
pub fn is_vanilla_special(sound: &str) -> bool {
    matches!(
        sound,
        "minecraft:music.under_water"
            | "minecraft:music.menu"
            | "minecraft:music.credits"
            | "minecraft:music.end"
            | "minecraft:music.dragon"
    )
}

/// Java `EventMusic.updateLowHealth`.
#[derive(Clone, Debug)]
pub struct LowHealth {
    pub active: bool,
    last_health: f32,
    ticks_since_hurt: u32,
    ticks_since_combat: u32,
}

impl Default for LowHealth {
    fn default() -> Self {
        Self {
            active: false,
            last_health: -1.0,
            ticks_since_hurt: u32::MAX,
            ticks_since_combat: u32::MAX,
        }
    }
}

impl LowHealth {
    /// One client tick. `monster_nearby` is None on ticks it isn't sampled (every 10 ticks), and then the
    /// last combat state carries over. `exempt`: dead, creative or spectator.
    pub fn tick(
        &mut self,
        health: f32,
        max_health: f32,
        monster_nearby: Option<bool>,
        exempt: bool,
    ) -> bool {
        if self.last_health >= 0.0 && health < self.last_health {
            self.ticks_since_hurt = 0;
        } else {
            self.ticks_since_hurt = self.ticks_since_hurt.saturating_add(1);
        }
        self.last_health = health;
        let monster = monster_nearby.unwrap_or(self.ticks_since_combat == 0);
        let in_combat = self.ticks_since_hurt < COMBAT_HURT_TICKS || monster;
        self.ticks_since_combat = if in_combat {
            0
        } else {
            self.ticks_since_combat.saturating_add(1)
        };
        if exempt {
            self.active = false;
            return false;
        }
        let fraction = if max_health > 0.0 {
            health / max_health
        } else {
            1.0
        };
        self.active = if self.active {
            fraction < LOW_HEALTH_STOP && self.ticks_since_combat < LOW_HEALTH_OUT_OF_COMBAT_TICKS
        } else {
            fraction < LOW_HEALTH_START && in_combat
        };
        self.active
    }
}

/// Java `EventMusic.sampleTravel`: one horizontal position a second over a 30 s window.
#[derive(Clone, Debug, Default)]
pub struct Travel {
    positions: Vec<[f64; 2]>,
    next: usize,
    pub travelling: bool,
}

fn horizontal(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

impl Travel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn sample(&mut self, pos: [f64; 2]) -> bool {
        let size = TRAVEL_WINDOW_SECONDS + 1;
        if self
            .last()
            .is_some_and(|last| horizontal(last, pos) > TELEPORT_DISTANCE)
        {
            self.reset();
        }
        if self.positions.len() < size {
            self.positions.push(pos);
            self.next = self.positions.len() % size;
        } else {
            self.positions[self.next] = pos;
            self.next = (self.next + 1) % size;
        }
        if self.positions.len() < size {
            return self.travelling;
        }
        // `next` now points at the oldest sample.
        let distance = horizontal(self.positions[self.next], pos);
        self.travelling = if self.travelling {
            distance >= TRAVEL_STOP_DISTANCE
        } else {
            distance >= TRAVEL_START_DISTANCE
        };
        self.travelling
    }

    fn last(&self) -> Option<[f64; 2]> {
        if self.positions.is_empty() {
            return None;
        }
        let size = TRAVEL_WINDOW_SECONDS + 1;
        let i = if self.positions.len() < size {
            self.positions.len() - 1
        } else {
            (self.next + size - 1) % size
        };
        Some(self.positions[i])
    }
}

/// Java `MusicStings` ducking: the music dips to 30% while a sting rings, then comes back over ~1 s.
#[derive(Clone, Debug)]
pub struct Duck {
    ticks_left: i32,
    pub factor: f32,
}

impl Default for Duck {
    fn default() -> Self {
        Self {
            ticks_left: 0,
            factor: 1.0,
        }
    }
}

impl Duck {
    pub fn duck(&mut self, ticks: i32) {
        self.ticks_left = self.ticks_left.max(ticks);
    }

    pub fn tick(&mut self) -> f32 {
        if self.ticks_left > 0 {
            self.ticks_left -= 1;
        }
        let target = if self.ticks_left > 0 {
            DUCKED_VOLUME
        } else {
            1.0
        };
        self.factor = if self.factor > target {
            (self.factor - DUCK_DOWN_PER_TICK).max(target)
        } else {
            (self.factor + DUCK_UP_PER_TICK).min(target)
        };
        self.factor
    }
}

/// Java `MusicStings.stingFor`: the class special's sting.
pub fn class_sting(class: &str) -> Option<&'static str> {
    Some(match class {
        "barbarian" => "dndclasses:sting.barbarian",
        "bard" => "dndclasses:sting.bard",
        "cleric" => "dndclasses:sting.cleric",
        "druid" => "dndclasses:sting.druid",
        "fighter" => "dndclasses:sting.fighter",
        "monk" => "dndclasses:sting.monk",
        "paladin" => "dndclasses:sting.paladin",
        "ranger" => "dndclasses:sting.ranger",
        "rogue" => "dndclasses:sting.rogue",
        "necromancer" => "dndclasses:sting.necromancer",
        "warlock" => "dndclasses:sting.warlock",
        "wizard" => "dndclasses:sting.wizard",
        "artificer" => "dndclasses:sting.artificer",
        "bloodhunter" => "dndclasses:sting.bloodhunter",
        "alchemist" => "dndclasses:sting.alchemist",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_order() {
        let all = Facts {
            boss_fight: true,
            low_health: true,
            in_dungeon: true,
            near_fortress: true,
            underdark: true,
            overworld: true,
            travelling: true,
            night: true,
        };
        assert_eq!(pick(all), Event::BossFight);
        assert_eq!(
            pick(Facts {
                boss_fight: false,
                ..all
            }),
            Event::LowHealth
        );
        assert_eq!(
            pick(Facts {
                overworld: false,
                travelling: true,
                ..Facts::default()
            }),
            Event::None
        );
        assert_eq!(
            pick(Facts {
                overworld: true,
                night: true,
                ..Facts::default()
            }),
            Event::Night
        );
        assert!(is_night(13000) && is_night(22999) && !is_night(23000) && !is_night(12999));
    }

    #[test]
    fn low_health_hysteresis() {
        let mut l = LowHealth::default();
        assert!(!l.tick(20.0, 20.0, Some(false), false));
        // Hurt to 20%: in combat, below 25%.
        assert!(l.tick(4.0, 20.0, Some(false), false));
        // Healed to 30%: still on (stops above 40%).
        assert!(l.tick(6.0, 20.0, None, false));
        assert!(!l.tick(9.0, 20.0, None, false));
        assert!(!l.tick(4.0, 20.0, None, true));
    }

    #[test]
    fn travel_needs_a_full_window() {
        let mut t = Travel::default();
        for i in 0..=30 {
            t.sample([f64::from(i) * 3.0, 0.0]);
        }
        assert!(t.travelling); // 90 blocks in 30 s
        for _ in 0..31 {
            t.sample([90.0, 0.0]);
        }
        assert!(!t.travelling);
        t.sample([500.0, 0.0]); // a teleport resets the window
        assert!(!t.travelling);
    }

    #[test]
    fn duck_dips_and_recovers() {
        let mut d = Duck::default();
        d.duck(10);
        for _ in 0..5 {
            d.tick();
        }
        assert!((d.factor - DUCKED_VOLUME).abs() < 1e-6);
        for _ in 0..40 {
            d.tick();
        }
        assert!((d.factor - 1.0).abs() < 1e-6);
    }
}
