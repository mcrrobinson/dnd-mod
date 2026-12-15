//! One goblin war party attacking a settlement (Java `GoblinRaid`). It comes in waves of Goblin Warriors, the
//! last one led by a Goblin Warlord; between waves there's a short lull with a horn call. Players near the
//! settlement see the raid's bar (counting down to the next wave, then the war party's remaining health) and
//! hear the raid music. A second bar shows the settlement's health, which the raid wears down; at 0 the
//! settlement has fallen and the raid is lost. Clearing every wave wins the raid and rewards everyone who took
//! part, scaled by the health left; if no one stays to defend it, the war party withdraws with its plunder.

use std::collections::{BTreeMap, BTreeSet};

use mod_api::{
    BossBarColor, BossBarOverlay, BossBarRef, Compound, EntityRef, LevelRef, PlayerRef, ServerHost,
    Tag, Text,
};

use super::health::{self, SettlementHealth};
use super::settlement::{Kind, Settlement};
use crate::core::nbt;
use crate::dungeon::access;
use crate::dungeon::state::BlockBox;
use crate::entities::common as c;
use crate::entities::goblins;
use crate::quest::host as qh;
use crate::quest::util::{self, Color, TextExt, tr};

/// Players within this many blocks (horizontally) of the rally point are in the raid.
pub const RADIUS: f64 = 96.0;
const FIRST_WAVE_DELAY: i32 = 200;
const WAVE_DELAY: i32 = 300;
const VICTORY_TICKS: i32 = 100;
/// With nobody defending for this long, the war party withdraws.
const ABANDON_TICKS: i32 = 20 * 120;
/// A raider not loaded for this long (while defenders are about) is counted as gone.
const MISSING_TICKS: i32 = 200;
/// The last few raiders of a wave start glowing after this long, so they can be found.
const GLOW_AFTER_TICKS: i32 = 20 * 30;
const GLOW_MAX_RAIDERS: usize = 2;
const SPAWN_DISTANCE: f64 = 32.0;
const DEFENDER_RANGE: f64 = 16.0;
const ADVANCEMENT: &str = "dndclasses:goblin_raid_defended";
const MUSIC: &str = "dndclasses:music.goblin_raid";
const HORN: &str = "minecraft:event.raid.horn";
/// Every raider carries this tag; a tagged goblin no raid claims is sent away when it loads.
pub const RAIDER_TAG: &str = "dndclasses.goblin_raider";
/// Settlement folk the raiders go for.
const FOLK: [&str; 4] = [
    "dndclasses:hobbit",
    "dndclasses:mountain_dwarf",
    "minecraft:villager",
    "minecraft:iron_golem",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Counting down to the next wave.
    Approaching,
    Fighting,
    Victory,
    /// Over; the manager drops it.
    Done,
    /// The settlement's health ran out: the raid is lost (shown for a few seconds, then Done).
    Fallen,
}

impl State {
    const ALL: [State; 5] = [
        State::Approaching,
        State::Fighting,
        State::Victory,
        State::Done,
        State::Fallen,
    ];

