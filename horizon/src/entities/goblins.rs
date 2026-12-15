//! Nether Fortress goblins (Java `GoblinWarriorEntity`, `GoblinWarlordEntity`, their models and
//! renderers).
//!
//! The Goblin Warrior is a tough goblin with a slow, telegraphed club swing (raised, then the hit
//! lands 10 ticks later if the target is still in reach, every 2 s). The Goblin Warlord is a big,
//! crowned warrior that guards the fortress's crossing, bellows for waves of warriors during a
//! fight and enrages below half health ([`WARLORD_FIGHT`]).
//!
//! Who a goblin may go for is the faction package's call (`stubs::faction::goblin_may_target`);
//! orcs (the Bloodtusk Horde) are allies, never targeted and never able to hurt a goblin.

use mod_api::{
    AttachmentCodec, AttachmentType, AttributeModifier, AttributeOperation, BossBarColor,
    BossBarOverlay, Compound, EntityPart, EntityRef, GeneralEntityTickEvent, Goal, GoalContext,
    GoalFlags, GoalRegistrar, Hand, Holder, Identifier, LevelRandomHost, LivingIncomingDamageEvent,
    LivingRef, ModifierLifetime, ServerHost, SpawnReason,
};

use crate::core::nbt;
use crate::entities::boss::{self, BossFight, Phase, minions, structures};
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::stubs::faction;

pub const WARRIOR: &str = "dndclasses:goblin_warrior";
pub const WARLORD: &str = "dndclasses:goblin_warlord";

/// How long a camp grudge lasts after the goblin last had the thief as its target (30 s).
pub const CAMP_GRUDGE_TICKS: i64 = 20 * 30;
/// How far a camp goblin roams from its camp's fire when it isn't chasing anything.
pub const CAMP_ROAM: i32 = 10;
/// Ticks between swings; vanilla melee mobs use 20.
const ATTACK_INTERVAL: i64 = 40;
/// Ticks from raising the club to the hit landing; matches the "attack" animation.
const WIND_UP: i64 = 10;

/// Ticks from starting the warcry to the minions appearing; matches the "warcry" animation.
const WARCRY_WIND_UP: i64 = 12;
const SUMMON_COOLDOWN: i64 = 300;
const ENRAGED_SUMMON_COOLDOWN: i64 = 200;
const WAVE_SIZE: i32 = 2;
const ENRAGED_WAVE_SIZE: i32 = 3;
/// No new wave while this many goblins are still fighting nearby.
const MAX_MINIONS: usize = 4;
const ENRAGED_MAX_MINIONS: usize = 6;
const MINION_RANGE: f64 = 24.0;
/// How far the warlord wanders from the spot it guards when not fighting.
const GUARD_RADIUS: i32 = 12;
/// Ticks between minion counts while the summon is ready but the cap is reached.
const GOBLIN_SCAN_INTERVAL: i64 = 10;

const ENRAGE_SPEED_ID: &str = "dndclasses:warlord_enrage_speed";
const ENRAGE_DAMAGE_ID: &str = "dndclasses:warlord_enrage_damage";

#[derive(Clone, Debug, Default)]
struct Goblin {
    loaded: bool,
    /// The leash: a camp goblin's fire or a warlord's guard spot, and its radius.
    home: Option<([i32; 3], i32)>,
    camp_center: Option<[i32; 3]>,
    /// Camp grudge: the thief's uuid and until when (tick count).
    grudge: Option<(u128, i64)>,
    // Slow melee
    next_attack_time: i64,
    hit_time: i64,
    /// Queued by the goal for the part's tick: "attack" animation, then the blow.
    raise: bool,
    strike: Option<u32>,
    // Warlord
    next_summon_time: i64,
    summon_time: i64,
    pending_wave: i32,
    next_goblin_scan: i64,
    /// Attackers to rally the nearby goblins against.
    rally: Vec<u32>,
}

static BRAINS: Brains<Goblin> = Brains::new();

fn fresh() -> Goblin {
    Goblin {
        hit_time: -1,
        summon_time: -1,
        ..Goblin::default()
    }
}

fn brain<R>(id: u32, f: impl FnOnce(&mut Goblin) -> R) -> R {
    if !BRAINS.contains(id) {
        BRAINS.with(id, |b| *b = fresh());
    }
    BRAINS.with(id, f)
}

