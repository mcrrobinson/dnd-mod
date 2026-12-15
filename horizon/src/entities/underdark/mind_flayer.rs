//! Mind Flayer (Java `MindFlayerEntity`, `MindFlayerSaves`, its model and renderer): an illithid
//! psion that haunts the deepest caves and the Underdark.
//!
//! - **Mind Blast**: every [`BLAST_COOLDOWN`] ticks, with its target in front within
//!   [`BLAST_RANGE`] blocks, a [`BLAST_WINDUP`]-tick wind-up and then a [`BLAST_ANGLE`]° cone: INT
//!   save or [`BLAST_DAMAGE`] psychic damage and Stunned (half damage on a success).
//! - **Tentacles**: an incapacitated creature within [`GRAB_RANGE`] blocks is grabbed and squeezed;
//!   after [`EXTRACT_TICKS`] ticks of holding a still-incapacitated victim it extracts its brain.
//! - **Blink** away when badly hurt or crowded, and **levitate** up to targets above it.
//! - **Thralls**: spawns with [`SPAWN_THRALLS`] charmed mobs and dominates more now and then, up to
//!   [`MAX_THRALLS`]. Colony thralls (tag [`COLONY_THRALL_TAG`]) near it are claimed.
//!
//! Specials stop while it can't act (stunned and the like).

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, GeneralEntityTickEvent, Goal,
    GoalContext, GoalFlags, GoalRegistrar, Holder, LivingRef, ServerHost, SpawnReason,
};

use crate::core::{Ability, nbt};
use crate::entities::boss;
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::interop::d20::{self, Condition, SaveContext};

pub const ID: &str = "dndclasses:mind_flayer";

/// Entity types a Mind Flayer brings along as thralls (Java tag `dndclasses:mind_flayer_thralls`,
/// with `#dndclasses:underdark/thralls`). TODO(horizon-api): no entity type tag reads; listed.
pub const THRALLS: &[&str] = &[
    "minecraft:zombie",
    "minecraft:skeleton",
    "dndclasses:drow_warrior",
    "dndclasses:drow_mage",
    "dndclasses:drow_priestess",
    "dndclasses:drow_elite",
    "dndclasses:duergar_soldier",
    "dndclasses:duergar_arbalester",
];

// Mind Blast
pub const BLAST_COOLDOWN: i32 = 160;
pub const BLAST_WINDUP: i32 = 20;
pub const BLAST_RANGE: f64 = 12.0;
pub const BLAST_ANGLE: f64 = 60.0;
pub const BLAST_DAMAGE: f32 = 6.0;
pub const STUN_TICKS: i32 = 80;
pub const STUN_SAVE_EVERY: i32 = 40;
const FIRST_BLAST: i32 = 60;
// Tentacles
pub const GRAB_RANGE: f64 = 2.5;
pub const SQUEEZE_INTERVAL: i32 = 20;
pub const SQUEEZE_DAMAGE: f32 = 4.0;
pub const EXTRACT_TICKS: i32 = 40;
pub const EXTRACT_DAMAGE: f32 = 16.0;
pub const RELEASE_AWAKE_TICKS: i32 = 40;
pub const RESCUE_DAMAGE: f32 = 10.0;
const GRAB_MAX_WIDTH: f64 = 1.5;
const GRAB_COOLDOWN: i64 = 60;
pub const LASH_DAMAGE: f64 = 5.0;
// Blink and levitate
pub const BLINK_COOLDOWN: i64 = 160;
pub const BLINK_HEALTH: f32 = 0.3;
pub const BLINK_CROWD: f64 = 2.0;
pub const BLINK_MIN: f64 = 8.0;
pub const BLINK_MAX: f64 = 14.0;
const LEVITATE_TICKS: i32 = 20;
// Thralls
pub const SPAWN_THRALLS: i32 = 2;
pub const MAX_THRALLS: usize = 3;
pub const DOMINATE_INTERVAL: i64 = 600;
pub const DOMINATE_RANGE: f64 = 16.0;
const THRALL_COUNT_RANGE: f64 = 32.0;
pub const COLONY_THRALL_TAG: &str = "dndclasses.colony_thrall";
pub const COLONY_THRALL_RANGE: f64 = 24.0;
// `MindFlayerSaves`
pub const MIND_BLAST_DC: i32 = 14;
pub const DOMINATE_DC: i32 = 14;
pub const GRAPPLE_DC: i32 = 14;
const BLAST_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.mind_blast",
    effect_key: "save.dndclasses.effect.mind_blast",
    source: None,
    tags: &["magic", "psychic"],
};
const DOMINATE_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.mind_flayer_dominate",
    effect_key: "save.dndclasses.effect.mind_flayer_dominate",
    source: None,
    tags: &["magic", "psychic"],
};

