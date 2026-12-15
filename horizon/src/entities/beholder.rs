//! The Beholder (Java `BeholderEntity`, `BeholderRays`, `BeholderAttackGoal`, `BeholderDriftGoal`, its model and
//! renderer): a floating eye tyrant guarding its lair deep underground.
//!
//! The fight alternates between two modes. **Gaze**: its great central eye is open and projects an anti-magic
//! cone (players in it get Anti-Magic: no class specials, magic items inert, class buffs dispelled); it closes
//! in to bite. **Rays**: it shuts the central eye and hangs back, charging and firing eye rays from its eight
//! eyestalks (slowing, levitation, enervation and fear, two stalks of each), aimed where the target stood when
//! the eye began to glow. Below half health it enrages: rays fire in pairs and more often. A Beholder that dies
//! over its lair's floor tears it open into an Underdark rift.

use mod_api::{
    AttachmentCodec, AttachmentType, BossBarColor, BossBarOverlay, Compound, EntityPart, EntityRef,
    GeneralEntityTickEvent, Goal, GoalContext, GoalFlags, GoalRegistrar, Hand, Holder, LivingRef,
    PlayerRef, ServerHost, Tag, Text,
};

use crate::core::Ability;
use crate::d20::Creature;
use crate::entities::boss::{self, BossFight, Phase};
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains, placed};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;

pub const ID: &str = "dndclasses:beholder";
pub const ADVANCEMENT: &str = "dndclasses:beholder_slayer";
pub const XP: i32 = 120;

/// Eyestalks, two of each ray.
pub const STALKS: usize = 8;

/// Anti-magic cone: reach, half-angle (30 degrees) and how long the effect lingers after leaving it.
pub const CONE_RANGE: f64 = 20.0;
const CONE_HALF_ANGLE: f64 = 30.0;
pub const ANTI_MAGIC_TICKS: i32 = 30;
const CONE_DUST: [f32; 3] = [0.55, 0.5, 0.7];

pub const GAZE_TICKS: i32 = 120;
pub const RAYS_TICKS: i32 = 160;
pub const ENRAGED_GAZE_TICKS: i32 = 80;
pub const ENRAGED_RAYS_TICKS: i32 = 200;
/// A hit this strong on an eyestalk shuts that eye for [`EYE_SHUT_TICKS`].
pub const EYE_SHUT_DAMAGE: f32 = 3.0;
pub const EYE_SHUT_TICKS: i64 = 200;
/// Frightened creatures this close get driven back.
pub const FEAR_RADIUS: f64 = 7.0;
/// `GENERIC_FLYING_SPEED` (the `zombie` template has no such attribute).
pub const FLYING_SPEED: f64 = 0.5;
const WIDTH: f64 = 2.25;
const HEIGHT: f64 = 2.4;

/// `BeholderRays`.
pub const CHARGE_TICKS: i32 = 16;
pub const RAY_COOLDOWN: i32 = 30;
pub const ENRAGED_RAY_COOLDOWN: i32 = 18;
pub const RAY_RANGE: f64 = 32.0;

/// `BossSaves`.
pub const BOSS_DC: i32 = 15;
pub const LAST_PHASE_DC: i32 = BOSS_DC + 1;
pub const RAY_WINDOW: i64 = 10;
pub const FEAR_RAY_TICKS: i32 = 160;
pub const FEAR_REPEAT_TICKS: i32 = 60;

/// `BeholderAttackGoal`.
const GAZE_DISTANCE: f64 = 2.5;
const RAY_DISTANCE: f64 = 9.0;
const BITE_COOLDOWN: i32 = 20;
/// `BeholderDriftGoal`.
const DRIFT_RANGE: i32 = 10;

const ANTI_MAGIC: &str = "dndclasses:anti_magic";
/// The magical buffs class powers give, dispelled when Anti-Magic lands (`AntiMagicEffect.onApplied`).
const DISPELLED: &[&str] = &[
    "dndclasses:arrow_storm",
    "dndclasses:mob_repel",
    "dndclasses:armor_buff",
    "dndclasses:invulnerability",
];

/// Geo state bits: eyestalk `i` shut is bit `i`; the central eye shut is bit 8.
const FLAG_CENTRAL_SHUT: u32 = 1 << 8;

/// The four kinds of eye ray, in eyestalk-pair order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ray {
    Slow,
    Levitation,
    Damage,
    Fear,
}

impl Ray {
    pub const ALL: [Ray; 4] = [Ray::Slow, Ray::Levitation, Ray::Damage, Ray::Fear];

    pub fn of_stalk(stalk: usize) -> Ray {
        Ray::ALL[stalk / 2]
    }

    pub fn id(self) -> &'static str {
        match self {
            Ray::Slow => "slow",
            Ray::Levitation => "levitation",
            Ray::Damage => "damage",
            Ray::Fear => "fear",
        }
    }

    fn color(self) -> u32 {
        match self {
            Ray::Slow => 0x468CFF,
            Ray::Levitation => 0xC878FF,
            Ray::Damage => 0xFF3228,
            Ray::Fear => 0xF0DC3C,
        }
    }

    fn rgb(self) -> [f32; 3] {
        let c = self.color();
        [
            ((c >> 16) & 0xFF) as f32 / 255.0,
            ((c >> 8) & 0xFF) as f32 / 255.0,
            (c & 0xFF) as f32 / 255.0,
        ]
    }

    fn save(self) -> (&'static str, Ability, bool, &'static str) {
        match self {
            Ray::Slow => (
                "save.dndclasses.slowing_ray",
                Ability::Dex,
                false,
                "save.dndclasses.effect.slowing_ray",
            ),
            Ray::Levitation => (
                "save.dndclasses.telekinetic_ray",
                Ability::Str,
                false,
                "save.dndclasses.effect.telekinetic_ray",
            ),
            Ray::Damage => (
                "save.dndclasses.enervation_ray",
                Ability::Con,
                true,
                "save.dndclasses.effect.half_damage",
            ),
            Ray::Fear => (
                "save.dndclasses.fear_ray",
                Ability::Wis,
                false,
                "save.dndclasses.effect.fear_ray",
            ),
        }
    }
}

