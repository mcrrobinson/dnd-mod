//! The Trial of Strength at an Orc Stronghold's Fighting Pit (Java `OrcTrial`) and its records (`BloodSworn`).
//!
//! A Half-Orc (or anyone Honored with the Bloodtusk Horde) steps into the pit and right-clicks the war drum on its
//! rim; an Orc Champion jumps in and a one-on-one duel starts under a duel bar. Other orcs watch and don't join in.
//!
//! The duel is non-lethal: whoever drops to [`FLOOR`] health or below loses, and damage that would take either
//! fighter below it is clamped there ([`incoming_damage`]). Leaving the pit's surroundings, logging out or running
//! out the clock ([`TIME_LIMIT`]) loses too.
//! - **Win**: Blood-Sworn at this hold ([`is_sworn`]): its orcs tolerate you and your party within 8 blocks, and its
//!   Quartermaster trades with you. An Orcish Greataxe, [`CLASS_XP`] class XP, [`STANDING`] standing with the horde
//!   and the advancement "Blood and Thunder".
//! - **Lose**: try again the next in-game day.
//!
//! The hold is the stronghold's start chunk (`ChunkPos.toLong`). The Java found the pit as the structure piece that
//! holds the drum (`Visit.pieceAt`); Horizon can't read pieces, so the pit is read off the world round a drum in an
//! Orc Stronghold: its middle lies [`PIT_RADIUS`]` + 1` blocks from the drum, over the sand floor (see
//! [`pit_at_drum`]), and the hold's start chunk is the middle's (the hold's centre is its start chunk's middle and
//! the pit 3 blocks from it).

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentType, BossBarColor, BossBarOverlay, BossBarRef, Compound, Holder,
    LevelRef, LivingRef, PlayerRef, ServerHost, SpawnReason, Tag, Text,
};

use super::orcs;
use crate::core::DndRace;
use crate::entities::common as c;
use crate::faction::model::{ReputationTier, ids};
use crate::quest::util::{Color, TextExt};

/// The duel's floor: at or below this health a fighter yields.
pub const FLOOR: f32 = 3.0;
pub const TIME_LIMIT: i64 = 20 * 180;
pub const CLASS_XP: i32 = 100;
pub const STANDING: i32 = 100;
/// The duellist must stay this close to the middle of the pit.
pub const LEASH: f64 = 12.0;
pub const BAR_RANGE: f64 = 32.0;
pub const ADVANCEMENT: &str = "dndclasses:blood_and_thunder";
/// `FightingPitPiece.RADIUS` / `DEPTH`.
pub const PIT_RADIUS: i32 = 7;
pub const PIT_DEPTH: i32 = 3;
/// Watching orcs this close to the pit stand down when a duel starts.
const STAND_DOWN_RANGE: f64 = 48.0;
const WAR_DRUM: &str = "dndclasses:war_drum";

// ---- The records (`BloodSworn`) ----

/// Per hold: who is Blood-Sworn there, and the in-game day each player last lost the Trial there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Records {
    pub sworn: HashMap<i64, Vec<u128>>,
    pub lost: HashMap<i64, HashMap<u128, i64>>,
}

impl Records {
    pub fn is_sworn(&self, hold: i64, player: u128) -> bool {
        self.sworn.get(&hold).is_some_and(|p| p.contains(&player))
    }

    pub fn set_sworn(&mut self, hold: i64, player: u128, sworn: bool) {
        let players = self.sworn.entry(hold).or_default();
        players.retain(|p| *p != player);
        if sworn {
            players.push(player);
        }
    }

    /// Whether `player` lost the Trial at this hold on day `today`.
    pub fn lost_on(&self, hold: i64, player: u128, today: i64) -> bool {
        self.lost
            .get(&hold)
            .and_then(|d| d.get(&player))
            .is_some_and(|d| *d == today)
    }

    pub fn set_lost(&mut self, hold: i64, player: u128, day: i64) {
        self.lost.entry(hold).or_default().insert(player, day);
    }

    /// Forgets a loss, so the player may try again today.
    pub fn clear_lost(&mut self, hold: i64, player: u128) {
        if let Some(d) = self.lost.get_mut(&hold) {
            d.remove(&player);
        }
    }