const FLAG_BLAST: u32 = 1;
const FLAG_GRAB: u32 = 2;
const FLAG_LEVITATING: u32 = 4;

#[derive(Clone, Debug, Default)]
struct Flayer {
    loaded: bool,
    blast_cooldown: i32,
    blast_windup: i32,
    held: Option<u32>,
    hold_ticks: i32,
    rescue_damage: f32,
    next_grab: i64,
    next_blink: i64,
    next_dominate: i64,
    pending_thralls: i32,
    /// Hits since the last tick: (attacker, amount).
    hits: Vec<(u32, f32)>,
    broke_free: bool,
}

static BRAINS: Brains<Flayer> = Brains::new();

/// Busy (holding or winding up), for the goals.
static BUSY: Brains<bool> = Brains::new();

/// Java NBT `BlastCooldown`, `PendingThralls`; the world package's colony sets thralls to 0.
static SAVED: AttachmentType<(i32, i32)> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "mind_flayer",
    default: || (FIRST_BLAST, 0),
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            nbt::put_int(&mut c, "BlastCooldown", s.0);
            nbt::put_int(&mut c, "PendingThralls", s.1);
            Ok(c)
        },
        decode: |c| {
            Ok((
                nbt::int_or(c, "BlastCooldown", FIRST_BLAST),
                nbt::int_or(c, "PendingThralls", 0),
            ))
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// The world package's `pending_thralls {count}` on a placed flayer (Java `setPendingThralls`).
static PLACED_THRALLS: AttachmentType<Option<i32>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "pending_thralls",
    default: || None,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let mut c = Compound::new();
            if let Some(n) = v {
                nbt::put_int(&mut c, "count", *n);
            }
            Ok(c)
        },
        decode: |c| Ok(nbt::int(c, "count")),
    }),
    copy_on_death: false,
    sync: false,
};

fn goals() -> GoalList {
    vec![
        (0, spec::swim()),
        (5, spec::wander_far(0.8)),
        (6, spec::look_at_player(10.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        // TODO(horizon-api): `RevengeGoal(this, MindFlayerEntity.class)` doesn't call other flayers.
        (1, spec::revenge(false)),
        (2, spec::target_players(true)),
        (3, spec::target_species(spec::MERCHANTS, 10, true, false)),
    ]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 80.0),
        ("minecraft:armor", 6.0),
        ("minecraft:movement_speed", 0.27),
        ("minecraft:attack_damage", LASH_DAMAGE),
        ("minecraft:follow_range", 32.0),
        // `handleFallDamage` false: it floats down.
        ("minecraft:fall_damage_multiplier", 0.0),
    ],
    xp: 40,
    goals,
    targets,
    keep: &["MindFlayerHoldStill", "MindFlayerLash"],
    on_join: Some(|host, e, fresh| {
        if fresh {
            let (cd, _) = SAVED
                .get(host, Holder::Entity(e.id()))
                .unwrap_or((FIRST_BLAST, 0));
            let _ = SAVED.set(host, Holder::Entity(e.id()), (cd, SPAWN_THRALLS));
        }
    }),
    forget: Some(|id| {
        BRAINS.forget(id);
        BUSY.forget(id);
    }),
    clear: Some(|| {
        BRAINS.clear();
        BUSY.clear();
    }),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, FlayerPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(FlayerVisual))
    }),
    on_hit: Some(on_hit),
    on_death: Some(|host, e| release(host, e, "died")),
    ..MobSpec::BASE
};

/// Thralls to call up on its first tick (0 for none): for structures (`setPendingThralls`).
pub fn set_pending_thralls(host: &mut dyn ServerHost, flayer: EntityRef, count: i32) {
    let (cd, _) = SAVED
        .get(host, Holder::Entity(flayer.id()))
        .unwrap_or((FIRST_BLAST, 0));
    let _ = SAVED.set(host, Holder::Entity(flayer.id()), (cd, count.max(0)));
    if BRAINS.contains(flayer.id()) {
        BRAINS.with(flayer.id(), |b| b.pending_thralls = count.max(0));
    }
}

/// Keeps it rooted while it holds someone or winds up a blast.
struct HoldStill;

impl Goal for HoldStill {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::JUMP)
    }
    fn name(&self) -> &'static str {
        "MindFlayerHoldStill"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BUSY.read(cx.mob().entity().id(), |b| *b)
    }
    fn start(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
}