/// The geo bone of eyestalk `stalk`'s eye or lid (`eye_slow_left`, `lid_fear_right`).
pub fn stalk_bone(prefix: &str, stalk: usize) -> String {
    format!(
        "{prefix}{}{}",
        Ray::of_stalk(stalk).id(),
        if stalk.is_multiple_of(2) {
            "_left"
        } else {
            "_right"
        }
    )
}

#[derive(Clone, Copy, Debug)]
struct Charge {
    stalk: usize,
    aim: [f64; 3],
    ticks: i32,
}

#[derive(Clone, Debug)]
struct Beholder {
    loaded: bool,
    home: Option<[i32; 3]>,
    home_radius: f64,
    gazing: bool,
    mode_ticks: i32,
    closed: u8,
    reopen_at: [i64; STALKS],
    charges: Vec<Charge>,
    ray_cooldown: i32,
    last_ray: Option<Ray>,
    bite_cooldown: i32,
    reposition: i32,
    /// `FloatMoveControl`'s destination and speed.
    move_to: Option<([f64; 3], f64)>,
    /// `BeholderDriftGoal`'s destination and ticks so far.
    drift: Option<([f64; 3], i32)>,
}

impl Default for Beholder {
    fn default() -> Self {
        Beholder {
            loaded: false,
            home: None,
            home_radius: 0.0,
            gazing: true,
            mode_ticks: GAZE_TICKS,
            closed: 0,
            reopen_at: [0; STALKS],
            charges: Vec::new(),
            ray_cooldown: RAY_COOLDOWN,
            last_ray: None,
            bite_cooldown: 0,
            reposition: 0,
            move_to: None,
            drift: None,
        }
    }
}

static BRAINS: Brains<Beholder> = Brains::new();

#[derive(Clone, Copy, Debug, Default)]
struct Saved {
    home: Option<[i32; 3]>,
    home_radius: f64,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "beholder",
    default: Saved::default,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            if let Some(h) = s.home {
                placed::put_pos(&mut c, "Home", h);
            }
            if s.home_radius > 0.0 {
                c.insert("HomeRadius".into(), Tag::Double(s.home_radius.to_bits()));
            }
            Ok(c)
        },
        decode: |c| {
            Ok(Saved {
                home: placed::get_pos(c, "Home"),
                home_radius: match c.get(&"HomeRadius".into()) {
                    Some(Tag::Double(b)) => f64::from_bits(*b),
                    _ => 0.0,
                },
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let (home, home_radius) = BRAINS.read(me.id(), |b| (b.home, b.home_radius));
    let _ = SAVED.set(host, Holder::Entity(me.id()), Saved { home, home_radius });
}

/// Sets its home and keeps it within `radius` blocks of it horizontally (0 = no limit): a dungeon's dome
/// (`DungeonWardBlockEntity`).
pub fn set_home(host: &mut dyn ServerHost, me: EntityRef, home: [i32; 3], radius: f64) {
    BRAINS.with(me.id(), |b| {
        b.home = Some(home);
        b.home_radius = radius.max(0.0);
    });
    save(host, me);
}

/// `keepNearHome`: `spot` pulled back within the home radius (horizontally), and to between 2 blocks under and
/// 6 over the home; unchanged without a limit.
pub fn keep_near_home(home: Option<[i32; 3]>, radius: f64, spot: [f64; 3]) -> [f64; 3] {
    let Some(h) = home.filter(|_| radius > 0.0) else {
        return spot;
    };
    let centre = [h[0] as f64 + 0.5, h[1] as f64, h[2] as f64 + 0.5];
    let (mut fx, mut fz) = (spot[0] - centre[0], spot[2] - centre[2]);
    let len2 = fx * fx + fz * fz;
    if len2 > radius * radius {
        let len = len2.sqrt();
        fx = fx / len * radius;
        fz = fz / len * radius;
    }
    let y = spot[1].clamp(centre[1] - 2.0, centre[1] + 6.0);
    [centre[0] + fx, y, centre[2] + fz]
}

/// Whether `to` (from the central eye) is inside a cone round `gaze` (a unit vector).
pub fn in_cone(to: [f64; 3], gaze: [f64; 3]) -> bool {
    let distance = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    if distance > CONE_RANGE {
        return false;
    }
    distance <= 1.5
        || (to[0] * gaze[0] + to[1] * gaze[1] + to[2] * gaze[2]) / distance
            >= CONE_HALF_ANGLE.to_radians().cos()
}

/// `getRotationVector(pitch, yaw)`.
pub fn look_vector(pitch: f32, yaw: f32) -> [f64; 3] {
    let (p, y) = ((pitch as f64).to_radians(), (-(yaw as f64)).to_radians());
    let (cp, sp) = (p.cos(), p.sin());
    [y.sin() * cp, -sp, y.cos() * cp]
}

// ---- Specs ----

fn goals() -> GoalList {
    vec![(6, spec::look_at_player(16.0)), (7, spec::look_around())]
}

fn targets() -> GoalList {
    vec![(1, spec::revenge(false)), (2, spec::target_players(true))]
}

pub static FIGHT: BossFight = BossFight {
    range: 48.0,
    music: Some("dndclasses:music.dragon_fight"),
    phases: &[Phase {
        below: 0.5,
        color: BossBarColor::Red,
        on_enter: enrage,
    }],
    advancement: Some(ADVANCEMENT),
    ..BossFight::new(BossBarColor::Purple, BossBarOverlay::Notched10)
};

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 250.0),
        ("minecraft:armor", 8.0),
        ("minecraft:armor_toughness", 2.0),
        ("minecraft:knockback_resistance", 0.8),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:attack_damage", 10.0),
        ("minecraft:follow_range", 32.0),
    ],
    xp: XP,
    goals,
    targets,
    keep: &["BeholderAttack", "BeholderDrift"],
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, BeholderPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(BeholderVisual))
    }),
    on_death: Some(on_death),
    ..MobSpec::BASE
};

pub struct BeholderPart;

