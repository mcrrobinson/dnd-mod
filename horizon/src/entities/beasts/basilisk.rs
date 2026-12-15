//! Basilisk (Java `BasiliskEntity`, `BasiliskSaves`, its model and renderer): a slow, heavily
//! armoured eight-legged lizard of the deep caves.
//!
//! - **Petrifying gaze** (passive): every [`GAZE_INTERVAL`] ticks, each player within
//!   [`GAZE_RANGE`] blocks who can see it and looks within [`GAZE_ANGLE`]° of its eyes makes a CON
//!   save, at most once per [`GAZE_ROLL_TICKS`] ticks. A failure starts turning them to stone
//!   (Restrained, key [`PETRIFYING_KEY`], with a repeat save that ends it or escalates to
//!   Petrified); failing by [`FAIL_BY`] or more petrifies at once. Blind players are safe.
//! - **Shield reflection**: a player raising a shield toward it makes no save; the basilisk saves
//!   against its own gaze (once per [`REFLECT_COOLDOWN`]) and on a failure becomes a statue.
//! - Other creatures in range facing it save every [`MOB_GAZE_INTERVAL`] ticks or become statues.
//! - **Bite**: 6 damage and a CON save against Poisoned and Poison I.
//!
//! The gaze runs from the part's tick, so it works on a `NoAI` basilisk too, and stops while the
//! basilisk can't act.

use mod_api::{
    EntityPart, EntityRef, GeneralEntityTickEvent, GoalRegistrar, LivingRef, ServerHost, Text,
};

use crate::core::Ability;
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::interop::d20::{self, Condition, SaveContext};

pub const ID: &str = "dndclasses:basilisk";

pub const GAZE_INTERVAL: i32 = 20;
pub const GAZE_RANGE: f64 = 8.0;
pub const GAZE_ANGLE: f64 = 30.0;
pub const GAZE_ROLL_TICKS: i64 = 100;
pub const SHIELD_ANGLE: f64 = 60.0;
pub const REFLECT_COOLDOWN: i64 = 200;
pub const MOB_GAZE_INTERVAL: i32 = 100;
/// How much bigger than basilisk.geo.json it's drawn: the model is 1.97 tall.
pub const MODEL_SCALE: f32 = 2.25;
/// How far in front of its centre the eyes are: 1.15 in the .geo.json.
const HEAD_FORWARD: f64 = 1.15 * MODEL_SCALE as f64;
/// Eye height: 0.7 in the .geo.json.
const EYE_HEIGHT: f64 = 0.7 * MODEL_SCALE as f64;
/// Bite reach from its centre to the target's (the snout is about 3.4 blocks ahead).
pub const BITE_REACH: f64 = 4.0;

// `BasiliskSaves`
pub const GAZE_DC: i32 = 12;
pub const BITE_DC: i32 = 12;
pub const GAZE_REPEAT_TICKS: i32 = 40;
pub const PETRIFIED_TICKS: i32 = 200;
pub const FAIL_BY: i32 = 5;
pub const POISON_TICKS: i32 = 100;
/// The condition key of the gaze's Restrained and Petrified (the Salve of Stone to Flesh removes it).
pub const PETRIFYING_KEY: &str = "petrifying";

const GAZE_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.basilisk_gaze",
    effect_key: "save.dndclasses.effect.basilisk_gaze",
    source: None,
    tags: &["petrify"],
};
const BITE_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.basilisk_bite",
    effect_key: "save.dndclasses.effect.basilisk_bite",
    source: None,
    tags: &["poison"],
};
const REFLECT_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.basilisk_reflection",
    effect_key: "save.dndclasses.effect.basilisk_gaze",
    source: None,
    tags: &["petrify"],
};

const FLAG_STATUE: u32 = 1;

#[derive(Clone, Debug, Default)]
struct Basilisk {
    /// Player uuid → world time their next gaze save may roll. Not saved.
    next_gaze_roll: Vec<(u128, i64)>,
    next_reflect: i64,
}