pub struct FlayerPart;

#[mod_api::horizon_part]
impl EntityPart for FlayerPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(1, HoldStill);
        let mut lash = MeleeGoal::new("MindFlayerLash", 1.2, true);
        lash.can_fight = |id| !BUSY.read(id, |b| *b);
        goals.add_goal(3, lash);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
    }
}

fn on_hit(hit: Hit<'_>) {
    if BRAINS.contains(hit.victim) {
        BRAINS.with(hit.victim, |b| b.hits.push((hit.attacker, hit.amount)));
    }
}

fn set_busy(me: EntityRef) {
    let busy = BRAINS.read(me.id(), |b| b.held.is_some() || b.blast_windup > 0);
    BUSY.with(me.id(), |b| *b = busy);
}

fn save_state(host: &mut dyn ServerHost, me: EntityRef) {
    let s = BRAINS.read(me.id(), |b| (b.blast_cooldown, b.pending_thralls));
    let _ = SAVED.set(host, Holder::Entity(me.id()), s);
}

// ---- Tick ----

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |b| b.loaded) {
        let (cd, mut pending) = SAVED
            .get(host, Holder::Entity(me.id()))
            .unwrap_or((FIRST_BLAST, 0));
        // A colony flayer the world placed calls up the count it was given (0: the colony's own).
        if let Ok(Some(count)) = PLACED_THRALLS.get(host, Holder::Entity(me.id())) {
            pending = count;
            let _ = PLACED_THRALLS.set(host, Holder::Entity(me.id()), None);
            let _ = SAVED.set(host, Holder::Entity(me.id()), (cd, pending));
        }
        BRAINS.with(me.id(), |b| {
            b.loaded = true;
            b.blast_cooldown = cd;
            b.pending_thralls = pending;
        });
    }
    if !c::is_alive(host, me) {
        return;
    }
    // Damage from anyone but the victim drives it off its hold.
    let (hits, broke) = BRAINS.with(me.id(), |b| {
        (
            std::mem::take(&mut b.hits),
            std::mem::take(&mut b.broke_free),
        )
    });
    if broke {
        release(host, me, "struggled free");
    }
    for (attacker, amount) in hits {
        let rescued = BRAINS.with(me.id(), |b| {
            if b.held.is_some_and(|h| h != attacker) {
                b.rescue_damage += amount;
                b.rescue_damage >= RESCUE_DAMAGE
            } else {
                false
            }
        });
        if rescued {
            release(host, me, "driven off");
        }
    }
    if !d20::can_act(host, me) {
        // Stunned itself: the tentacles go slack.
        if BRAINS.read(me.id(), |b| b.held.is_some()) {
            release(host, me, "stunned");
        }
        let _ = melee::take_strike(me.id());
        return;
    }
    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        lash(host, me, victim);
    }
    let now = c::game_time(host, me);
    let age = me.tick_count(host).unwrap_or(0);
    let pending = BRAINS.with(me.id(), |b| std::mem::take(&mut b.pending_thralls));
    if pending > 0 {
        spawn_thralls(host, me, pending);
        save_state(host, me);
    }
    if age % 20 == 7 {
        claim_colony_thralls(host, me);
    }
    let (held, windup) = BRAINS.read(me.id(), |b| (b.held, b.blast_windup));
    if held.is_some() {
        tick_hold(host, me);
    } else if windup > 0 {
        tick_windup(host, me);
    } else {
        let (cd, next_grab) = BRAINS.with(me.id(), |b| {
            if b.blast_cooldown > 0 {
                b.blast_cooldown -= 1;
            }
            (b.blast_cooldown, b.next_grab)
        });
        if age % 5 == 0 && now >= next_grab {
            try_grab(host, me);
        }
        if BRAINS.read(me.id(), |b| b.held.is_none()) && cd <= 0 {
            try_start_blast(host, me);
        }
        if age % 20 == 0 {
            save_state(host, me);
        }
    }
    if now >= BRAINS.read(me.id(), |b| b.next_blink) && age % 5 == 0 {
        try_blink(host, me, now);
    }
    if age % 10 == 0 {
        try_levitate(host, me);
    }
    let levitation = host.effect_key("minecraft:levitation");
    let levitating = LivingRef::new(me)
        .effects(host)
        .unwrap_or_default()
        .iter()
        .any(|fx| Some(fx.id) == levitation);
    let _ = sync::set_flag(host, me, FLAG_LEVITATING, levitating);
    if now >= BRAINS.read(me.id(), |b| b.next_dominate) && age > 40 {
        BRAINS.with(me.id(), |b| b.next_dominate = now + DOMINATE_INTERVAL);
        try_dominate(host, me);
    }
    set_busy(me);
    if BUSY.read(me.id(), |b| *b)
        && let Some(v) = me.velocity(host)
    {
        me.set_velocity(host, [0.0, v[1], 0.0]);
    }
}

