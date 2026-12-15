//! Shared boss fight logic (Java `entity/boss`): the boss bar, fight music, health phases, the
//! kill advancement, boss minions, Legendary Resistance and the structure-boss spawn helpers.
//!
//! A boss module declares one `static FIGHT: BossFight` and calls [`BossFight::tick`] from its
//! part's `general_entity_tick` and [`BossFight::on_death`] from its `MobSpec::on_death`; the bar
//! goes away by itself when the boss leaves its level ([`on_leave`], called from
//! `entities::entity_leave`).
//!
//! ```ignore
//! static FIGHT: BossFight = BossFight {
//!     range: 48.0,
//!     music: Some("dndclasses:music.dragon_fight"),
//!     phases: &[Phase { below: 0.5, color: BossBarColor::Red, on_enter: enrage }],
//!     ..BossFight::new(BossBarColor::Yellow, BossBarOverlay::Notched10)
//! };
//! ```
//!
//! The bar is a Horizon custom boss bar (`dndclasses:boss/<uuid>`), created on the boss's first
//! tick and removed when it leaves its level. Experience is `MobSpec::xp`; a loot table other
//! than the type's goes in the entity type declaration (`loot_table`).

pub mod legendary;
pub mod minions;
pub mod structures;

use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentHolder, AttachmentQueries, AttachmentType, BossBarColor,
    BossBarOverlay, BossBarRef, ClientHost, Compound, EntityRef, Holder, LivingRef, MobRef, Music,
    MusicEvent, PlayerRef, ServerHost, Text,
};

use crate::core::nbt;
use crate::entities::common::{self as c, Brains};
use crate::entities::interop::systems;

/// A health phase: entered once, when health drops below `below` of max health.
pub struct Phase {
    pub below: f32,
    /// The bar's colour from this phase on.
    pub color: BossBarColor,
    /// Runs once on entering (not again when the boss is loaded in this phase).
    pub on_enter: fn(&mut dyn ServerHost, EntityRef),
}

/// One boss type's fight (Java `new BossFight(this, color, style).range(..).music(..)...`).
pub struct BossFight {
    pub color: BossBarColor,
    pub overlay: BossBarOverlay,
    /// Players within this many blocks see the bar (default 64).
    pub range: f64,
    /// Sound event id of the fight track, played to players who can see the bar.
    pub music: Option<&'static str>,
    /// From highest threshold to lowest; the first is phase 1 (phase 0 is the start).
    pub phases: &'static [Phase],
    /// Advancement granted to the player credited with the kill.
    pub advancement: Option<&'static str>,
    /// Extra condition for the fight to count (a tamed dragon isn't a boss fight).
    pub active_when: Option<fn(&mut dyn ServerHost, EntityRef) -> bool>,
    /// Builds the bar's name instead of the boss's display name, every tick.
    pub title: Option<fn(&mut dyn ServerHost, EntityRef) -> Text>,
}

impl BossFight {
    pub const fn new(color: BossBarColor, overlay: BossBarOverlay) -> Self {
        Self {
            color,
            overlay,
            range: 64.0,
            music: None,
            phases: &[],
            advancement: None,
            active_when: None,
            title: None,
        }
    }

    /// Call every server tick of the boss.
    pub fn tick(&'static self, host: &mut dyn ServerHost, boss: EntityRef) {
        let id = boss.id();
        if !LIVE.contains(id) {
            let phase = PHASE
                .get(host, Holder::Entity(id))
                .unwrap_or(0)
                .clamp(0, self.phases.len() as i32);
            LIVE.with(id, |l| {
                l.fight = Some(self);
                l.phase = phase as usize;
            });
        }
        self.update_phase(host, boss);
        self.update_bar(host, boss);
    }

    fn update_phase(&self, host: &mut dyn ServerHost, boss: EntityRef) {
        let living = LivingRef::new(boss);
        if !living.alive(host).unwrap_or(false) {
            return;
        }
        let health = health_fraction(host, boss);
        loop {
            let phase = LIVE.read(boss.id(), |l| l.phase);
            let Some(next) = self.phases.get(phase) else {
                break;
            };
            if health >= next.below {
                break;
            }
            LIVE.with(boss.id(), |l| l.phase = phase + 1);
            let _ = PHASE.set(host, Holder::Entity(boss.id()), phase as i32 + 1);
            c::log_action(host, boss, &format!("phase {}", phase + 1), None);
            (next.on_enter)(host, boss);
        }
    }

