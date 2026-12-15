//! Magmamunchers (Java `MagmamuncherEntity`, `MagmamuncherAlphaEntity`, their models and renderers).
//!
//! - **Magmamuncher**: a 60 HP Nether beast that never starts a fight but fights back when hit, and
//!   so do the others nearby. Fire immune (declared), walks through fire and lava.
//! - **Magmamuncher Alpha**: the Nether's boss, the same model at 2.5x. Its bites set targets alight
//!   for [`BITE_FIRE_SECONDS`] s. Below half health it enrages: faster, harder bites, longer burns,
//!   two Magmamunchers called to its side, and volleys of [`SPIT_VOLLEY`] small fireballs every
//!   [`SPIT_COOLDOWN`] ticks at targets [`SPIT_MIN_RANGE`]-[`SPIT_MAX_RANGE`] blocks off.

use mod_api::{
    AttributeModifier, AttributeOperation, BossBarColor, BossBarOverlay, Compound, EntityPart,
    EntityRef, GeneralEntityTickEvent, GoalRegistrar, Identifier, LivingRef, ModifierLifetime,
    ServerHost, SpawnReason,
};

use crate::entities::boss::{self, BossFight, Phase};
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;

pub const MUNCHER: &str = "dndclasses:magmamuncher";
pub const ALPHA: &str = "dndclasses:magmamuncher_alpha";

pub const BITE_FIRE_SECONDS: i32 = 4;
pub const ENRAGED_BITE_FIRE_SECONDS: i32 = 8;
pub const SPIT_COOLDOWN: i64 = 80;
pub const SPIT_VOLLEY: usize = 3;
pub const SPIT_MIN_RANGE: f64 = 4.0;
pub const SPIT_MAX_RANGE: f64 = 20.0;
pub const PACK_SIZE: usize = 2;
const BITES: [&str; 3] = ["attack1", "attack2", "attack3"];
const ENRAGE_SPEED_ID: &str = "dndclasses:magmamuncher_alpha_enrage_speed";
const ENRAGE_DAMAGE_ID: &str = "dndclasses:magmamuncher_alpha_enrage_damage";

#[derive(Clone, Debug, Default)]
struct Alpha {
    next_spit: i64,
}

static ALPHAS: Brains<Alpha> = Brains::new();

// ---- Magmamuncher ----

fn muncher_goals() -> GoalList {
    vec![
        (1, spec::swim()),
        // TODO(horizon-api): `SitGoal` and `FollowOwnerGoal(1.0, 10, 2)` have no goal spec. The Java
        // never tames a Magmamuncher (no taming interaction), so they never run there either.
        (5, spec::wander_far(1.0)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

fn muncher_targets() -> GoalList {
    // TODO(horizon-api): `TrackOwnerAttackerGoal` / `AttackWithOwnerGoal` (owner goals, inert untamed).
    // Never starts a fight, but fights back when hit, and so do the others nearby.
    vec![(3, spec::revenge(true))]
}

pub static MUNCHER_SPEC: MobSpec = MobSpec {
    id: MUNCHER,
    attributes: &[
        ("minecraft:max_health", 60.0),
        ("minecraft:movement_speed", 0.2),
        ("minecraft:attack_damage", 6.0),
    ],
    xp: 10,
    goals: muncher_goals,
    targets: muncher_targets,
    keep: &["MagmamuncherMelee"],
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(MUNCHER, MuncherPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(
            e,
            MUNCHER,
            std::sync::Arc::new(MuncherVisual(false)),
        )
    }),
    ..MobSpec::BASE
};

pub struct MuncherPart;

#[mod_api::horizon_part]
impl EntityPart for MuncherPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(3, MeleeGoal::new("MagmamuncherMelee", 1.0, true));
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id))
            && let Some(mob) = host.mob(me)
        {
            mob.attack(host, LivingRef::new(victim));
        }
    }
}

/// `entity_interact` on a Magmamuncher: the Java's can't be tamed or bred, so the wolf template's
/// bone taming is refused (the click is consumed).
pub fn refuses_item(host: &dyn mod_api::Host, stack: Option<&mod_api::ItemStack>) -> bool {
    stack.is_some_and(|s| crate::items::stack::is(host, s, "minecraft:bone"))
}

// ---- Alpha ----

fn alpha_goals() -> GoalList {
    vec![
        (1, spec::swim()),
        (5, spec::wander_far(0.8)),
        (6, spec::look_at_player(12.0)),
        (7, spec::look_around()),
    ]
}