    fn ordinal(self) -> i32 {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0) as i32
    }

    pub fn name(self) -> &'static str {
        match self {
            State::Approaching => "APPROACHING",
            State::Fighting => "FIGHTING",
            State::Victory => "VICTORY",
            State::Done => "DONE",
            State::Fallen => "FALLEN",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raider {
    pub health: f32,
    pub max_health: f32,
    pub missing_ticks: i32,
}

#[derive(Clone, Debug)]
pub struct Raid {
    pub id: i32,
    pub dim: String,
    pub kind: Kind,
    pub settlement_key: i64,
    pub rally: [i32; 3],
    pub bounds: BlockBox,
    pub total_waves: i32,
    pub state: State,
    pub wave: i32,
    state_ticks: i32,
    absent_ticks: i32,
    pub raiders: BTreeMap<u128, Raider>,
    participants: BTreeSet<u128>,
    wave_spawn: Option<[i32; 3]>,
    first_wave_delay: i32,
    lookouts_checked: bool,
    pub health: SettlementHealth,
    // Runtime only.
    bar_named: Option<(State, i32)>,
    health_shown: i32,
}

/// Waves by difficulty: 2 on Easy, 3 on Normal, 4 on Hard.
pub fn waves_for(difficulty: &str) -> i32 {
    match difficulty {
        "hard" => 4,
        "normal" => 3,
        _ => 2,
    }
}

/// Goblin Warriors in a wave: one more each wave, one more again on Hard.
pub fn warriors_in(wave: i32, hard: bool) -> i32 {
    1 + wave + i32::from(hard)
}

fn put_pos(c: &mut Compound, key: &str, p: [i32; 3]) {
    c.insert(key.into(), Tag::IntArray(p.to_vec()));
}

fn get_pos(c: &Compound, key: &str) -> Option<[i32; 3]> {
    match c.get(&key.into()) {
        Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
        _ => None,
    }
}

fn long(c: &Compound, key: &str) -> i64 {
    crate::dungeon::state::long(c, key, 0)
}

impl Raid {
    pub fn new(id: i32, dim: &str, settlement: &Settlement, difficulty: &str) -> Self {
        Raid {
            id,
            dim: dim.to_owned(),
            kind: settlement.kind,
            settlement_key: settlement.key,
            rally: settlement.rally,
            bounds: settlement.bounds,
            total_waves: waves_for(difficulty),
            state: State::Approaching,
            wave: 0,
            state_ticks: FIRST_WAVE_DELAY,
            absent_ticks: 0,
            raiders: BTreeMap::new(),
            participants: BTreeSet::new(),
            wave_spawn: None,
            first_wave_delay: FIRST_WAVE_DELAY,
            lookouts_checked: false,
            health: SettlementHealth::default(),
            bar_named: None,
            health_shown: i32::MIN,
        }
    }

    pub fn encode(&self) -> Compound {
        let mut c = Compound::new();
        nbt::put_int(&mut c, "Id", self.id);
        nbt::put_string(&mut c, "Dimension", &self.dim);
        nbt::put_string(&mut c, "Kind", self.kind.id());
        c.insert("Settlement".into(), Tag::Long(self.settlement_key));
        put_pos(&mut c, "Rally", self.rally);
        put_pos(&mut c, "BoundsMin", self.bounds.min);
        put_pos(&mut c, "BoundsMax", self.bounds.max);
        nbt::put_int(&mut c, "TotalWaves", self.total_waves);
        nbt::put_int(&mut c, "State", self.state.ordinal());
        nbt::put_int(&mut c, "Wave", self.wave);
        nbt::put_int(&mut c, "StateTicks", self.state_ticks);
        nbt::put_int(&mut c, "AbsentTicks", self.absent_ticks);
        let raiders = self
            .raiders
            .iter()
            .map(|(uuid, r)| {
                let mut t = Compound::new();
                t.insert("UUID".into(), crate::dungeon::ward::uuid_tag(*uuid));
                t.insert("Health".into(), Tag::Float(r.health.to_bits()));
                t.insert("MaxHealth".into(), Tag::Float(r.max_health.to_bits()));
                Tag::Compound(t)
            })
            .collect();
        c.insert("Raiders".into(), Tag::List(raiders));
        c.insert(
            "Participants".into(),
            Tag::List(
                self.participants
                    .iter()
                    .map(|u| crate::dungeon::ward::uuid_tag(*u))
                    .collect(),
            ),
        );
        if let Some(p) = self.wave_spawn {
            put_pos(&mut c, "WaveSpawn", p);
        }
        nbt::put_int(&mut c, "FirstWaveDelay", self.first_wave_delay);
        nbt::put_int(&mut c, "LookoutsChecked", i32::from(self.lookouts_checked));
        c.insert(
            "SettlementHealth".into(),
            Tag::Compound(self.health.encode()),
        );
        c
    }

    pub fn decode(c: &Compound) -> Self {
        let rally = get_pos(c, "Rally").unwrap_or_default();
        let float = |t: &Compound, k: &str| match t.get(&k.into()) {
            Some(Tag::Float(b)) => f32::from_bits(*b),
            _ => 0.0,
        };
        let mut raiders = BTreeMap::new();
        if let Some(Tag::List(list)) = c.get(&"Raiders".into()) {
            for t in list {
                if let Tag::Compound(t) = t
                    && let Some(uuid) = t
                        .get(&"UUID".into())
                        .and_then(crate::dungeon::ward::tag_uuid)
                {
                    raiders.insert(
                        uuid,
                        Raider {
                            health: float(t, "Health"),
                            max_health: float(t, "MaxHealth"),
                            missing_ticks: 0,
                        },
                    );
                }
            }
        }
        let participants = match c.get(&"Participants".into()) {
            Some(Tag::List(list)) => list
                .iter()
                .filter_map(crate::dungeon::ward::tag_uuid)
                .collect(),
            _ => BTreeSet::new(),
        };
        let state = State::ALL[nbt::int_or(c, "State", 0).clamp(0, 4) as usize];
        Raid {
            id: nbt::int_or(c, "Id", 0),
            dim: nbt::string(c, "Dimension").unwrap_or_else(|| "minecraft:overworld".into()),
            kind: Kind::by_id(&nbt::string(c, "Kind").unwrap_or_default()),
            settlement_key: long(c, "Settlement"),
            rally,
            bounds: match (get_pos(c, "BoundsMin"), get_pos(c, "BoundsMax")) {
                (Some(a), Some(b)) => BlockBox::new(a, b),
                _ => super::settlement::wilds(rally).bounds,
            },
            total_waves: nbt::int_or(c, "TotalWaves", 1).max(1),
            state,
            wave: nbt::int_or(c, "Wave", 0),
            state_ticks: nbt::int_or(c, "StateTicks", 0),
            absent_ticks: nbt::int_or(c, "AbsentTicks", 0),
            raiders,
            participants,
            wave_spawn: get_pos(c, "WaveSpawn"),
            first_wave_delay: nbt::int_or(c, "FirstWaveDelay", FIRST_WAVE_DELAY),
            lookouts_checked: nbt::int_or(c, "LookoutsChecked", 1) != 0,
            health: match c.get(&"SettlementHealth".into()) {
                Some(Tag::Compound(h)) => SettlementHealth::decode(h),
                _ => SettlementHealth::default(),
            },
            bar_named: None,
            health_shown: i32::MIN,
        }
    }

    pub fn is_over(&self) -> bool {
        self.state == State::Done
    }

    fn place_name(&self) -> Text {
        tr(self.kind.name_key(), vec![])
    }

    fn settlement_id(&self) -> String {
        self.kind.structure()
    }

    // ---- Bars ----

    fn bar_id(&self) -> String {
        format!("dndclasses:goblin_raid/{}", self.id)
    }

    fn bar(&self, host: &mut dyn ServerHost, health: bool) -> Option<BossBarRef> {
        let id = if health {
            format!("{}_health", self.bar_id())
        } else {
            self.bar_id()
        };
        if let Some(bar) = host.boss_bar(&id) {
            return Some(bar);
        }
        let bar = host.create_boss_bar(&id, util::empty()).ok().flatten()?;
        bar.set_color(
            host,
            if health {
                BossBarColor::Green
            } else {
                BossBarColor::Red
            },
        );
        bar.set_overlay(
            host,
            if health {
                BossBarOverlay::Progress
            } else {
                BossBarOverlay::Notched10
            },
        );
        bar.set_max(host, 1000);
        Some(bar)
    }

    fn set_percent(host: &mut dyn ServerHost, bar: Option<BossBarRef>, fraction: f32) {
        if let Some(bar) = bar {
            bar.set_value(host, (fraction.clamp(0.0, 1.0) * 1000.0).round() as i32);
        }
    }

    fn set_name(host: &mut dyn ServerHost, bar: Option<BossBarRef>, name: Text) {
        if let Some(bar) = bar {
            let _ = bar.set_name(host, name);
        }
    }

    fn sync_viewers(&mut self, host: &mut dyn ServerHost, defenders: &[PlayerRef]) {
        let bar_id = self.bar_id();
        for health in [false, true] {
            let Some(bar) = self.bar(host, health) else {
                continue;
            };
            let viewers = bar.players(host).unwrap_or_default();
            for p in &viewers {
                if !defenders.contains(p) {
                    bar.remove_player(host, *p);
                    if !health {
                        crate::music::set_bar_track(host, p.uuid(), &bar_id, None);
                    }
                }
            }
            for p in defenders {
                if !viewers.contains(p) {
                    bar.add_player(host, *p);
                    if !health && self.state != State::Victory {
                        crate::music::set_bar_track(host, p.uuid(), &bar_id, Some(MUSIC));
                    }
                }
            }
        }
        for p in defenders {
            if !p.is_creative(host).unwrap_or(false) && !crate::dm::is_dm(host, p.uuid()) {
                self.participants.insert(p.uuid());
            }
        }
    }

    fn stop_music(&self, host: &mut dyn ServerHost) {
        let bar_id = self.bar_id();
        if let Some(bar) = self.bar(host, false) {
            for p in bar.players(host).unwrap_or_default() {
                crate::music::set_bar_track(host, p.uuid(), &bar_id, None);
            }
        }
    }

    /// Takes the bars and music away from everyone.
    pub fn clear_bar(&self, host: &mut dyn ServerHost) {
        self.stop_music(host);
        for health in [false, true] {
            if let Some(bar) = self.bar(host, health) {
                bar.remove(host);
            }
        }
    }

    fn end(&mut self, host: &mut dyn ServerHost) {
        self.state = State::Done;
        self.clear_bar(host);
    }

    fn named_for(&mut self, state: State) -> bool {
        if self.bar_named == Some((state, self.wave)) {
            return false;
        }
        self.bar_named = Some((state, self.wave));
        true
    }

    fn update_health_bar(&mut self, host: &mut dyn ServerHost) {
        let fraction = self.health.get() / health::MAX;
        let shown = self.health.shown();
        let bar = self.bar(host, true);
        if shown != self.health_shown {
            self.health_shown = shown;
            let name = tr(
                "raid.dndclasses.goblin.health",
                vec![
                    tr(
                        format!("raid.dndclasses.goblin.short.{}", self.kind.id()),
                        vec![],
                    ),
                    util::lit(shown.to_string()),
                    util::lit((health::MAX as i32).to_string()),
                ],
            );
            Self::set_name(host, bar, name);
        }
        Self::set_percent(host, bar, fraction);
        if let Some(bar) = bar {
            bar.set_color(
                host,
                if fraction > 0.6 {
                    BossBarColor::Green
                } else if fraction > 0.3 {
                    BossBarColor::Yellow
                } else {
                    BossBarColor::Red
                },
            );
        }
    }

    // ---- Tick ----

    fn in_range(&self, p: [f64; 3]) -> bool {
        let dx = p[0] - (f64::from(self.rally[0]) + 0.5);
        let dz = p[2] - (f64::from(self.rally[2]) + 0.5);
        dx * dx + dz * dz < RADIUS * RADIUS && (p[1] - f64::from(self.rally[1])).abs() < RADIUS
    }

    fn near_rally(&self, p: [f64; 3], radius: f64, height: f64) -> bool {
        let dx = p[0] - (f64::from(self.rally[0]) + 0.5);
        let dz = p[2] - (f64::from(self.rally[2]) + 0.5);
        dx * dx + dz * dz < radius * radius && (p[1] - f64::from(self.rally[1])).abs() < height
    }

    fn players_in_range(&self, host: &mut dyn ServerHost, level: LevelRef) -> Vec<PlayerRef> {
        level
            .online_players(host)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.entity().position(host).is_some_and(|q| self.in_range(q)))
            .collect()
    }

    fn defenders(&self, host: &mut dyn ServerHost, level: LevelRef) -> Vec<PlayerRef> {
        self.players_in_range(host, level)
            .into_iter()
            .filter(|p| c::is_alive(host, p.entity()) && !p.is_spectator(host).unwrap_or(false))
            .collect()
    }

    pub fn tick(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        if self.state == State::Done {
            return;
        }
        // Peaceful sweeps the goblins away; that mustn't count as beating them.
        if level.difficulty(host) == Some("peaceful")
            && !matches!(self.state, State::Victory | State::Fallen)
        {
            self.withdraw(host, level, "raid.dndclasses.goblin.withdrew");
            return;
        }
        let defenders = self.defenders(host, level);
        self.sync_viewers(host, &defenders);
        if matches!(self.state, State::Victory | State::Fallen) {
            self.state_ticks -= 1;
            if self.state_ticks <= 0 {
                self.end(host);
            }
            return;
        }
        // Nobody about: the raid stands still until it's abandoned.
        if defenders.is_empty() {
            self.absent_ticks += 1;
            if self.absent_ticks >= ABANDON_TICKS {
                self.withdraw(host, level, "raid.dndclasses.goblin.withdrew");
            }
            return;
        }
        self.absent_ticks = 0;
        if !self.health.is_sampled() {
            self.sample_buildings(host, level);
        }
        let now = level.game_time(host).unwrap_or(0);
        if self.wave > 0 && now % health::CHECK_INTERVAL == 0 {
            let gone = self.health.check_buildings(|p| gone(host, level, p));
            if gone > 0 {
                log::info!(
                    "[GoblinRaid] raid {} settlement health {} ({gone} building block(s) lost, {} of {} so far)",
                    self.id,
                    self.health.shown(),
                    self.health.buildings_lost(),
                    self.health.sample_size()
                );
            }
        }
        self.update_health_bar(host);
        if self.health.has_fallen() {
            self.fall(host, level);
            return;
        }
        if self.state == State::Approaching {
            if self.wave == 0 && !self.lookouts_checked {
                self.lookouts_checked = true;
                self.lookouts(host, &defenders);
            }
            if self.named_for(State::Approaching) {
                let name = tr(
                    "raid.dndclasses.goblin.approaching",
                    vec![
                        util::lit((self.wave + 1).to_string()),
                        util::lit(self.total_waves.to_string()),
                    ],
                );
                let bar = self.bar(host, false);
                Self::set_name(host, bar, name);
            }
            let delay = if self.wave == 0 {
                self.first_wave_delay
            } else {
                WAVE_DELAY
            };
            let bar = self.bar(host, false);
            Self::set_percent(
                host,
                bar,
                1.0 - (self.state_ticks as f32 / delay as f32).clamp(0.0, 1.0),
            );
            self.state_ticks -= 1;
            if self.state_ticks <= 0 {
                self.spawn_wave(host, level);
            }
            return;
        }
        // Fighting
        self.state_ticks += 1;
        self.update_raiders(host);
        if self.named_for(State::Fighting) {
            let name = tr(
                "raid.dndclasses.goblin.fighting",
                vec![
                    util::lit(self.wave.to_string()),
                    util::lit(self.total_waves.to_string()),
                    self.place_name(),
                ],
            );
            let bar = self.bar(host, false);
            Self::set_name(host, bar, name);
        }
        let (hp, max) = self.raiders.values().fold((0.0f32, 0.0f32), |(h, m), r| {
            (h + r.health, m + r.max_health)
        });
        let bar = self.bar(host, false);
        Self::set_percent(host, bar, if max <= 0.0 { 0.0 } else { hp / max });
        if self.raiders.is_empty() {
            if self.wave >= self.total_waves {
                self.win(host, level);
            } else {
                self.state = State::Approaching;
                self.state_ticks = WAVE_DELAY;
                self.wave_spawn = Some(self.find_spawn(host, level));
                let listeners = self.players_in_range(host, level);
                blow_horn(host, &listeners);
            }
        } else if self.state_ticks % 20 == 0 {
            let goblins = self.steer(host, level, &defenders);
            self.check_hold(host, level, &goblins, &defenders);
        }
    }

    // ---- Waves ----

    fn spawn_wave(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        self.wave += 1;
        self.state = State::Fighting;
        self.state_ticks = 0;
        let spawn = match self.wave_spawn.take() {
            Some(s) => s,
            None => self.find_spawn(host, level),
        };
        let final_wave = self.wave >= self.total_waves;
        let hard = level.difficulty(host) == Some("hard");
        for _ in 0..warriors_in(self.wave, hard) {
            self.add_raider(host, level, goblins::WARRIOR, spawn);
        }
        if final_wave && let Some(warlord) = self.add_raider(host, level, goblins::WARLORD, spawn) {
            // TODO(merge): entities — Java `GoblinWarlordEntity.setGuardPos(rally)`: the warlord holds the rally
            // point between fights. The goblins' saved guard spot is private to `entities::goblins`; until it's
            // exposed the warlord is steered to the rally like the warriors.
            let _ = warlord;
        }
        if self.wave == 1 {
            let listeners = self.players_in_range(host, level);
            blow_horn(host, &listeners);
        }
        let message = if final_wave {
            tr("raid.dndclasses.goblin.warlord", vec![self.place_name()]).color(Color::Red)
        } else {
            tr(
                "raid.dndclasses.goblin.wave",
                vec![
                    util::lit(self.wave.to_string()),
                    util::lit(self.total_waves.to_string()),
                    self.place_name(),
                ],
            )
            .color(Color::Red)
        };
        self.message(host, level, message);
        log::info!(
            "[GoblinRaid] raid {} wave {}/{} at {} {} {} ({} raiders)",
            self.id,
            self.wave,
            self.total_waves,
            spawn[0],
            spawn[1],
            spawn[2],
            self.raiders.len()
        );
    }

    fn add_raider(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        kind: &str,
        spawn: [i32; 3],
    ) -> Option<EntityRef> {
        let mut at = access::centre(spawn);
        for attempt in 0..12 {
            let (dx, dz) = if attempt == 0 {
                (0, 0)
            } else {
                (c::rand_int(7) - 3, c::rand_int(7) - 3)
            };
            if let Some(p) =
                super::settlement::ground(host, level, spawn[0] + dx, spawn[1], spawn[2] + dz)
            {
                at = access::centre(p);
                break;
            }
        }
        // Summoned bare so its spawn setup (gear) runs.
        let id = host.summon(&self.dim, kind, at, Compound::new())?;
        let goblin = host.entity(id)?;
        goblin.add_tag(host, RAIDER_TAG);
        if let Some(mob) = host.mob(goblin) {
            mob.set_persistence_required(host);
        }
        let living = host.living(goblin);
        let max = living.and_then(|l| l.max_health(host)).unwrap_or(20.0);
        let hp = living.and_then(|l| l.health(host)).unwrap_or(max);
        if let Some(uuid) = goblin.uuid(host) {
            self.raiders.insert(
                uuid,
                Raider {
                    health: hp,
                    max_health: max,
                    missing_ticks: 0,
                },
            );
        }
        c::particles(
            host,
            goblin,
            "minecraft:large_smoke",
            [at[0], at[1] + 0.9, at[2]],
            10,
            [0.4, 0.6, 0.4],
            0.02,
        );
        Some(goblin)
    }

    /// Open ground about 32 blocks from the rally point, in loaded chunks, where the war party gathers.
    fn find_spawn(&self, host: &mut dyn ServerHost, level: LevelRef) -> [i32; 3] {
        let base = f64::from(c::rand_f32()) * std::f64::consts::TAU;
        for attempt in 0..40 {
            let angle = if attempt == 0 {
                base
            } else {
                base + (f64::from(c::rand_f32()) * 2.0 - 1.0) * std::f64::consts::PI
            };
            let distance = SPAWN_DISTANCE - f64::from(attempt) * 0.4;
            let x = (f64::from(self.rally[0]) + angle.cos() * distance).floor() as i32;
            let z = (f64::from(self.rally[2]) + angle.sin() * distance).floor() as i32;
            if let Some(top) = super::settlement::ground(host, level, x, self.rally[1], z) {
                return top;
            }
        }
        self.rally
    }

    /// Friendly with the hobbits: their lookouts spot the war party 10 s early.
    fn lookouts(&mut self, host: &mut dyn ServerHost, defenders: &[PlayerRef]) {
        let settlement = self.settlement_id();
        let friends: Vec<PlayerRef> = defenders
            .iter()
            .copied()
            .filter(|p| crate::faction::effects::early_raid_warning(host, p.uuid(), &settlement))
            .collect();
        if friends.is_empty() {
            return;
        }
        self.first_wave_delay = FIRST_WAVE_DELAY + crate::faction::effects::EARLY_HORN_TICKS;
        self.state_ticks += crate::faction::effects::EARLY_HORN_TICKS;
        blow_horn(host, &friends);
        for p in &friends {
            qh::tell(
                host,
                p.uuid(),
                tr(
                    "raid.dndclasses.goblin.lookouts",
                    vec![
                        self.place_name(),
                        util::lit((self.state_ticks / 20).to_string()),
                    ],
                )
                .color(Color::Gold),
            );
        }
        log::info!(
            "[GoblinRaid] raid {} lookouts warn {} player(s): first wave in {} s",
            self.id,
            friends.len(),
            self.state_ticks / 20
        );
    }

    fn message(&self, host: &mut dyn ServerHost, level: LevelRef, text: Text) {
        for p in self.players_in_range(host, level) {
            qh::tell(host, p.uuid(), text.clone());
        }
    }

    // ---- Raiders ----

    /// Drops dead or vanished raiders, records the health of the rest, and lights up stragglers.
    fn update_raiders(&mut self, host: &mut dyn ServerHost) {
        let glow = self.state_ticks > GLOW_AFTER_TICKS
            && self.raiders.len() <= GLOW_MAX_RAIDERS
            && self.state_ticks % 20 == 0;
        let mut gone = Vec::new();
        for (uuid, r) in self.raiders.iter_mut() {
            let Some(e) = access::by_uuid(host, *uuid) else {
                r.missing_ticks += 1;
                if r.missing_ticks > MISSING_TICKS {
                    gone.push(*uuid);
                }
                continue;
            };
            r.missing_ticks = 0;
            let Some(living) = host.living(e).filter(|l| l.alive(host).unwrap_or(false)) else {
                gone.push(*uuid);
                continue;
            };
            r.health = living.health(host).unwrap_or(0.0);
            r.max_health = living.max_health(host).unwrap_or(r.max_health);
            if glow {
                c::effect(host, e, "minecraft:glowing", 60, 0, false, false);
            }
        }
        for u in gone {
            self.raiders.remove(&u);
        }
    }

    fn goblins(&self, host: &mut dyn ServerHost) -> Vec<EntityRef> {
        let found: Vec<EntityRef> = self
            .raiders
            .keys()
            .filter_map(|u| access::by_uuid(host, *u))
            .collect();
        found
            .into_iter()
            .filter(|e| c::is_alive(host, *e))
            .collect()
    }

    /// Raiders without a fight pick on the nearest defender, or else march on the rally point; the
    /// settlement's fighters turn on the nearest raider.
    fn steer(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        players: &[PlayerRef],
    ) -> Vec<EntityRef> {
        let goblins = self.goblins(host);
        let rally = [
            f64::from(self.rally[0]) + 0.5,
            f64::from(self.rally[1]),
            f64::from(self.rally[2]) + 0.5,
        ];
        for g in &goblins {
            let Some(mob) = host.mob(*g) else { continue };
            if mob
                .target(host)
                .is_some_and(|t| c::is_alive(host, t.entity()))
            {
                continue;
            }
            if let Some(defender) = nearest_defender(host, *g, players) {
                let target = host.living(defender);
                mob.set_target(host, target);
                continue;
            }
            if c::dist_sq(c::pos(host, *g), rally) > 36.0
                && (self.state_ticks % 100 == 20 || self.state_ticks <= 20)
            {
                mob.move_to(host, rally, 1.0);
            }
        }
        if let (Some(kind), false) = (self.kind.fighters(), goblins.is_empty()) {
            let min = [rally[0] - 48.0, rally[1] - 24.0, rally[2] - 48.0];
            let max = [rally[0] + 48.0, rally[1] + 24.0, rally[2] + 48.0];
            for f in level.entities_in(host, min, max).unwrap_or_default() {
                if f.kind(host).map(|k| k.id(host)).as_deref() != Some(kind)
                    || !c::is_alive(host, f)
                {
                    continue;
                }
                let Some(mob) = host.mob(f).filter(|m| m.target(host).is_none()) else {
                    continue;
                };
                let at = c::pos(host, f);
                let nearest = goblins
                    .iter()
                    .map(|g| (c::dist_sq(c::pos(host, *g), at), *g))
                    .filter(|(d, _)| *d < 32.0 * 32.0)
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, g)) = nearest {
                    let target = host.living(g);
                    mob.set_target(host, target);
                }
            }
        }
        goblins
    }

    /// Raiders on the rally point with no defender there wear the settlement down (once a second).
    fn check_hold(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        goblins: &[EntityRef],
        players: &[PlayerRef],
    ) {
        let held = goblins.iter().any(|g| {
            let p = c::pos(host, *g);
            self.near_rally(p, health::HOLD_RADIUS, 4.0)
        });
        if !held {
            return;
        }
        for p in players {
            let at = c::pos(host, p.entity());
            if !p.is_creative(host).unwrap_or(false)
                && !crate::dm::is_dm(host, p.uuid())
                && self.near_rally(at, health::HOLD_RADIUS, 4.0)
            {
                return;
            }
        }
        if let Some(kind) = self.kind.fighters() {
            let r = [
                f64::from(self.rally[0]) + 0.5,
                f64::from(self.rally[1]),
                f64::from(self.rally[2]) + 0.5,
            ];
            let h = health::HOLD_RADIUS;
            for f in level
                .entities_in(
                    host,
                    [r[0] - h, r[1] - 4.0, r[2] - h],
                    [r[0] + h, r[1] + 4.0, r[2] + h],
                )
                .unwrap_or_default()
            {
                if f.kind(host).map(|k| k.id(host)).as_deref() == Some(kind)
                    && c::is_alive(host, f)
                    && self.near_rally(c::pos(host, f), h, 4.0)
                {
                    return;
                }
            }
        }
        self.health.damage(health::HOLD_PER_SECOND);
        if self.state_ticks % 200 == 0 {
            log::info!(
                "[GoblinRaid] raid {} settlement health {} (raiders hold the rally point)",
                self.id,
                self.health.shown()
            );
        }
    }

    // ---- Settlement health ----

    fn is_underway(&self) -> bool {
        self.wave > 0 && matches!(self.state, State::Fighting | State::Approaching)
    }

    fn sample_buildings(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        let b = self.bounds;
        let size = [
            b.max[0] - b.min[0] + 1,
            b.max[1] - b.min[1] + 1,
            b.max[2] - b.min[2] + 1,
        ];
        let mut found = BTreeSet::new();
        // TODO(horizon-api): no piece boxes and no bulk block read; random positions in the settlement's box
        // stand in for the Java's scan of its pieces (reservoir-sampled).
        for _ in 0..SAMPLE_ATTEMPTS {
            if found.len() >= health::SAMPLE_SIZE {
                break;
            }
            let pos = [
                b.min[0] + c::rand_int(size[0]),
                b.min[1] + c::rand_int(size[1]),
                b.min[2] + c::rand_int(size[2]),
            ];
            if !found.contains(&pos) && level.is_loaded(host, pos) && is_building(host, level, pos)
            {
                found.insert(pos);
            }
        }
        self.health.take_sample(found);
        log::info!(
            "[GoblinRaid] raid {} watching {} building block(s) of {}",
            self.id,
            self.health.sample_size(),
            self.kind.id()
        );
    }

    /// Someone died near the settlement: a member of its faction costs it 10 health.
    pub fn on_death(&mut self, host: &mut dyn ServerHost, entity: EntityRef) {
        if !self.is_underway() || self.kind == Kind::Wilds {
            return;
        }
        let Some(at) = entity.position(host) else {
            return;
        };
        if !self.near_rally(at, health::FOLK_RADIUS, RADIUS) {
            return;
        }
        let settlement = self.settlement_id();
        let Some(facts) = qh::LiveEntity::of(host, entity) else {
            return;
        };
        let (kind, tags) = (facts.kind.clone(), facts.tags.clone());
        let mut folk = false;
        for f in crate::faction::all() {
            let facts = qh::LiveEntity {
                host,
                kind: kind.clone(),
                tags: tags.clone(),
            };
            if f.is_member(&facts) && crate::faction::owns_settlement(host, &f, &settlement) {
                folk = true;
                break;
            }
        }
        if folk {
            self.health.add_folk_killed(1);
            log::info!(
                "[GoblinRaid] raid {} settlement health {} ({kind} killed, {} folk lost so far)",
                self.id,
                self.health.shown(),
                self.health.folk_killed()
            );
        }
    }

    /// A player broke a block by hand: it no longer counts as a building lost to the raid.
    pub fn on_player_break(&mut self, pos: [i32; 3]) {
        if !self.is_over() {
            self.health.player_broke(pos);
        }
    }

    // ---- Outcome ----

    fn fall(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        self.state = State::Fallen;
        self.state_ticks = VICTORY_TICKS;
        let bar = self.bar(host, false);
        Self::set_name(
            host,
            bar,
            tr("raid.dndclasses.goblin.defeat", vec![self.place_name()]),
        );
        if let Some(bar) = bar {
            bar.set_color(host, BossBarColor::Red);
        }
        Self::set_percent(host, bar, 0.0);
        self.update_health_bar(host);
        self.stop_music(host);
        self.message(
            host,
            level,
            tr("raid.dndclasses.goblin.fallen", vec![self.place_name()]).color(Color::DarkRed),
        );
        let settlement = self.settlement_id();
        let mut penalised = 0;
        for uuid in self.participants.clone() {
            if host.player(uuid).is_some() {
                crate::faction::raid_lost(host, uuid, &settlement);
                penalised += 1;
            }
        }
        self.send_raiders_away(host);
        let listeners = self.players_in_range(host, level);
        blow_horn(host, &listeners);
        log::info!(
            "[GoblinRaid] raid {} lost: {} has fallen ({} folk killed, {} of {} building block(s) lost); {penalised} player(s) lose standing",
            self.id,
            self.kind.id(),
            self.health.folk_killed(),
            self.health.buildings_lost(),
            self.health.sample_size()
        );
    }

    fn win(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        self.state = State::Victory;
        self.state_ticks = VICTORY_TICKS;
        let bar = self.bar(host, false);
        Self::set_name(
            host,
            bar,
            tr("raid.dndclasses.goblin.victory", vec![self.place_name()]),
        );
        if let Some(bar) = bar {
            bar.set_color(host, BossBarColor::Green);
        }
        Self::set_percent(host, bar, 1.0);
        self.stop_music(host);
        self.update_health_bar(host);
        let scale = self.health.reward_scale();
        let loot_chance = self.health.loot_chance();
        log::info!(
            "[GoblinRaid] raid {} won by {} players with settlement health {} (rewards x{scale:.2}, loot chance {loot_chance:.2})",
            self.id,
            self.participants.len(),
            self.health.shown()
        );
        self.cheer(host, level);
        let table = format!("dndclasses:gameplay/goblin_raid_{}", self.kind.id());
        let settlement = self.settlement_id();
        let mut defenders = Vec::new();
        for uuid in self.participants.clone() {
            let Some(player) = host.player(uuid).filter(|p| c::is_alive(host, p.entity())) else {
                continue;
            };
            defenders.push(uuid);
            qh::tell(
                host,
                uuid,
                tr("raid.dndclasses.goblin.reward", vec![self.place_name()]).color(Color::Gold),
            );
            if self.health.shown() < health::MAX as i32 {
                qh::tell(
                    host,
                    uuid,
                    tr(
                        "raid.dndclasses.goblin.reward_scaled",
                        vec![
                            self.place_name(),
                            util::lit(self.health.shown().to_string()),
                            util::lit((health::MAX as i32).to_string()),
                        ],
                    )
                    .color(Color::Yellow),
                );
            }
            c::effect(
                host,
                player.entity(),
                "minecraft:hero_of_the_village",
                20 * 60 * 40,
                0,
                false,
                true,
            );
            let rolls = crate::faction::effects::raid_loot_rolls(host, uuid, &settlement);
            if rolls > 1 {
                qh::tell(
                    host,
                    uuid,
                    tr("raid.dndclasses.goblin.reward_exalted", vec![]).color(Color::Gold),
                );
            }
            let at = c::pos(host, player.entity());
            let mut given = 0;
            for _ in 0..rolls {
                // A battered settlement has less to share.
                if c::rand_f32() >= loot_chance {
                    continue;
                }
                // TODO(horizon-api): `roll_loot` has no GIFT context; it rolls with the player as the entity.
                for stack in level
                    .roll_loot(host, &table, at, None, Some(player.entity()))
                    .ok()
                    .flatten()
                    .unwrap_or_default()
                {
                    given += 1;
                    qh::give_stack(host, uuid, stack);
                }
            }
            log::info!(
                "[GoblinRaid] raid {} reward for {}: {rolls} loot roll(s), {given} stack(s)",
                self.id,
                qh::name(host, uuid)
            );
            let xp = ((40 + 20 * self.total_waves) as f32 * scale)
                .round()
                .max(1.0) as u32;
            level.award_experience(host, at[0], at[1], at[2], xp);
            crate::faction::raid_won(host, uuid, &settlement, goblins::WARRIOR, scale);
            if matches!(self.kind, Kind::Fortress | Kind::Enclave | Kind::Temple) {
                crate::entities::settlement::grudges::raid_won(
                    host, player, level, self.rally, RADIUS,
                );
            }
            crate::entities::boss::grant_advancement(host, player, ADVANCEMENT);
        }
        crate::quest::on_raid_won(host, &defenders, self.kind.id());
        access::sound(
            host,
            level,
            access::centre(self.rally),
            "minecraft:ui.toast.challenge_complete",
            mod_api::SoundSource::Neutral,
            1.0,
            1.0,
        );
    }

    /// The settlement cheers: hobbits and dwarves hop with happy particles.
    fn cheer(&self, host: &mut dyn ServerHost, level: LevelRef) {
        let r = access::centre(self.rally);
        for folk in level
            .entities_in(
                host,
                [r[0] - 64.0, r[1] - 32.0, r[2] - 64.0],
                [r[0] + 64.0, r[1] + 32.0, r[2] + 64.0],
            )
            .unwrap_or_default()
        {
            let kind = folk.kind(host).map(|k| k.id(host)).unwrap_or_default();
            let hobbit = kind == "dndclasses:hobbit";
            if !(hobbit || kind == "dndclasses:mountain_dwarf") || !c::is_alive(host, folk) {
                continue;
            }
            let at = c::pos(host, folk);
            let eye = c::eye_y(host, folk);
            c::particles(
                host,
                folk,
                "minecraft:happy_villager",
                [at[0], eye + 0.3, at[2]],
                8,
                [0.4, 0.3, 0.4],
                0.0,
            );
            c::sound(
                host,
                folk,
                "minecraft:entity.villager.celebrate",
                1.0,
                if hobbit { 1.35 } else { 0.7 },
            );
            if folk.on_ground(host).unwrap_or(false) {
                c::add_velocity(host, folk, [0.0, 0.42, 0.0]);
            }
        }
    }

    /// The war party gives up (or is called off): its goblins leave in a puff of smoke.
    pub fn withdraw(&mut self, host: &mut dyn ServerHost, level: LevelRef, message_key: &str) {
        let _ = level;
        self.send_raiders_away(host);
        for uuid in self.participants.clone() {
            if host.player(uuid).is_some() {
                qh::tell(host, uuid, tr(message_key, vec![self.place_name()]));
            }
        }
        log::info!("[GoblinRaid] raid {} withdrew", self.id);
        self.end(host);
    }

    fn send_raiders_away(&mut self, host: &mut dyn ServerHost) {
        for uuid in std::mem::take(&mut self.raiders).into_keys() {
            if let Some(e) = access::by_uuid(host, uuid).filter(|e| c::is_alive(host, *e)) {
                send_away(host, e);
            }
        }
    }
}