    fn encode(&self) -> Compound {
        let mut keys: Vec<i64> = self.sworn.keys().chain(self.lost.keys()).copied().collect();
        keys.sort_unstable();
        keys.dedup();
        let holds = keys
            .into_iter()
            .map(|hold| {
                let mut e = Compound::new();
                e.insert("Hold".into(), Tag::Long(hold));
                let sworn = self
                    .sworn
                    .get(&hold)
                    .into_iter()
                    .flatten()
                    .map(|u| Tag::IntArray(super::anger::uuid_ints(*u).to_vec()))
                    .collect();
                e.insert("Sworn".into(), Tag::List(sworn));
                let lost = self
                    .lost
                    .get(&hold)
                    .into_iter()
                    .flatten()
                    .map(|(u, day)| {
                        let mut l = Compound::new();
                        l.insert(
                            "Player".into(),
                            Tag::IntArray(super::anger::uuid_ints(*u).to_vec()),
                        );
                        l.insert("Day".into(), Tag::Long(*day));
                        Tag::Compound(l)
                    })
                    .collect();
                e.insert("Lost".into(), Tag::List(lost));
                Tag::Compound(e)
            })
            .collect();
        let mut c = Compound::new();
        c.insert("Holds".into(), Tag::List(holds));
        c
    }

    fn decode(c: &Compound) -> Records {
        fn uuid(t: Option<&Tag>) -> Option<u128> {
            match t {
                Some(Tag::IntArray(v)) if v.len() == 4 => {
                    Some(super::anger::ints_uuid([v[0], v[1], v[2], v[3]]))
                }
                _ => None,
            }
        }
        let mut r = Records::default();
        let Some(Tag::List(holds)) = c.get(&"Holds".into()) else {
            return r;
        };
        for t in holds {
            let Tag::Compound(e) = t else { continue };
            let Some(Tag::Long(hold)) = e.get(&"Hold".into()) else {
                continue;
            };
            if let Some(Tag::List(sworn)) = e.get(&"Sworn".into()) {
                for u in sworn.iter().filter_map(|t| uuid(Some(t))) {
                    r.set_sworn(*hold, u, true);
                }
            }
            if let Some(Tag::List(lost)) = e.get(&"Lost".into()) {
                for l in lost {
                    let Tag::Compound(l) = l else { continue };
                    if let (Some(u), Some(Tag::Long(day))) =
                        (uuid(l.get(&"Player".into())), l.get(&"Day".into()))
                    {
                        r.set_lost(*hold, u, *day);
                    }
                }
            }
        }
        r
    }
}

/// Java `dndclasses_blood_sworn` (saved with the world).
static BLOOD_SWORN: AttachmentType<Records> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "blood_sworn",
    default: Records::default,
    codec: Some(AttachmentCodec {
        encode: |r| Ok(r.encode()),
        decode: |c| Ok(Records::decode(c)),
    }),
    copy_on_death: false,
    sync: false,
};

/// TODO(horizon-api): one server-wide attachment (`Holder::Level` is the overworld's), not one per level as the
/// Java's `PersistentState`; holds are keyed by start chunk, so two dimensions' holds could share a key.
fn records(host: &mut dyn ServerHost) -> Records {
    BLOOD_SWORN.get(host, Holder::Level).unwrap_or_default()
}

fn edit_records(host: &mut dyn ServerHost, f: impl FnOnce(&mut Records)) {
    let mut r = records(host);
    f(&mut r);
    let _ = BLOOD_SWORN.set(host, Holder::Level, r);
}

/// `BloodSworn.isSworn`.
pub fn is_sworn(host: &mut dyn ServerHost, hold: i64, player: u128) -> bool {
    hold != orcs::NO_HOLD && records(host).is_sworn(hold, player)
}

/// `BloodSworn.setSworn` (for a command).
pub fn set_sworn(host: &mut dyn ServerHost, hold: i64, player: u128, sworn: bool) {
    edit_records(host, |r| r.set_sworn(hold, player, sworn));
}

/// `BloodSworn.clearLost` (for a command).
pub fn clear_lost(host: &mut dyn ServerHost, hold: i64, player: u128) {
    edit_records(host, |r| r.clear_lost(hold, player));
}

// ---- The pit ----

