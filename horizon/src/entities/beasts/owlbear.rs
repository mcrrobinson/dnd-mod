//! Owlbear (Java `OwlbearEntity`, `OwlbearChargeGoal`, `OwlbearModel`/`OwlbearRenderer`).
//!
//! A hostile bear with an owl's head. Besides its claw swipes it charges from a few blocks off
//! (roar, wind-up, a straight rush that bowls over the first thing it hits, or a stun when it
//! runs into a wall) and turns some swipes into a bear hug that pins and crushes its victim.
//!
//! The goals claim the mob's controls as the Java goals did; the world writes they made (velocity,
//! damage, particles) happen in the part's tick, which has a server host.

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, GeneralEntityTickEvent, Goal,
    GoalContext, GoalFlags, GoalRegistrar, Holder, LivingRef, ServerHost,
};

use crate::core::{Ability, nbt};
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::interop::d20::{self, Condition, SaveContext};

pub const ID: &str = "dndclasses:owlbear";

/// Tag for a furious owlbear (a dungeon champion, the Goblin Warren's Grimclaw): below half health
/// it charges every [`FURY_CHARGE_COOLDOWN`] ticks instead of [`CHARGE_COOLDOWN`].
pub const FURY_TAG: &str = "dndclasses.owlbear_fury";
pub const CHARGE_COOLDOWN: i64 = 120;
pub const FURY_CHARGE_COOLDOWN: i64 = 80;

// Bear hug
const HUG_CHANCE: f32 = 0.35;
const HUG_TICKS: i32 = 60;
const HUG_CRUSH_INTERVAL: i32 = 10;
const HUG_CRUSH_DAMAGE: f32 = 3.0;
/// Damage the hugged victim must deal to break free (also shown by a natural 20 Study).
pub const HUG_BREAK_DAMAGE: f32 = 6.0;
const HUG_COOLDOWN: i64 = 160;
/// Targets wider than this (other big mobs) can't be hugged.
const HUG_MAX_WIDTH: f64 = 1.5;

// Charge (`OwlbearChargeGoal`)
const MIN_RANGE: f64 = 5.0;
const MAX_RANGE: f64 = 16.0;
const WINDUP_TICKS: i32 = 20;
const MAX_CHARGE_TICKS: i32 = 30;
const CHARGE_SPEED: f64 = 0.65;
const DAMAGE_MULTIPLIER: f32 = 1.5;
const KNOCKBACK: f64 = 1.5;
const STUN_TICKS: i32 = 50;
/// How long a failed STR save against the charge leaves the target Prone.
pub const PRONE_TICKS: i32 = 60;

// Saves (`GrabSaves`)
pub const OWLBEAR_HUG_DC: i32 = 13;
pub const OWLBEAR_CHARGE_DC: i32 = 13;
const HUG_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.owlbear_hug",
    effect_key: "save.dndclasses.effect.owlbear_hug",
    source: None,
    tags: &["grapple"],
};
const CHARGE_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.owlbear_charge",
    effect_key: "save.dndclasses.effect.owlbear_charge",
    source: None,
    tags: &["grapple"],
};

/// Synced state bits (the Java's tracked `CHARGING` and `HUGGING`).
pub const FLAG_CHARGING: u32 = 1;
pub const FLAG_HUGGING: u32 = 2;

const SWIPES: [&str; 2] = ["swipe", "swipe_left"];
const ROAR: &str = "roar";

#[derive(Clone, Debug, Default)]
struct Charge {
    ticks: i32,
    direction: [f64; 3],
    last_pos: Option<[f64; 3]>,
    done: bool,
    /// The goal stopped: clean up next tick (`OwlbearChargeGoal.stop`).
    stopped: bool,
    started: bool,
}

#[derive(Clone, Debug, Default)]
struct Owlbear {
    loaded: bool,
    hugged: Option<EntityRef>,
    hug_ticks: i32,
    hug_damage_taken: f32,
    next_hug_time: i64,
    /// Chance a claw hit becomes a hug (`HugChance` in NBT; 1.0 forces hugs for tests).
    hug_chance: f32,
    stun_ticks: i32,
    charge: Option<Charge>,
    next_charge_time: i64,
    /// Claw hits that landed since the last tick (`tryAttack` returning true), by victim id.
    hits: Vec<u32>,
    /// The hugged victim dealt enough damage back.
    break_free: bool,
    saved: (i32, f32),
}