#[mod_api::horizon_part]
impl EntityPart for BeholderPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, AttackGoal);
        goals.add_goal(5, DriftGoal);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if !c::is_alive(host, me) {
            return;
        }
        tick(host, me);
        FIGHT.tick(host, me);
    }
}

/// `BeholderAttackGoal`'s controls while it has a target; the part's tick picks where to hover and bites.
struct AttackGoal;

impl Goal for AttackGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "BeholderAttack"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        mob.target(host)
            .is_some_and(|t| t.health(host).is_some_and(|h| h > 0.0))
    }
    fn start(&mut self, cx: &mut GoalContext<'_>) {
        BRAINS.with(cx.mob().entity().id(), |b| b.reposition = 0);
    }
}

/// `BeholderDriftGoal`'s controls while the tick has a drift under way.
struct DriftGoal;

impl Goal for DriftGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
    }
    fn name(&self) -> &'static str {
        "BeholderDrift"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |b| b.drift.is_some())
    }
}

// ---- The tick ----

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    if saved.home.is_none() {
        // The lair's cavern writes the shared `home` attachment (`BeholderCavernPiece.getHome`).
        saved.home = placed::home(host, me).pos;
    }
    me.set_no_gravity(host, true);
    if let Some(mob) = host.mob(me) {
        mob.set_persistence_required(host);
    }
    BRAINS.with(me.id(), |b| {
        b.loaded = true;
        b.home = saved.home;
        b.home_radius = saved.home_radius;
    });
    if saved.home.is_some() {
        save(host, me);
    }
}

fn is_enraged(me: u32) -> bool {
    boss::phase(me) >= 1
}

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |b| b.loaded) {
        load(host, me);
    }
    let age = me.tick_count(host).unwrap_or(0) as i64;
    if BRAINS.read(me.id(), |b| b.home.is_none()) {
        let here = me.block_position(host);
        BRAINS.with(me.id(), |b| b.home = here);
        save(host, me);
    }
    // Face where it looks: the whole body is the head.
    if let Some(head) = me.head_yaw(host) {
        let pitch = me.rotation(host).map_or(0.0, |r| r[1]);
        me.set_rotation(host, head, pitch);
    }

    // Shut eyes reopen.
    let closed_before = BRAINS.read(me.id(), |b| b.closed);
    BRAINS.with(me.id(), |b| {
        for i in 0..STALKS {
            if b.closed & (1 << i) != 0 && age >= b.reopen_at[i] {
                b.closed &= !(1 << i);
            }
        }
    });

    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t));
    let fighting = target.is_some();
    let enraged = is_enraged(me.id());
    let switched = BRAINS.with(me.id(), |b| {
        if fighting {
            b.mode_ticks -= 1;
            if b.mode_ticks <= 0 {
                b.gazing = !b.gazing;
                b.mode_ticks = match (b.gazing, enraged) {
                    (true, false) => GAZE_TICKS,
                    (true, true) => ENRAGED_GAZE_TICKS,
                    (false, false) => RAYS_TICKS,
                    (false, true) => ENRAGED_RAYS_TICKS,
                };
                // `BeholderRays.restart`: the first volley half a second after a switch.
                b.charges.clear();
                b.ray_cooldown = 10;
                return Some(b.gazing);
            }
        } else if !b.gazing {
            // Out of a fight its great eye stays open.
            b.gazing = true;
            b.mode_ticks = GAZE_TICKS;
            b.charges.clear();
        }
        None
    });
    if let Some(gazing) = switched {
        let sound = if gazing {
            "minecraft:entity.elder_guardian.curse"
        } else {
            "minecraft:entity.evoker.prepare_attack"
        };
        c::sound(host, me, sound, 1.5, 0.7);
    }
    let (gazing, closed) = BRAINS.read(me.id(), |b| (b.gazing, b.closed));
    let _ = sync::set_flag(host, me, FLAG_CENTRAL_SHUT, !gazing);
    if closed != closed_before {
        for i in 0..STALKS {
            let _ = sync::set_flag(host, me, 1 << i, closed & (1 << i) != 0);
        }
    }

    if gazing {
        tick_cone(host, me, age, fighting);
    } else if let Some(t) = target {
        tick_rays(host, me, t);
    }
    if age % 10 == 0 {
        drive_back_frightened(host, me);
    }

    match target {
        Some(t) => attack_tick(host, me, t),
        None => drift_tick(host, me),
    }
    float_move(host, me);
}

/// `FloatMoveControl`: straight at its destination, like a vex or a ghast, whichever way it faces.
fn float_move(host: &mut dyn ServerHost, me: EntityRef) {
    let Some((dest, speed)) = BRAINS.read(me.id(), |b| b.move_to) else {
        return;
    };
    let p = c::pos(host, me);
    let delta = [dest[0] - p[0], dest[1] - p[1], dest[2] - p[2]];
    let distance = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    let v = me.velocity(host).unwrap_or([0.0; 3]);
    if distance < 0.5 {
        BRAINS.with(me.id(), |b| b.move_to = None);
        me.set_velocity(host, [v[0] * 0.5, v[1] * 0.5, v[2] * 0.5]);
        return;
    }
    let k = speed * FLYING_SPEED * 0.05 / distance;
    me.set_velocity(
        host,
        [
            v[0] + delta[0] * k,
            v[1] + delta[1] * k,
            v[2] + delta[2] * k,
        ],
    );
}

fn has_room(host: &mut dyn ServerHost, me: EntityRef, spot: [f64; 3]) -> bool {
    let Some(level) = me.level(host) else {
        return false;
    };
    let hw = WIDTH / 2.0;
    !level
        .has_collisions(
            host,
            [
                spot[0] - hw,
                spot[1],
                spot[2] - hw,
                spot[0] + hw,
                spot[1] + HEIGHT,
                spot[2] + hw,
            ],
        )
        .unwrap_or(true)
}