/// Java NBT `CampCenter` (warriors) and `GuardPos` (the warlord).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Saved {
    camp_center: Option<[i32; 3]>,
    guard_pos: Option<[i32; 3]>,
}

fn put_pos(c: &mut Compound, key: &str, p: Option<[i32; 3]>) {
    if let Some(p) = p {
        nbt::put_string(c, key, &format!("{},{},{}", p[0], p[1], p[2]));
    }
}

fn get_pos(c: &Compound, key: &str) -> Option<[i32; 3]> {
    let s = nbt::string(c, key)?;
    let v: Vec<i32> = s.split(',').filter_map(|p| p.parse().ok()).collect();
    (v.len() == 3).then(|| [v[0], v[1], v[2]])
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "goblin",
    default: Saved::default,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            put_pos(&mut c, "CampCenter", s.camp_center);
            put_pos(&mut c, "GuardPos", s.guard_pos);
            Ok(c)
        },
        decode: |c| {
            Ok(Saved {
                camp_center: get_pos(c, "CampCenter"),
                guard_pos: get_pos(c, "GuardPos"),
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

// ---- Goals and specs ----

fn goals() -> GoalList {
    vec![
        (1, spec::swim()),
        (5, spec::wander_far(0.8)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        // TODO(horizon-api): `RevengeGoal(this, ZombifiedPiglinEntity.class)` ignores zombified
        // piglins; `HurtByTarget` takes no exclusions.
        (1, spec::revenge(false)),
        // The faction predicate is applied in the tick (a player it may not target is dropped).
        (2, spec::target_players(true)),
        (
            3,
            spec::target_species(&["minecraft:iron_golem"], 10, true, false),
        ),
    ]
}

const KEEP: &[&str] = &["GoblinSlowMelee", "GoblinGoHome"];

fn is_orc(kind: &str) -> bool {
    kind.starts_with("dndclasses:orc")
}

fn is_goblin_kind(kind: &str) -> bool {
    kind == WARRIOR || kind == WARLORD
}

/// No friendly fire from the horde's crossbows and axes.
fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    let attacker = e.source.causing;
    if attacker > 0 && BRAINS.contains(e.entity as u32) && ORCS.contains(attacker as u32) {
        e.cancelled = true;
    }
}

/// Orcs in loaded levels (the damage hook can't read an attacker's kind).
static ORCS: Brains<()> = Brains::new();

/// `entity_join_level` / `entity_leave_level` of any entity: keeps [`ORCS`].
pub fn note_entity(id: u32, kind: &str, joined: bool) {
    if is_orc(kind) {
        if joined {
            ORCS.with(id, |_| ());
        } else {
            ORCS.forget(id);
        }
    }
}

pub static WARRIOR_SPEC: MobSpec = MobSpec {
    id: WARRIOR,
    attributes: &[
        ("minecraft:max_health", 50.0),
        ("minecraft:armor", 6.0),
        ("minecraft:knockback_resistance", 0.6),
        ("minecraft:movement_speed", 0.24),
        ("minecraft:attack_damage", 9.0),
        ("minecraft:attack_knockback", 1.0),
        ("minecraft:follow_range", 24.0),
    ],
    xp: 10,
    goals,
    targets,
    keep: KEEP,
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| {
        BRAINS.clear();
        ORCS.clear();
    }),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(WARRIOR, WarriorPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, WARRIOR, std::sync::Arc::new(WarriorVisual))
    }),
    on_incoming: Some(on_incoming),
    ..MobSpec::BASE
};

pub static WARLORD_SPEC: MobSpec = MobSpec {
    id: WARLORD,
    attributes: &[
        ("minecraft:max_health", 250.0),
        ("minecraft:armor", 12.0),
        ("minecraft:armor_toughness", 4.0),
        ("minecraft:knockback_resistance", 0.9),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:attack_damage", 15.0),
        ("minecraft:attack_knockback", 1.5),
        ("minecraft:follow_range", 32.0),
    ],
    xp: 60,
    goals,
    targets,
    keep: KEEP,
    on_join: Some(|host, e, _| {
        if let Some(mob) = host.mob(e) {
            // `cannotDespawn`.
            mob.set_persistence_required(host);
        }
    }),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(WARLORD, WarlordPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, WARLORD, std::sync::Arc::new(WarlordVisual))
    }),
    on_hit: Some(warlord_hit),
    on_incoming: Some(on_incoming),
    on_death: Some(|host, e| WARLORD_FIGHT.on_death(host, e)),
};

