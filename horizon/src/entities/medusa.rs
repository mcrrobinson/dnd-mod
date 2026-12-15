//! The Medusa (Java `MedusaEntity`, `MedusaSaves`, its model and renderer): lair boss of the Gorgon's Temple.
//!
//! - **Petrifying Gaze**: every 20 ticks (10 enraged) each player within 24 blocks who meets her eyes makes a CON
//!   save; a failure starts them turning to stone (Restrained with a repeat save that escalates to Petrified), a
//!   failure by 5 or more is Petrified at once. Looking away avoids it; a raised shield turns the gaze back on her
//!   (Stunned, 4 damage). Mobs that face her save too and become statues.
//! - **Snake hair**: a bite within 3 blocks, then a CON save or Poisoned.
//! - **Longbow**: volleys of 3 arrows (5 enraged) from 6-24 blocks. She keeps 8-14 blocks away.
//!
//! The gaze runs from the tick, not a goal, so it works on a `NoAI` Medusa too.

use mod_api::{
    BossBarColor, BossBarOverlay, Compound, EntityPart, EntityRef, GeneralEntityTickEvent, Goal,
    GoalContext, GoalFlags, GoalRegistrar, LivingRef, PlayerRef, ServerHost, Tag, Text,
};

use crate::core::Ability;
use crate::d20::Creature;
use crate::d20::conditions::{self, Condition};
use crate::entities::boss::{self, BossFight, Phase};
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains, placed};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;

pub const ID: &str = "dndclasses:medusa";
pub const LOOT_TABLE: &str = "dndclasses:entities/medusa";
/// Command tag on a Medusa placed in a Gorgon's Temple.
pub const LAIR_TAG: &str = "dndclasses.medusa_lair";
pub const XP: i32 = 80;

pub const GAZE_INTERVAL: i64 = 20;
pub const ENRAGED_GAZE_INTERVAL: i64 = 10;
pub const GAZE_RANGE: f64 = 24.0;
pub const MOB_GAZE_RANGE: f64 = 16.0;
/// A player meets her gaze when they look within this many degrees of her eyes...
pub const MEET_ANGLE: f64 = 30.0;
/// ...and she faces them within this many degrees. Also how squarely a shield has to face her.
pub const FACE_ANGLE: f64 = 60.0;
pub const REFLECT_COOLDOWN: i64 = 200;
pub const REFLECT_STUN_TICKS: i32 = 20;
pub const REFLECT_DAMAGE: f32 = 4.0;

pub const BITE_RANGE: f64 = 3.0;
pub const BITE_COOLDOWN: i64 = 30;
pub const VOLLEY_MIN: f64 = 6.0;
pub const VOLLEY_MAX: f64 = 24.0;
pub const VOLLEY_COOLDOWN: i64 = 60;
pub const ENRAGED_VOLLEY_COOLDOWN: i64 = 45;
pub const VOLLEY_ARROWS: i32 = 3;
pub const ENRAGED_VOLLEY_ARROWS: i32 = 5;
/// Total spread of a volley, in degrees.
pub const VOLLEY_SPREAD: f32 = 10.0;
/// Arrow speed 1.6 x damage 2.5 = 4 damage per arrow.
const ARROW_SPEED: f64 = 1.6;
const ARROW_DAMAGE: f64 = 2.5;
const DRAW_TICKS: i32 = 15;

pub const KEEP_MIN: f64 = 8.0;
pub const KEEP_MAX: f64 = 14.0;
/// She leashes this close to her lair.
pub const LEASH: f64 = 24.0;
const SPEECH_RANGE: f64 = 32.0;

/// `MedusaSaves`.
pub const GAZE_DC: i32 = 14;
pub const ENRAGED_GAZE_DC: i32 = GAZE_DC + 1;
pub const SNAKES_DC: i32 = 13;
pub const GAZE_WINDOW: i64 = 100;
pub const PETRIFY_REPEAT_TICKS: i32 = 40;
pub const PETRIFIED_TICKS: i32 = 300;
pub const FAIL_BY_PETRIFIES: i32 = 5;
pub const SNAKE_POISON_TICKS: i32 = 100;
const GAZE_SAVE: &str = "save.dndclasses.medusa_gaze";
const GAZE_EFFECT: &str = "save.dndclasses.effect.medusa_gaze";
const SNAKES_SAVE: &str = "save.dndclasses.medusa_snakes";
const SNAKES_EFFECT: &str = "save.dndclasses.effect.medusa_snakes";