/// `BeholderAttackGoal.tick`: stares at the target, hovers at its mode's distance, and bites while gazing.
fn attack_tick(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    BRAINS.with(me.id(), |b| b.drift = None);
    let Some(mob) = host.mob(me) else {
        return;
    };
    if let Some(eye) = target.eye_position(host) {
        mob.look_at(host, eye);
    }
    let (reposition, gazing, home, radius) = BRAINS.with(me.id(), |b| {
        b.bite_cooldown = (b.bite_cooldown - 1).max(0);
        b.reposition -= 1;
        (b.reposition, b.gazing, b.home, b.home_radius)
    });
    if reposition <= 0 {
        // A dungeon Beholder stays in its dome: it hangs back at the edge instead of following.
        let spot = keep_near_home(home, radius, hover_spot(host, me, target, gazing));
        BRAINS.with(me.id(), |b| {
            b.reposition = 10;
            b.move_to = Some((spot, 1.0));
        });
    }
    if gazing && BRAINS.read(me.id(), |b| b.bite_cooldown == 0) {
        let (Some(mine), Some(theirs)) = (me.bounding_box(host), target.bounding_box(host)) else {
            return;
        };
        let reach =
            (0..3).all(|i| mine[0][i] - 1.2 < theirs[1][i] && mine[1][i] + 1.2 > theirs[0][i]);
        if reach {
            mob.living().swing(host, Hand::Main, false);
            if mob.attack(host, LivingRef::new(target)) {
                let _ = sync::trigger(host, me, "bite");
            }
            BRAINS.with(me.id(), |b| b.bite_cooldown = BITE_COOLDOWN);
        }
    }
}

/// Somewhere on the line from the target to the Beholder, at the distance its mode wants, with room for it.
fn hover_spot(
    host: &mut dyn ServerHost,
    me: EntityRef,
    target: EntityRef,
    gazing: bool,
) -> [f64; 3] {
    let (p, t) = (c::pos(host, me), c::pos(host, target));
    let (mut ax, mut az) = (p[0] - t[0], p[2] - t[2]);
    if ax * ax + az * az < 1.0e-4 {
        (ax, az) = (1.0, 0.0);
    }
    let len = (ax * ax + az * az).sqrt();
    let d = if gazing { GAZE_DISTANCE } else { RAY_DISTANCE };
    let (ax, az) = (ax / len * d, az / len * d);
    let heights: [f64; 3] = if gazing {
        [0.0, 1.0, -0.5]
    } else {
        [3.0, 1.5, 0.0]
    };
    for h in heights {
        let spot = [t[0] + ax, t[1] + h, t[2] + az];
        if has_room(host, me, spot) {
            return spot;
        }
    }
    // Boxed in: straight for the target instead.
    [t[0], t[1] + 1.0, t[2]]
}

/// `BeholderDriftGoal`: out of a fight it drifts slowly round its home, never far from it.
fn drift_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let drift = BRAINS.read(me.id(), |b| b.drift);
    if let Some((dest, ticks)) = drift {
        let moving = BRAINS.read(me.id(), |b| b.move_to.is_some());
        if !moving || ticks + 1 >= 200 {
            BRAINS.with(me.id(), |b| {
                b.drift = None;
                b.move_to = None;
            });
            return;
        }
        BRAINS.with(me.id(), |b| b.drift = Some((dest, ticks + 1)));
        if let Some(mob) = host.mob(me) {
            mob.look_at(host, [dest[0], dest[1] + 1.2, dest[2]]);
        }
        return;
    }
    if c::rand_int(60) != 0 {
        return;
    }
    let (home, radius) = BRAINS.read(me.id(), |b| (b.home, b.home_radius));
    let home = home
        .or_else(|| me.block_position(host))
        .unwrap_or([0, 0, 0]);
    let range = if radius > 0.0 {
        (radius as i32 - 2).clamp(2, DRIFT_RANGE)
    } else {
        DRIFT_RANGE
    };
    let between = |lo: i32, hi: i32| lo + c::rand_int(hi - lo + 1);
    for _ in 0..8 {
        let spot = keep_near_home(
            Some(home),
            radius,
            [
                home[0] as f64 + 0.5 + between(-range, range) as f64,
                home[1] as f64 + between(-2, 4) as f64,
                home[2] as f64 + 0.5 + between(-range, range) as f64,
            ],
        );
        if has_room(host, me, spot) {
            BRAINS.with(me.id(), |b| {
                b.drift = Some((spot, 0));
                b.move_to = Some((spot, 0.4));
            });
            return;
        }
    }
}

// ---- Gaze ----

fn gaze(host: &mut dyn ServerHost, me: EntityRef) -> [f64; 3] {
    let pitch = me.rotation(host).map_or(0.0, |r| r[1]);
    let yaw = me.head_yaw(host).unwrap_or(0.0);
    look_vector(pitch, yaw)
}

/// Where the central eye is: 1.25 up and 1.2 out along its gaze.
fn central_eye(host: &mut dyn ServerHost, me: EntityRef) -> [f64; 3] {
    let p = c::pos(host, me);
    let g = gaze(host, me);
    [
        p[0] + g[0] * 1.2,
        p[1] + 1.25 + g[1] * 1.2,
        p[2] + g[2] * 1.2,
    ]
}

/// `isInCone`: within reach, inside the cone and in sight.
pub fn is_in_cone(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef) -> bool {
    let Some(bb) = e.bounding_box(host) else {
        return false;
    };
    let centre = [
        (bb[0][0] + bb[1][0]) / 2.0,
        (bb[0][1] + bb[1][1]) / 2.0,
        (bb[0][2] + bb[1][2]) / 2.0,
    ];
    let eye = central_eye(host, me);
    let g = gaze(host, me);
    in_cone(
        [centre[0] - eye[0], centre[1] - eye[1], centre[2] - eye[2]],
        g,
    ) && LivingRef::new(me)
        .has_line_of_sight(host, e)
        .unwrap_or(false)
}

fn tick_cone(host: &mut dyn ServerHost, me: EntityRef, age: i64, fighting: bool) {
    if age % 5 == 0 {
        let p = c::pos(host, me);
        let reach = CONE_RANGE + 4.0;
        let players = me
            .level(host)
            .and_then(|l| l.online_players(host))
            .unwrap_or_default();
        for player in players {
            let e = player.entity();
            if c::dist_sq(c::pos(host, e), p) < reach * reach
                && !c::is_untouchable_player(host, e)
                && is_in_cone(host, me, e)
            {
                apply_anti_magic(host, e);
            }
        }
    }
    if age % 2 == 0 && fighting {
        cone_particles(host, me);
    }
}