/// Boss bar for players near a warlord fighting a player; turns red when it enrages.
pub static WARLORD_FIGHT: BossFight = BossFight {
    range: 48.0,
    phases: &[Phase {
        below: 0.5,
        color: BossBarColor::Red,
        on_enter: enrage,
    }],
    ..BossFight::new(BossBarColor::Yellow, BossBarOverlay::Notched10)
};

fn game_time_of(cx: &GoalContext<'_>) -> i64 {
    let mob = cx.mob().entity();
    mob.level(cx.host())
        .and_then(|l| l.game_time(cx.host()))
        .unwrap_or(0)
}

/// `SlowMeleeAttackGoal`: `MeleeAttackGoal` (speed 1.0, doesn't follow unseen targets) with a
/// slow, telegraphed swing.
struct SlowMelee {
    repath: i32,
}

impl Goal for SlowMelee {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "GoblinSlowMelee"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        let busy = BRAINS.read(mob.entity().id(), |b| b.summon_time >= 0);
        !busy
            && mob
                .target(host)
                .is_some_and(|t| t.alive(host).unwrap_or(false))
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        self.can_use(cx)
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        brain(cx.mob().entity().id(), |b| b.hit_time = -1);
        cx.stop_navigation();
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let mob = cx.mob();
        let me = mob.entity();
        let host = cx.host();
        let Some(target) = mob.target(host) else {
            return;
        };
        let t = target.entity();
        let (Some(a), Some(b)) = (me.position(host), t.position(host)) else {
            return;
        };
        let w = me.dimensions(host).map(|d| d[0]).unwrap_or(0.8);
        let tw = t.dimensions(host).map(|d| d[0]).unwrap_or(0.6);
        // `getSquaredMaxAttackDistance` (1.19.4).
        let reach = (w * 2.0) * (w * 2.0) + tw;
        let d = c::dist_sq(a, b);
        let seen = mob.living().has_line_of_sight(host, t).unwrap_or(false);
        let now = game_time_of(cx);
        if let Some(eye) = t.eye_position(cx.host()) {
            cx.look_at(eye);
        }
        self.repath -= 1;
        if seen && self.repath <= 0 {
            self.repath = 4 + (d.sqrt() as i32).min(10);
            cx.move_to(b, 1.0);
        }
        let in_reach = d <= reach;
        brain(me.id(), |g| {
            if g.hit_time >= 0 {
                if now >= g.hit_time {
                    g.hit_time = -1;
                    if in_reach {
                        g.strike = Some(t.id());
                    }
                }
            } else if in_reach && now >= g.next_attack_time {
                g.next_attack_time = now + ATTACK_INTERVAL;
                g.hit_time = now + WIND_UP;
                g.raise = true;
            }
        });
    }
}

/// `GoToWalkTargetGoal`: walks back into range of its leash (a camp's fire, a warlord's guard
/// spot) after a fight.
struct GoHome;

impl Goal for GoHome {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
    }
    fn name(&self) -> &'static str {
        "GoblinGoHome"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        let Some((home, radius)) = BRAINS.read(mob.entity().id(), |b| b.home) else {
            return false;
        };
        let Some(p) = mob.entity().position(host) else {
            return false;
        };
        let h = [home[0] as f64 + 0.5, home[1] as f64, home[2] as f64 + 0.5];
        mob.target(host).is_none() && c::dist_sq(p, h) > (radius * radius) as f64
    }
    fn start(&mut self, cx: &mut GoalContext<'_>) {
        if let Some((home, _)) = BRAINS.read(cx.mob().entity().id(), |b| b.home) {
            cx.move_to(
                [home[0] as f64 + 0.5, home[1] as f64, home[2] as f64 + 0.5],
                1.0,
            );
        }
    }
}

pub struct WarriorPart;

#[mod_api::horizon_part]
impl EntityPart for WarriorPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, SlowMelee { repath: 0 });
        goals.add_goal(4, GoHome);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        warrior_tick(host, event.entity);
    }
}

pub struct WarlordPart;

#[mod_api::horizon_part]
impl EntityPart for WarlordPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, SlowMelee { repath: 0 });
        goals.add_goal(4, GoHome);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        warrior_tick(host, me);
        if !c::is_alive(host, me) {
            return;
        }
        warlord_tick(host, me);
        WARLORD_FIGHT.tick(host, me);
    }
}