#[derive(Clone, Debug, Default)]
struct Medusa {
    loaded: bool,
    home: Option<[i32; 3]>,
    next_reflect: i64,
    next_bite: i64,
    next_volley: i64,
    /// Ticks left drawing the bow; -1 when not.
    drawing: i32,
    close_ticks: i32,
}

static BRAINS: Brains<Medusa> = Brains::new();

fn is_enraged(me: u32) -> bool {
    boss::phase(me) >= 1
}

pub fn gaze_dc(me: u32) -> i32 {
    if is_enraged(me) {
        ENRAGED_GAZE_DC
    } else {
        GAZE_DC
    }
}

// ---- Specs ----

fn goals() -> GoalList {
    vec![
        (1, spec::swim()),
        (5, spec::wander_far(0.6)),
        (6, spec::look_at_player(16.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        (1, spec::revenge(false)),
        (2, spec::target_players(true)),
        (
            3,
            spec::target_species(&["minecraft:iron_golem"], 10, true, false),
        ),
    ]
}

pub static FIGHT: BossFight = BossFight {
    range: SPEECH_RANGE,
    phases: &[Phase {
        below: 0.5,
        color: BossBarColor::Red,
        on_enter: enrage,
    }],
    ..BossFight::new(BossBarColor::Green, BossBarOverlay::Notched10)
};

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 140.0),
        ("minecraft:armor", 8.0),
        ("minecraft:armor_toughness", 2.0),
        ("minecraft:knockback_resistance", 0.5),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:attack_damage", 6.0),
        ("minecraft:follow_range", 32.0),
    ],
    xp: XP,
    goals,
    targets,
    keep: &["MedusaCombat"],
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, MedusaPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(MedusaVisual))
    }),
    on_death: Some(on_death),
    ..MobSpec::BASE
};

pub struct MedusaPart;

#[mod_api::horizon_part]
impl EntityPart for MedusaPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, CombatGoal);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        FIGHT.tick(host, me);
        if !c::is_alive(host, me) {
            return;
        }
        tick(host, me);
    }
}

/// `CombatGoal`'s controls while she has a target; the part's tick keeps her distance, draws and bites.
struct CombatGoal;

impl Goal for CombatGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "MedusaCombat"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        mob.target(host)
            .is_some_and(|t| t.health(host).is_some_and(|h| h > 0.0))
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        BRAINS.with(cx.mob().entity().id(), |b| {
            b.drawing = -1;
            b.close_ticks = 0;
        });
        cx.stop_navigation();
    }
}

/// Her lair: she keeps within [`KEEP_MAX`] blocks of it while calm, and walks back past [`LEASH`].
pub fn set_home(host: &mut dyn ServerHost, me: EntityRef, home: [i32; 3]) {
    BRAINS.with(me.id(), |b| b.home = Some(home));
    placed::set_home(host, me, home, Some(KEEP_MAX as i32));
    placed::restrict(host, me, home, KEEP_MAX as i32);
}

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    let home = placed::home(host, me).pos;
    match home {
        Some(h) => {
            placed::restrict(host, me, h, KEEP_MAX as i32);
            // A structure boss (`StructureBosses.placeMedusa`) is the temple's.
            if crate::entities::boss::structures::home(host, me).is_some()
                && !me
                    .tags(host)
                    .unwrap_or_default()
                    .iter()
                    .any(|t| t == LAIR_TAG)
            {
                me.add_tag(host, LAIR_TAG);
            }
        }
        None => {
            if let Some(here) = me.block_position(host) {
                set_home(host, me, here);
            }
        }
    }
    if let Some(mob) = host.mob(me) {
        mob.set_persistence_required(host);
    }
    let home = placed::home(host, me).pos;
    BRAINS.with(me.id(), |b| {
        b.loaded = true;
        b.home = home;
        b.drawing = -1;
    });
}

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |b| b.loaded) {
        load(host, me);
    }
    let age = me.tick_count(host).unwrap_or(0) as i64;
    let interval = if is_enraged(me.id()) {
        ENRAGED_GAZE_INTERVAL
    } else {
        GAZE_INTERVAL
    };
    if age % interval == 0 && conditions::can_act(Creature::of(host, me)) {
        gaze(host, me);
    }
    // Lured too far from her temple: drop the chase and walk home.
    if age % 20 == 0
        && let Some(home) = BRAINS.read(me.id(), |b| b.home)
        && let Some(bp) = me.block_position(host)
    {
        let d = [
            (bp[0] - home[0]) as f64,
            (bp[1] - home[1]) as f64,
            (bp[2] - home[2]) as f64,
        ];
        if (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() > LEASH
            && let Some(mob) = host.mob(me)
        {
            mob.set_target(host, None);
            mob.move_to(
                host,
                [home[0] as f64 + 0.5, home[1] as f64, home[2] as f64 + 0.5],
                1.1,
            );
        }
    }
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t));
    if let Some(t) = target {
        combat_tick(host, me, t, age);
    }
}

