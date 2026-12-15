//! Troll (Java `TrollEntity`, `TrollComboGoal`, `TrollModel`/`TrollRenderer`): a big, hunched brute
//! of the swamps, taigas and dark forests that regenerates every second and won't stay down.
//!
//! - **Rend**: a left claw, then a right claw [`COMBO_GAP`] ticks later; if both land the second
//!   one rends for [`REND_BONUS`] more and throws the target back.
//! - **Regeneration**: [`REGEN_AMOUNT`] HP every [`REGEN_INTERVAL`] ticks, unless it took fire or
//!   acid damage in the last [`BANE_TICKS`] ticks or is burning.
//! - **Felled**: a blow that would kill it, unless it's fire or acid (or it's burning, or the damage
//!   bypasses death saves, like `/kill`), drops it to 1 HP instead. It lies there ignoring
//!   everything but fire and acid, and gets up [`FELLED_TICKS`] ticks later with [`RISE_HEALTH`] HP.
//!   Fire or acid while it's down kill it for good, and only that true death drops loot and XP.

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, GeneralEntityTickEvent, Goal,
    GoalContext, GoalFlags, GoalRegistrar, Hand, Holder, LevelRandomHost,
    LivingIncomingDamageEvent, LivingRef, ServerHost,
};

use crate::core::nbt;
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;

pub const ID: &str = "dndclasses:troll";

pub const REGEN_AMOUNT: f32 = 3.0;
pub const REGEN_INTERVAL: i32 = 20;
pub const BANE_TICKS: i64 = 100;
pub const FELLED_TICKS: i32 = 200;
pub const RISE_HEALTH: f32 = 20.0;
/// How long a player's hit still earns them the kill when someone else burns it.
pub const CREDIT_TICKS: i64 = 600;

pub const COMBO_REACH: f64 = 2.8;
pub const COMBO_FOLLOW_REACH: f64 = 3.2;
pub const COMBO_GAP: i32 = 8;
pub const COMBO_COOLDOWN: i64 = 30;
pub const REND_BONUS: f32 = 4.0;
pub const REND_KNOCKBACK: f64 = 0.8;

const CLAW_LEFT: &str = "claw_left";
const CLAW_RIGHT: &str = "claw_right";
const REND: &str = "rend";
const RISE: &str = "rise";

pub const FLAG_FELLED: u32 = 1;
/// Has a target: runs rather than walks.
pub const FLAG_FIGHTING: u32 = 2;

/// Fire and acid (Java tag `dndclasses:troll_bane` = `#minecraft:is_fire` + `#dndclasses:is_acid`).
/// TODO(horizon-api): no damage type tag reads; the tags' members are listed.
const BANE: &[&str] = &[
    "minecraft:in_fire",
    "minecraft:campfire",
    "minecraft:on_fire",
    "minecraft:lava",
    "minecraft:hot_floor",
    "minecraft:unattributed_fire",
    "minecraft:fireball",
    "dndclasses:gelatinous_cube",
];
/// Damage that ends a creature outright (Java tag `dndclasses:bypasses_death_saves`; `/kill`
/// is `generic_kill` in 26.x).
const BYPASSES_DEATH_SAVES: &[&str] = &["minecraft:out_of_world", "minecraft:generic_kill"];

pub fn is_bane(damage_type: &str) -> bool {
    BANE.contains(&damage_type)
}

fn bypasses(damage_type: &str) -> bool {
    BYPASSES_DEATH_SAVES.contains(&damage_type)
}

#[derive(Clone, Debug, Default)]
struct Combo {
    target: u32,
    ticks: i32,
    first_landed: bool,
}

#[derive(Clone, Debug, Default)]
struct Troll {
    loaded: bool,
    felled: bool,
    felled_ticks: i32,
    burned: bool,
    last_bane_time: Option<i64>,
    /// Bane damage came in since the last tick (the damage hook has no clock).
    bane_hit: bool,
    combo: Option<Combo>,
    /// Set by the goal: start the combo on this target.
    start_combo: Option<u32>,
    next_combo_time: i64,
    /// (player entity id, world time) of the last player hit, for the burn credit.
    last_player_hit: Option<(u32, i64)>,
    player_hits: Vec<u32>,
    /// Set when it falls: the tick plays the effects.
    just_felled: bool,
}