// ---- Warrior ----

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    let saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    let warlord = me.kind(host).is_some_and(|k| k.id(host) == WARLORD);
    // A structure warlord's guard spot (set by `structures::spawn_at`) is its post.
    let guard = saved.guard_pos.or_else(|| {
        if warlord {
            structures::home(host, me)
        } else {
            None
        }
    });
    let home = match (saved.camp_center, guard) {
        (Some(camp), _) => Some((camp, CAMP_ROAM)),
        (None, Some(g)) => Some((g, GUARD_RADIUS)),
        _ => None,
    };
    if let (Some((at, radius)), Some(mob)) = (home, host.mob(me)) {
        mob.restrict_to(host, at, radius);
    }
    if guard.is_some() && saved.guard_pos.is_none() {
        let _ = SAVED.set(
            host,
            Holder::Entity(me.id()),
            Saved {
                guard_pos: guard,
                ..saved
            },
        );
    }
    // TODO(merge): world — `findOldCamp` (camps generated before `CampCenter` was saved) needs
    // `GoblinCampLaw.campCenterNear`.
    brain(me.id(), |b| {
        b.loaded = true;
        b.camp_center = saved.camp_center;
        b.home = home;
    });
}

fn warrior_tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !brain(me.id(), |b| b.loaded) {
        load(host, me);
    }
    let (raise, strike) = brain(me.id(), |b| (std::mem::take(&mut b.raise), b.strike.take()));
    if raise {
        let _ = sync::trigger(host, me, "attack");
    }
    let Some(mob) = host.mob(me) else {
        return;
    };
    if let Some(victim) = strike.and_then(|id| host.entity(id)) {
        mob.living().swing(host, Hand::Main, false);
        mob.attack(host, LivingRef::new(victim));
    }
    let Some(target) = mob.target(host) else {
        return;
    };
    let t = target.entity();
    let kind = t.kind(host).map(|k| k.id(host)).unwrap_or_default();
    // Allied with the Bloodtusk Horde: goblins never go for orcs.
    if is_orc(&kind) {
        mob.set_target(host, None);
        return;
    }
    let Some(player) = c::as_player(host, t) else {
        return;
    };
    let age = me.tick_count(host).unwrap_or(0) as i64;
    let provoked = brain(me.id(), |b| match b.grudge {
        Some((uuid, until)) if uuid == player.uuid() && age < until => {
            // A camp grudge lasts while the fight does.
            b.grudge = Some((uuid, age + CAMP_GRUDGE_TICKS));
            true
        }
        _ => false,
    });
    // Stand down if the player's standing changed mid-fight (a quest or /rep made peace); a new
    // target is checked every tick in place of the Java `setTarget` override.
    if !provoked && age % 20 == 0 && !faction::goblin_may_target(host, me, player, true) {
        mob.set_target(host, None);
    }
}

/// Garrisons a goblin at a camp: it stays within [`CAMP_ROAM`] blocks of `center` (the fire)
/// unless it's chasing something (for the world package's goblin camps).
pub fn set_camp_center(host: &mut dyn ServerHost, goblin: EntityRef, center: [i32; 3]) {
    let saved = SAVED
        .get(host, Holder::Entity(goblin.id()))
        .unwrap_or_default();
    let _ = SAVED.set(
        host,
        Holder::Entity(goblin.id()),
        Saved {
            camp_center: Some(center),
            ..saved
        },
    );
    if let Some(mob) = host.mob(goblin) {
        mob.restrict_to(host, center, CAMP_ROAM);
    }
    brain(goblin.id(), |b| {
        b.camp_center = Some(center);
        b.home = Some((center, CAMP_ROAM));
    });
}

pub fn camp_center(goblin: u32) -> Option<[i32; 3]> {
    BRAINS.read(goblin, |b| b.camp_center)
}

/// This goblin saw (or heard) `player` open the camp chief's chest: it goes for them whatever
/// their standing, for [`CAMP_GRUDGE_TICKS`] after it last had them as its target.
pub fn provoke_by_theft(host: &mut dyn ServerHost, goblin: EntityRef, player: mod_api::PlayerRef) {
    let age = goblin.tick_count(host).unwrap_or(0) as i64;
    brain(goblin.id(), |b| {
        b.grudge = Some((player.uuid(), age + CAMP_GRUDGE_TICKS))
    });
    if let Some(mob) = host.mob(goblin) {
        if let Some(eye) = player.entity().eye_position(host) {
            mob.look_at(host, eye);
        }
        mob.set_target(host, Some(LivingRef::new(player.entity())));
    }
}