fn broadcast(host: &mut dyn ServerHost, me: EntityRef, line: Text) {
    let p = c::pos(host, me);
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        if c::dist_sq(c::pos(host, player.entity()), p) < SPEECH_RANGE * SPEECH_RANGE {
            let _ = player.tell(host, line.clone());
        }
    }
}

fn styled(key: &str, name: String, color: &str) -> Text {
    let mut t = Text::translate(key, vec![Text::literal(name)]);
    t.style.color = Some(color.into());
    t.style.italic = Some(true);
    t
}

fn enrage(host: &mut dyn ServerHost, me: EntityRef) {
    let name = me.name(host).unwrap_or_default();
    broadcast(
        host,
        me,
        styled("chat.dndclasses.medusa.enrage", name, "dark_green"),
    );
    c::sound(host, me, "minecraft:entity.cat.hiss", 2.0, 0.6);
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    c::log_action(host, me, "enrage", target);
}

// ---- The gaze ----

/// `Vec3d.fromPolar(pitch, yaw)`.
pub fn polar(pitch: f32, yaw: f32) -> [f64; 3] {
    let (p, y) = ((pitch as f64).to_radians(), (yaw as f64).to_radians());
    let (cp, sp) = (p.cos(), p.sin());
    [-y.sin() * cp, -sp, y.cos() * cp]
}