static BRAINS: Brains<Basilisk> = Brains::new();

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
        (1, spec::revenge(false)),
        (2, spec::target_players(true)),
        (3, spec::target_species(spec::MERCHANTS, 10, true, false)),
    ]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 75.0),
        ("minecraft:armor", 10.0),
        ("minecraft:knockback_resistance", 0.8),
        ("minecraft:movement_speed", 0.18),
        ("minecraft:attack_damage", 6.0),
        ("minecraft:follow_range", 16.0),
        // Climbs full blocks like a horse instead of snagging on every ledge.
        ("minecraft:step_height", 1.0),
    ],
    xp: 20,
    goals,
    targets,
    keep: &["BasiliskBite"],
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, BasiliskPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(BasiliskVisual))
    }),
    ..MobSpec::BASE
};

pub struct BasiliskPart;

#[mod_api::horizon_part]
impl EntityPart for BasiliskPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        let mut bite = MeleeGoal::new("BasiliskBite", 1.0, false);
        bite.reach = |_, tw| BITE_REACH * BITE_REACH + tw;
        goals.add_goal(2, bite);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
    }
}

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !c::is_alive(host, me) {
        return;
    }
    let statue = d20::has_condition(host, me, Condition::Petrified);
    let _ = sync::set_flag(host, me, FLAG_STATUE, statue);
    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        bite(host, me, victim);
    }
    if me.tick_count(host).unwrap_or(0) % GAZE_INTERVAL == 0 && d20::can_act(host, me) {
        tick_gaze(host, me);
    }
}

// ---- Bite ----

fn bite(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    if !mob.attack(host, LivingRef::new(victim)) {
        return;
    }
    let _ = sync::trigger(host, me, "bite");
    if !c::is_alive(host, victim) {
        return;
    }
    c::log_action(host, me, "bite", Some(victim));
    let save = d20::roll_save(
        host,
        victim,
        Ability::Con,
        BITE_DC,
        SaveContext {
            source: Some(me),
            ..BITE_SAVE
        },
    );
    if !save.succeeded {
        d20::apply_condition(
            host,
            victim,
            Condition::Poisoned,
            Some(me),
            "",
            POISON_TICKS,
        );
        c::effect(
            host,
            victim,
            "minecraft:poison",
            POISON_TICKS,
            0,
            false,
            true,
        );
    }
}

// ---- Gaze ----

/// Where its eyes are: at the front of the model, ahead of the hitbox centre.
fn eyes_pos(host: &mut dyn ServerHost, me: EntityRef) -> [f64; 3] {
    let p = c::pos(host, me);
    let yaw = (me.body_yaw(host).unwrap_or(0.0) as f64).to_radians();
    [
        p[0] - yaw.sin() * HEAD_FORWARD,
        p[1] + EYE_HEIGHT,
        p[2] + yaw.cos() * HEAD_FORWARD,
    ]
}

/// Whether a viewer at `eye` looking along `look` looks within `degrees` of `target`.
pub fn looks_at(eye: [f64; 3], look: [f64; 3], target: [f64; 3], degrees: f64) -> bool {
    let to = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
    let len = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    if len < 1.0e-4 {
        return true;
    }
    let cos = (look[0] * to[0] + look[1] * to[1] + look[2] * to[2]) / len;
    cos >= degrees.to_radians().cos()
}

fn is_looked_at_by(
    host: &mut dyn ServerHost,
    me: EntityRef,
    viewer: EntityRef,
    degrees: f64,
) -> bool {
    let (Some(eye), Some(look)) = (viewer.eye_position(host), viewer.view_vector(host)) else {
        return false;
    };
    let target = eyes_pos(host, me);
    looks_at(eye, look, target, degrees)
}

fn is_blind(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    if d20::has_condition(host, e, Condition::Blinded) {
        return true;
    }
    let blindness = host.effect_key("minecraft:blindness");
    LivingRef::new(e)
        .effects(host)
        .unwrap_or_default()
        .iter()
        .any(|fx| Some(fx.id) == blindness)
}