/// Java `Provokable.provokedBy`, for the faction package.
pub fn provoked_by(host: &mut dyn ServerHost, goblin: EntityRef, player: u128) -> bool {
    let age = goblin.tick_count(host).unwrap_or(0) as i64;
    BRAINS.read(goblin.id(), |b| {
        b.grudge
            .is_some_and(|(u, until)| u == player && age < until)
    })
}

// ---- Warlord ----

fn is_enraged(me: u32) -> bool {
    boss::phase(me) >= 1
}

fn warlord_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let now = c::game_time(host, me);
    let Some(mob) = host.mob(me) else {
        return;
    };
    let target = mob.target(host).map(|t| t.entity());

    // Idle goblins nearby rally to their warlord.
    let rally = brain(me.id(), |b| std::mem::take(&mut b.rally));
    let attackers: Vec<EntityRef> = rally.into_iter().filter_map(|id| host.entity(id)).collect();
    for attacker in attackers {
        let kind = attacker.kind(host).map(|k| k.id(host)).unwrap_or_default();
        if is_goblin_kind(&kind) || host.living(attacker).is_none() {
            continue;
        }
        for goblin in nearby_goblins(host, me) {
            if let Some(g) = host.mob(goblin)
                && g.target(host).is_none()
            {
                g.set_target(host, Some(LivingRef::new(attacker)));
            }
        }
    }

    let summon_time = brain(me.id(), |b| b.summon_time);
    if summon_time >= 0 {
        // Stand still and roar until the wave arrives.
        mob.stop(host);
        if let Some(eye) = target.and_then(|t| t.eye_position(host)) {
            mob.look_at(host, eye);
        }
        if now >= summon_time {
            brain(me.id(), |b| b.summon_time = -1);
            summon_wave(host, me, target);
        }
        return;
    }
    let Some(t) = target.filter(|t| c::is_alive(host, *t)) else {
        return;
    };
    let (next_summon, next_scan) = brain(me.id(), |b| (b.next_summon_time, b.next_goblin_scan));
    if now < next_summon || now < next_scan {
        return;
    }
    brain(me.id(), |b| b.next_goblin_scan = now + GOBLIN_SCAN_INTERVAL);
    let enraged = is_enraged(me.id());
    let cap = if enraged {
        ENRAGED_MAX_MINIONS
    } else {
        MAX_MINIONS
    };
    if nearby_goblins(host, me).len() >= cap {
        return;
    }
    brain(me.id(), |b| {
        b.pending_wave = if enraged {
            ENRAGED_WAVE_SIZE
        } else {
            WAVE_SIZE
        };
        b.summon_time = now + WARCRY_WIND_UP;
        b.next_summon_time = now
            + if enraged {
                ENRAGED_SUMMON_COOLDOWN
            } else {
                SUMMON_COOLDOWN
            };
    });
    let _ = sync::trigger(host, me, "warcry");
    c::sound(host, me, "minecraft:entity.ravager.roar", 2.0, 1.3);
    c::log_action(host, me, "warcry", Some(t));
}

/// Living Goblin Warriors round the warlord, whether it summoned them or they live here.
fn nearby_goblins(host: &mut dyn ServerHost, me: EntityRef) -> Vec<EntityRef> {
    let p = c::pos(host, me);
    let r = MINION_RANGE;
    c::living_in(
        host,
        me,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    )
    .into_iter()
    .filter(|e| e.id() != me.id() && e.kind(host).is_some_and(|k| k.id(host) == WARRIOR))
    .collect()
}