/// Anti-Magic for `ANTI_MAGIC_TICKS`, dispelling the class powers' magical buffs as it lands.
fn apply_anti_magic(host: &mut dyn ServerHost, e: EntityRef) {
    let living = LivingRef::new(e);
    let had = host.effect_key(ANTI_MAGIC).is_some_and(|k| {
        living
            .effects(host)
            .unwrap_or_default()
            .iter()
            .any(|x| x.id == k)
    });
    c::effect(host, e, ANTI_MAGIC, ANTI_MAGIC_TICKS, 0, false, true);
    if !had {
        for id in DISPELLED {
            if let Some(k) = host.effect_key(id) {
                living.remove_effect(host, k);
            }
        }
    }
}

fn cone_particles(host: &mut dyn ServerHost, me: EntityRef) {
    let eye = central_eye(host, me);
    let dir = gaze(host, me);
    let side = if dir[1].abs() > 0.95 {
        [1.0, 0.0, 0.0]
    } else {
        // dir × (0, 1, 0)
        let s = [-dir[2], 0.0, dir[0]];
        let l = (s[0] * s[0] + s[2] * s[2]).sqrt();
        [s[0] / l, 0.0, s[2] / l]
    };
    // side × dir
    let up = [
        side[1] * dir[2] - side[2] * dir[1],
        side[2] * dir[0] - side[0] * dir[2],
        side[0] * dir[1] - side[1] * dir[0],
    ];
    let tan = CONE_HALF_ANGLE.to_radians().tan();
    for _ in 0..10 {
        let t = 1.0 + c::rand_f32() as f64 * (CONE_RANGE - 1.0);
        let angle = c::rand_f32() as f64 * std::f64::consts::TAU;
        let r = t * tan * (c::rand_f32() as f64).sqrt();
        let (cs, sn) = (angle.cos() * r, angle.sin() * r);
        let p = [
            eye[0] + dir[0] * t + side[0] * cs + up[0] * sn,
            eye[1] + dir[1] * t + side[1] * cs + up[1] * sn,
            eye[2] + dir[2] * t + side[2] * cs + up[2] * sn,
        ];
        c::dust(host, me, CONE_DUST, 1.0, p, 1, [0.0; 3]);
    }
}

/// Server side of `AntiMagicEffect.blocks`: a player in the cone's after-effect can't use class specials, and
/// is told why (for `obstacles::arcane_seal::set_anti_magic` and the class powers).
pub fn anti_magic_blocks(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let Some(key) = host.effect_key(ANTI_MAGIC) else {
        return false;
    };
    let suppressed = LivingRef::new(player.entity())
        .effects(host)
        .unwrap_or_default()
        .iter()
        .any(|e| e.id == key);
    if suppressed {
        let _ = player.action_bar(
            host,
            Text::translate("effect.dndclasses.anti_magic.blocked", vec![]),
        );
    }
    suppressed
}

/// Frightened creatures can't bring themselves to come near it.
fn drive_back_frightened(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(uuid) = me.known_uuid(host) else {
        return;
    };
    let (min, max) = c::box_grown(host, me, FEAR_RADIUS);
    let p = c::pos(host, me);
    for e in c::living_in(host, me, min, max) {
        if e.id() == me.id() {
            continue;
        }
        let creature = Creature::of(host, e);
        if !crate::d20::conditions::has_from(
            creature,
            crate::d20::conditions::Condition::Frightened,
            Some(uuid),
        ) {
            continue;
        }
        let q = c::pos(host, e);
        let (mut ax, mut az) = (q[0] - p[0], q[2] - p[2]);
        if ax * ax + az * az < 1.0e-4 {
            (ax, az) = (1.0, 0.0);
        }
        let len = (ax * ax + az * az).sqrt();
        c::add_velocity(host, e, [ax / len * 0.7, 0.25, az / len * 0.7]);
    }
}

// ---- Rays (`BeholderRays`) ----

/// Where eyestalk `stalk`'s eye is: its bone's pivot at rest, turned with the body (the Java reads the stalk's
/// hit shape, which follows the rest pose on the server).
fn stalk_eye(host: &mut dyn ServerHost, me: EntityRef, stalk: usize) -> [f64; 3] {
    let p = c::pos(host, me);
    let pivot = crate::entities::geo::asset("beholder").and_then(|a| {
        let i = a.model.bone(&stalk_bone("eye_", stalk))?;
        Some(a.model.bones[i].pivot)
    });
    let Some(pv) = pivot else {
        return [p[0], p[1] + HEIGHT + 0.8, p[2]];
    };
    // Model texels from the root (24 above the feet, y down) drawn after `scale(-1, -1, 1)` and
    // `rotate(180 - yaw)`.
    let (mx, h, mz) = (
        -(pv[0] as f64) / 16.0,
        (24.0 - pv[1] as f64) / 16.0,
        pv[2] as f64 / 16.0,
    );
    let yaw = me.body_yaw(host).unwrap_or(0.0) as f64;
    let th = (180.0 - yaw).to_radians();
    let (x, z) = (
        mx * th.cos() + mz * th.sin(),
        -mx * th.sin() + mz * th.cos(),
    );
    [p[0] + x, p[1] + h, p[2] + z]
}