static BRAINS: Brains<Owlbear> = Brains::new();

/// What the Java wrote to NBT: `StunTicks` and `HugChance`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Saved {
    stun_ticks: i32,
    hug_chance: f32,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "owlbear",
    default: || Saved {
        stun_ticks: 0,
        hug_chance: HUG_CHANCE,
    },
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            nbt::put_int(&mut c, "StunTicks", s.stun_ticks);
            c.insert(
                "HugChance".into(),
                mod_api::Tag::Float(s.hug_chance.to_bits()),
            );
            Ok(c)
        },
        decode: |c| {
            let hug_chance = match c.get(&"HugChance".into()) {
                Some(mod_api::Tag::Float(f)) => f32::from_bits(*f),
                _ => HUG_CHANCE,
            };
            Ok(Saved {
                stun_ticks: nbt::int_or(c, "StunTicks", 0),
                hug_chance,
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

fn goals() -> GoalList {
    vec![
        (0, spec::swim()),
        (3, spec::melee(1.2, true)),
        (5, spec::wander_far(0.8)),
        (6, spec::look_at_player(10.0)),
        (7, spec::look_around()),
    ]
}

/// Animals a hungry owlbear goes after: `AnimalEntity`s no wider than [`HUG_MAX_WIDTH`].
const PREY: &[&str] = &[
    "minecraft:cow",
    "minecraft:pig",
    "minecraft:sheep",
    "minecraft:chicken",
    "minecraft:rabbit",
    "minecraft:goat",
    "minecraft:fox",
    "minecraft:llama",
    "minecraft:horse",
    "minecraft:donkey",
    "minecraft:mule",
    "minecraft:mooshroom",
    "minecraft:wolf",
    "minecraft:cat",
    "minecraft:ocelot",
    "minecraft:panda",
    "minecraft:polar_bear",
    "minecraft:turtle",
    "minecraft:armadillo",
    "minecraft:frog",
];

fn targets() -> GoalList {
    vec![
        (1, spec::revenge(false)),
        (2, spec::target_players(true)),
        (3, spec::target_species(spec::MERCHANTS, 10, true, false)),
        // Hungry: livestock and deer-sized game too, but only now and then (1 in 40).
        (4, spec::target_species(PREY, 40, true, false)),
    ]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 50.0),
        ("minecraft:armor", 4.0),
        ("minecraft:knockback_resistance", 0.6),
        ("minecraft:movement_speed", 0.27),
        ("minecraft:attack_damage", 8.0),
        ("minecraft:attack_knockback", 0.5),
        ("minecraft:follow_range", 24.0),
        // `setStepHeight(1.0F)`: the charge carries it over roots and single blocks.
        ("minecraft:step_height", 1.0),
    ],
    xp: 15,
    goals,
    targets,
    keep: &["OwlbearHoldStill", "OwlbearCharge"],
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, OwlbearPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(OwlbearVisual))
    }),
    on_hit: Some(|h| on_damage(h.victim, h.attacker, h.damage_type, h.amount)),
    on_incoming: Some(|_, e| {
        let attacker = e.source.causing;
        if attacker > 0
            && e.source.damage_type == "minecraft:mob_attack"
            && refuses_attack(attacker as u32)
        {
            e.cancelled = true;
        }
    }),
    on_death: Some(on_death),
    ..MobSpec::BASE
};

// ---- Goals ----

fn game_time_of(cx: &GoalContext<'_>) -> i64 {
    let mob = cx.mob().entity();
    mob.level(cx.host())
        .and_then(|l| l.game_time(cx.host()))
        .unwrap_or(0)
}

/// Keeps the owlbear rooted while it's hugging something or stunned.
struct HoldStill;

impl Goal for HoldStill {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
            .union(GoalFlags::JUMP)
            .union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "OwlbearHoldStill"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let id = cx.mob().entity().id();
        BRAINS.read(id, |b| b.hugged.is_some() || b.stun_ticks > 0)
    }
    fn start(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        // The horizontal velocity is zeroed in the part's tick, which can write it.
        cx.stop_navigation();
    }
}

/// `OwlbearChargeGoal`: decides when to charge and holds the controls while it runs.
struct ChargeGoal;