static BRAINS: Brains<Troll> = Brains::new();

/// Java NBT `Felled`, `FelledTicks`.
static SAVED: AttachmentType<(bool, i32)> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "troll",
    default: || (false, 0),
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            nbt::put_int(&mut c, "Felled", s.0 as i32);
            nbt::put_int(&mut c, "FelledTicks", s.1);
            Ok(c)
        },
        decode: |c| {
            Ok((
                nbt::int_or(c, "Felled", 0) != 0,
                nbt::int_or(c, "FelledTicks", 0),
            ))
        },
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
        (1, spec::revenge(false)),
        (2, spec::target_players(true)),
        (3, spec::target_species(spec::MERCHANTS, 10, true, false)),
        (
            3,
            spec::target_species(&["minecraft:iron_golem"], 10, true, false),
        ),
    ]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 70.0),
        ("minecraft:armor", 6.0),
        ("minecraft:knockback_resistance", 0.5),
        ("minecraft:movement_speed", 0.28),
        ("minecraft:attack_damage", 7.0),
        ("minecraft:follow_range", 32.0),
        ("minecraft:step_height", 1.0),
    ],
    xp: 25,
    goals,
    targets,
    keep: &["TrollLieStill", "TrollCombo"],
    on_join: None,
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, TrollPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(TrollVisual))
    }),
    on_hit: Some(on_hit),
    on_incoming: Some(on_incoming),
    on_death: None,
    prevent_death: Some(prevent_death),
    no_drops: Some(|id| !BRAINS.read(id, |b| b.burned)),
    extra_drops: None,
};

// ---- Damage, felling and burning ----

fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    let id = e.entity as u32;
    if !BRAINS.contains(id) {
        return;
    }
    let damage_type = e.source.damage_type;
    let bane = is_bane(damage_type);
    let felled = BRAINS.with(id, |b| {
        b.bane_hit |= bane;
        if b.felled && bane {
            // Fire or acid on a felled troll: it dies for good.
            b.burned = true;
            b.felled = false;
        }
        b.felled
    });
    if bane && BRAINS.read(id, |b| b.burned) {
        e.container
            .set_new_damage(e.container.new_damage().max(100.0));
        e.container.set_post_attack_invulnerability_ticks(0);
    } else if felled {
        if bypasses(damage_type) {
            e.container
                .set_new_damage(e.container.new_damage().max(1000.0));
        } else {
            // Ignores everything else while it's down (`canTakeDamage` false for mobs too).
            e.cancelled = true;
        }
    }
}

fn on_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && BRAINS.contains(hit.victim) {
        BRAINS.with(hit.victim, |b| b.player_hits.push(hit.attacker));
    }
}

/// `applyDamage`'s lethal blow: falls instead, unless fire/acid, burning or `/kill`.
fn prevent_death(host: &mut dyn ServerHost, me: EntityRef, damage_type: &str) -> bool {
    if BRAINS.read(me.id(), |b| b.felled || b.burned) {
        return false;
    }
    if is_bane(damage_type) || me.is_on_fire(host).unwrap_or(false) {
        BRAINS.with(me.id(), |b| b.burned = true);
        log_burned(host, me);
        return false;
    }
    if bypasses(damage_type) {
        return false;
    }
    let living = LivingRef::new(me);
    living.set_health(host, 1.0);
    BRAINS.with(me.id(), |b| {
        b.felled = true;
        b.felled_ticks = FELLED_TICKS;
        b.combo = None;
        b.start_combo = None;
        b.just_felled = true;
    });
    let _ = sync::set_flag(host, me, FLAG_FELLED, true);
    let _ = SAVED.set(host, Holder::Entity(me.id()), (true, FELLED_TICKS));
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, None);
        mob.stop(host);
    }
    log::info!("[Troll] felled by {damage_type}");
    c::log_action(host, me, "felled", None);
    c::sound(host, me, "minecraft:entity.ravager.stunned", 1.2, 0.6);
    true
}