/// Whether `to` lies within `degrees` of `look`.
pub fn within(look: [f64; 3], to: [f64; 3], degrees: f64) -> bool {
    let (ll, tl) = (
        (look[0] * look[0] + look[1] * look[1] + look[2] * look[2]).sqrt(),
        (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt(),
    );
    if ll < 1.0e-9 || tl < 1.0e-9 {
        return false;
    }
    (look[0] * to[0] + look[1] * to[1] + look[2] * to[2]) / (ll * tl) >= degrees.to_radians().cos()
}

fn eye(host: &mut dyn ServerHost, e: EntityRef) -> [f64; 3] {
    e.eye_position(host).unwrap_or_else(|| c::pos(host, e))
}

/// Where `e`'s face points: its head yaw and pitch.
fn facing(host: &mut dyn ServerHost, e: EntityRef) -> [f64; 3] {
    let pitch = e.rotation(host).map_or(0.0, |r| r[1]);
    let yaw = e
        .head_yaw(host)
        .or_else(|| e.rotation(host).map(|r| r[0]))
        .unwrap_or(0.0);
    polar(pitch, yaw)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn blind(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let creature = Creature::of(host, e);
    conditions::has(creature, Condition::Blinded)
        || host.effect_key("minecraft:blindness").is_some_and(|k| {
            LivingRef::new(e)
                .effects(host)
                .unwrap_or_default()
                .iter()
                .any(|x| x.id == k)
        })
}

/// Already turning to stone (or stone) from her gaze: no new save.
fn petrifying(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let creature = Creature::of(host, e);
    conditions::has(creature, Condition::Petrified)
        || conditions::all(creature)
            .iter()
            .any(|i| i.condition == Condition::Restrained && i.key == "petrifying")
}

/// One gaze check: every player and mob in range who meets her eyes.
fn gaze(host: &mut dyn ServerHost, me: EntityRef) {
    let my_eye = eye(host, me);
    let my_look = facing(host, me);
    let p = c::pos(host, me);
    let mut met = false;
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        let e = player.entity();
        if !c::is_alive(host, e)
            || c::is_untouchable_player(host, e)
            || c::dist_sq(c::pos(host, e), p) > GAZE_RANGE * GAZE_RANGE
        {
            continue;
        }
        let their_eye = eye(host, e);
        let faces = within(my_look, sub(their_eye, my_eye), FACE_ANGLE);
        if !faces
            || !LivingRef::new(me)
                .has_line_of_sight(host, e)
                .unwrap_or(false)
            || blind(host, e)
            || petrifying(host, e)
        {
            continue;
        }
        let rot = e.rotation(host).unwrap_or([0.0; 2]);
        let their_look = polar(rot[1], rot[0]);
        let toward_her = sub(my_eye, their_eye);
        if LivingRef::new(e).is_blocking(host).unwrap_or(false)
            && within(their_look, toward_her, FACE_ANGLE)
        {
            met |= reflect(host, me, player);
            continue;
        }
        if within(their_look, toward_her, MEET_ANGLE) {
            met |= gaze_at(host, me, player);
        }
    }
    let (min, max) = c::box_grown(host, me, MOB_GAZE_RANGE);
    for mob in c::living_in(host, me, min, max) {
        if mob.id() == me.id()
            || host.mob(mob).is_none()
            || !c::is_alive(host, mob)
            || boss::is_boss(mob.id())
        {
            continue;
        }
        if c::dist_sq(c::pos(host, mob), p) > MOB_GAZE_RANGE * MOB_GAZE_RANGE
            || blind(host, mob)
            || petrifying(host, mob)
        {
            continue;
        }
        let mob_eye = eye(host, mob);
        let mob_look = facing(host, mob);
        if !within(mob_look, sub(my_eye, mob_eye), FACE_ANGLE)
            || !LivingRef::new(me)
                .has_line_of_sight(host, mob)
                .unwrap_or(false)
        {
            continue;
        }
        let creature = Creature::of(host, mob);
        if conditions::is_immune(host, creature, Condition::Petrified, Some(me)) {
            continue;
        }
        // Mobs roll silently; a failure makes a statue around her lair.
        let save = crate::d20::saves::of(creature, Ability::Con, gaze_dc(me.id()))
            .label(GAZE_SAVE)
            .source(Some(me))
            .exposure_entity(Some(me), "gaze", GAZE_WINDOW)
            .tags(&["magic", "petrify"])
            .roll(host);
        if save.fresh && save.failed() {
            conditions::of(creature, Condition::Petrified)
                .source(host, Some(me))
                .key("petrifying")
                .ticks(conditions::INDEFINITE)
                .apply(host);
            c::log_action(host, me, "gaze", Some(mob));
            met = true;
        }
    }
    if met {
        let _ = sync::trigger(host, me, "gaze");
        c::sound(host, me, "minecraft:entity.elder_guardian.curse", 1.0, 1.5);
    }
}

/// A player meets her eyes: a fresh CON save each [`GAZE_WINDOW`] ticks.
fn gaze_at(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) -> bool {
    let dc = gaze_dc(me.id());
    let creature = Creature::player(player);
    let save = crate::d20::saves::of(creature, Ability::Con, dc)
        .label(GAZE_SAVE)
        .source(Some(me))
        .exposure_entity(Some(me), "gaze", GAZE_WINDOW)
        .tags(&["magic", "petrify"])
        .on_success(GAZE_EFFECT)
        .on_failure("save.dndclasses.effect.medusa_gaze.failure")
        .roll(host);
    if !save.fresh {
        return false;
    }
    c::log_action(host, me, "gaze", Some(player.entity()));
    let warning = crate::items::colored(
        Text::translate("entity.dndclasses.medusa.gaze_warning", vec![]),
        "dark_green",
    );
    let _ = player.action_bar(host, warning);
    if save.failed() {
        if save.roll.total() <= dc - FAIL_BY_PETRIFIES {
            conditions::of(creature, Condition::Petrified)
                .source(host, Some(me))
                .key("petrifying")
                .ticks(PETRIFIED_TICKS)
                .apply(host);
        } else {
            conditions::of(creature, Condition::Restrained)
                .source(host, Some(me))
                .key("petrifying")
                .ticks(conditions::INDEFINITE)
                .repeat_save(Ability::Con, dc, PETRIFY_REPEAT_TICKS)
                .save_label("save.dndclasses.medusa_petrify")
                .save_tags(&["magic", "petrify"])
                .escalate_on_failure(Condition::Petrified, PETRIFIED_TICKS)
                .apply(host);
        }
    }
    true
}

/// A shield raised at her turns the gaze back: Stunned and hurt, once per [`REFLECT_COOLDOWN`] ticks.
fn reflect(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) -> bool {
    let now = c::game_time(host, me);
    if now < BRAINS.read(me.id(), |b| b.next_reflect) {
        return false;
    }
    BRAINS.with(me.id(), |b| b.next_reflect = now + REFLECT_COOLDOWN);
    c::log_action(host, me, "reflect", Some(player.entity()));
    let name = me.name(host).unwrap_or_default();
    broadcast(
        host,
        me,
        styled("chat.dndclasses.medusa.reflect", name, "green"),
    );
    let creature = Creature::of(host, me);
    conditions::of(creature, Condition::Stunned)
        .source(host, Some(player.entity()))
        .key("reflection")
        .ticks(REFLECT_STUN_TICKS)
        .apply(host);
    me.hurt(
        host,
        "minecraft:indirect_magic",
        REFLECT_DAMAGE,
        Some(player.entity()),
        Some(player.entity()),
    );
    let _ = sync::trigger(host, me, "reel");
    let p = c::pos(host, me);
    let ey = c::eye_y(host, me);
    c::particles(
        host,
        me,
        "minecraft:end_rod",
        [p[0], ey, p[2]],
        12,
        [0.3, 0.2, 0.3],
        0.02,
    );
    true
}

// ---- Snakes and bow ----

/// Snake hair bite: 6 damage, then a CON save or Poisoned.
fn bite(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let _ = sync::trigger(host, me, "bite");
    let Some(mob) = host.mob(me) else {
        return;
    };
    if !mob.attack(host, LivingRef::new(target)) {
        return;
    }
    c::log_action(host, me, "bite", Some(target));
    let creature = Creature::of(host, target);
    let save = crate::d20::saves::of(creature, Ability::Con, SNAKES_DC)
        .label(SNAKES_SAVE)
        .source(Some(me))
        .tags(&["poison"])
        .on_success(SNAKES_EFFECT)
        .on_failure("save.dndclasses.effect.medusa_snakes.failure")
        .roll(host);
    if save.failed() {
        conditions::of(creature, Condition::Poisoned)
            .source(host, Some(me))
            .key("snakes")
            .ticks(SNAKE_POISON_TICKS)
            .apply(host);
        // No source: the data-driven poison save would roll a second time for the same bite.
        c::effect(
            host,
            target,
            "minecraft:poison",
            SNAKE_POISON_TICKS,
            0,
            false,
            true,
        );
    }
}

fn gaussian() -> f64 {
    let u1 = (c::rand_f32() as f64).max(1.0e-7);
    let u2 = c::rand_f32() as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// The horizontal aims of a volley's arrows: `(dx, dz)` turned by offsets fanned over [`VOLLEY_SPREAD`] degrees.
pub fn volley_aims(dx: f64, dz: f64, arrows: i32) -> Vec<(f64, f64)> {
    (0..arrows)
        .map(|i| {
            let offset = if arrows == 1 {
                0.0
            } else {
                -VOLLEY_SPREAD / 2.0 + VOLLEY_SPREAD * i as f32 / (arrows - 1) as f32
            };
            let rad = (offset as f64).to_radians();
            (
                dx * rad.cos() - dz * rad.sin(),
                dx * rad.sin() + dz * rad.cos(),
            )
        })
        .collect()
}

/// A volley: 3 arrows (5 enraged) fanned over [`VOLLEY_SPREAD`] degrees.
fn volley(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let Some(dimension) = me.level(host).and_then(|l| l.dimension().id(host)) else {
        return;
    };
    let arrows = if is_enraged(me.id()) {
        ENRAGED_VOLLEY_ARROWS
    } else {
        VOLLEY_ARROWS
    };
    let p = c::pos(host, me);
    let t = c::pos(host, target);
    let (dx, dz) = (t[0] - p[0], t[2] - p[2]);
    let flat = (dx * dx + dz * dz).sqrt();
    let from = [p[0], c::eye_y(host, me) - 0.1, p[2]];
    let dy = c::body_y(host, target, 1.0 / 3.0) - from[1];
    for (rx, rz) in volley_aims(dx, dz, arrows) {
        let dir = [rx, dy + flat * 0.2, rz];
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
            .sqrt()
            .max(1.0e-9);
        let motion: Vec<Tag> = dir
            .iter()
            .map(|d| Tag::Double(((d / len + gaussian() * 0.0075) * ARROW_SPEED).to_bits()))
            .collect();
        let mut nbt = Compound::new();
        nbt.insert("Motion".into(), Tag::List(motion));
        nbt.insert("damage".into(), Tag::Double(ARROW_DAMAGE.to_bits()));
        nbt.insert("pickup".into(), Tag::Byte(0));
        if let Some(id) = host.summon(&dimension, "minecraft:arrow", from, nbt)
            && let Some(arrow) = host.entity(id).and_then(|e| host.projectile(e))
        {
            arrow.set_owner(host, Some(me));
        }
    }
    let _ = sync::trigger(host, me, "bow_release");
    c::sound(host, me, "minecraft:entity.skeleton.shoot", 1.0, 0.8);
    c::log_action(host, me, "volley", Some(target));
}

/// `NoPenaltyTargeting.findFrom(mob, 10, 4, from)`: a spot up to 10 blocks off, away from `from`.
pub fn spot_away(host: &mut dyn ServerHost, me: EntityRef, from: [f64; 3]) -> Option<[f64; 3]> {
    let p = c::pos(host, me);
    let (mut ax, mut az) = (p[0] - from[0], p[2] - from[2]);
    if ax * ax + az * az < 1.0e-4 {
        (ax, az) = (1.0, 0.0);
    }
    let len = (ax * ax + az * az).sqrt();
    let level = me.level(host)?;
    for _ in 0..10 {
        let angle = (c::rand_f32() as f64 - 0.5) * std::f64::consts::FRAC_PI_2;
        let (s, co) = angle.sin_cos();
        let (ux, uz) = (ax / len * co - az / len * s, ax / len * s + az / len * co);
        let d = 3.0 + c::rand_f32() as f64 * 7.0;
        let spot = [
            p[0] + ux * d,
            p[1] + (c::rand_int(9) - 4) as f64,
            p[2] + uz * d,
        ];
        if let Some(found) = c::standing_room(host, level, spot, 0.0, 1.5, 6, 3, 3, 0.3, 1.9) {
            return Some(found);
        }
    }
    None
}

/// `CombatGoal.tick`: keeps 8-14 blocks away so the gaze and the bow matter, draws and looses volleys, and bites
/// anyone who sticks close.
fn combat_tick(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef, age: i64) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let now = c::game_time(host, me);
    if let Some(e) = target.eye_position(host) {
        mob.look_at(host, e);
    }
    let distance = c::dist_sq(c::pos(host, me), c::pos(host, target)).sqrt();
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);

    if distance <= BITE_RANGE {
        let bite_now = BRAINS.with(me.id(), |b| {
            b.close_ticks += 1;
            let ready = now >= b.next_bite;
            if ready {
                b.next_bite = now + BITE_COOLDOWN;
            }
            ready
        });
        if bite_now {
            bite(host, me, target);
        }
    } else {
        BRAINS.with(me.id(), |b| b.close_ticks = 0);
    }

    let drawing = BRAINS.read(me.id(), |b| b.drawing);
    if drawing >= 0 {
        let loose = BRAINS.with(me.id(), |b| {
            b.drawing -= 1;
            if b.drawing == 0 {
                b.drawing = -1;
                true
            } else {
                false
            }
        });
        if loose && sees && distance <= VOLLEY_MAX + 4.0 {
            volley(host, me, target);
        }
    } else if sees
        && (VOLLEY_MIN..=VOLLEY_MAX).contains(&distance)
        && now >= BRAINS.read(me.id(), |b| b.next_volley)
    {
        let cooldown = if is_enraged(me.id()) {
            ENRAGED_VOLLEY_COOLDOWN
        } else {
            VOLLEY_COOLDOWN
        };
        BRAINS.with(me.id(), |b| {
            b.next_volley = now + cooldown;
            b.drawing = DRAW_TICKS;
        });
        let _ = sync::trigger(host, me, "bow_draw");
    }

    if age % 10 != 0 {
        return;
    }
    let close_ticks = BRAINS.read(me.id(), |b| b.close_ticks);
    let t = c::pos(host, target);
    if !sees || distance > KEEP_MAX {
        mob.move_to(host, t, 1.0);
    } else if distance < BITE_RANGE + 1.0 || close_ticks > 40 {
        // They stick to her: close in and bite.
        mob.move_to(host, t, 1.1);
    } else if distance < KEEP_MIN {
        if let Some(away) = spot_away(host, me, t) {
            mob.move_to(host, away, 1.15);
        }
    } else {
        mob.stop(host);
    }
}