impl Goal for ChargeGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
            .union(GoalFlags::LOOK)
            .union(GoalFlags::JUMP)
    }
    fn name(&self) -> &'static str {
        "OwlbearCharge"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let me = mob.entity();
        let now = game_time_of(cx);
        let host = cx.host();
        let (busy, next) = BRAINS.read(me.id(), |b| {
            (
                b.hugged.is_some() || b.stun_ticks > 0 || b.charge.is_some(),
                b.next_charge_time,
            )
        });
        if now < next || busy || !me.on_ground(host).unwrap_or(false) {
            return false;
        }
        let Some(target) = mob.target(host) else {
            return false;
        };
        if !target.alive(host).unwrap_or(false)
            || !mob
                .living()
                .has_line_of_sight(host, target.entity())
                .unwrap_or(false)
        {
            return false;
        }
        let (Some(a), Some(b)) = (me.position(host), target.entity().position(host)) else {
            return false;
        };
        let d = c::dist_sq(a, b);
        (MIN_RANGE * MIN_RANGE..=MAX_RANGE * MAX_RANGE).contains(&d) && (b[1] - a[1]).abs() < 3.0
    }
    fn start(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
        BRAINS.with(cx.mob().entity().id(), |b| {
            b.charge = Some(Charge::default())
        });
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |b| {
            b.charge.as_ref().is_some_and(|c| !c.done && !c.stopped)
                && b.hugged.is_none()
                && b.stun_ticks <= 0
        })
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let mob = cx.mob();
        let winding = BRAINS.read(mob.entity().id(), |b| {
            b.charge.as_ref().is_some_and(|c| c.ticks < WINDUP_TICKS)
        });
        if winding {
            cx.stop_navigation();
            if let Some(target) = mob.target(cx.host())
                && let Some(eye) = target.entity().eye_position(cx.host())
            {
                cx.look_at(eye);
            }
        }
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        BRAINS.with(cx.mob().entity().id(), |b| {
            if let Some(c) = b.charge.as_mut() {
                c.stopped = true;
            }
        });
    }
}

// ---- The part ----

pub struct OwlbearPart;

#[mod_api::horizon_part]
impl EntityPart for OwlbearPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(1, HoldStill);
        goals.add_goal(2, ChargeGoal);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
    }
}

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    if BRAINS.read(me.id(), |b| b.loaded) {
        return;
    }
    let saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or(Saved {
        stun_ticks: 0,
        hug_chance: HUG_CHANCE,
    });
    BRAINS.with(me.id(), |b| {
        b.loaded = true;
        b.stun_ticks = saved.stun_ticks;
        b.hug_chance = saved.hug_chance;
        b.saved = (saved.stun_ticks, saved.hug_chance);
    });
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let (now, before) = BRAINS.read(me.id(), |b| ((b.stun_ticks, b.hug_chance), b.saved));
    // Write on a stun starting or ending, not every tick of it.
    if (now.0 > 0) != (before.0 > 0) || now.1 != before.1 {
        let _ = SAVED.set(
            host,
            Holder::Entity(me.id()),
            Saved {
                stun_ticks: now.0,
                hug_chance: now.1,
            },
        );
        BRAINS.with(me.id(), |b| b.saved = now);
    }
}

/// `chargeCooldown()`: shorter for a furious owlbear below half health.
fn charge_cooldown(host: &mut dyn ServerHost, me: EntityRef) -> i64 {
    let furious = me
        .tags(host)
        .unwrap_or_default()
        .iter()
        .any(|t| t == FURY_TAG);
    let living = LivingRef::new(me);
    let low = living.health(host).unwrap_or(0.0) < living.max_health(host).unwrap_or(0.0) * 0.5;
    if furious && low {
        FURY_CHARGE_COOLDOWN
    } else {
        CHARGE_COOLDOWN
    }
}