fn alpha_targets() -> GoalList {
    vec![
        // `RevengeGoal(this, MagmamuncherEntity.class)`: wild munchers are its kin; dropped in the tick.
        (1, spec::revenge(false)),
        (2, spec::target_players(true)),
    ]
}

pub static ALPHA_FIGHT: BossFight = BossFight {
    range: 48.0,
    music: Some("dndclasses:music.dragon_fight"),
    phases: &[Phase {
        below: 0.5,
        color: BossBarColor::Red,
        on_enter: enrage,
    }],
    ..BossFight::new(BossBarColor::Yellow, BossBarOverlay::Notched10)
};

pub static ALPHA_SPEC: MobSpec = MobSpec {
    id: ALPHA,
    attributes: &[
        ("minecraft:max_health", 300.0),
        ("minecraft:armor", 10.0),
        ("minecraft:armor_toughness", 2.0),
        ("minecraft:knockback_resistance", 1.0),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:attack_damage", 14.0),
        ("minecraft:attack_knockback", 1.5),
        ("minecraft:follow_range", 32.0),
    ],
    xp: 100,
    goals: alpha_goals,
    targets: alpha_targets,
    keep: &["MagmamuncherAlphaMelee"],
    forget: Some(|id| ALPHAS.forget(id)),
    clear: Some(|| ALPHAS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ALPHA, AlphaPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ALPHA, std::sync::Arc::new(MuncherVisual(true)))
    }),
    on_death: Some(|host, e| ALPHA_FIGHT.on_death(host, e)),
    ..MobSpec::BASE
};

pub struct AlphaPart;

#[mod_api::horizon_part]
impl EntityPart for AlphaPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, MeleeGoal::new("MagmamuncherAlphaMelee", 1.1, true));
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
        alpha_tick(host, me);
        ALPHA_FIGHT.tick(host, me);
        // Once it has fought a player it stays, so kiting it out of range can't despawn it.
        if ALPHA_FIGHT.is_fighting_player(host, me)
            && let Some(mob) = host.mob(me)
        {
            mob.set_persistence_required(host);
        }
    }
}

fn is_enraged(me: u32) -> bool {
    boss::phase(me) >= 1
}

fn is_wild_muncher(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    e.kind(host).is_some_and(|k| k.id(host) == MUNCHER) && LivingRef::new(e).owner(host).is_none()
}

fn alpha_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let target = mob
        .target(host)
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t));
    // `isTeammate`: it never goes for a wild Magmamuncher.
    if let Some(t) = target
        && is_wild_muncher(host, t)
    {
        mob.set_target(host, None);
        return;
    }
    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        bite(host, me, victim);
    }
    let age = me.tick_count(host).unwrap_or(0);
    if age % 4 == 0 {
        // Embers drifting off its back.
        let p = c::pos(host, me);
        let w = c::width(host, me) * 0.6;
        let at = [
            p[0] + c::rand_signed() as f64 * w,
            c::body_y(host, me, 0.7 + c::rand_f32() as f64 * 0.3),
            p[2] + c::rand_signed() as f64 * w,
        ];
        let kind = if c::rand_f32() < 0.5 {
            "minecraft:flame"
        } else {
            "minecraft:lava"
        };
        c::particles(host, me, kind, at, 1, [0.0, 0.0, 0.0], 0.02);
    }
    let Some(t) = target else {
        return;
    };
    let now = c::game_time(host, me);
    if is_enraged(me.id()) && now >= ALPHAS.read(me.id(), |a| a.next_spit) {
        let d = c::dist_sq(c::pos(host, me), c::pos(host, t)).sqrt();
        if d > SPIT_MIN_RANGE
            && d < SPIT_MAX_RANGE
            && LivingRef::new(me)
                .has_line_of_sight(host, t)
                .unwrap_or(false)
        {
            ALPHAS.with(me.id(), |a| a.next_spit = now + SPIT_COOLDOWN);
            spit_fire(host, me, t);
        }
    }
}

fn bite(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    if mob.attack(host, LivingRef::new(victim)) {
        let seconds = if is_enraged(me.id()) {
            ENRAGED_BITE_FIRE_SECONDS
        } else {
            BITE_FIRE_SECONDS
        };
        // `setOnFireFor`: never shortens a longer burn.
        let ticks = victim.fire_ticks(host).unwrap_or(0).max(seconds * 20);
        victim.set_remaining_fire_ticks(host, ticks);
        let _ = sync::trigger(host, me, BITES[c::rand_int(BITES.len() as i32) as usize]);
    }
}