/// How many random positions are tried when sampling a settlement's buildings.
const SAMPLE_ATTEMPTS: usize = 6000;

/// A raider leaves in a puff of smoke.
pub fn send_away(host: &mut dyn ServerHost, e: EntityRef) {
    let at = c::pos(host, e);
    let y = c::body_y(host, e, 0.5);
    c::particles(
        host,
        e,
        "minecraft:large_smoke",
        [at[0], y, at[2]],
        15,
        [0.4, 0.6, 0.4],
        0.02,
    );
    e.discard(host);
}

/// The raid horn, for each listener.
///
/// TODO(horizon-api): no positioned sound for one player, so the horn plays at the listener rather than 13
/// blocks towards the war party.
fn blow_horn(host: &mut dyn ServerHost, listeners: &[PlayerRef]) {
    for p in listeners {
        qh::sound(host, p.uuid(), HORN, 64.0, 0.8);
    }
}

/// The nearest folk (hobbit, dwarf, villager, golem) or player within 16 blocks the goblin may go for; Marked
/// players count as half as far away.
fn nearest_defender(
    host: &mut dyn ServerHost,
    goblin: EntityRef,
    players: &[PlayerRef],
) -> Option<EntityRef> {
    let at = c::pos(host, goblin);
    let mut best = DEFENDER_RANGE * DEFENDER_RANGE;
    let mut nearest = None;
    let (min, max) = c::box_grown(host, goblin, DEFENDER_RANGE);
    for e in c::living_in(host, goblin, min, max) {
        let kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
        if !FOLK.contains(&kind.as_str()) || !c::is_alive(host, e) {
            continue;
        }
        let d = c::dist_sq(c::pos(host, e), at);
        if d < best {
            best = d;
            nearest = Some(e);
        }
    }
    let goblins = crate::faction::get(crate::faction::ids::GOBLINS);
    for p in players {
        let mut d = c::dist_sq(c::pos(host, p.entity()), at);
        if goblins
            .as_ref()
            .is_some_and(|f| crate::faction::effects::is_marked(host, p.uuid(), f))
        {
            d /= 4.0;
        }
        if d >= best || p.is_creative(host).unwrap_or(false) || crate::dm::is_dm(host, p.uuid()) {
            continue;
        }
        let tier = crate::faction::effects::tier_with_entity(host, p.uuid(), goblin);
        let provoked = goblins::provoked_by(host, goblin, p.uuid());
        if crate::faction::effects::goblin_may_target(tier, provoked, false, d) {
            best = d;
            nearest = Some(p.entity());
        }
    }
    nearest
}