/// Already turning to stone or a statue: no new save.
fn already_petrifying(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    d20::has_condition(host, e, Condition::Petrified)
        || d20::has_condition_key(host, e, Condition::Restrained, PETRIFYING_KEY)
}

fn can_see(host: &mut dyn ServerHost, viewer: EntityRef, me: EntityRef) -> bool {
    LivingRef::new(viewer)
        .has_line_of_sight(host, me)
        .unwrap_or(false)
}

fn tick_gaze(host: &mut dyn ServerHost, me: EntityRef) {
    let now = c::game_time(host, me);
    let at = c::pos(host, me);
    let players = me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default();
    let mut gazed = false;
    for player in players {
        let pe = player.entity();
        if player.is_spectator(host).unwrap_or(false)
            || player.is_creative(host).unwrap_or(false)
            || !c::is_alive(host, pe)
            || c::dist_sq(c::pos(host, pe), at) > GAZE_RANGE * GAZE_RANGE
            || is_blind(host, pe)
            || !can_see(host, pe, me)
        {
            continue;
        }
        if LivingRef::new(pe).is_blocking(host).unwrap_or(false)
            && is_looked_at_by(host, me, pe, SHIELD_ANGLE)
        {
            reflect(host, me, pe, now);
            continue;
        }
        if !is_looked_at_by(host, me, pe, GAZE_ANGLE) || already_petrifying(host, pe) {
            continue;
        }
        let uuid = player.uuid();
        let ready = BRAINS.with(me.id(), |b| {
            if b.next_gaze_roll.iter().any(|(u, t)| *u == uuid && now < *t) {
                return false;
            }
            b.next_gaze_roll.retain(|(u, _)| *u != uuid);
            b.next_gaze_roll.push((uuid, now + GAZE_ROLL_TICKS));
            true
        });
        if ready {
            gazed = true;
            gaze(host, me, pe, player);
        }
    }
    if gazed {
        let _ = sync::trigger(host, me, "gaze");
        c::sound(host, me, "minecraft:entity.elder_guardian.curse", 0.35, 1.8);
    }
    if me.tick_count(host).unwrap_or(0) % MOB_GAZE_INTERVAL == 0 {
        gaze_at_mobs(host, me);
    }
}

fn gaze(host: &mut dyn ServerHost, me: EntityRef, pe: EntityRef, player: mod_api::PlayerRef) {
    c::log_action(host, me, "gaze", Some(pe));
    // TODO(horizon-api): the line is GRAY in the Java (`TextStyle` isn't exported).
    let _ = player.action_bar(
        host,
        Text::translate("entity.dndclasses.basilisk.gaze", Vec::new()),
    );
    let save = d20::roll_save(
        host,
        pe,
        Ability::Con,
        GAZE_DC,
        SaveContext {
            source: Some(me),
            ..GAZE_SAVE
        },
    );
    if save.succeeded {
        return;
    }
    if save.total <= GAZE_DC - FAIL_BY {
        d20::apply_condition(
            host,
            pe,
            Condition::Petrified,
            Some(me),
            PETRIFYING_KEY,
            PETRIFIED_TICKS,
        );
    } else {
        petrifying(host, pe, me);
    }
}

/// Starts turning `target` to stone: Restrained with a CON repeat save every
/// [`GAZE_REPEAT_TICKS`] ticks that ends it, or on a failure makes it Petrified for
/// [`PETRIFIED_TICKS`] ticks. Public so other petrifying sources can reuse the basilisk's rule.
pub fn petrifying(host: &mut dyn ServerHost, target: EntityRef, source: EntityRef) {
    d20::apply_repeating(
        host,
        target,
        Condition::Restrained,
        Some(source),
        PETRIFYING_KEY,
        Ability::Con,
        GAZE_DC,
        GAZE_REPEAT_TICKS,
        "save.dndclasses.basilisk_petrify",
        Condition::Petrified,
        PETRIFIED_TICKS,
    );
}