pub fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !c::is_alive(host, me) {
        return;
    }
    load(host, me);
    let hits = BRAINS.with(me.id(), |b| std::mem::take(&mut b.hits));
    for victim in hits {
        if let Some(v) = host.entity(victim) {
            on_claw_hit(host, me, v);
        }
    }
    tick_charge(host, me);
    if BRAINS.read(me.id(), |b| b.break_free) {
        BRAINS.with(me.id(), |b| b.break_free = false);
        end_hug(host, me);
    }
    if BRAINS.read(me.id(), |b| b.hugged.is_some()) {
        tick_hug(host, me);
    }
    let (stunned, hugging) = BRAINS.read(me.id(), |b| (b.stun_ticks > 0, b.hugged.is_some()));
    if stunned {
        BRAINS.with(me.id(), |b| b.stun_ticks -= 1);
        if me.tick_count(host).unwrap_or(0) % 5 == 0 {
            let p = c::pos(host, me);
            let y = c::eye_y(host, me) + 0.4;
            c::particles(
                host,
                me,
                "minecraft:crit",
                [p[0], y, p[2]],
                2,
                [0.4, 0.1, 0.4],
                0.0,
            );
        }
    }
    if stunned || hugging {
        // HoldStillGoal.tick: no sliding while rooted.
        let v = me.velocity(host).unwrap_or([0.0; 3]);
        me.set_velocity(host, [0.0, v[1], 0.0]);
    }
    save(host, me);
}

/// Dazed after charging head first into a wall: it can't move or attack for a while.
fn stun(host: &mut dyn ServerHost, me: EntityRef, ticks: i32) {
    BRAINS.with(me.id(), |b| b.stun_ticks = ticks);
    if let Some(mob) = host.mob(me) {
        mob.stop(host);
    }
    c::sound(host, me, "minecraft:entity.ravager.stunned", 1.0, 0.9);
}

// ---- Charge ----

fn tick_charge(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(mut charge) = BRAINS.read(me.id(), |b| b.charge.clone()) else {
        return;
    };
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    if charge.stopped {
        // OwlbearChargeGoal.stop
        let _ = sync::set_flag(host, me, FLAG_CHARGING, false);
        let v = me.velocity(host).unwrap_or([0.0; 3]);
        me.set_velocity(host, [v[0] * 0.3, v[1], v[2] * 0.3]);
        let next = c::game_time(host, me) + charge_cooldown(host, me);
        BRAINS.with(me.id(), |b| {
            b.charge = None;
            b.next_charge_time = next;
        });
        return;
    }
    if charge.done {
        return;
    }
    if !charge.started {
        // OwlbearChargeGoal.start
        charge.started = true;
        let _ = sync::trigger(host, me, ROAR);
        c::sound(host, me, "minecraft:entity.polar_bear.warning", 2.0, 0.6);
        let cooldown = charge_cooldown(host, me);
        c::log_action(host, me, &format!("charge (cooldown {cooldown})"), target);
    }
    charge.ticks += 1;
    if charge.ticks <= WINDUP_TICKS {
        wind_up(host, me, target, &mut charge);
    } else {
        rush(host, me, target, &mut charge);
    }
    BRAINS.with(me.id(), |b| {
        if let Some(stored) = b.charge.as_mut() {
            let stopped = stored.stopped;
            *stored = charge;
            stored.stopped |= stopped;
        }
    });
}

fn wind_up(
    host: &mut dyn ServerHost,
    me: EntityRef,
    target: Option<EntityRef>,
    charge: &mut Charge,
) {
    let Some(target) = target.filter(|t| c::is_alive(host, *t)) else {
        charge.done = true;
        return;
    };
    if let Some(mob) = host.mob(me) {
        mob.stop(host);
        if let Some(eye) = target.eye_position(host) {
            mob.look_at(host, eye);
        }
    }
    let to = c::pos(host, target);
    c::face_towards(host, me, to);
    let p = c::pos(host, me);
    if charge.ticks % 5 == 0 {
        // Pawing the ground.
        c::block_particles_below(host, me, [p[0], p[1] + 0.1, p[2]], 8, [0.5, 0.05, 0.5], 0.1);
    }
    if charge.ticks == WINDUP_TICKS {
        let (dx, dz) = (to[0] - p[0], to[2] - p[2]);
        let len_sq = dx * dx + dz * dz;
        if len_sq < 1.0e-4 {
            charge.done = true;
            return;
        }
        let len = len_sq.sqrt();
        charge.direction = [dx / len, 0.0, dz / len];
        let _ = sync::set_flag(host, me, FLAG_CHARGING, true);
        c::sound(host, me, "minecraft:entity.ravager.roar", 1.5, 1.1);
    }
}