const NATURAL: [&str; 8] = [
    "minecraft:dirt",
    "minecraft:base_stone_overworld",
    "minecraft:sand",
    "minecraft:leaves",
    "minecraft:ice",
    "minecraft:snow",
    "minecraft:terracotta",
    "minecraft:replaceable",
];
const NATURAL_BLOCKS: [&str; 9] = [
    "minecraft:gravel",
    "minecraft:bedrock",
    "minecraft:dirt_path",
    "minecraft:farmland",
    "minecraft:clay",
    "minecraft:water",
    "minecraft:lava",
    "minecraft:air",
    "minecraft:cave_air",
];

/// A block worth watching: built, not air, fluids, plants or natural ground (Java `isBuilding`).
fn is_building(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    let Some(id) = access::block_id(host, level, pos) else {
        return false;
    };
    if NATURAL_BLOCKS.contains(&id.as_str()) {
        return false;
    }
    !NATURAL
        .iter()
        .any(|tag| qh::in_tag(host, "minecraft:block", &id, tag))
}

/// Whether a watched block is gone: air, fire or replaceable now (None while unloaded).
fn gone(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<bool> {
    if !level.is_loaded(host, pos) {
        return None;
    }
    let id = access::block_id(host, level, pos)?;
    Some(
        matches!(id.as_str(), "minecraft:air" | "minecraft:cave_air")
            || qh::in_tag(host, "minecraft:block", &id, "minecraft:fire")
            || qh::in_tag(host, "minecraft:block", &id, "minecraft:replaceable"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_follow_the_difficulty() {
        assert_eq!(waves_for("easy"), 2);
        assert_eq!(waves_for("normal"), 3);
        assert_eq!(waves_for("hard"), 4);
        assert_eq!(warriors_in(1, false), 2);
        assert_eq!(warriors_in(3, true), 5);
    }

    #[test]
    fn raids_round_trip() {
        let s = super::super::settlement::wilds([5, 70, -3]);
        let mut r = Raid::new(7, "minecraft:overworld", &s, "normal");
        r.raiders.insert(
            42,
            Raider {
                health: 10.0,
                max_health: 20.0,
                missing_ticks: 0,
            },
        );
        r.participants.insert(9);
        r.wave = 2;
        r.state = State::Fighting;
        let back = Raid::decode(&r.encode());
        assert_eq!(back.id, 7);
        assert_eq!(back.total_waves, 3);
        assert_eq!(back.rally, [5, 70, -3]);
        assert_eq!(back.state, State::Fighting);
        assert_eq!(back.raiders, r.raiders);
        assert_eq!(back.participants, r.participants);
        assert_eq!(back.bounds, r.bounds);
    }
}