/// Below half health: hits harder, moves faster and calls bigger waves.
fn enrage(host: &mut dyn ServerHost, me: EntityRef) {
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    c::log_action(host, me, "enrage", target);
    let living = LivingRef::new(me);
    for (attribute, id, amount, op) in [
        (
            "minecraft:movement_speed",
            ENRAGE_SPEED_ID,
            0.25,
            AttributeOperation::AddMultipliedBase,
        ),
        (
            "minecraft:attack_damage",
            ENRAGE_DAMAGE_ID,
            5.0,
            AttributeOperation::AddValue,
        ),
    ] {
        let Ok(id) = Identifier::parse(id) else {
            continue;
        };
        let has = living
            .attribute_modifiers(host, attribute)
            .is_some_and(|m| m.iter().any(|m| m.id == id));
        if !has {
            living.add_attribute_modifier(
                host,
                attribute,
                AttributeModifier::new(id, amount, op),
                ModifierLifetime::Permanent,
            );
        }
    }
    c::sound(host, me, "minecraft:entity.piglin_brute.angry", 2.0, 0.8);
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.9);
    c::particles(
        host,
        me,
        "minecraft:angry_villager",
        [p[0], y, p[2]],
        6,
        [0.6, 0.4, 0.6],
        0.0,
    );
    // Answer the first big wound with a wave straight away.
    let now = c::game_time(host, me);
    brain(me.id(), |b| b.next_summon_time = now);
}

fn summon_wave(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    let wave = brain(me.id(), |b| b.pending_wave);
    c::log_action(host, me, &format!("summon {wave} warriors"), target);
    let Some(level) = me.level(host) else {
        return;
    };
    let at = c::pos(host, me);
    for _ in 0..wave {
        // Goblin Warrior box: 0.8 x 1.5.
        let Some(spot) = c::standing_room(host, level, at, 2.5, 4.5, 12, 1, 2, 0.4, 1.5) else {
            continue;
        };
        let Some(minion) = level.spawn_mob(host, WARRIOR, spot, SpawnReason::MobSummoned) else {
            continue;
        };
        minion.set_rotation(host, c::rand_f32() * 360.0, 0.0);
        minions::mark(host, minion);
        if let (Some(t), Some(m)) = (target.filter(|t| c::is_alive(host, *t)), host.mob(minion)) {
            m.set_target(host, Some(LivingRef::new(t)));
        }
        let mid = c::body_y(host, minion, 0.5);
        c::particles(
            host,
            minion,
            "minecraft:large_smoke",
            [spot[0], mid, spot[2]],
            15,
            [0.4, 0.6, 0.4],
            0.02,
        );
        c::particles(
            host,
            minion,
            "minecraft:flame",
            [spot[0], spot[1] + 0.1, spot[2]],
            10,
            [0.4, 0.1, 0.4],
            0.02,
        );
    }
    c::sound(host, me, "minecraft:entity.evoker.cast_spell", 1.5, 0.6);
}

/// The warlord took a hit: idle goblins nearby rally against a non-goblin attacker.
fn warlord_hit(hit: Hit<'_>) {
    if hit.attacker == 0 || hit.attacker == hit.victim || !BRAINS.contains(hit.victim) {
        return;
    }
    // Only the warlord rallies; warriors' brains have no fight (checked in the tick by kind).
    if boss::is_boss(hit.victim) {
        BRAINS.with(hit.victim, |b| b.rally.push(hit.attacker));
    }
}

/// Whether a damage source's attacker kind should be ignored by the rally (another goblin).
pub fn is_goblin(kind: &str) -> bool {
    is_goblin_kind(kind)
}

// ---- Client ----

struct WarriorVisual;

impl GeoVisual for WarriorVisual {
    fn asset(&self) -> &'static str {
        "goblin_warrior"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/goblin_warrior"
    }
    fn turns_head(&self) -> bool {
        true
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.moving { "walk" } else { "idle" })
    }
}

struct WarlordVisual;

impl GeoVisual for WarlordVisual {
    fn asset(&self) -> &'static str {
        "goblin_warlord"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/goblin_warlord"
    }
    /// The Goblin Warrior's model with a crown, scaled to match the larger hitbox.
    fn scale(&self) -> f32 {
        1.4
    }
    fn turns_head(&self) -> bool {
        true
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.moving { "walk" } else { "idle" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orcs_are_allies_and_goblins_are_kin() {
        assert!(is_orc("dndclasses:orc_warrior"));
        assert!(is_orc("dndclasses:orc_war_chief"));
        assert!(!is_orc("minecraft:zombie"));
        assert!(is_goblin(WARLORD) && is_goblin(WARRIOR));
    }

    #[test]
    fn saved_positions_round_trip() {
        let mut c = Compound::new();
        put_pos(&mut c, "GuardPos", Some([1, -64, 30]));
        assert_eq!(get_pos(&c, "GuardPos"), Some([1, -64, 30]));
        assert_eq!(get_pos(&c, "CampCenter"), None);
    }
}
