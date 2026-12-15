//! The Matron Mother (Java `DrowMatronEntity`): the Underdark's first boss, high priestess of a drow house, in the
//! Sanctum at the top of the Drow Spire. 220 health, 10 armour, a scourge (8 and Drow Poison, CON 14).
//!
//! - **Spider Swarm** every [`SWARM_COOLDOWN`] ticks: [`SWARM_COUNT`] cave spiders, at most [`MAX_SPIDERS`] alive
//!   (boss minions; they vanish when she dies).
//! - **Darkness** every [`DARKNESS_COOLDOWN`] ticks, radius [`DARKNESS_RADIUS`], round her target.
//! - **Lash of the Spider Queen** every [`LASH_COOLDOWN`] ticks: players within [`LASH_RANGE`] make a WIS save
//!   (DC 15) or are Frightened for 6 s.
//! - **Phase 50%: Web Storm**, at once and then every [`WEB_STORM_COOLDOWN`] ticks: every player within
//!   [`WEB_STORM_RANGE`] makes a DEX save (DC 14); a failure leaves a cobweb at their feet for [`WEB_TICKS`] ticks
//!   and Restrains them. She rises [`WEB_STORM_RISE`] blocks and throws [`STORM_DARTS`] Magic Missiles a second for
//!   3 s.
//! - **Phase 25%: Call the Elites**, once: every Drow Elite within [`CALL_RANGE`] gets Strength I and runs to her
//!   Sanctum.
//!
//! She idles within [`WANDER_RADIUS`] blocks of home, and drawn more than [`HOME_RADIUS`] away she steps through
//! the shadows back.

use mod_api::{
    AttachmentCodec, AttachmentType, BossBarColor, BossBarOverlay, Compound, EntityRef, Hand,
    Holder, LivingRef, ServerHost, Tag, Text,
};

use super::drow;
use crate::core::Ability;
use crate::d20::Creature;
use crate::d20::conditions::{self, Condition};
use crate::entities::boss::{self, BossFight, Phase};
use crate::entities::common::{self as c, Brains, placed};

pub const ADVANCEMENT: &str = "dndclasses:underdark/matron";
pub const XP: i32 = 80;
pub const HOME_RADIUS: f64 = 14.0;
pub const WANDER_RADIUS: i32 = 4;
pub const SPEECH_RANGE: f64 = 48.0;
pub const SWARM_COOLDOWN: i32 = 300;
pub const SWARM_COUNT: usize = 2;
pub const MAX_SPIDERS: usize = 6;
pub const DARKNESS_COOLDOWN: i32 = 440;
pub const DARKNESS_RADIUS: f64 = 6.0;
pub const LASH_COOLDOWN: i32 = 360;
pub const LASH_RANGE: f64 = 6.0;
pub const WEB_STORM_COOLDOWN: i32 = 240;
pub const WEB_STORM_RANGE: f64 = 16.0;
pub const WEB_STORM_TICKS: i32 = 60;
pub const WEB_STORM_RISE: f64 = 3.0;
pub const WEB_RESTRAIN_TICKS: i32 = 80;
pub const WEB_TICKS: i64 = 200;
pub const STORM_DARTS: i32 = 3;
pub const STORM_DART_DAMAGE: f32 = 2.0;
pub const CALL_RANGE: f64 = 48.0;
pub const WEB_KEY: &str = "web_storm";

/// `DrowSaves`.
pub const LASH_DC: i32 = 15;
pub const LASH_TICKS: i32 = 120;
pub const WEB_STORM_DC: i32 = 14;
const LASH_SAVE: &str = "save.dndclasses.matron_lash";
const LASH_EFFECT: &str = "save.dndclasses.effect.matron_lash";
const WEB_SAVE: &str = "save.dndclasses.web_storm";
const WEB_EFFECT: &str = "save.dndclasses.effect.web_storm";

const MATRONS: &[&str] = &[
    "Quenthel",
    "Triel",
    "Yvonnel",
    "Malice",
    "SiNafay",
    "Mez'Barris",
    "Zeerith",
    "Ghenni",
    "Miz'ri",
    "Ulviirala",
    "Byrtyn",
    "Lirdnolu",
];