fn log_burned(host: &mut dyn ServerHost, me: EntityRef) {
    // TODO(horizon-api): no `setAttacking(credit)`: a burn by fire alone can't credit the last
    // player hitter with the kill (player-kill loot and XP).
    let credit = BRAINS
        .read(me.id(), |b| b.last_player_hit)
        .filter(|(_, at)| c::game_time(host, me) - at <= CREDIT_TICKS)
        .and_then(|(id, _)| host.entity(id));
    let name = credit
        .and_then(|p| p.name(host))
        .unwrap_or_else(|| "fire".into());
    log::info!("[Troll] burned by {name}");
    c::log_action(host, me, "burned", credit);
}

/// Fire or acid on a felled troll: it dies for good.
fn burn_away(host: &mut dyn ServerHost, me: EntityRef, damage_type: &str) {
    BRAINS.with(me.id(), |b| {
        b.burned = true;
        b.felled = false;
    });
    let _ = sync::set_flag(host, me, FLAG_FELLED, false);
    let _ = SAVED.set(host, Holder::Entity(me.id()), (false, 0));
    log_burned(host, me);
    me.set_invulnerable_time(host, 0);
    let health = LivingRef::new(me).health(host).unwrap_or(1.0);
    me.hurt(host, damage_type, (health + 1.0).max(100.0), None, None);
}

fn rise(host: &mut dyn ServerHost, me: EntityRef) {
    BRAINS.with(me.id(), |b| {
        b.felled = false;
        b.felled_ticks = 0;
    });
    let _ = sync::set_flag(host, me, FLAG_FELLED, false);
    let _ = SAVED.set(host, Holder::Entity(me.id()), (false, 0));
    let living = LivingRef::new(me);
    let health = living.health(host).unwrap_or(1.0).max(RISE_HEALTH);
    living.set_health(host, health);
    log::info!("[Troll] rises ({} HP)", health.round());
    c::log_action(host, me, "rise", None);
    let _ = sync::trigger(host, me, RISE);
    c::sound(host, me, "minecraft:entity.ravager.roar", 1.5, 0.7);
}

// ---- Goals ----

fn game_time_of(cx: &GoalContext<'_>) -> i64 {
    let mob = cx.mob().entity();
    mob.level(cx.host())
        .and_then(|l| l.game_time(cx.host()))
        .unwrap_or(0)
}

/// Keeps a felled troll on the ground: no moving, jumping or looking about.
struct LieStill;

impl Goal for LieStill {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
            .union(GoalFlags::JUMP)
            .union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "TrollLieStill"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |b| b.felled)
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

/// `TrollComboGoal`: `MeleeAttackGoal` (speed 1.15, follows unseen targets) that starts the Rend
/// combo once within [`COMBO_REACH`].
struct ComboGoal {
    repath: i32,
}

impl Goal for ComboGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "TrollCombo"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        !BRAINS.read(mob.entity().id(), |b| b.felled)
            && mob
                .target(host)
                .is_some_and(|t| t.alive(host).unwrap_or(false))
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        self.can_use(cx)
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
    fn requires_update_every_tick(&self) -> bool {
        true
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
        let d = c::dist_sq(a, b);
        let now = game_time_of(cx);
        if let Some(eye) = t.eye_position(cx.host()) {
            cx.look_at(eye);
        }
        self.repath -= 1;
        if self.repath <= 0 {
            self.repath = 4 + (d.sqrt() as i32).min(10);
            cx.move_to(b, 1.15);
        }
        BRAINS.with(me.id(), |g| {
            if !g.felled
                && g.combo.is_none()
                && g.start_combo.is_none()
                && now >= g.next_combo_time
                && d <= COMBO_REACH * COMBO_REACH
            {
                g.start_combo = Some(t.id());
            }
        });
    }
}

pub struct TrollPart;

#[mod_api::horizon_part]
impl EntityPart for TrollPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(1, LieStill);
        goals.add_goal(2, ComboGoal { repath: 0 });
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
    }
}

// ---- Ticking ----

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    let (felled, ticks) = SAVED
        .get(host, Holder::Entity(me.id()))
        .unwrap_or((false, 0));
    BRAINS.with(me.id(), |b| {
        b.loaded = true;
        b.felled = felled;
        b.felled_ticks = ticks;
    });
    let _ = sync::set_flag(host, me, FLAG_FELLED, felled);
}