/// A Fighting Pit as read off the world round its drum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pit {
    /// The hold's key: its start chunk as `ChunkPos.toLong`.
    pub hold: i64,
    /// `floor(0)`: the middle of the pit, standing on the sand.
    pub middle: [i32; 3],
    /// From the drum towards the gate (x, z).
    pub toward: [i32; 2],
    pub drum: [i32; 3],
}

impl Pit {
    /// `FightingPitPiece.floor`: where a fighter stands on the pit floor, `offset` blocks from the middle towards
    /// the gate.
    pub fn floor(&self, offset: i32) -> [i32; 3] {
        [
            self.middle[0] + self.toward[0] * offset,
            self.middle[1],
            self.middle[2] + self.toward[1] * offset,
        ]
    }

    /// `FightingPitPiece.inPit`: down in the pit (inside the wall, below the rim).
    pub fn in_pit(&self, pos: [i32; 3]) -> bool {
        let dx = f64::from(pos[0] - self.middle[0]);
        let dz = f64::from(pos[2] - self.middle[2]);
        let r = f64::from(PIT_RADIUS) + 0.5;
        dx * dx + dz * dz <= r * r && pos[1] < self.middle[1] + PIT_DEPTH
    }
}

/// `ChunkPos.toLong` of the chunk holding `pos`.
pub fn hold_of(pos: [i32; 3]) -> i64 {
    let (cx, cz) = (pos[0].div_euclid(16), pos[2].div_euclid(16));
    (i64::from(cx) & 0xFFFF_FFFF) | ((i64::from(cz) & 0xFFFF_FFFF) << 32)
}

/// The middle of a pit whose drum is at `drum` and whose sand floor `is_sand` finds, trying the four ways.
pub fn pit_from_drum(drum: [i32; 3], mut is_sand: impl FnMut([i32; 3]) -> bool) -> Option<Pit> {
    const AWAY: i32 = PIT_RADIUS + 1;
    [[0, 1], [0, -1], [1, 0], [-1, 0]]
        .into_iter()
        .find_map(|toward: [i32; 2]| {
            let middle = [
                drum[0] + toward[0] * AWAY,
                drum[1] - PIT_DEPTH,
                drum[2] + toward[1] * AWAY,
            ];
            is_sand([middle[0], middle[1] - 1, middle[2]]).then_some(Pit {
                hold: hold_of(middle),
                middle,
                toward,
                drum,
            })
        })
}