fn rush(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>, charge: &mut Charge) {
    if charge.ticks > WINDUP_TICKS + MAX_CHARGE_TICKS {
        charge.done = true;
        return;
    }
    let p = c::pos(host, me);
    let dir = charge.direction;
    c::face_towards(host, me, [p[0] + dir[0], p[1], p[2] + dir[2]]);
    let v = me.velocity(host).unwrap_or([0.0; 3]);
    me.set_velocity(host, [dir[0] * CHARGE_SPEED, v[1], dir[2] * CHARGE_SPEED]);

    // Anything in its path: the target, or any other living thing that's not an owlbear.
    let (lo, hi) = c::box_grown(host, me, 0.4);
    let my_kind = me.kind(host);
    for hit in c::living_in(host, me, lo, hi) {
        if hit == me || !c::is_alive(host, hit) || hit.kind(host) == my_kind {
            continue;
        }
        // TODO(horizon-api): `isTeammate` (scoreboard teams) has no read; only the target and
        // non-owlbears are told apart.
        let _ = target;
        ram(host, me, hit, dir);
        charge.done = true;
        return;
    }

    // `horizontalCollision`: the rush made almost no headway since last tick.
    // TODO(horizon-api): no read of `Entity.horizontalCollision`; the stalled distance stands in.
    let stalled = charge.last_pos.is_some_and(|last| {
        ((p[0] - last[0]).powi(2) + (p[2] - last[2]).powi(2)).sqrt() < CHARGE_SPEED * 0.25
    });
    charge.last_pos = Some(p);
    if stalled && charge.ticks > WINDUP_TICKS + 2 {
        // Head first into a tree or wall.
        c::sound(host, me, "minecraft:entity.generic.big_fall", 1.5, 0.6);
        let eye = c::eye_y(host, me);
        c::particles(
            host,
            me,
            "minecraft:poof",
            [p[0], eye, p[2]],
            10,
            [0.5, 0.3, 0.5],
            0.02,
        );
        stun(host, me, STUN_TICKS);
        charge.done = true;
    }
}

fn ram(host: &mut dyn ServerHost, me: EntityRef, hit: EntityRef, dir: [f64; 3]) {
    let damage = LivingRef::new(me)
        .attribute_value(host, "minecraft:attack_damage")
        .unwrap_or(8.0) as f32
        * DAMAGE_MULTIPLIER;
    let before = hit.velocity(host).unwrap_or([0.0; 3]);
    if hit.hurt(host, "minecraft:mob_attack", damage, Some(me), Some(me)) == Some(true) {
        let save = d20::roll_save(
            host,
            hit,
            Ability::Str,
            OWLBEAR_CHARGE_DC,
            SaveContext {
                source: Some(me),
                ..CHARGE_SAVE
            },
        );
        if save.succeeded {
            // Stands their ground: full damage, but not thrown (undo the hurt's own knockback too).
            hit.set_velocity(host, before);
            let name = hit.name(host).unwrap_or_default();
            log::info!("[Grapple] {name} stands firm against the owlbear's charge");
        } else {
            c::knockback(host, hit, KNOCKBACK, -dir[0], -dir[2]);
            c::add_velocity(host, hit, [0.0, 0.4, 0.0]);
            // Bowled over: Prone (players stand again with jump).
            d20::apply_condition(host, hit, Condition::Prone, Some(me), "charge", PRONE_TICKS);
        }
    }
    c::sound(host, me, "minecraft:entity.ravager.attack", 1.5, 0.8);
    let _ = sync::trigger(host, me, "swipe");
}

// ---- Bear hug ----

/// `tryAttack` after `super.tryAttack` landed: the swipe animation and the hug roll.
fn on_claw_hit(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    let swipe = SWIPES[c::rand_int(SWIPES.len() as i32) as usize];
    let _ = sync::trigger(host, me, swipe);
    if !c::is_alive(host, victim) || !can_hug(host, me, victim) {
        return;
    }
    let chance = BRAINS.read(me.id(), |b| b.hug_chance);
    if c::rand_f32() >= chance {
        return;
    }
    let save = d20::roll_save(
        host,
        victim,
        Ability::Str,
        OWLBEAR_HUG_DC,
        SaveContext {
            source: Some(me),
            ..HUG_SAVE
        },
    );
    if save.succeeded {
        // Shrugs off the arms: just the swipe. Wait out the cooldown before the next try.
        let name = victim.name(host).unwrap_or_default();
        log::info!("[Grapple] {name} resists the owlbear's hug");
        let next = c::game_time(host, me) + HUG_COOLDOWN;
        BRAINS.with(me.id(), |b| b.next_hug_time = next);
    } else {
        start_hug(host, me, victim);
    }
}