fn tick_rays(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let charges = BRAINS.read(me.id(), |b| b.charges.clone());
    let mut fire = Vec::new();
    let mut kept = Vec::new();
    for mut charge in charges {
        let eye = stalk_eye(host, me, charge.stalk);
        c::dust(
            host,
            me,
            Ray::of_stalk(charge.stalk).rgb(),
            1.2,
            eye,
            3,
            [0.15; 3],
        );
        charge.ticks -= 1;
        if charge.ticks <= 0 {
            fire.push(charge)
        } else {
            kept.push(charge)
        }
    }
    BRAINS.with(me.id(), |b| b.charges = kept);
    for charge in fire {
        fire_ray(host, me, charge);
    }

    let enraged = is_enraged(me.id());
    let ready = BRAINS.with(me.id(), |b| {
        if !b.charges.is_empty() {
            return false;
        }
        b.ray_cooldown -= 1;
        b.ray_cooldown <= 0
    });
    if !ready
        || !LivingRef::new(me)
            .has_line_of_sight(host, target)
            .unwrap_or(false)
    {
        return;
    }
    let Some(bb) = target.bounding_box(host) else {
        return;
    };
    let aim = [
        (bb[0][0] + bb[1][0]) / 2.0,
        (bb[0][1] + bb[1][1]) / 2.0,
        (bb[0][2] + bb[1][2]) / 2.0,
    ];
    let volley = if enraged { 2 } else { 1 };
    let any = BRAINS.with(me.id(), |b| {
        for _ in 0..volley {
            let Some(stalk) = pick_stalk(b.closed, &b.charges, b.last_ray) else {
                break;
            };
            // Aimed where the target is now: it has CHARGE_TICKS to get out of the way.
            b.charges.push(Charge {
                stalk,
                aim,
                ticks: CHARGE_TICKS,
            });
            b.last_ray = Some(Ray::of_stalk(stalk));
        }
        b.ray_cooldown = if enraged {
            ENRAGED_RAY_COOLDOWN
        } else {
            RAY_COOLDOWN
        };
        !b.charges.is_empty()
    });
    if any {
        c::sound(host, me, "minecraft:block.beacon.power_select", 1.0, 1.6);
    }
}

/// A random open eye, preferring a different ray from the last; None if every eye is shut or charging.
fn pick_stalk(closed: u8, charges: &[Charge], last: Option<Ray>) -> Option<usize> {
    let mut open = Vec::new();
    let mut fresh = Vec::new();
    for i in 0..STALKS {
        if closed & (1 << i) != 0
            || charges
                .iter()
                .any(|c| Ray::of_stalk(c.stalk) == Ray::of_stalk(i))
        {
            continue;
        }
        open.push(i);
        if Some(Ray::of_stalk(i)) != last {
            fresh.push(i);
        }
    }
    let pool = if fresh.is_empty() { open } else { fresh };
    (!pool.is_empty()).then(|| pool[c::rand_int(pool.len() as i32) as usize])
}

fn fire_ray(host: &mut dyn ServerHost, me: EntityRef, charge: Charge) {
    let ray = Ray::of_stalk(charge.stalk);
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    c::log_action(host, me, &format!("ray {}", ray.id()), target);
    let Some(level) = me.level(host) else {
        return;
    };
    let from = stalk_eye(host, me, charge.stalk);
    let dir = [
        charge.aim[0] - from[0],
        charge.aim[1] - from[1],
        charge.aim[2] - from[2],
    ];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if len * len < 1.0e-4 {
        return;
    }
    let unit = [dir[0] / len, dir[1] / len, dir[2] / len];
    let mut to = [
        from[0] + unit[0] * RAY_RANGE,
        from[1] + unit[1] * RAY_RANGE,
        from[2] + unit[2] * RAY_RANGE,
    ];
    if let Some(hit) = level.clip(
        host,
        from,
        to,
        mod_api::ClipBlock::Collider,
        mod_api::ClipFluid::None,
    ) && !hit.miss
    {
        to = hit.location;
    }
    // `ProjectileUtil.getEntityCollision`: the nearest living thing whose box (grown by its margin) the segment
    // passes through.
    let min = [
        from[0].min(to[0]) - 1.0,
        from[1].min(to[1]) - 1.0,
        from[2].min(to[2]) - 1.0,
    ];
    let max = [
        from[0].max(to[0]) + 1.0,
        from[1].max(to[1]) + 1.0,
        from[2].max(to[2]) + 1.0,
    ];
    let mut victim = None;
    let mut best = f64::MAX;
    for e in c::living_in(host, me, min, max) {
        if e.id() == me.id() || !c::is_alive(host, e) || c::is_untouchable_player(host, e) {
            continue;
        }
        let Some(bb) = e.bounding_box(host) else {
            continue;
        };
        let grow = 0.3;
        let lo = [bb[0][0] - grow, bb[0][1] - grow, bb[0][2] - grow];
        let hi = [bb[1][0] + grow, bb[1][1] + grow, bb[1][2] + grow];
        if let Some(t) = segment_box(from, to, lo, hi)
            && t < best
        {
            best = t;
            victim = Some(e);
        }
    }
    if victim.is_some() {
        to = [
            from[0] + (to[0] - from[0]) * best,
            from[1] + (to[1] - from[1]) * best,
            from[2] + (to[2] - from[2]) * best,
        ];
    }
    let length = c::dist_sq(from, to).sqrt();
    let mut d = 0.0;
    while d < length {
        let p = [
            from[0] + unit[0] * d,
            from[1] + unit[1] * d,
            from[2] + unit[2] * d,
        ];
        c::dust(host, me, ray.rgb(), 1.2, p, 1, [0.0; 3]);
        d += 0.35;
    }
    level.play_sound(
        host,
        "minecraft:entity.evoker.cast_spell",
        from,
        mod_api::SoundSource::Hostile,
        1.5,
        1.4,
    );
    if let Some(v) = victim {
        apply_ray(host, me, ray, v);
    }
}

/// Where along `from`→`to` (0 to 1) the segment enters the box, if it does.
pub fn segment_box(from: [f64; 3], to: [f64; 3], lo: [f64; 3], hi: [f64; 3]) -> Option<f64> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for i in 0..3 {
        let d = to[i] - from[i];
        if d.abs() < 1.0e-12 {
            if from[i] < lo[i] || from[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[i] - from[i]) / d, (hi[i] - from[i]) / d);
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        t0 = t0.max(a);
        t1 = t1.min(b);
        if t0 > t1 {
            return None;
        }
    }
    Some(t0)
}