/// `OrcTrial.pitWithDrum`: the Fighting Pit whose war drum is at `pos` (the War Drum, or a hold's older note block
/// on a hay bale), in an Orc Stronghold.
pub fn pit_at_drum(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<Pit> {
    let id = |host: &mut dyn ServerHost, p: [i32; 3]| {
        level.block(host, p).map(|b| b.id(host)).unwrap_or_default()
    };
    let here = id(host, pos);
    let below = [pos[0], pos[1] - 1, pos[2]];
    let drum = if here == WAR_DRUM {
        pos
    } else if here == "minecraft:note_block" && id(host, below) == "minecraft:hay_block" {
        below
    } else {
        return None;
    };
    if crate::world::homes::home_at(host, level, drum)
        .is_none_or(|h| h.structure != "orc_stronghold")
    {
        return None;
    }
    pit_from_drum(drum, |p| {
        matches!(
            id(host, p).as_str(),
            "minecraft:sand" | "minecraft:red_sand"
        )
    })
}

// ---- The duel ----

#[derive(Clone, Debug)]
struct Duel {
    champion: u32,
    hold: i64,
    middle: [i32; 3],
    level: LevelRef,
    bar: Option<BossBarRef>,
    started: i64,
}

static DUELS: Mutex<Option<HashMap<u128, Duel>>> = Mutex::new(None);
/// Each duellist's health as of its last hit or tick, by entity id, for the non-lethal clamp (the damage hook
/// can't read health).
static HEALTH: Mutex<Option<HashMap<i32, f32>>> = Mutex::new(None);

fn duels<R>(f: impl FnOnce(&mut HashMap<u128, Duel>) -> R) -> R {
    f(DUELS.lock().unwrap().get_or_insert_with(HashMap::new))
}

fn health<R>(f: impl FnOnce(&mut HashMap<i32, f32>) -> R) -> R {
    f(HEALTH.lock().unwrap().get_or_insert_with(HashMap::new))
}

/// `OrcTrial.isDueling`.
pub fn is_dueling(player: u128) -> bool {
    duels(|d| d.contains_key(&player))
}

/// `OrcTrial.isChampion`: whether this Champion is fighting a duel right now.
pub fn is_champion(champion: u32) -> bool {
    duels(|d| d.values().any(|duel| duel.champion == champion))
}

/// `OrcTrial.eligible`: a Half-Orc, or Honored with the horde.
pub fn eligible(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::systems::lifecycle::active_race_of(host, player) == DndRace::HalfOrc
        || crate::faction::get(ids::BLOODTUSK_HORDE).is_some_and(|horde| {
            crate::faction::tier(host, player.uuid(), &horde) >= ReputationTier::Honored
        })
}

/// From `entities::register`: the greataxe a winner gets.
pub fn register(r: &mut dyn mod_api::Registrar) {
    crate::blocks::want_item(r, crate::items::weapons::ORCISH_GREATAXE);
}

/// `Hooks::right_click_block` (Java's `UseBlockCallback`): the drum of a Fighting Pit calls the Trial instead of
/// rallying. True when it was one.
pub fn use_block(host: &mut dyn ServerHost, player: u128, pos: [i32; 3]) -> bool {
    let Some(player) = host.player(player) else {
        return false;
    };
    let Some(level) = player.entity().level(host) else {
        return false;
    };
    let Some(pit) = pit_at_drum(host, level, pos) else {
        return false;
    };
    beat(host, player, level, pit);
    true
}

fn beat(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, pit: Pit) {
    level.play_sound(
        host,
        "minecraft:block.note_block.basedrum",
        crate::blocks::centre(pit.drum),
        mod_api::SoundSource::Blocks,
        2.0,
        0.6,
    );
    let hold = pit.hold;
    let uuid = player.uuid();
    let today = crate::quest::host::day(host);
    let records = records(host);
    let feet = player.entity().block_position(host).unwrap_or(pit.drum);
    let refusal = if player.is_creative(host).unwrap_or(false)
        || player.is_spectator(host).unwrap_or(false)
    {
        Some("message.dndclasses.trial.creative")
    } else if !eligible(host, player) {
        Some("message.dndclasses.trial.not_kin")
    } else if records.is_sworn(hold, uuid) {
        Some("message.dndclasses.trial.already")
    } else if records.lost_on(hold, uuid, today) {
        Some("message.dndclasses.trial.tomorrow")
    } else if duels(|d| d.contains_key(&uuid) || d.values().any(|duel| duel.hold == hold)) {
        Some("message.dndclasses.trial.busy")
    } else if !pit.in_pit(feet) {
        Some("message.dndclasses.trial.step_in")
    } else if LivingRef::new(player.entity()).health(host).unwrap_or(0.0) <= FLOOR + 1.0 {
        Some("message.dndclasses.trial.wounded")
    } else {
        None
    };
    if let Some(key) = refusal {
        let _ = player.action_bar(host, Text::translate(key, vec![]).color(Color::Gold));
        log::info!(
            "[OrcTrial] {} beat the drum at hold {hold}: refused ({})",
            player.name(host).unwrap_or_default(),
            key.rsplit('.').next().unwrap_or(key)
        );
        return;
    }
    start(host, player, level, pit);
}

fn dist_sq(a: [i32; 3], b: [i32; 3]) -> i64 {
    (0..3).map(|i| i64::from(a[i] - b[i]).pow(2)).sum()
}

fn start(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, pit: Pit) {
    let middle = pit.floor(0);
    // The Champion jumps in on the far side of the pit from the player.
    let feet = player.entity().block_position(host).unwrap_or(middle);
    let side = if dist_sq(feet, pit.floor(4)) < dist_sq(feet, pit.floor(-4)) {
        -4
    } else {
        4
    };
    let spot = pit.floor(side);
    let at = [
        f64::from(spot[0]) + 0.5,
        f64::from(spot[1]) + 1.5,
        f64::from(spot[2]) + 0.5,
    ];
    let Some(champion) = level.spawn_mob(host, orcs::CHAMPION, at, SpawnReason::Event) else {
        return;
    };
    orcs::enter_duel(host, champion, player.uuid(), middle, PIT_RADIUS, pit.hold);
    if let Some(mob) = host.mob(champion) {
        mob.set_target(host, Some(LivingRef::new(player.entity())));
    }
    c::particles(
        host,
        champion,
        "minecraft:campfire_cosy_smoke",
        [at[0], f64::from(spot[1]) + 0.2, at[2]],
        10,
        [0.5, 0.1, 0.5],
        0.02,
    );
    level.play_sound(
        host,
        "minecraft:entity.ravager.roar",
        crate::blocks::centre(spot),
        mod_api::SoundSource::Hostile,
        1.5,
        1.1,
    );
    let champion_name = Text::literal(champion.name(host).unwrap_or_default());
    let bar_id = format!(
        "{}:trial/{}",
        crate::core::MOD_ID,
        crate::quest::util::uuid_string(player.uuid())
    );
    let title = Text::translate("bossbar.dndclasses.trial", vec![champion_name.clone()]);
    let bar = match host.boss_bar(&bar_id) {
        Some(bar) => {
            let _ = bar.set_name(host, title);
            Some(bar)
        }
        None => host.create_boss_bar(&bar_id, title).ok().flatten(),
    };
    if let Some(bar) = bar {
        bar.set_color(host, BossBarColor::Yellow);
        bar.set_overlay(host, BossBarOverlay::Notched10);
        bar.set_max(host, 1000);
        bar.set_value(host, 1000);
        bar.set_visible(host, true);
    }
    let started = level.game_time(host).unwrap_or(0);
    duels(|d| {
        d.insert(
            player.uuid(),
            Duel {
                champion: champion.id(),
                hold: pit.hold,
                middle,
                level,
                bar,
                started,
            },
        )
    });
    // The watching orcs stand down while the duel lasts.
    let r = STAND_DOWN_RANGE;
    let m = crate::blocks::centre(middle);
    for orc in level
        .entities_in(
            host,
            [m[0] - r, m[1] - r, m[2] - r],
            [m[0] + r, m[1] + r, m[2] + r],
        )
        .unwrap_or_default()
    {
        if orc.id() == champion.id() || !orcs::is_orc(orc.id()) {
            continue;
        }
        if let Some(mob) = host.mob(orc)
            && mob
                .target(host)
                .is_some_and(|t| t.entity().id() == player.entity().id())
        {
            mob.set_target(host, None);
        }
    }
    let line =
        Text::translate("message.dndclasses.trial.start", vec![champion_name]).color(Color::Red);
    let _ = player.tell(host, line);
    log::info!(
        "[OrcTrial] {} started the Trial of Strength at hold {} against {}",
        player.name(host).unwrap_or_default(),
        pit.hold,
        champion.name(host).unwrap_or_default()
    );
}

/// The non-lethal clamp (Java `PlayerEntityMixin` / `OrcChampionEntity.setHealth`): a hit on a duellist takes them
/// no lower than [`FLOOR`]. From `Hooks::living_incoming_damage`, before the Downed check.
pub fn incoming_damage(event: &mut mod_api::LivingIncomingDamageEvent<'_>) {
    if HEALTH.lock().unwrap().as_ref().is_none_or(|h| h.is_empty()) {
        return;
    }
    health(|h| {
        let Some(now) = h.get_mut(&event.entity) else {
            return;
        };
        let allowed = (*now - FLOOR).max(0.0);
        let d = event.container.new_damage();
        if d > allowed {
            event.container.set_new_damage(allowed);
        }
        *now -= d.min(allowed);
    });
}

/// `Hooks::player_logged_out`: a duellist who logs out has fled.
pub fn player_logged_out(host: &mut dyn ServerHost, player: u128) {
    let Some(duel) = duels(|d| d.get(&player).cloned()) else {
        return;
    };
    match host.player(player) {
        Some(p) => end(host, &duel, p, false, "fled"),
        None => drop_duel(host, player, &duel),
    }
}

/// Forgets a duel whose player is gone: the bar and the Champion go.
fn drop_duel(host: &mut dyn ServerHost, player: u128, duel: &Duel) {
    duels(|d| d.remove(&player));
    health(|h| h.remove(&(duel.champion as i32)));
    if let Some(bar) = duel.bar {
        bar.remove(host);
    }
    if let Some(champion) = host.entity(duel.champion) {
        champion.discard(host);
    }
}

/// `OrcTrial.tick` (each server tick).
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let all: Vec<(u128, Duel)> = duels(|d| d.iter().map(|(k, v)| (*k, v.clone())).collect());
    if all.is_empty() {
        return;
    }
    for (uuid, duel) in all {
        let Some(player) = host.player(uuid) else {
            drop_duel(host, uuid, &duel);
            continue;
        };
        let pe = player.entity();
        let alive = c::is_alive(host, pe);
        let player_health = LivingRef::new(pe).health(host).unwrap_or(0.0);
        let champion = host.entity(duel.champion).filter(|e| c::is_alive(host, *e));
        let champion_health = champion.and_then(|e| LivingRef::new(e).health(host));
        let middle = crate::blocks::centre(duel.middle);
        let feet = player.entity().block_position(host).map(|p| {
            [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]) + 0.5,
                f64::from(p[2]) + 0.5,
            ]
        });
        let now = duel.level.game_time(host).unwrap_or(0);
        if !alive || player_health <= FLOOR {
            end(
                host,
                &duel,
                player,
                false,
                if alive { "yielded" } else { "died" },
            );
        } else if champion_health.is_none_or(|h| h <= FLOOR) {
            end(host, &duel, player, true, "champion yielded");
        } else if pe.level(host) != Some(duel.level)
            || feet.is_none_or(|f| c::dist_sq(f, middle) >= LEASH * LEASH)
        {
            end(host, &duel, player, false, "fled");
        } else if now - duel.started > TIME_LIMIT {
            end(host, &duel, player, false, "time");
        } else if let (Some(champion), Some(ch)) = (champion, champion_health) {
            health(|h| {
                h.insert(pe.id() as i32, player_health);
                h.insert(champion.id() as i32, ch);
            });
            let max = LivingRef::new(champion).max_health(host).unwrap_or(1.0) - FLOOR;
            let part = ((ch - FLOOR) / max.max(0.001)).clamp(0.0, 1.0);
            if let Some(bar) = duel.bar {
                bar.set_value(host, (part * 1000.0).round() as i32);
            }
            if let Some(mob) = host.mob(champion)
                && mob.target(host).is_none_or(|t| t.entity().id() != pe.id())
            {
                mob.set_target(host, Some(LivingRef::new(pe)));
            }
            if tick.is_multiple_of(10)
                && let Some(bar) = duel.bar
            {
                sync_viewers(host, bar, duel.level, middle);
            }
        }
    }
}