fn can_hug(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) -> bool {
    let now = c::game_time(host, me);
    now >= BRAINS.read(me.id(), |b| b.next_hug_time)
        && c::width(host, target) <= HUG_MAX_WIDTH
        && !target.is_passenger(host).unwrap_or(false)
        && !c::is_untouchable_player(host, target)
}

fn start_hug(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    BRAINS.with(me.id(), |b| {
        b.hugged = Some(target);
        b.hug_ticks = HUG_TICKS;
        b.hug_damage_taken = 0.0;
    });
    c::log_action(host, me, "bear hug", Some(target));
    let _ = sync::set_flag(host, me, FLAG_HUGGING, true);
    if let Some(mob) = host.mob(me) {
        mob.stop(host);
    }
    let name = target.name(host).unwrap_or_default();
    log::info!("[Grapple] the owlbear hugs {name}");
    d20::grapple_hold(
        host,
        target,
        me,
        OWLBEAR_HUG_DC,
        "grapple.dndclasses.owlbear",
    );
    c::sound(host, me, "minecraft:entity.polar_bear.warning", 1.5, 0.8);
}

fn end_hug(host: &mut dyn ServerHost, me: EntityRef) {
    let target = BRAINS.with(me.id(), |b| {
        b.hug_ticks = 0;
        b.hugged.take()
    });
    if let Some(t) = target {
        d20::grapple_release(host, t, me);
    }
    let _ = sync::set_flag(host, me, FLAG_HUGGING, false);
    let next = c::game_time(host, me) + HUG_COOLDOWN;
    BRAINS.with(me.id(), |b| b.next_hug_time = next);
    if let Some(t) = target.filter(|t| c::is_alive(host, *t)) {
        // Tossed aside.
        let (tp, mp) = (c::pos(host, t), c::pos(host, me));
        let (ax, az) = (tp[0] - mp[0], tp[2] - mp[2]);
        let len_sq = ax * ax + az * az;
        if len_sq > 1.0e-4 {
            let len = len_sq.sqrt();
            c::knockback(host, t, 0.6, -ax / len, -az / len);
        }
    }
}

/// Pins the hugged target just in front of the owlbear and crushes it every so often.
fn tick_hug(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(target) = BRAINS.read(me.id(), |b| b.hugged) else {
        return;
    };
    let same_level = target.level(host).is_some() && target.level(host) == me.level(host);
    let (tp, mp) = (c::pos(host, target), c::pos(host, me));
    let ticks = BRAINS.with(me.id(), |b| {
        b.hug_ticks -= 1;
        b.hug_ticks
    });
    if !c::is_alive(host, target)
        || !same_level
        || c::dist_sq(tp, mp) > 16.0
        || ticks <= 0
        || c::is_untouchable_player(host, target)
    {
        end_hug(host, me);
        return;
    }
    if let (Some(mob), Some(eye)) = (host.mob(me), target.eye_position(host)) {
        mob.look_at(host, eye);
    }
    let yaw = me.body_yaw(host).unwrap_or(0.0).to_radians() as f64;
    // The model reaches further forward than the hitbox: hold the target at the end of its arms.
    let reach = c::width(host, me) / 2.0 + c::width(host, target) / 2.0 + 0.6;
    let hold = [
        mp[0] - yaw.sin() * reach,
        mp[1] + 0.3,
        mp[2] + yaw.cos() * reach,
    ];
    let pull = [hold[0] - tp[0], hold[1] - tp[1], hold[2] - tp[2]];
    let v = target.velocity(host).unwrap_or([0.0; 3]);
    target.set_velocity(
        host,
        [pull[0] * 0.5, v[1].min(0.0) + pull[1] * 0.3, pull[2] * 0.5],
    );
    c::effect(host, target, "minecraft:slowness", 10, 6, false, false);

    if ticks % HUG_CRUSH_INTERVAL == 0 {
        target.set_invulnerable_time(host, 0);
        if target.hurt(
            host,
            "minecraft:mob_attack",
            HUG_CRUSH_DAMAGE,
            Some(me),
            Some(me),
        ) == Some(true)
        {
            c::sound(host, me, "minecraft:entity.player.attack.crit", 1.0, 0.6);
            let y = c::body_y(host, target, 0.5);
            c::particles(
                host,
                me,
                "minecraft:damage_indicator",
                [tp[0], y, tp[2]],
                3,
                [0.2; 3],
                0.1,
            );
        }
    }
}