fn on_death(host: &mut dyn ServerHost, me: EntityRef) {
    FIGHT.on_death(host, me);
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.6);
    c::particles(
        host,
        me,
        "minecraft:item_snowball",
        [p[0], y, p[2]],
        30,
        [0.4, 0.8, 0.4],
        0.05,
    );
    c::sound(host, me, "minecraft:entity.cat.hiss", 2.0, 0.5);
}

/// The gaze and snake saves for creature study (`MedusaSaves`).
pub fn register_saves() {
    crate::d20::saves::register_mob_save(ID, GAZE_SAVE, Ability::Con, GAZE_DC, false, GAZE_EFFECT);
    crate::d20::saves::register_mob_save(
        ID,
        SNAKES_SAVE,
        Ability::Con,
        SNAKES_DC,
        false,
        SNAKES_EFFECT,
    );
}

// ---- Client ----

pub struct MedusaVisual;

impl GeoVisual for MedusaVisual {
    fn asset(&self) -> &'static str {
        "medusa"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/medusa"
    }
    fn turns_head(&self) -> bool {
        // Her gaze follows you.
        true
    }
    fn base_transition(&self) -> f32 {
        5.0
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.moving { "walk" } else { "idle" })
    }
    fn glowmask(&self) -> Option<&'static str> {
        Some("dndclasses:entity/medusa_glowmask")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polar_matches_vanilla() {
        let south = polar(0.0, 0.0);
        assert!(south[2] > 0.99);
        let west = polar(0.0, 90.0);
        assert!(west[0] < -0.99);
        let down = polar(90.0, 0.0);
        assert!(down[1] < -0.99);
    }

    #[test]
    fn angles() {
        assert!(within([0.0, 0.0, 1.0], [0.0, 0.0, 5.0], MEET_ANGLE));
        assert!(!within([0.0, 0.0, 1.0], [1.0, 0.0, 1.0], MEET_ANGLE));
        assert!(within([0.0, 0.0, 1.0], [1.0, 0.0, 1.0], FACE_ANGLE));
    }

    #[test]
    fn volley_fans_out() {
        let aims = volley_aims(10.0, 0.0, 3);
        assert_eq!(aims.len(), 3);
        assert!((aims[1].0 - 10.0).abs() < 1.0e-9 && aims[1].1.abs() < 1.0e-9);
        assert!(aims[0].1 < 0.0 && aims[2].1 > 0.0);
        assert_eq!(volley_aims(1.0, 0.0, 1), vec![(1.0, 0.0)]);
    }
}