    fn current_color(&self, phase: usize) -> BossBarColor {
        if phase == 0 {
            self.color
        } else {
            self.phases[phase - 1].color
        }
    }

    fn update_bar(&self, host: &mut dyn ServerHost, boss: EntityRef) {
        let Some(bar) = self.bar(host, boss) else {
            return;
        };
        bar.set_max(host, BAR_MAX);
        let value = (health_fraction(host, boss) * BAR_MAX as f32).round() as i32;
        bar.set_value(host, value);
        self.update_name(host, boss, bar);
        let phase = LIVE.read(boss.id(), |l| l.phase);
        bar.set_color(host, self.current_color(phase));

        let fighting = self.is_fighting_player(host, boss);
        let Some(level) = boss.level(host) else {
            return;
        };
        let viewers = bar.players(host).unwrap_or_default();
        for player in &viewers {
            if !(fighting && self.in_range(host, boss, *player)) {
                bar.remove_player(host, *player);
                self.music_off(host, bar, *player);
            }
        }
        if !fighting {
            return;
        }
        for player in level.online_players(host).unwrap_or_default() {
            if !viewers.iter().any(|v| v.uuid() == player.uuid())
                && self.in_range(host, boss, player)
            {
                bar.add_player(host, player);
                self.music_on(host, bar, player);
            }
        }
    }

    /// The boss's bar, created on first use.
    fn bar(&self, host: &mut dyn ServerHost, boss: EntityRef) -> Option<BossBarRef> {
        if let Some(bar) = LIVE.read(boss.id(), |l| l.bar) {
            return Some(bar);
        }
        let id = bar_id(host, boss);
        let bar = match host.boss_bar(&id) {
            Some(bar) => bar,
            None => host
                .create_boss_bar(&id, Text::literal(boss.name(host).unwrap_or_default()))
                .ok()??,
        };
        bar.set_overlay(host, self.overlay);
        bar.set_visible(host, true);
        LIVE.with(boss.id(), |l| l.bar = Some(bar));
        Some(bar)
    }

    /// Renames the bar when the boss's name (custom name, team) changes, or every tick to the
    /// `title`.
    fn update_name(&self, host: &mut dyn ServerHost, boss: EntityRef, bar: BossBarRef) {
        let text = match self.title {
            Some(title) => title(host, boss),
            None => Text::literal(boss.name(host).unwrap_or_default()),
        };
        let key = format!("{text:?}");
        if LIVE.read(boss.id(), |l| l.name.as_deref() == Some(key.as_str())) {
            return;
        }
        if bar.set_name(host, text).unwrap_or(false) {
            LIVE.with(boss.id(), |l| l.name = Some(key));
        }
    }

    /// The boss is fighting a player, or a player in the fight is Downed nearby (mobs ignore
    /// Downed players, but the fight isn't over while they crawl about).
    pub fn is_fighting_player(&self, host: &mut dyn ServerHost, boss: EntityRef) -> bool {
        if !c::is_alive(host, boss) || !self.active_when.is_none_or(|f| f(host, boss)) {
            return false;
        }
        let target = MobRef::new(boss).target(host);
        if target.is_some_and(|t| is_fighter(host, t.entity())) {
            return true;
        }
        if LivingRef::new(boss)
            .last_attacker(host)
            .is_some_and(|a| is_fighter(host, a))
        {
            return true;
        }
        let Some(bar) = LIVE.read(boss.id(), |l| l.bar) else {
            return false;
        };
        bar.players(host)
            .unwrap_or_default()
            .into_iter()
            .any(|p| systems::is_downed(host, p) && self.in_range(host, boss, p))
    }

    fn in_range(&self, host: &mut dyn ServerHost, boss: EntityRef, player: PlayerRef) -> bool {
        let e = player.entity();
        e.level(host) == boss.level(host)
            && c::is_alive(host, e)
            && !player.is_spectator(host).unwrap_or(false)
            && c::dist_sq(c::pos(host, e), c::pos(host, boss)) < self.range * self.range
    }

    fn music_on(&self, host: &mut dyn ServerHost, bar: BossBarRef, player: PlayerRef) {
        if let Some(track) = self.music {
            set_music(host, bar, player, Some(track));
        }
    }