/// Regeneration and the felled timer run every tick, also on a `NoAI` troll.
pub fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |b| b.loaded) {
        load(host, me);
    }
    if !c::is_alive(host, me) {
        return;
    }
    let now = c::game_time(host, me);
    let hits = BRAINS.with(me.id(), |b| {
        if std::mem::take(&mut b.bane_hit) {
            b.last_bane_time = Some(now);
        }
        std::mem::take(&mut b.player_hits)
    });
    for attacker in hits {
        if let Some(e) = host.entity(attacker)
            && c::as_player(host, e).is_some()
        {
            BRAINS.with(me.id(), |b| b.last_player_hit = Some((attacker, now)));
        }
    }
    let Some(mob) = host.mob(me) else {
        return;
    };
    let fighting = mob.target(host).is_some();
    let _ = sync::set_flag(host, me, FLAG_FIGHTING, fighting);

    if BRAINS.read(me.id(), |b| b.felled) {
        if me.is_on_fire(host).unwrap_or(false) {
            // Caught fire while down (lava, a fire block, a flaming arrow's burn).
            burn_away(host, me, "minecraft:on_fire");
            return;
        }
        mob.set_target(host, None);
        if let Some(v) = me.velocity(host) {
            me.set_velocity(host, [0.0, v[1], 0.0]);
        }
        let left = BRAINS.with(me.id(), |b| {
            b.felled_ticks -= 1;
            b.felled_ticks
        });
        if left <= 0 {
            rise(host, me);
        } else {
            if left % 20 == 0 {
                let _ = SAVED.set(host, Holder::Entity(me.id()), (true, left));
            }
            if me.tick_count(host).unwrap_or(0) % 10 == 0 {
                let p = c::pos(host, me);
                c::particles(
                    host,
                    me,
                    "minecraft:happy_villager",
                    [p[0], p[1] + 0.4, p[2]],
                    2,
                    [0.6, 0.2, 0.6],
                    0.0,
                );
            }
        }
        return;
    }

    tick_combo(host, me, now);

    if me.tick_count(host).unwrap_or(0) % REGEN_INTERVAL == 0 {
        let p = c::pos(host, me);
        let y = c::body_y(host, me, 0.6);
        let last_bane = BRAINS.read(me.id(), |b| b.last_bane_time);
        let suppressed =
            me.is_on_fire(host).unwrap_or(false) || last_bane.is_some_and(|t| now - t < BANE_TICKS);
        let living = LivingRef::new(me);
        if suppressed {
            c::particles(
                host,
                me,
                "minecraft:smoke",
                [p[0], y, p[2]],
                4,
                [0.4, 0.5, 0.4],
                0.01,
            );
        } else if living.health(host).unwrap_or(0.0) < living.max_health(host).unwrap_or(0.0) {
            living.heal(host, REGEN_AMOUNT);
            c::particles(
                host,
                me,
                "minecraft:happy_villager",
                [p[0], y, p[2]],
                4,
                [0.5, 0.6, 0.5],
                0.0,
            );
        }
    }
}