fn lash(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    if BUSY.read(me.id(), |b| *b) {
        return;
    }
    if let Some(mob) = host.mob(me)
        && mob.attack(host, LivingRef::new(victim))
    {
        let _ = sync::trigger(host, me, "lash");
    }
}

fn target_of(host: &mut dyn ServerHost, me: EntityRef) -> Option<EntityRef> {
    host.mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t))
}

fn look_at(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    if let (Some(mob), Some(eye)) = (host.mob(me), target.eye_position(host)) {
        mob.look_at(host, eye);
    }
}

fn can_see(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef) -> bool {
    LivingRef::new(me)
        .has_line_of_sight(host, e)
        .unwrap_or(false)
}

// ---- Mind Blast ----

fn eye(host: &mut dyn ServerHost, e: EntityRef) -> [f64; 3] {
    e.eye_position(host).unwrap_or_else(|| c::pos(host, e))
}

fn facing(yaw_deg: f32, pitch_deg: f32) -> [f64; 3] {
    let (y, p) = (
        (yaw_deg as f64).to_radians(),
        (pitch_deg as f64).to_radians(),
    );
    [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l < 1.0e-9 {
        v
    } else {
        [v[0] / l, v[1] / l, v[2] / l]
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Direction of the cone: towards the target when the head already faces it, otherwise where the
/// head faces.
fn look_direction(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) -> [f64; 3] {
    let head = me.head_yaw(host).unwrap_or(0.0);
    let pitch = me.rotation(host).map_or(0.0, |r| r[1]);
    if let Some(t) = target {
        let (a, b) = (eye(host, me), eye(host, t));
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        if dot(d, d) > 1.0e-4 {
            let face = facing(head, 0.0);
            let flat = normalize([d[0], 0.0, d[2]]);
            if dot(face, flat) >= (BLAST_ANGLE / 2.0).to_radians().cos() {
                return normalize(d);
            }
            return face;
        }
    }
    facing(head, pitch)
}

/// Whether `point` (an entity's box centre) is inside the cone along `axis` from `eye`.
pub fn in_cone(eye: [f64; 3], axis: [f64; 3], point: [f64; 3]) -> bool {
    let to = [point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]];
    let distance = dot(to, to).sqrt();
    if distance > BLAST_RANGE {
        return false;
    }
    if distance < 1.0 {
        return true;
    }
    dot(axis, normalize(to)) >= (BLAST_ANGLE / 2.0).to_radians().cos()
}

fn centre(host: &mut dyn ServerHost, e: EntityRef) -> [f64; 3] {
    match e.bounding_box(host) {
        Some(bb) => [
            (bb[0][0] + bb[1][0]) / 2.0,
            (bb[0][1] + bb[1][1]) / 2.0,
            (bb[0][2] + bb[1][2]) / 2.0,
        ],
        None => c::pos(host, e),
    }
}

fn try_start_blast(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(target) = target_of(host, me) else {
        return;
    };
    if c::dist_sq(c::pos(host, me), c::pos(host, target)) > BLAST_RANGE * BLAST_RANGE
        || !can_see(host, me, target)
    {
        return;
    }
    look_at(host, me, target);
    let axis = look_direction(host, me, Some(target));
    let (e, p) = (eye(host, me), centre(host, target));
    if !in_cone(e, axis, p) {
        return; // turn to face it first
    }
    BRAINS.with(me.id(), |b| b.blast_windup = BLAST_WINDUP);
    let _ = sync::set_flag(host, me, FLAG_BLAST, true);
    if let Some(mob) = host.mob(me) {
        mob.stop(host);
    }
    c::sound(host, me, "minecraft:entity.warden.sonic_charge", 1.5, 1.6);
    c::log_action(host, me, "mind blast wind-up", Some(target));
}

fn tick_windup(host: &mut dyn ServerHost, me: EntityRef) {
    let target = target_of(host, me);
    if let Some(t) = target {
        look_at(host, me, t);
    }
    if let Some(mob) = host.mob(me) {
        mob.stop(host);
    }
    if me.tick_count(host).unwrap_or(0) % 2 == 0 {
        let p = c::pos(host, me);
        let y = eye(host, me)[1];
        c::particles(
            host,
            me,
            "minecraft:witch",
            [p[0], y, p[2]],
            4,
            [0.4, 0.3, 0.4],
            0.05,
        );
    }
    let left = BRAINS.with(me.id(), |b| {
        b.blast_windup -= 1;
        b.blast_windup
    });
    if left <= 0 {
        fire_blast(host, me, target);
    }
}

fn fire_blast(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    BRAINS.with(me.id(), |b| b.blast_cooldown = BLAST_COOLDOWN);
    let _ = sync::set_flag(host, me, FLAG_BLAST, false);
    let axis = look_direction(host, me, target);
    c::log_action(host, me, "Mind Blast", target);
    c::sound(host, me, "minecraft:entity.warden.sonic_boom", 1.2, 1.6);
    let e = eye(host, me);
    for i in 1..=10 {
        let d = i as f64 * 1.2;
        let p = [e[0] + axis[0] * d, e[1] + axis[1] * d, e[2] + axis[2] * d];
        let s = i as f64 * 0.12;
        c::particles(host, me, "minecraft:witch", p, 3 + i, [s, s, s], 0.0);
    }
    let at = c::pos(host, me);
    let r = BLAST_RANGE + 1.0;
    let victims = c::living_in(
        host,
        me,
        [at[0] - r, at[1] - r, at[2] - r],
        [at[0] + r, at[1] + r, at[2] + r],
    );
    for victim in victims {
        if blast_affects(host, me, victim, target)
            && in_cone(e, axis, centre(host, victim))
            && can_see(host, me, victim)
        {
            blast(host, me, victim);
        }
    }
}

/// Players, pets, villagers and the like: not other monsters, its thralls or other Mind Flayers.
fn blast_affects(
    host: &mut dyn ServerHost,
    me: EntityRef,
    e: EntityRef,
    target: Option<EntityRef>,
) -> bool {
    if e.id() == me.id() || !c::is_alive(host, e) || is_flayer(host, e) || is_thrall(host, me, e) {
        return false;
    }
    if c::as_player(host, e).is_some() {
        return !c::is_untouchable_player(host, e);
    }
    !c::is_monster(host, e) || target.is_some_and(|t| t.id() == e.id())
}

fn is_flayer(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    e.kind(host).is_some_and(|k| k.id(host) == ID)
}

fn blast(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    let save = d20::roll_save(
        host,
        victim,
        Ability::Int,
        MIND_BLAST_DC,
        SaveContext {
            source: Some(me),
            ..BLAST_SAVE
        },
    );
    // A half-damage save.
    let damage = if save.succeeded {
        BLAST_DAMAGE / 2.0
    } else {
        BLAST_DAMAGE
    };
    log::info!(
        "[MindFlayer] Mind Blast hits {}: {} ({damage} damage)",
        victim.name(host).unwrap_or_default(),
        if save.succeeded {
            "half damage"
        } else {
            "stunned"
        }
    );
    if damage > 0.0 {
        victim.set_invulnerable_time(host, 0);
        victim.hurt(host, "minecraft:indirect_magic", damage, Some(me), Some(me));
    }
    if !save.succeeded && c::is_alive(host, victim) {
        d20::apply_with_repeat_save(
            host,
            victim,
            Condition::Stunned,
            Some(me),
            STUN_TICKS,
            Ability::Int,
            MIND_BLAST_DC,
            STUN_SAVE_EVERY,
        );
    }
}

// ---- Tentacles ----

fn dazed(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    d20::has_condition(host, e, Condition::Incapacitated)
        && !d20::has_condition(host, e, Condition::Petrified)
}

fn can_grab(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef) -> bool {
    if e.id() == me.id()
        || !c::is_alive(host, e)
        || is_flayer(host, e)
        || is_thrall(host, me, e)
        || !dazed(host, e)
        || c::width(host, e) > GRAB_MAX_WIDTH
        || e.is_passenger(host).unwrap_or(false)
        || c::is_untouchable_player(host, e)
    {
        return false;
    }
    c::dist_sq(c::pos(host, me), c::pos(host, e)).sqrt() <= GRAB_RANGE + c::width(host, e) / 2.0
}

fn try_grab(host: &mut dyn ServerHost, me: EntityRef) {
    let mut victim = target_of(host, me).filter(|t| can_grab(host, me, *t));
    if victim.is_none() {
        let p = c::pos(host, me);
        let r = GRAB_RANGE + 1.0;
        let around = c::living_in(
            host,
            me,
            [p[0] - r, p[1] - r, p[2] - r],
            [p[0] + r, p[1] + r, p[2] + r],
        );
        victim = around.into_iter().find(|e| can_grab(host, me, *e));
    }
    if let Some(v) = victim {
        start_hold(host, me, v);
    }
}

fn start_hold(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    BRAINS.with(me.id(), |b| {
        b.held = Some(victim.id());
        b.hold_ticks = 0;
        b.rescue_damage = 0.0;
    });
    let _ = sync::set_flag(host, me, FLAG_GRAB, true);
    if let Some(mob) = host.mob(me) {
        mob.stop(host);
    }
    c::log_action(host, me, "tentacle grab", Some(victim));
    log::info!(
        "[Grapple] the mind flayer grabs {}",
        victim.name(host).unwrap_or_default()
    );
    d20::grapple_hold(
        host,
        victim,
        me,
        GRAPPLE_DC,
        "grapple.dndclasses.mind_flayer",
    );
    c::sound(host, me, "minecraft:entity.squid.squirt", 1.2, 0.6);
}

fn release(host: &mut dyn ServerHost, me: EntityRef, why: &str) {
    let now = c::game_time(host, me);
    let victim = BRAINS.with(me.id(), |b| {
        b.hold_ticks = 0;
        b.next_grab = now + GRAB_COOLDOWN;
        b.held.take()
    });
    let _ = sync::set_flag(host, me, FLAG_GRAB, false);
    set_busy(me);
    if let Some(v) = victim.and_then(|id| host.entity(id)) {
        d20::grapple_release(host, v, me);
        log::info!(
            "[Grapple] the mind flayer lets go of {} ({why})",
            v.name(host).unwrap_or_default()
        );
    }
}

fn tick_hold(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(victim) = BRAINS
        .read(me.id(), |b| b.held)
        .and_then(|id| host.entity(id))
    else {
        release(host, me, "lost hold");
        return;
    };
    if !c::is_alive(host, victim)
        || victim.level(host) != me.level(host)
        || c::dist_sq(c::pos(host, me), c::pos(host, victim)) > 16.0
        || c::is_untouchable_player(host, victim)
    {
        release(host, me, "lost hold");
        return;
    }
    let ticks = BRAINS.with(me.id(), |b| {
        b.hold_ticks += 1;
        b.hold_ticks
    });
    look_at(host, me, victim);
    let yaw = (me.body_yaw(host).unwrap_or(0.0) as f64).to_radians();
    let reach = c::width(host, me) / 2.0 + c::width(host, victim) / 2.0 + 0.4;
    let p = c::pos(host, me);
    let hold = [p[0] - yaw.sin() * reach, p[1], p[2] + yaw.cos() * reach];
    let v = c::pos(host, victim);
    let pull = [hold[0] - v[0], hold[1] - v[1], hold[2] - v[2]];
    let vy = victim.velocity(host).map_or(0.0, |v| v[1].min(0.0));
    victim.set_velocity(host, [pull[0] * 0.5, vy + pull[1] * 0.3, pull[2] * 0.5]);
    let dazed = dazed(host, victim);
    if ticks >= EXTRACT_TICKS && dazed {
        extract_brain(host, me, victim);
        return;
    }
    if !dazed && ticks >= RELEASE_AWAKE_TICKS {
        release(host, me, "came to");
        return;
    }
    if ticks % SQUEEZE_INTERVAL == 0 {
        victim.set_invulnerable_time(host, 0);
        if victim
            .hurt(
                host,
                "minecraft:mob_attack",
                SQUEEZE_DAMAGE,
                Some(me),
                Some(me),
            )
            .unwrap_or(false)
        {
            c::sound(host, me, "minecraft:entity.squid.hurt", 1.0, 0.6);
        }
    }
}

fn extract_brain(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    c::log_action(host, me, "Extract Brain", Some(victim));
    log::info!(
        "[MindFlayer] Extract Brain on {} ({EXTRACT_DAMAGE} damage)",
        victim.name(host).unwrap_or_default()
    );
    let _ = sync::trigger(host, me, "extract");
    victim.set_invulnerable_time(host, 0);
    victim.hurt(
        host,
        "minecraft:indirect_magic",
        EXTRACT_DAMAGE,
        Some(me),
        Some(me),
    );
    c::sound(host, me, "minecraft:entity.generic.eat", 1.5, 0.5);
    let p = c::pos(host, victim);
    let y = eye(host, victim)[1];
    c::particles(
        host,
        victim,
        "minecraft:damage_indicator",
        [p[0], y, p[2]],
        6,
        [0.2, 0.2, 0.2],
        0.1,
    );
    release(host, me, "brain extracted");
}

/// `Grapple.Holder.isHolding`.
pub fn is_holding(holder: u32, victim: u32) -> bool {
    BRAINS.contains(holder) && BRAINS.read(holder, |b| b.held == Some(victim))
}

pub fn break_free(holder: u32, victim: u32) {
    if is_holding(holder, victim) {
        BRAINS.with(holder, |b| b.broke_free = true);
    }
}

// ---- Blink and levitate ----

fn try_blink(host: &mut dyn ServerHost, me: EntityRef, now: i64) {
    let living = LivingRef::new(me);
    let hurt =
        living.health(host).unwrap_or(0.0) < living.max_health(host).unwrap_or(0.0) * BLINK_HEALTH;
    let held = BRAINS.read(me.id(), |b| b.held);
    let p = c::pos(host, me);
    let players = me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default();
    let crowded = players.into_iter().any(|pl| {
        let e = pl.entity();
        Some(e.id()) != held
            && c::is_alive(host, e)
            && !c::is_untouchable_player(host, e)
            && !d20::has_condition(host, e, Condition::Incapacitated)
            && c::dist_sq(c::pos(host, e), p) <= BLINK_CROWD * BLINK_CROWD
    });
    if !hurt && !crowded {
        return;
    }
    BRAINS.with(me.id(), |b| {
        b.next_blink = now + BLINK_COOLDOWN;
        b.blast_windup = 0;
    });
    let _ = sync::set_flag(host, me, FLAG_BLAST, false);
    let target = target_of(host, me);
    if held.is_some() {
        release(host, me, "blinked away");
    }
    let from = me
        .block_position(host)
        .unwrap_or([p[0] as i32, p[1] as i32, p[2] as i32]);
    let moved = c::blink(
        host,
        me,
        from,
        BLINK_MIN,
        BLINK_MAX,
        target,
        "minecraft:witch",
    ) || c::blink(
        host,
        me,
        from,
        BLINK_MIN,
        BLINK_MAX,
        None,
        "minecraft:witch",
    );
    if moved {
        let _ = sync::trigger(host, me, "blink");
    }
    c::log_action(
        host,
        me,
        if moved { "blink" } else { "blink (no spot)" },
        target,
    );
    log::info!(
        "[MindFlayer] blink ({})",
        if hurt { "hurt" } else { "crowded" }
    );
}

fn try_levitate(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(target) = target_of(host, me) else {
        return;
    };
    if BRAINS.read(me.id(), |b| b.held.is_some()) {
        return;
    }
    let (a, b) = (c::pos(host, me), c::pos(host, target));
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    if dy >= 3.0 && dx * dx + dz * dz <= 64.0 {
        c::effect(
            host,
            me,
            "minecraft:levitation",
            LEVITATE_TICKS,
            0,
            false,
            false,
        );
        c::log_action(host, me, "levitate", Some(target));
    }
}

// ---- Thralls ----

/// Whether `e` is one of this Mind Flayer's charmed thralls.
pub fn is_thrall(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef) -> bool {
    d20::has_condition_from(host, e, Condition::Charmed, me)
}

fn thrall_count(host: &mut dyn ServerHost, me: EntityRef) -> usize {
    let p = c::pos(host, me);
    let r = THRALL_COUNT_RANGE;
    c::living_in(
        host,
        me,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    )
    .into_iter()
    .filter(|e| is_thrall(host, me, *e))
    .count()
}

/// Calls up `count` thralls round it, each Charmed by it until it dies. Public so structures can
/// give it more.
pub fn spawn_thralls(host: &mut dyn ServerHost, me: EntityRef, count: i32) {
    let Some(level) = me.level(host) else {
        return;
    };
    let p = c::pos(host, me);
    // Only the vanilla kinds are sure to exist: the drow and duergar come with their packages.
    let kinds: Vec<&str> = THRALLS
        .iter()
        .copied()
        .filter(|k| k.starts_with("minecraft:"))
        .collect();
    for _ in 0..count {
        let kind = kinds[c::rand_int(kinds.len() as i32) as usize];
        let angle = c::rand_f32() as f64 * std::f64::consts::TAU;
        let at = [p[0] + angle.cos() * 1.5, p[1], p[2] + angle.sin() * 1.5];
        let Some(thrall) = level.spawn_mob(host, kind, at, SpawnReason::Reinforcement) else {
            continue;
        };
        enthrall(host, me, thrall);
    }
}

/// Charms the colony thralls near it that nobody holds. Returns how many.
pub fn claim_colony_thralls(host: &mut dyn ServerHost, me: EntityRef) -> usize {
    let p = c::pos(host, me);
    let r = COLONY_THRALL_RANGE;
    let around = c::living_in(
        host,
        me,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    );
    let mut claimed = 0;
    for mob in around {
        let tagged = mob
            .tags(host)
            .is_some_and(|t| t.iter().any(|t| t == COLONY_THRALL_TAG));
        if tagged && !d20::has_condition(host, mob, Condition::Charmed) && enthrall(host, me, mob) {
            claimed += 1;
        }
    }
    claimed
}

/// Makes `mob` this Mind Flayer's thrall: Charmed, indefinitely, until the flayer is gone.
pub fn enthrall(host: &mut dyn ServerHost, me: EntityRef, mob: EntityRef) -> bool {
    let charmed = d20::apply_until_source_gone(host, mob, Condition::Charmed, me);
    if charmed {
        c::log_action(host, me, "thrall", Some(mob));
    }
    charmed
}

/// Dominate: a hostile, non-boss mob nearby saves (WIS) or becomes a thrall. Never players.
fn try_dominate(host: &mut dyn ServerHost, me: EntityRef) {
    if thrall_count(host, me) >= MAX_THRALLS {
        return;
    }
    let p = c::pos(host, me);
    let r = DOMINATE_RANGE;
    let around = c::living_in(
        host,
        me,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    );
    let candidates: Vec<EntityRef> = around
        .into_iter()
        .filter(|m| {
            m.id() != me.id()
                && c::as_player(host, *m).is_none()
                && c::is_monster(host, *m)
                && !boss::is_boss(m.id())
                && !is_flayer(host, *m)
                && !d20::has_condition(host, *m, Condition::Charmed)
                && !d20::is_immune(host, *m, Condition::Charmed, Some(me))
                && c::dist_sq(c::pos(host, *m), p) <= r * r
        })
        .collect();
    if candidates.is_empty() {
        return;
    }
    let mob = candidates[c::rand_int(candidates.len() as i32) as usize];
    let save = d20::roll_save(
        host,
        mob,
        Ability::Wis,
        DOMINATE_DC,
        SaveContext {
            source: Some(me),
            ..DOMINATE_SAVE
        },
    );
    c::log_action(host, me, "dominate", Some(mob));
    log::info!(
        "[MindFlayer] dominate {}: {}",
        mob.name(host).unwrap_or_default(),
        if save.succeeded {
            "resists"
        } else {
            "enthralled"
        }
    );
    if !save.succeeded {
        enthrall(host, me, mob);
    }
}

// ---- Client ----

pub struct FlayerVisual;

impl GeoVisual for FlayerVisual {
    fn asset(&self) -> &'static str {
        "mind_flayer"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/mind_flayer"
    }
    fn turns_head(&self) -> bool {
        true
    }
    /// The blank white eyes glow in the dark.
    fn glowmask(&self) -> Option<&'static str> {
        Some("dndclasses:entity/mind_flayer_glowmask")
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(FLAG_GRAB) {
            "grab"
        } else if view.has(FLAG_BLAST) {
            "mind_blast"
        } else if view.has(FLAG_LEVITATING) {
            "levitate"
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
    fn cone_is_sixty_degrees_and_twelve_blocks() {
        let eye = [0.0, 0.0, 0.0];
        let axis = [0.0, 0.0, 1.0];
        assert!(in_cone(eye, axis, [0.0, 0.0, 11.0]));
        assert!(!in_cone(eye, axis, [0.0, 0.0, 13.0]));
        // 29 degrees off is in; 31 is out.
        let a = 29f64.to_radians();
        assert!(in_cone(eye, axis, [a.sin() * 5.0, 0.0, a.cos() * 5.0]));
        let b = 31f64.to_radians();
        assert!(!in_cone(eye, axis, [b.sin() * 5.0, 0.0, b.cos() * 5.0]));
        // Point blank always counts.
        assert!(in_cone(eye, axis, [0.0, 0.0, -0.5]));
    }

    #[test]
    fn facing_matches_vanilla_rotation_vector() {
        let f = facing(90.0, 0.0);
        assert!((f[0] + 1.0).abs() < 1e-9 && f[2].abs() < 1e-9);
    }
}