/// A ray's effect after the victim's save (DC 15, 16 enraged; one roll per ray): DEX against slowing (the sting
/// still lands), STR against levitation, CON against enervation (half damage), WIS against fear (just a moment's
/// darkness).
fn apply_ray(host: &mut dyn ServerHost, me: EntityRef, ray: Ray, victim: EntityRef) {
    let enraged = is_enraged(me.id());
    let (label, ability, halves, effect) = ray.save();
    let dc = if enraged { LAST_PHASE_DC } else { BOSS_DC };
    let tag = format!("ray:{}", ray.id());
    let creature = Creature::of(host, victim);
    let mut save = crate::d20::saves::of(creature, ability, dc)
        .label(label)
        .source(Some(me))
        .exposure_entity(Some(me), &tag, RAY_WINDOW)
        .on_success(effect);
    if halves {
        save = save.halves_damage();
    }
    match ray {
        Ray::Slow => {
            let result = save
                .on_failure("save.dndclasses.effect.slowing_ray.failure")
                .roll(host);
            victim.hurt(host, "minecraft:indirect_magic", 2.0, Some(me), Some(me));
            if result.failed() {
                c::effect(host, victim, "minecraft:slowness", 120, 2, false, true);
            }
        }
        Ray::Levitation => {
            let result = save
                .on_failure("save.dndclasses.effect.telekinetic_ray.failure")
                .roll(host);
            if result.failed() {
                c::effect(host, victim, "minecraft:levitation", 50, 1, false, true);
            }
        }
        Ray::Damage => {
            let full = if enraged { 10.0 } else { 8.0 };
            // `DragonSaves.isUnaffected`: nothing to save against, so the full blow lands (and does nothing).
            let amount = if crate::entities::dragons::breath::is_unaffected(
                host,
                victim,
                "minecraft:indirect_magic",
            ) {
                full
            } else {
                save.roll(host).damage(full)
            };
            victim.hurt(host, "minecraft:indirect_magic", amount, Some(me), Some(me));
        }
        Ray::Fear => {
            let result = save
                .tags(&["fear"])
                .on_failure("save.dndclasses.effect.fear_ray.failure")
                .roll(host);
            if result.failed() {
                crate::d20::conditions::of(creature, crate::d20::conditions::Condition::Frightened)
                    .source(host, Some(me))
                    .key("fear_ray")
                    .ticks(FEAR_RAY_TICKS)
                    .save_label(label)
                    .repeat_save(Ability::Wis, dc, FEAR_REPEAT_TICKS)
                    .save_tags(&["fear"])
                    .apply(host);
                c::effect(host, victim, "minecraft:darkness", 80, 0, false, true);
            } else {
                c::effect(host, victim, "minecraft:darkness", 20, 0, false, true);
            }
        }
    }
}

/// Registers the ray saves for creature study (`BossSaves` entries).
pub fn register_saves() {
    for ray in Ray::ALL {
        let (label, ability, halves, effect) = ray.save();
        crate::d20::saves::register_mob_save(ID, label, ability, BOSS_DC, halves, effect);
    }
}

// ---- Enrage and death ----

fn enrage(host: &mut dyn ServerHost, me: EntityRef) {
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    c::log_action(host, me, "enrage", target);
    c::sound(host, me, "minecraft:entity.elder_guardian.curse", 2.0, 0.8);
    // It opens every eye in its fury.
    BRAINS.with(me.id(), |b| {
        b.closed = 0;
        b.gazing = false;
        b.mode_ticks = ENRAGED_RAYS_TICKS;
    });
    for i in 0..STALKS {
        let _ = sync::set_flag(host, me, 1 << i, false);
    }
}

/// A solid hit (at least [`EYE_SHUT_DAMAGE`]) on eyestalk `stalk` shuts that eye for a while and drops its
/// charge (`damagePart`).
pub fn shut_eye(host: &mut dyn ServerHost, me: EntityRef, stalk: usize, amount: f32) {
    if stalk >= STALKS
        || amount < EYE_SHUT_DAMAGE
        || BRAINS.read(me.id(), |b| b.closed & (1 << stalk) != 0)
    {
        return;
    }
    let age = me.tick_count(host).unwrap_or(0) as i64;
    BRAINS.with(me.id(), |b| {
        b.closed |= 1 << stalk;
        b.reopen_at[stalk] = age + EYE_SHUT_TICKS;
        b.charges.retain(|c| c.stalk != stalk);
    });
    let _ = sync::set_flag(host, me, 1 << stalk, true);
    c::sound(host, me, "minecraft:entity.guardian.hurt_land", 1.5, 0.6);
}

fn on_death(host: &mut dyn ServerHost, me: EntityRef) {
    FIGHT.on_death(host, me);
    // A lair's eye tyrant was floating over a way down: its floor splits open into an Underdark rift.
    let home = BRAINS.read(me.id(), |b| b.home).or_else(|| {
        SAVED
            .get(host, Holder::Entity(me.id()))
            .ok()
            .and_then(|s| s.home)
    });
    if let (Some(home), Some(level)) = (home, me.level(host)) {
        tear_open(host, me, level, [home[0], home[1] - LAIR_HOVER, home[2]]);
    }
}

/// How far over its lair's floor the Beholder's home is (`BeholderCavernPiece.HOVER`).
const LAIR_HOVER: i32 = 5;