#[derive(Clone, Debug, Default)]
struct Matron {
    home: Option<[i32; 3]>,
    swarm_cooldown: i32,
    darkness_cooldown: i32,
    lash_cooldown: i32,
    web_storm_cooldown: i32,
    global_cooldown: i32,
    storm_ticks: i32,
    storm_base_y: f64,
    /// She lost her gravity to the storm (and gets it back when it ends).
    floating: bool,
    greeted: bool,
    /// The Web Storm's cobwebs and when each goes.
    webs: Vec<([i32; 3], i64)>,
}

static BRAINS: Brains<Matron> = Brains::new();

/// Java NBT `Greeted`, `StormFloating`, `Webs`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Saved {
    greeted: bool,
    floating: bool,
    webs: Vec<([i32; 3], i64)>,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "drow_matron",
    default: Saved::default,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            c.insert("Greeted".into(), Tag::Byte(s.greeted as i8));
            c.insert("StormFloating".into(), Tag::Byte(s.floating as i8));
            let webs = s
                .webs
                .iter()
                .map(|(p, until)| {
                    let mut e = Compound::new();
                    e.insert("Pos".into(), Tag::IntArray(p.to_vec()));
                    e.insert("Until".into(), Tag::Long(*until));
                    Tag::Compound(e)
                })
                .collect();
            c.insert("Webs".into(), Tag::List(webs));
            Ok(c)
        },
        decode: |c| {
            let webs = match c.get(&"Webs".into()) {
                Some(Tag::List(l)) => l
                    .iter()
                    .filter_map(|t| {
                        let Tag::Compound(e) = t else { return None };
                        let pos = match e.get(&"Pos".into()) {
                            Some(Tag::IntArray(v)) if v.len() == 3 => [v[0], v[1], v[2]],
                            _ => return None,
                        };
                        let until = match e.get(&"Until".into()) {
                            Some(Tag::Long(u)) => *u,
                            _ => 0,
                        };
                        Some((pos, until))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Ok(Saved {
                greeted: matches!(c.get(&"Greeted".into()), Some(Tag::Byte(1))),
                floating: matches!(c.get(&"StormFloating".into()), Some(Tag::Byte(1))),
                webs,
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

pub static FIGHT: BossFight = BossFight {
    range: SPEECH_RANGE,
    music: Some("dndclasses:music.matron_fight"),
    phases: &[
        Phase {
            below: 0.5,
            color: BossBarColor::Pink,
            on_enter: enter_web_storm,
        },
        Phase {
            below: 0.25,
            color: BossBarColor::Red,
            on_enter: call_the_elites,
        },
    ],
    advancement: Some(ADVANCEMENT),
    ..BossFight::new(BossBarColor::Purple, BossBarOverlay::Notched10)
};

pub fn forget(id: u32) {
    BRAINS.forget(id);
}

pub fn clear() {
    BRAINS.clear();
}

pub fn is_storming(id: u32) -> bool {
    BRAINS.read(id, |m| m.storm_ticks > 0)
}

/// "Matron X of House Y" (`DrowMatronEntity.drowName`).
pub fn random_name() -> Text {
    let first = MATRONS[c::rand_int(MATRONS.len() as i32) as usize];
    Text::translate(
        "entity.dndclasses.drow_matron.named",
        vec![Text::literal(first), Text::literal(drow::house())],
    )
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let saved = BRAINS.read(me.id(), |m| Saved {
        greeted: m.greeted,
        floating: m.floating,
        webs: m.webs.clone(),
    });
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

/// Her first tick: home (the Spire's marker, else where she stands), the saved state, the Java field defaults.
pub(super) fn load(host: &mut dyn ServerHost, me: EntityRef) {
    let saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    if saved.floating {
        // Saved mid-storm: the storm is over, so she gets her gravity back.
        me.set_no_gravity(host, false);
    }
    let home = boss::structures::home(host, me)
        .or_else(|| placed::home(host, me).pos)
        .or_else(|| me.block_position(host));
    if let Some(h) = home {
        placed::set_home(host, me, h, Some(WANDER_RADIUS));
        if let Some(mob) = host.mob(me) {
            mob.restrict_to(host, h, WANDER_RADIUS);
        }
    }
    BRAINS.with(me.id(), |m| {
        m.home = home;
        m.swarm_cooldown = 40;
        m.darkness_cooldown = 100;
        m.lash_cooldown = 80;
        m.greeted = saved.greeted;
        m.floating = false;
        m.webs = saved.webs.clone();
    });
    if saved.floating {
        save(host, me);
    }
}

// ---- Talking ----

fn speak(host: &mut dyn ServerHost, me: EntityRef, line: &str) {
    let name = me.name(host).unwrap_or_default();
    let mut say = Text::translate(format!("entity.dndclasses.drow_matron.say.{line}"), vec![]);
    say.style.italic = Some(true);
    let mut text = Text::translate(
        "chat.dndclasses.drow_matron.speech",
        vec![Text::literal(name), say],
    );
    text.style.color = Some("dark_purple".into());
    let p = c::pos(host, me);
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        if c::dist_sq(c::pos(host, player.entity()), p) < SPEECH_RANGE * SPEECH_RANGE {
            let _ = player.tell(host, text.clone());
        }
    }
}

/// `setTarget`: her first player target hears her greeting.
pub(super) fn greet(host: &mut dyn ServerHost, me: EntityRef) {
    if BRAINS.read(me.id(), |m| m.greeted) {
        return;
    }
    BRAINS.with(me.id(), |m| m.greeted = true);
    save(host, me);
    speak(host, me, "greet");
}

// ---- Ticking (`tick` and `mobTick`) ----

pub(super) fn tick(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>, age: i64) {
    if age % 10 == 0 {
        clear_old_webs(host, me, false);
    }
    if BRAINS.read(me.id(), |m| m.storm_ticks > 0) {
        // From the tick, not the AI, so the storm runs its course whatever she's doing.
        tick_storm(host, me, target);
    }
    BRAINS.with(me.id(), |m| {
        for cd in [
            &mut m.swarm_cooldown,
            &mut m.darkness_cooldown,
            &mut m.lash_cooldown,
            &mut m.web_storm_cooldown,
            &mut m.global_cooldown,
        ] {
            if *cd > 0 {
                *cd -= 1;
            }
        }
    });
    if age % 20 == 0 {
        drow::direct_summons(host, me, target);
        leash(host, me);
    }
    if BRAINS.read(me.id(), |m| m.storm_ticks > 0) {
        return;
    }
    let Some(target) = target else {
        return;
    };
    if BRAINS.read(me.id(), |m| m.global_cooldown > 0)
        || !conditions::can_act(Creature::of(host, me))
    {
        return;
    }
    let d2 = c::dist_sq(c::pos(host, me), c::pos(host, target));
    let m = BRAINS.get(me.id()).unwrap_or_default();
    if boss::phase(me.id()) >= 1
        && m.web_storm_cooldown <= 0
        && d2 <= WEB_STORM_RANGE * WEB_STORM_RANGE
    {
        web_storm(host, me, Some(target));
    } else if m.swarm_cooldown <= 0 && d2 <= 24.0 * 24.0 {
        swarm(host, me, target);
    } else if m.lash_cooldown <= 0 && d2 <= LASH_RANGE * LASH_RANGE {
        lash(host, me, target);
    } else if m.darkness_cooldown <= 0
        && d2 <= 16.0 * 16.0
        && LivingRef::new(me)
            .has_line_of_sight(host, target)
            .unwrap_or(false)
    {
        darkness(host, me, target);
    }
}

/// Dragged too far from her Sanctum, she steps through the shadows back home.
fn leash(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(home) = BRAINS.read(me.id(), |m| m.home) else {
        return;
    };
    let center = [
        home[0] as f64 + 0.5,
        home[1] as f64 + 0.5,
        home[2] as f64 + 0.5,
    ];
    let from = c::pos(host, me);
    if c::dist_sq(from, center) < HOME_RADIUS * HOME_RADIUS {
        return;
    }
    let mid = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:squid_ink",
        [from[0], mid, from[2]],
        30,
        [0.4, 0.8, 0.4],
        0.05,
    );
    let Some(level) = me.level(host) else {
        return;
    };
    let width = c::width(host, me);
    let height = me.dimensions(host).map_or(2.2, |d| d[1]);
    let Some(spot) = c::standing_room(
        host,
        level,
        [center[0], home[1] as f64, center[2]],
        0.0,
        3.0,
        12,
        2,
        3,
        width / 2.0,
        height,
    ) else {
        return;
    };
    if !me.teleport_to(host, spot, None) {
        return;
    }
    if let Some(mob) = host.mob(me) {
        mob.stop(host);
    }
    c::sound(host, me, "minecraft:entity.enderman.teleport", 1.0, 0.6);
    let mid = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:squid_ink",
        [spot[0], mid, spot[2]],
        30,
        [0.4, 0.8, 0.4],
        0.05,
    );
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    c::log_action(host, me, "shadow step home", target);
}

// ---- Spells ----

fn swarm(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    BRAINS.with(me.id(), |m| m.swarm_cooldown = SWARM_COOLDOWN);
    if drow::living_summons(host, me).len() >= MAX_SPIDERS {
        return;
    }
    BRAINS.with(me.id(), |m| m.global_cooldown = drow::GLOBAL_COOLDOWN);
    drow::summon_spiders(host, me, target, SWARM_COUNT, MAX_SPIDERS, true);
}

fn darkness(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    BRAINS.with(me.id(), |m| {
        m.darkness_cooldown = DARKNESS_COOLDOWN;
        m.global_cooldown = drow::GLOBAL_COOLDOWN;
    });
    c::log_action(host, me, "darkness", Some(target));
    c::sound(host, me, "minecraft:entity.illusioner.cast_spell", 1.2, 0.6);
    let t = c::pos(host, target);
    drow::cast_darkness(host, me, [t[0], t[1] + 1.0, t[2]], DARKNESS_RADIUS);
}

fn lash(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    BRAINS.with(me.id(), |m| {
        m.lash_cooldown = LASH_COOLDOWN;
        m.global_cooldown = drow::GLOBAL_COOLDOWN;
    });
    c::log_action(host, me, "lash of the spider queen", Some(target));
    c::sound(host, me, "minecraft:entity.spider.ambient", 2.0, 0.4);
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:squid_ink",
        [p[0], y, p[2]],
        40,
        [LASH_RANGE * 0.3, 0.4, LASH_RANGE * 0.3],
        0.05,
    );
    let players = drow::players_within(host, me, LASH_RANGE);
    drow::frighten(
        host,
        me,
        &players,
        LASH_DC,
        LASH_SAVE,
        "save.dndclasses.effect.matron_lash.failed",
        LASH_TICKS,
    );
}

// ---- Phase 1: the Web Storm ----

fn enter_web_storm(host: &mut dyn ServerHost, me: EntityRef) {
    speak(host, me, "web_storm");
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    c::log_action(host, me, "phase: web storm", target);
    web_storm(host, me, target);
}

fn web_storm(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    BRAINS.with(me.id(), |m| {
        m.web_storm_cooldown = WEB_STORM_COOLDOWN;
        m.global_cooldown = drow::GLOBAL_COOLDOWN;
    });
    c::log_action(host, me, "web storm", target);
    c::sound(host, me, "minecraft:entity.evoker.cast_spell", 1.5, 0.7);
    c::sound(host, me, "minecraft:entity.spider.ambient", 1.5, 0.6);
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.8);
    c::particles(
        host,
        me,
        "minecraft:cloud",
        [p[0], y, p[2]],
        60,
        [4.0, 1.5, 4.0],
        0.05,
    );
    for player in drow::players_within(host, me, WEB_STORM_RANGE) {
        let creature = Creature::player(player);
        let result = crate::d20::saves::of(creature, Ability::Dex, WEB_STORM_DC)
            .label(WEB_SAVE)
            .source(Some(me))
            .exposure_entity(Some(me), WEB_KEY, 20)
            .tags(&["web"])
            .on_success("save.dndclasses.effect.web_storm.saved")
            .on_failure("save.dndclasses.effect.web_storm.failed")
            .roll(host);
        let name = player.entity().name(host).unwrap_or_default();
        if result.failed() {
            let web = ensnare(host, me, player.entity());
            log::info!("[DrowMatron] Web Storm: {name} failed the DEX save, webbed at {web:?}");
        } else {
            log::info!("[DrowMatron] Web Storm: {name} saved, no web");
        }
    }
    // She rises and rains Magic Missiles down for the rest of the storm.
    let floating = me.no_gravity(host).unwrap_or(false);
    BRAINS.with(me.id(), |m| {
        m.storm_ticks = WEB_STORM_TICKS;
        m.storm_base_y = p[1];
    });
    if !floating {
        me.set_no_gravity(host, true);
        BRAINS.with(me.id(), |m| m.floating = true);
        save(host, me);
    }
}

fn is_air(state: &str) -> bool {
    matches!(
        state,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    )
}

/// A cobweb at the player's feet (if there's room) and Restrained. Returns where the web went.
fn ensnare(host: &mut dyn ServerHost, me: EntityRef, player: EntityRef) -> Option<[i32; 3]> {
    let feet = player.block_position(host)?;
    let level = me.level(host)?;
    let mut placed_at = None;
    let state = level
        .block_state(host, feet)
        .and_then(|s| host.block_state_string(s))
        .unwrap_or_default();
    if is_air(&state)
        && let Some(cobweb) = host.block_state_id("minecraft:cobweb")
        && level
            .set_block(host, feet, cobweb, crate::blocks::notify_all())
            .unwrap_or(false)
    {
        let until = level.game_time(host).unwrap_or(0) + WEB_TICKS;
        BRAINS.with(me.id(), |m| m.webs.push((feet, until)));
        save(host, me);
        placed_at = Some(feet);
    }
    let creature = Creature::of(host, player);
    if !conditions::is_immune(host, creature, Condition::Restrained, Some(me)) {
        conditions::of(creature, Condition::Restrained)
            .source(host, Some(me))
            .key(WEB_KEY)
            .ticks(WEB_RESTRAIN_TICKS)
            .apply(host);
    }
    let p = c::pos(host, player);
    c::particles(
        host,
        player,
        "minecraft:cloud",
        [p[0], p[1] + 0.3, p[2]],
        12,
        [0.3, 0.2, 0.3],
        0.01,
    );
    placed_at
}

/// The storm's lift: rises to [`WEB_STORM_RISE`] above where it started, and holds there.
pub fn storm_lift(base_y: f64, y: f64) -> f64 {
    let up = base_y + WEB_STORM_RISE - y;
    if up > 0.05 { (up * 0.5).min(0.3) } else { 0.0 }
}

fn tick_storm(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    let (left, base) = BRAINS.with(me.id(), |m| {
        m.storm_ticks -= 1;
        (m.storm_ticks, m.storm_base_y)
    });
    let v = me.velocity(host).unwrap_or([0.0; 3]);
    let y = c::pos(host, me)[1];
    me.set_velocity(host, [v[0] * 0.5, storm_lift(base, y), v[2] * 0.5]);
    if left % 20 == 10 {
        let target = target.or_else(|| {
            let players = drow::players_within(host, me, WEB_STORM_RANGE);
            (!players.is_empty())
                .then(|| players[c::rand_int(players.len() as i32) as usize].entity())
        });
        if let Some(t) = target {
            c::log_action(host, me, "storm missiles", Some(t));
            LivingRef::new(me).swing(host, Hand::Main, false);
            drow::magic_missiles(host, me, t, STORM_DARTS, STORM_DART_DAMAGE);
        }
    }
    if left <= 0 {
        land(host, me);
    }
}

fn land(host: &mut dyn ServerHost, me: EntityRef) {
    let floating = BRAINS.with(me.id(), |m| {
        m.storm_ticks = 0;
        std::mem::replace(&mut m.floating, false)
    });
    if floating {
        me.set_no_gravity(host, false);
        c::effect(host, me, "minecraft:slow_falling", 40, 0, false, false);
        save(host, me);
    }
}

/// Removes the Web Storm's cobwebs that have lasted their time (or all of them).
fn clear_old_webs(host: &mut dyn ServerHost, me: EntityRef, all: bool) {
    let webs = BRAINS.read(me.id(), |m| m.webs.clone());
    if webs.is_empty() {
        return;
    }
    let Some(level) = me.level(host) else {
        return;
    };
    let now = level.game_time(host).unwrap_or(0);
    let mut kept = Vec::new();
    for (pos, until) in webs.iter().copied() {
        if !all && now < until {
            kept.push((pos, until));
            continue;
        }
        let loaded = level.is_loaded(host, pos);
        if loaded {
            let state = level
                .block_state(host, pos)
                .and_then(|s| host.block_state_string(s))
                .unwrap_or_default();
            if state == "minecraft:cobweb"
                && let Some(air) = host.block_state_id("minecraft:air")
            {
                let _ = level.set_block(host, pos, air, crate::blocks::notify_all());
            }
        } else if !all {
            kept.push((pos, until));
        }
    }
    if kept.len() != webs.len() {
        BRAINS.with(me.id(), |m| m.webs = kept);
        save(host, me);
    }
}

// ---- Phase 2: Call the Elites ----

fn call_the_elites(host: &mut dyn ServerHost, me: EntityRef) {
    speak(host, me, "elites");
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    let foe = target
        .filter(|t| c::as_player(host, *t).is_some())
        .or_else(|| LivingRef::new(me).last_attacker(host));
    c::log_action(host, me, "call the elites", foe);
    let sanctum = BRAINS
        .read(me.id(), |m| m.home)
        .or_else(|| me.block_position(host))
        .unwrap_or([0; 3]);
    let (min, max) = c::box_grown(host, me, CALL_RANGE);
    let p = c::pos(host, me);
    let mut answered = 0;
    for e in c::living_in(host, me, min, max) {
        if drow::kind_of(e.id()) == Some(drow::Kind::Elite)
            && c::is_alive(host, e)
            && c::dist_sq(c::pos(host, e), p) <= CALL_RANGE * CALL_RANGE
        {
            drow::answer_call(host, e, sanctum, foe);
            answered += 1;
        }
    }
    c::sound(host, me, "minecraft:event.raid.horn", 2.0, 1.4);
    log::info!(
        "[DrowMatron] {} calls the elites: {answered} answer",
        me.name(host).unwrap_or_default()
    );
}

// ---- Death ----

pub(super) fn on_death(host: &mut dyn ServerHost, me: EntityRef) {
    FIGHT.on_death(host, me);
    speak(host, me, "death");
    clear_old_webs(host, me, true);
    land(host, me);
}

/// The lash and web saves for creature study (`DrowSaves`).
pub fn register_saves() {
    crate::d20::saves::register_mob_save(
        drow::MATRON,
        LASH_SAVE,
        Ability::Wis,
        LASH_DC,
        false,
        LASH_EFFECT,
    );
    crate::d20::saves::register_mob_save(
        drow::MATRON,
        WEB_SAVE,
        Ability::Dex,
        WEB_STORM_DC,
        false,
        WEB_EFFECT,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storm_rises_and_holds() {
        assert!((storm_lift(64.0, 64.0) - 0.3).abs() < 1.0e-9);
        assert!((storm_lift(64.0, 66.6) - 0.2).abs() < 1.0e-9);
        assert_eq!(storm_lift(64.0, 67.0), 0.0);
        assert_eq!(storm_lift(64.0, 68.0), 0.0);
    }

    #[test]
    fn names_from_the_list() {
        assert_eq!(MATRONS.len(), 12);
    }
}