fn tick_combo(host: &mut dyn ServerHost, me: EntityRef, now: i64) {
    if let Some(target) = BRAINS
        .with(me.id(), |b| b.start_combo.take())
        .and_then(|id| host.entity(id))
    {
        start_combo(host, me, target);
        return;
    }
    let Some(combo) = BRAINS.read(me.id(), |b| b.combo.clone()) else {
        return;
    };
    let Some(target) = host
        .entity(combo.target)
        .filter(|t| c::is_alive(host, *t) && t.level(host) == me.level(host))
    else {
        end_combo(me, now);
        return;
    };
    if let (Some(mob), Some(eye)) = (host.mob(me), target.eye_position(host)) {
        mob.look_at(host, eye);
    }
    let left = BRAINS.with(me.id(), |b| {
        let c = b.combo.as_mut().expect("combo");
        c.ticks -= 1;
        c.ticks
    });
    if left > 0 {
        return;
    }
    if c::dist_sq(c::pos(host, me), c::pos(host, target)) <= COMBO_FOLLOW_REACH * COMBO_FOLLOW_REACH
    {
        let rend = combo.first_landed;
        let _ = sync::trigger(host, me, if rend { REND } else { CLAW_RIGHT });
        LivingRef::new(me).swing(host, Hand::Off, false);
        // The right claw comes inside the left's hit cooldown; let it through.
        target.set_invulnerable_time(host, 0);
        let hit = claw(
            host,
            me,
            target,
            if rend { REND_BONUS } else { 0.0 },
            if rend { REND_KNOCKBACK } else { 0.0 },
        );
        if hit && rend {
            c::log_action(host, me, "rend", Some(target));
            c::sound(host, me, "minecraft:entity.player.attack.crit", 1.0, 0.6);
            let p = c::pos(host, target);
            let y = c::body_y(host, target, 0.5);
            c::particles(
                host,
                target,
                "minecraft:damage_indicator",
                [p[0], y, p[2]],
                4,
                [0.3, 0.3, 0.3],
                0.1,
            );
        }
    }
    end_combo(me, now);
}

/// The left claw, now; the right one follows in [`COMBO_GAP`] ticks.
fn start_combo(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let _ = sync::trigger(host, me, CLAW_LEFT);
    LivingRef::new(me).swing(host, Hand::Main, false);
    // The left claw hooks rather than shoves: undo the hit knockback so the right claw can follow.
    let velocity = target.velocity(host);
    let landed = claw(host, me, target, 0.0, 0.0);
    if landed && let Some(v) = velocity {
        target.set_velocity(host, v);
    }
    BRAINS.with(me.id(), |b| {
        b.combo = Some(Combo {
            target: target.id(),
            ticks: COMBO_GAP,
            first_landed: landed,
        })
    });
}

fn end_combo(me: EntityRef, now: i64) {
    BRAINS.with(me.id(), |b| {
        if b.combo.take().is_some() {
            b.next_combo_time = now + COMBO_COOLDOWN;
        }
    });
}

/// One claw: the attack damage plus `bonus`, and a shove of `knockback` away from the troll.
fn claw(
    host: &mut dyn ServerHost,
    me: EntityRef,
    target: EntityRef,
    bonus: f32,
    knockback: f64,
) -> bool {
    let damage = LivingRef::new(me)
        .attribute_value(host, "minecraft:attack_damage")
        .unwrap_or(7.0) as f32
        + bonus;
    let hit = target
        .hurt(host, "minecraft:mob_attack", damage, Some(me), Some(me))
        .unwrap_or(false);
    if hit && knockback > 0.0 {
        let (a, b) = (c::pos(host, me), c::pos(host, target));
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let len = (dx * dx + dz * dz).sqrt();
        if len * len > 1.0e-4 {
            c::knockback(host, target, knockback, -dx / len, -dz / len);
        }
    }
    hit
}

// ---- Client ----

pub struct TrollVisual;

impl GeoVisual for TrollVisual {
    fn asset(&self) -> &'static str {
        "troll"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/troll"
    }
    /// The model is about 2.6 blocks tall; scaled up to fill its 2.9 block hitbox.
    fn scale(&self) -> f32 {
        1.1
    }
    fn turns_head(&self) -> bool {
        true
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(FLAG_FELLED) {
            "felled"
        } else if view.moving {
            if view.has(FLAG_FIGHTING) {
                "run"
            } else {
                "walk"
            }
        } else {
            "idle"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_and_acid_are_bane_and_kill_bypasses() {
        assert!(is_bane("minecraft:lava") && is_bane("dndclasses:gelatinous_cube"));
        assert!(!is_bane("minecraft:player_attack"));
        assert!(bypasses("minecraft:out_of_world") && !bypasses("minecraft:mob_attack"));
    }

    #[test]
    fn only_a_burned_troll_drops_anything() {
        BRAINS.with(700, |b| b.burned = false);
        assert!((SPEC.no_drops.unwrap())(700));
        BRAINS.with(700, |b| b.burned = true);
        assert!(!(SPEC.no_drops.unwrap())(700));
        BRAINS.forget(700);
    }
}