    fn music_off(&self, host: &mut dyn ServerHost, bar: BossBarRef, player: PlayerRef) {
        if self.music.is_some() {
            set_music(host, bar, player, None);
        }
    }

    /// Call from the boss's death: death listeners, then the kill advancement.
    pub fn on_death(&self, host: &mut dyn ServerHost, boss: EntityRef) {
        if LIVE.with(boss.id(), |l| std::mem::replace(&mut l.killed, true)) {
            return;
        }
        let listeners = DEATH_LISTENERS
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default();
        if !listeners.is_empty() {
            let near: Vec<PlayerRef> = boss
                .level(host)
                .and_then(|l| l.online_players(host))
                .unwrap_or_default()
                .into_iter()
                .filter(|p| self.in_range(host, boss, *p))
                .collect();
            for listener in listeners {
                listener(host, boss, &near);
            }
        }
        // The player vanilla credits with the kill (player_killed_entity).
        let killer = LivingRef::new(boss)
            .kill_credit(host)
            .and_then(|k| c::as_player(host, k));
        if let (Some(advancement), Some(player)) = (self.advancement, killer) {
            grant_advancement(host, player, advancement);
        }
    }

    /// Party wipe: the fight is on and every player in range (Dungeon Masters aside) is Downed.
    pub fn is_party_wiped(&self, host: &mut dyn ServerHost, boss: EntityRef) -> bool {
        if !self.is_fighting_player(host, boss) {
            return false;
        }
        let players: Vec<PlayerRef> = boss
            .level(host)
            .and_then(|l| l.online_players(host))
            .unwrap_or_default()
            .into_iter()
            .filter(|p| self.in_range(host, boss, *p) && !systems::is_dm(host, *p))
            .collect();
        !players.is_empty() && players.iter().all(|p| systems::is_downed(host, *p))
    }
}

/// The bar shows health in thousandths.
const BAR_MAX: i32 = 1000;

/// A live boss's runtime state.
#[derive(Clone, Default)]
struct Live {
    fight: Option<&'static BossFight>,
    phase: usize,
    bar: Option<BossBarRef>,
    /// What the bar's name was last set from.
    name: Option<String>,
    killed: bool,
}

static LIVE: Brains<Live> = Brains::new();

/// Java `BossPhase`.
static PHASE: AttachmentType<i32> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "boss_phase",
    default: || 0,
    codec: Some(AttachmentCodec {
        encode: |p| {
            let mut c = Compound::new();
            nbt::put_int(&mut c, "BossPhase", *p);
            Ok(c)
        },
        decode: |c| Ok(nbt::int_or(c, "BossPhase", 0)),
    }),
    copy_on_death: false,
    sync: false,
};

fn health_fraction(host: &mut dyn ServerHost, boss: EntityRef) -> f32 {
    let living = LivingRef::new(boss);
    let max = living.max_health(host).unwrap_or(1.0).max(f32::EPSILON);
    (living.health(host).unwrap_or(0.0) / max).clamp(0.0, 1.0)
}

fn bar_id(host: &mut dyn ServerHost, boss: EntityRef) -> String {
    match boss.uuid(host) {
        Some(uuid) => format!("{}:boss/{uuid:032x}", crate::core::MOD_ID),
        None => format!("{}:boss/e{}", crate::core::MOD_ID, boss.id()),
    }
}

/// A real player in the fight: Dungeon Masters don't start or keep up boss fights.
fn is_fighter(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    c::as_player(host, e).is_some_and(|p| !systems::is_dm(host, p))
}

/// The boss's current phase: 0 at the start, then 1, 2... (0 before its first tick).
pub fn phase(boss: u32) -> usize {
    LIVE.read(boss, |l| l.phase)
}

/// The boss (entity) of the fight the player is in (in range of, while it's on), if any.
pub fn fight_near(host: &mut dyn ServerHost, player: PlayerRef) -> Option<EntityRef> {
    for id in LIVE.ids() {
        let Some(fight) = LIVE.read(id, |l| l.fight) else {
            continue;
        };
        let Some(boss) = host.entity(id) else {
            continue;
        };
        if fight.in_range(host, boss, player) && fight.is_fighting_player(host, boss) {
            return Some(boss);
        }
    }
    None
}

/// The player is in range of a boss fight that's on (no rests, death saves rules).
pub fn in_any_fight(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    fight_near(host, player).is_some()
}