// ---- Hooks the mod root routes here ----

/// A hit landed (`living_damage_post`): `victim` took `amount` from `attacker`.
pub fn on_damage(victim: u32, attacker: u32, damage_type: &str, amount: f32) {
    if BRAINS.contains(attacker) && damage_type == "minecraft:mob_attack" {
        // The melee goal's blow: `tryAttack` returned true. The charge and crush hits come from
        // this module itself and are told apart by not being queued while charging or hugging.
        BRAINS.with(attacker, |b| {
            if b.charge.as_ref().is_none_or(|c| c.ticks <= WINDUP_TICKS) && b.hugged.is_none() {
                b.hits.push(victim);
            }
        });
    }
    if BRAINS.contains(victim) {
        BRAINS.with(victim, |b| {
            if b.hugged.is_some_and(|h| h.id() == attacker) {
                b.hug_damage_taken += amount;
                if b.hug_damage_taken >= HUG_BREAK_DAMAGE {
                    // Fought its way out.
                    b.break_free = true;
                }
            }
        });
    }
}

/// `tryAttack` refuses while stunned or hugging (`living_incoming_damage`): true cancels.
pub fn refuses_attack(attacker: u32) -> bool {
    BRAINS.contains(attacker) && BRAINS.read(attacker, |b| b.stun_ticks > 0 || b.hugged.is_some())
}

/// `Grapple.Holder.breakFree`: the victim struggled free (Athletics or Acrobatics vs the hug DC).
pub fn break_free(holder: u32, victim: u32) {
    if BRAINS.contains(holder) {
        BRAINS.with(holder, |b| {
            if b.hugged.is_some_and(|h| h.id() == victim) {
                b.break_free = true;
            }
        });
    }
}

/// `Grapple.Holder.isHolding`.
pub fn is_holding(holder: u32, victim: u32) -> bool {
    BRAINS.contains(holder) && BRAINS.read(holder, |b| b.hugged.is_some_and(|h| h.id() == victim))
}

/// `onDeath`: lets go of a hug.
pub fn on_death(host: &mut dyn ServerHost, me: EntityRef) {
    if BRAINS.read(me.id(), |b| b.hugged.is_some()) {
        end_hug(host, me);
    }
}

// ---- Client ----

pub struct OwlbearVisual;

impl GeoVisual for OwlbearVisual {
    fn asset(&self) -> &'static str {
        "owlbear"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/owlbear"
    }
    /// The model is about 1.7 blocks tall on all fours; scaled up to fill its 1.9 block hitbox.
    fn scale(&self) -> f32 {
        1.12
    }
    fn turns_head(&self) -> bool {
        true
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(FLAG_HUGGING) {
            "hug"
        } else if view.has(FLAG_CHARGING) {
            "run"
        } else if view.moving {
            "walk"
        } else {
            "idle"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_queue_only_from_the_melee_blow() {
        BRAINS.with(900, |b| b.hug_chance = 1.0);
        on_damage(901, 900, "minecraft:mob_attack", 8.0);
        assert_eq!(BRAINS.read(900, |b| b.hits.clone()), vec![901]);
        BRAINS.with(900, |b| {
            b.hits.clear();
            b.charge = Some(Charge {
                ticks: WINDUP_TICKS + 3,
                ..Charge::default()
            });
        });
        on_damage(901, 900, "minecraft:mob_attack", 12.0);
        assert!(BRAINS.read(900, |b| b.hits.is_empty()));
        BRAINS.forget(900);
    }

    #[test]
    fn six_damage_from_the_victim_breaks_the_hug() {
        let victim = EntityRef::new(mod_api::WorldEpoch::new(1), 951);
        BRAINS.with(950, |b| b.hugged = Some(victim));
        on_damage(950, 951, "minecraft:player_attack", 4.0);
        assert!(!BRAINS.read(950, |b| b.break_free));
        on_damage(950, 777, "minecraft:player_attack", 5.0);
        assert!(
            !BRAINS.read(950, |b| b.break_free),
            "other attackers don't count"
        );
        on_damage(950, 951, "minecraft:player_attack", 2.0);
        assert!(BRAINS.read(950, |b| b.break_free));
        assert!(refuses_attack(950));
        BRAINS.forget(950);
    }
}