/// `BossBars.syncViewers`: players in the duel's level within [`BAR_RANGE`] of the pit see the bar.
fn sync_viewers(host: &mut dyn ServerHost, bar: BossBarRef, level: LevelRef, middle: [f64; 3]) {
    let shown = bar.players(host).unwrap_or_default();
    let near: Vec<PlayerRef> = level
        .online_players(host)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            p.entity()
                .position(host)
                .is_some_and(|at| c::dist_sq(at, middle) <= BAR_RANGE * BAR_RANGE)
        })
        .collect();
    for p in &shown {
        if !near.iter().any(|n| n.uuid() == p.uuid()) {
            bar.remove_player(host, *p);
        }
    }
    for p in near {
        if !shown.iter().any(|s| s.uuid() == p.uuid()) {
            bar.add_player(host, p);
        }
    }
}

fn end(host: &mut dyn ServerHost, duel: &Duel, player: PlayerRef, won: bool, why: &str) {
    let uuid = player.uuid();
    duels(|d| d.remove(&uuid));
    health(|h| {
        h.remove(&(player.entity().id() as i32));
        h.remove(&(duel.champion as i32));
    });
    if let Some(bar) = duel.bar {
        bar.remove(host);
    }
    if let Some(champion) = host.entity(duel.champion) {
        orcs::leave_duel(host, champion);
        let at = c::pos(host, champion);
        c::particles(
            host,
            champion,
            "minecraft:poof",
            [at[0], at[1] + 1.0, at[2]],
            12,
            [0.4, 0.6, 0.4],
            0.02,
        );
        champion.discard(host);
    }
    let health_now = LivingRef::new(player.entity()).health(host).unwrap_or(0.0);
    log::info!(
        "[OrcTrial] {} {} the Trial at hold {} ({why}), health {health_now}",
        player.name(host).unwrap_or_default(),
        if won { "won" } else { "lost" },
        duel.hold
    );
    if won {
        edit_records(host, |r| r.set_sworn(duel.hold, uuid, true));
        if let Some(axe) = crate::blocks::new_stack(crate::items::weapons::ORCISH_GREATAXE)
            && player.give_stack(host, axe.clone()).is_err()
        {
            let _ = player.drop_stack(host, axe, false);
        }
        crate::systems::progression::add_xp(host, player, CLASS_XP);
        crate::faction::add(
            host,
            uuid,
            ids::BLOODTUSK_HORDE,
            STANDING,
            crate::faction::Source::Quest,
        );
        crate::entities::boss::grant_advancement(host, player, ADVANCEMENT);
        title(
            host,
            player,
            Text::translate("message.dndclasses.trial.won", vec![]).color(Color::DarkRed),
            Text::translate("message.dndclasses.trial.won.subtitle", vec![]).color(Color::Gold),
        );
        if let Some(at) = player.entity().position(host) {
            duel.level.play_sound(
                host,
                "minecraft:event.raid.horn",
                at,
                mod_api::SoundSource::Players,
                2.0,
                1.0,
            );
        }
    } else {
        let today = crate::quest::host::day(host);
        edit_records(host, |r| r.set_lost(duel.hold, uuid, today));
        if c::is_alive(host, player.entity()) {
            title(
                host,
                player,
                Text::translate("message.dndclasses.trial.lost", vec![]).color(Color::Gray),
                Text::translate("message.dndclasses.trial.lost.subtitle", vec![])
                    .color(Color::Gray),
            );
        }
    }
}