/// `UnderdarkRifts.tearOpen`: the 3x3 middle of a lair's floor eye turns to Rift Veil and the iris round it cracks.
/// Only over a lair's floor (its obsidian pupil), and only once.
fn tear_open(host: &mut dyn ServerHost, me: EntityRef, level: mod_api::LevelRef, centre: [i32; 3]) {
    let id_at = |host: &mut dyn ServerHost, p: [i32; 3]| {
        level
            .block_state(host, p)
            .and_then(|s| host.block_state_string(s))
            .unwrap_or_default()
    };
    let here = id_at(host, centre);
    // TODO(horizon-api): `getStructureContaining(home, BEHOLDER_LAIR)` has no read; the lair's pupil block stands in.
    if !here.starts_with("minecraft:obsidian") {
        return;
    }
    let (Some(veil), Some(deepslate), Some(cracked)) = (
        host.block_state_id(crate::blocks::underdark::RIFT_VEIL),
        host.block_state_id("minecraft:deepslate"),
        host.block_state_id("minecraft:cracked_deepslate_tiles"),
    ) else {
        return;
    };
    for dx in -2..=2 {
        for dz in -2..=2 {
            let p = [centre[0] + dx, centre[1], centre[2] + dz];
            if dx.abs() <= 1 && dz.abs() <= 1 {
                let _ = level.set_block(host, p, veil, crate::blocks::notify_all());
                let below = [p[0], p[1] - 1, p[2]];
                let fx = below[0] as f64;
                let (fy, fz) = (below[1] as f64, below[2] as f64);
                if !level
                    .has_collisions(
                        host,
                        [
                            fx + 0.01,
                            fy + 0.01,
                            fz + 0.01,
                            fx + 0.99,
                            fy + 0.99,
                            fz + 0.99,
                        ],
                    )
                    .unwrap_or(true)
                {
                    let _ = level.set_block(host, below, deepslate, crate::blocks::notify_all());
                }
            } else if c::rand_f32() < 0.5 {
                let _ = level.set_block(host, p, cracked, crate::blocks::notify_all());
            }
        }
    }
    let at = [
        centre[0] as f64 + 0.5,
        centre[1] as f64 + 0.5,
        centre[2] as f64 + 0.5,
    ];
    level.play_sound(
        host,
        "minecraft:entity.ravager.roar",
        at,
        mod_api::SoundSource::Hostile,
        2.0,
        0.5,
    );
    level.play_sound(
        host,
        "minecraft:entity.generic.explode",
        at,
        mod_api::SoundSource::Blocks,
        1.5,
        0.6,
    );
    c::particles(
        host,
        me,
        "minecraft:explosion",
        [at[0], at[1] + 0.5, at[2]],
        6,
        [1.5, 0.2, 1.5],
        0.0,
    );
    c::particles(
        host,
        me,
        "minecraft:reverse_portal",
        [at[0], at[1] + 0.5, at[2]],
        120,
        [1.2, 0.3, 1.2],
        0.05,
    );
    for player in level.online_players(host).unwrap_or_default() {
        if c::dist_sq(c::pos(host, player.entity()), at) < 64.0 * 64.0 {
            let mut line = Text::translate("underdark.dndclasses.beholder_rift", vec![]);
            line.style.color = Some("gray".into());
            line.style.italic = Some(true);
            let _ = player.tell(host, line);
        }
    }
    log::info!(
        "[dndclasses] [Underdark] Beholder rift torn open at {} {} {}",
        centre[0],
        centre[1],
        centre[2]
    );
}

// ---- Client ----

pub struct BeholderVisual;

impl GeoVisual for BeholderVisual {
    fn asset(&self) -> &'static str {
        "beholder"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/beholder/beholder"
    }
    fn base_animation(&self, _: &AnimView<'_>) -> Option<&'static str> {
        Some("idle")
    }
    /// Tilts the body to its gaze and shuts the closed eyes (lid instead of eye).
    fn adjust(
        &self,
        asset: &crate::entities::geo::GeoAsset,
        view: &AnimView<'_>,
        pose: &mut [crate::entities::geo::controller::BonePose],
    ) {
        let model = &asset.model;
        if let (Some(i), Some(l)) = (model.bone("body"), view.living)
            && let Some(p) = pose.get_mut(i)
        {
            p.rot[0] += l.x_rot.to_radians();
        }
        let mut hide = |bone: &str| {
            if let Some(i) = model.bone(bone)
                && let Some(p) = pose.get_mut(i)
            {
                p.scale = [0.0; 3];
            }
        };
        let shut = view.has(FLAG_CENTRAL_SHUT);
        hide(if shut { "central_eye" } else { "central_lid" });
        for stalk in 0..STALKS {
            let closed = view.has(1 << stalk);
            hide(&stalk_bone(if closed { "eye_" } else { "lid_" }, stalk));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stalks_pair_up() {
        assert_eq!(Ray::of_stalk(0), Ray::Slow);
        assert_eq!(Ray::of_stalk(7), Ray::Fear);
        assert_eq!(stalk_bone("eye_", 3), "eye_levitation_right");
        assert_eq!(stalk_bone("lid_", 4), "lid_damage_left");
    }

    #[test]
    fn cone() {
        let gaze = [0.0, 0.0, 1.0];
        assert!(in_cone([0.0, 0.0, 10.0], gaze));
        assert!(!in_cone([0.0, 0.0, 21.0], gaze));
        assert!(!in_cone([10.0, 0.0, 10.0], gaze)); // 45 degrees off
        assert!(in_cone([1.0, 0.0, -0.5], gaze)); // right by the eye
    }

    #[test]
    fn home_leash() {
        let p = keep_near_home(Some([0, 64, 0]), 5.0, [20.5, 80.0, 0.5]);
        assert!((p[0] - 5.5).abs() < 1.0e-9 && (p[1] - 70.0).abs() < 1.0e-9);
        assert_eq!(
            keep_near_home(Some([0, 64, 0]), 0.0, [20.0, 80.0, 0.0]),
            [20.0, 80.0, 0.0]
        );
    }

    #[test]
    fn picks_a_fresh_ray() {
        for _ in 0..20 {
            let s = pick_stalk(0, &[], Some(Ray::Slow)).unwrap();
            assert_ne!(Ray::of_stalk(s), Ray::Slow);
        }
        assert_eq!(pick_stalk(0xFF, &[], None), None);
    }

    #[test]
    fn segment_hits_box() {
        let t = segment_box(
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [4.0, -1.0, -1.0],
            [6.0, 1.0, 1.0],
        )
        .unwrap();
        assert!((t - 0.4).abs() < 1.0e-9);
        assert!(
            segment_box(
                [0.0, 5.0, 0.0],
                [10.0, 5.0, 0.0],
                [4.0, -1.0, -1.0],
                [6.0, 1.0, 1.0]
            )
            .is_none()
        );
    }

    #[test]
    fn looking_south_is_plus_z() {
        let v = look_vector(0.0, 0.0);
        assert!(v[2] > 0.99);
    }
}