/// Party wipe in the fight of boss `boss` (false if it isn't a live boss).
pub fn is_party_wiped(host: &mut dyn ServerHost, boss: EntityRef) -> bool {
    match LIVE.read(boss.id(), |l| l.fight) {
        Some(fight) => fight.is_party_wiped(host, boss),
        None => false,
    }
}

/// The entity has a boss fight (has ticked as a boss and hasn't left).
pub fn is_boss(id: u32) -> bool {
    LIVE.read(id, |l| l.fight.is_some())
}

/// Something that happens to each player in range when a boss dies (the Deck of Many Things'
/// Comet).
pub type DeathListener = fn(&mut dyn ServerHost, EntityRef, &[PlayerRef]);

static DEATH_LISTENERS: Mutex<Vec<DeathListener>> = Mutex::new(Vec::new());

pub fn register_death_listener(listener: DeathListener) {
    if let Ok(mut l) = DEATH_LISTENERS.lock() {
        l.push(listener);
    }
}

/// Grants every remaining criterion of an advancement.
pub fn grant_advancement(host: &mut dyn ServerHost, player: PlayerRef, id: &str) {
    // TODO(horizon-api): no advancement grant call; go through the vanilla command.
    let Some(name) = player.name(host) else {
        return;
    };
    host.commands()
        .run_command(&format!("advancement grant {name} only {id}"));
}

/// The boss left its level (`remove(reason)`): its viewers lose the bar and its music, and the
/// bar goes.
pub fn on_leave(host: &mut dyn ServerHost, id: u32) {
    let Some(live) = LIVE.get(id) else {
        return;
    };
    LIVE.forget(id);
    if let Some(bar) = live.bar {
        for player in bar.players(host).unwrap_or_default() {
            set_music(host, bar, player, None);
        }
        bar.remove(host);
    }
}

pub fn clear() {
    LIVE.clear();
    structures::clear();
    if let Ok(mut m) = MUSIC.lock() {
        m.clear();
    }
}

// ---- music ---------------------------------------------------------------------------------

/// The fight track a player's client should play (Java `dndclasses:boss_music` packet), synced
/// to the player's own client as an attachment on the player.
pub static BOSS_MUSIC: AttachmentType<String> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "boss_music",
    default: String::new,
    codec: Some(AttachmentCodec {
        encode: |t| {
            let mut c = Compound::new();
            nbt::put_string(&mut c, "Track", t);
            Ok(c)
        },
        decode: |c| Ok(nbt::string(c, "Track").unwrap_or_default()),
    }),
    copy_on_death: false,
    sync: true,
};

/// Each player's fight tracks by bar (the client plays the latest).
type MusicTable = Vec<(u128, Vec<(String, &'static str)>)>;
static MUSIC: Mutex<MusicTable> = Mutex::new(Vec::new());

fn set_music(
    host: &mut dyn ServerHost,
    bar: BossBarRef,
    player: PlayerRef,
    track: Option<&'static str>,
) {
    let bar_id = bar.id(host).unwrap_or_default();
    let now = {
        let Ok(mut table) = MUSIC.lock() else {
            return;
        };
        let pos = match table.iter().position(|(u, _)| *u == player.uuid()) {
            Some(i) => i,
            None => {
                table.push((player.uuid(), Vec::new()));
                table.len() - 1
            }
        };
        let tracks = &mut table[pos].1;
        tracks.retain(|(b, _)| *b != bar_id);
        if let Some(track) = track {
            tracks.push((bar_id, track));
        }
        let now = tracks.last().map(|(_, t)| *t).unwrap_or("");
        if tracks.is_empty() {
            table.remove(pos);
        }
        now
    };
    let _ = BOSS_MUSIC.set(host, Holder::Entity(player.entity().id()), now.to_owned());
}

/// `Hooks::music`: the local player's fight track replaces the situational music
/// (Java `EventMusic`). Runs after `music::client::music`, so a fight track wins over mood tracks.
pub fn music(host: &dyn ClientHost, event: &mut MusicEvent<'_>) {
    let Some(me) = host.local_player() else {
        return;
    };
    let Ok(rows) = host.query(&BOSS_MUSIC) else {
        return;
    };
    for row in rows.iter().flatten() {
        if let AttachmentHolder::Entity(e) = row.holder
            && e.id() == me.entity().id()
            && !row.value.is_empty()
        {
            *event.music = Some(Music::new(row.value, 0, 0, true));
        }
    }
}