/// A title and subtitle (fade 10, stay 60, out 20).
/// TODO(horizon-api): no title packet call on a player; sent through `/title`, as the DM's titles are.
fn title(host: &mut dyn ServerHost, player: PlayerRef, title: Text, subtitle: Text) {
    let uuid = crate::quest::util::uuid_string(player.uuid());
    let title = crate::quest::sync::text_to_json(&title).to_string();
    let subtitle = crate::quest::sync::text_to_json(&subtitle).to_string();
    let commands = host.commands();
    commands.run_command(&format!("title {uuid} times 10 60 20"));
    commands.run_command(&format!("title {uuid} subtitle {subtitle}"));
    commands.run_command(&format!("title {uuid} title {title}"));
}

pub fn clear() {
    *DUELS.lock().unwrap() = None;
    *HEALTH.lock().unwrap() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip_and_rules() {
        let mut r = Records::default();
        r.set_sworn(7, 42, true);
        r.set_lost(7, 43, 12);
        r.set_lost(-3, 44, 1);
        assert!(r.is_sworn(7, 42) && !r.is_sworn(7, 43) && !r.is_sworn(8, 42));
        assert!(r.lost_on(7, 43, 12) && !r.lost_on(7, 43, 13));
        assert_eq!(Records::decode(&r.encode()), r);
        r.clear_lost(7, 43);
        assert!(!r.lost_on(7, 43, 12));
        r.set_sworn(7, 42, false);
        assert!(!r.is_sworn(7, 42));
    }

    #[test]
    fn pit_found_from_its_drum() {
        // A pit whose gate lies east of the drum: the middle 8 east and 3 down, sand under it.
        let drum = [100, 70, 40];
        let pit = pit_from_drum(drum, |p| p == [108, 66, 40]).unwrap();
        assert_eq!(pit.middle, [108, 67, 40]);
        assert_eq!(pit.toward, [1, 0]);
        assert_eq!(pit.floor(4), [112, 67, 40]);
        assert_eq!(pit.hold, hold_of([108, 0, 40]));
        assert!(pit.in_pit([110, 67, 44]));
        assert!(!pit.in_pit([108, 70, 40]));
        assert!(!pit.in_pit([108, 67, 48]));
        assert!(pit_from_drum(drum, |_| false).is_none());
    }

    #[test]
    fn hold_is_the_chunk_key() {
        assert_eq!(hold_of([8, 0, 8]), 0);
        assert_eq!(hold_of([-1, 0, 0]), 0xFFFF_FFFF);
        assert_eq!(hold_of([0, 0, 16]), 1 << 32);
    }
}