/// A raised shield turns its gaze back on it: it saves against itself or becomes a statue.
fn reflect(host: &mut dyn ServerHost, me: EntityRef, pe: EntityRef, now: i64) {
    if BRAINS.read(me.id(), |b| now < b.next_reflect) {
        return;
    }
    BRAINS.with(me.id(), |b| b.next_reflect = now + REFLECT_COOLDOWN);
    c::log_action(host, me, "reflected gaze", Some(pe));
    let _ = sync::trigger(host, me, "gaze");
    let save = d20::roll_save(
        host,
        me,
        Ability::Con,
        GAZE_DC,
        SaveContext {
            source: Some(pe),
            ..REFLECT_SAVE
        },
    );
    let name = pe.name(host).unwrap_or_default();
    log::info!(
        "[Basilisk] {name} reflects its gaze back with a shield: {}",
        if save.succeeded {
            "it resists"
        } else {
            "it turns to stone"
        }
    );
    if save.succeeded {
        return;
    }
    d20::apply_condition(
        host,
        me,
        Condition::Petrified,
        None,
        "reflection",
        d20::INDEFINITE,
    );
    if let Some(player) = c::as_player(host, pe) {
        let mine = Text::literal(me.name(host).unwrap_or_default());
        let _ = player.action_bar(
            host,
            Text::translate("entity.dndclasses.basilisk.reflected", vec![mine]),
        );
    }
    c::sound(host, me, "minecraft:block.stone.place", 1.5, 0.6);
}

/// Other creatures within range that face it (and can see it) save or become statues.
fn gaze_at_mobs(host: &mut dyn ServerHost, me: EntityRef) {
    let p = c::pos(host, me);
    let r = GAZE_RANGE;
    let around = c::living_in(
        host,
        me,
        [p[0] - r - 1.6, p[1] - r, p[2] - r - 1.6],
        [p[0] + r + 1.6, p[1] + r + 2.0, p[2] + r + 1.6],
    );
    for mob in around {
        if mob.id() == me.id() || c::as_player(host, mob).is_some() {
            continue;
        }
        let kind = mob.kind(host).map(|k| k.id(host)).unwrap_or_default();
        if kind == ID || kind == "minecraft:armor_stand" || c::dist_sq(c::pos(host, mob), p) > r * r
        {
            continue;
        }
        if already_petrifying(host, mob)
            || is_blind(host, mob)
            || d20::is_immune(host, mob, Condition::Petrified, Some(me))
            || !is_looked_at_by(host, me, mob, GAZE_ANGLE)
            || !can_see(host, mob, me)
        {
            continue;
        }
        c::log_action(host, me, "gaze", Some(mob));
        let save = d20::roll_save(
            host,
            mob,
            Ability::Con,
            GAZE_DC,
            SaveContext {
                source: Some(me),
                ..GAZE_SAVE
            },
        );
        if !save.succeeded {
            d20::apply_condition(
                host,
                mob,
                Condition::Petrified,
                Some(me),
                PETRIFYING_KEY,
                d20::INDEFINITE,
            );
        }
    }
}

// ---- Client ----

pub struct BasiliskVisual;

impl GeoVisual for BasiliskVisual {
    fn asset(&self) -> &'static str {
        "basilisk"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/basilisk"
    }
    fn scale(&self) -> f32 {
        MODEL_SCALE
    }
    fn turns_head(&self) -> bool {
        true
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(FLAG_STATUE) {
            "statue"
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
    fn gaze_cone() {
        let eye = [0.0, 0.0, 0.0];
        assert!(looks_at(eye, [0.0, 0.0, 1.0], [0.0, 0.0, 5.0], GAZE_ANGLE));
        // 45 degrees off: outside the 30 degree gaze, inside the 60 degree shield cone.
        assert!(!looks_at(eye, [0.0, 0.0, 1.0], [5.0, 0.0, 5.0], GAZE_ANGLE));
        assert!(looks_at(
            eye,
            [0.0, 0.0, 1.0],
            [5.0, 0.0, 5.0],
            SHIELD_ANGLE
        ));
    }
}