/// A spread of small fireballs from the mouth, like a blaze volley but all at once.
fn spit_fire(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    c::log_action(host, me, "spit fire", Some(target));
    let _ = sync::trigger(host, me, "attack1");
    if let (Some(mob), Some(eye)) = (host.mob(me), target.eye_position(host)) {
        mob.look_at(host, eye);
    }
    let Some(dimension) = me.level(host).and_then(|l| l.dimension().id(host)) else {
        return;
    };
    let p = c::pos(host, me);
    let mouth_y = c::body_y(host, me, 0.6);
    let t = c::pos(host, target);
    let (dx, dy, dz) = (
        t[0] - p[0],
        c::body_y(host, target, 0.5) - mouth_y,
        t[2] - p[2],
    );
    let distance = c::dist_sq(p, t).sqrt().max(1.0);
    let spread = (dx * dx + dz * dz).sqrt().sqrt() * 0.4;
    for _ in 0..SPIT_VOLLEY {
        let dir = [dx + gaussian() * spread, dy, dz + gaussian() * spread];
        let at = [
            p[0] + dx / distance * 1.5,
            mouth_y,
            p[2] + dz / distance * 1.5,
        ];
        // `new SmallFireballEntity(world, owner, dx, dy, dz)`
        c::summon_hurting_projectile(
            host,
            &dimension,
            "minecraft:small_fireball",
            at,
            dir,
            me,
            Compound::new(),
        );
    }
    c::sound(host, me, "minecraft:entity.blaze.shoot", 2.0, 0.6);
}

fn gaussian() -> f64 {
    let u1 = (c::rand_f32() as f64).max(1.0e-7);
    let u2 = c::rand_f32() as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// Below half health: faster, harder bites, longer burns, fireball volleys and a pack.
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
            0.3,
            AttributeOperation::AddMultipliedBase,
        ),
        (
            "minecraft:attack_damage",
            ENRAGE_DAMAGE_ID,
            6.0,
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
    c::sound(host, me, "minecraft:entity.ravager.roar", 3.0, 0.6);
    let p = c::pos(host, me);
    let (high, mid) = (c::body_y(host, me, 0.8), c::body_y(host, me, 0.5));
    c::particles(
        host,
        me,
        "minecraft:lava",
        [p[0], high, p[2]],
        30,
        [1.2, 0.6, 1.2],
        0.0,
    );
    c::particles(
        host,
        me,
        "minecraft:flame",
        [p[0], mid, p[2]],
        60,
        [1.5, 0.8, 1.5],
        0.05,
    );
    summon_pack(host, me);
    let now = c::game_time(host, me);
    ALPHAS.with(me.id(), |a| a.next_spit = now + 20);
}

/// Two regular Magmamunchers crawl out of the ground to join the fight.
fn summon_pack(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(level) = me.level(host) else {
        return;
    };
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .or_else(|| LivingRef::new(me).last_attacker(host))
        .filter(|t| c::is_alive(host, *t));
    let at = c::pos(host, me);
    for _ in 0..PACK_SIZE {
        // TODO(horizon-api): the Magmamuncher's box isn't readable before it spawns; 1.4 x 1.2 assumed.
        let Some(spot) = c::standing_room(host, level, at, 3.0, 5.5, 12, 1, 2, 0.7, 1.2) else {
            continue;
        };
        let Some(minion) = level.spawn_mob(host, MUNCHER, spot, SpawnReason::MobSummoned) else {
            continue;
        };
        if let (Some(t), Some(m)) = (target, host.mob(minion)) {
            m.set_target(host, Some(LivingRef::new(t)));
        }
        c::particles(
            host,
            minion,
            "minecraft:lava",
            [spot[0], spot[1] + 0.2, spot[2]],
            12,
            [0.5, 0.2, 0.5],
            0.0,
        );
        let mid = c::body_y(host, minion, 0.5);
        c::particles(
            host,
            minion,
            "minecraft:large_smoke",
            [spot[0], mid, spot[2]],
            15,
            [0.5, 0.5, 0.5],
            0.02,
        );
    }
}

// ---- Client ----

pub struct MuncherVisual(bool);

impl GeoVisual for MuncherVisual {
    fn asset(&self) -> &'static str {
        "magmamuncher"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/magmamuncher/magma"
    }
    /// The Alpha is the same model scaled up 2.5x to match its box.
    /// TODO(horizon-api): its darker, redder tint (`getRenderColor`, redder still when enraged) has no
    /// colour multiplier in the geo draw.
    fn scale(&self) -> f32 {
        if self.0 { 2.5 } else { 1.0 }
    }
    fn base_transition(&self) -> f32 {
        if self.0 { 4.0 } else { 0.0 }
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.moving { "walk" } else { "idle" })
    }
}
