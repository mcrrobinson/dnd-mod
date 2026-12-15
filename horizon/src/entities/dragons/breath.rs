//! A dragon's breath (Java `FireBreath`, `FrostBreath`, `AncientFireBreath`): a wind-up (rearing back with a
//! growl), then a cone of flame from the mouth that slowly swings after the target, so players can dodge by
//! moving sideways. Every hit of one breath reuses the victim's first DEX save; a success halves the damage.
//!
//! The Java read the mouth from the head's hit part (posed by the flight animation); without multipart
//! hit shapes the mouth is a fixed offset ahead of and above the body ([`Spec::mouth`]).

use mod_api::{BlockUpdateFlags, ClipBlock, ClipFluid, EntityRef, LivingRef, ServerHost};

use crate::core::Ability;
use crate::d20::Creature;
use crate::d20::saves::SaveResult;
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::sync;

/// `FireBreath.WINDUP` / `DURATION`.
pub const WINDUP: i32 = 12;
pub const DURATION: i32 = 40;
/// `FireBreath.TRACKING`: how far the aim moves towards the target each tick while breathing.
const TRACKING: f64 = 0.12;
/// `FireBreath.BURN_SECONDS` / `BURN_SECONDS_SAVED`.
pub const BURN_SECONDS: i32 = 5;
pub const BURN_SECONDS_SAVED: i32 = 2;
/// `FrostBreath`: Slowness II for 5 s (half on a save) and Freeze for 2 s (none on a save).
pub const SLOWNESS_TICKS: i32 = 100;
pub const SLOWNESS_AMPLIFIER: i32 = 1;
pub const FREEZE_TICKS: i32 = 40;
/// `DragonSaves.BREATH_WINDOW`: one breath is one exposure.
pub const BREATH_WINDOW: i64 = 60;
/// `AncientFireBreath`.
pub const ANCIENT_BURN_SECONDS: i32 = 8;
pub const ANCIENT_BURN_SECONDS_SAVED: i32 = 3;
pub const ANCIENT_WINDOW: i64 = 20 + 50 + 10;

pub const FIRE_BREATH: &str = "save.dndclasses.fire_breath";
pub const FROST_BREATH: &str = "save.dndclasses.frost_breath";
pub const ANCIENT_FIRE_BREATH: &str = "save.dndclasses.ancient_fire_breath";
pub const FIRE_BREATH_EFFECT: &str = "save.dndclasses.effect.fire_breath";
pub const FROST_BREATH_EFFECT: &str = "save.dndclasses.effect.frost_breath";

/// Puffs sent per tick of flame (the Java client drew 30; each is a packet here).
const PUFFS: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Fire,
    Frost,
    /// The Ancient Red's: wider, longer, hotter; sets fires everywhere in its Molten Fury.
    Ancient,
}

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub element: Element,
    pub range: f64,
    pub damage: f32,
    pub dc: i32,
    pub windup: i32,
    pub flame: i32,
    /// Half-angle of the cone, in degrees.
    pub cone_deg: f64,
    /// The mouth: blocks ahead of the body and above the feet.
    pub mouth: [f64; 2],
}

impl Spec {
    /// The Wyverns' and lair dragons' fire breath (12 wind-up, 40 flame, 10 degrees).
    pub const fn fire(range: f64, damage: f32, dc: i32, mouth: [f64; 2]) -> Spec {
        Spec {
            element: Element::Fire,
            range,
            damage,
            dc,
            windup: WINDUP,
            flame: DURATION,
            cone_deg: 10.0,
            mouth,
        }
    }

    fn cone_tan(&self) -> f64 {
        self.cone_deg.to_radians().tan()
    }
}

#[derive(Clone, Debug)]
struct Breath {
    /// Ticks left of the whole breath (wind-up + flame); 0 when not breathing.
    ticks: i32,
    /// Unit vector the flame points along.
    aim: [f64; 3],
}

impl Default for Breath {
    fn default() -> Self {
        Breath {
            ticks: 0,
            aim: [0.0, 0.0, 1.0],
        }
    }
}

static BREATHS: Brains<Breath> = Brains::new();

pub fn forget(id: u32) {
    BREATHS.forget(id);
}

pub fn clear() {
    BREATHS.clear();
}

pub fn is_breathing(id: u32) -> bool {
    BREATHS.read(id, |b| b.ticks > 0)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn len(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn scale(a: [f64; 3], k: f64) -> [f64; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn normalize(a: [f64; 3]) -> [f64; 3] {
    let l = len(a);
    if l < 1.0e-9 { a } else { scale(a, 1.0 / l) }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `Vec3d.fromPolar(0, yaw)`.
fn forward(yaw: f32) -> [f64; 3] {
    let y = (yaw as f64).to_radians();
    [-y.sin(), 0.0, y.cos()]
}

/// Where the flame comes out: ahead of the body, at the head's height.
pub fn mouth(host: &mut dyn ServerHost, me: EntityRef, spec: &Spec) -> [f64; 3] {
    let p = c::pos(host, me);
    let yaw = me.rotation(host).map_or(0.0, |r| r[0]);
    let f = forward(yaw);
    [
        p[0] + f[0] * spec.mouth[0],
        p[1] + spec.mouth[1],
        p[2] + f[2] * spec.mouth[0],
    ]
}

fn mouth_underwater(host: &mut dyn ServerHost, me: EntityRef, at: [f64; 3]) -> bool {
    let Some(level) = me.level(host) else {
        return false;
    };
    let pos = [
        at[0].floor() as i32,
        at[1].floor() as i32,
        at[2].floor() as i32,
    ];
    level
        .block_state(host, pos)
        .and_then(|s| host.block_state_string(s))
        .is_some_and(|s| {
            s.starts_with("minecraft:water")
                || s.starts_with("minecraft:bubble_column")
                || s.contains("waterlogged=true")
        })
}

fn direction_to(
    host: &mut dyn ServerHost,
    me: EntityRef,
    spec: &Spec,
    target: EntityRef,
) -> [f64; 3] {
    let aim_at = [
        c::pos(host, target)[0],
        c::body_y(host, target, 0.5),
        c::pos(host, target)[2],
    ];
    let dir = sub(aim_at, mouth(host, me, spec));
    if dot(dir, dir) < 1.0e-4 {
        let rot = me.rotation(host).unwrap_or([0.0; 2]);
        crate::entities::medusa::polar(rot[1], rot[0])
    } else {
        normalize(dir)
    }
}

/// `FireBreath.start`: rears back with a growl; returns whether it started.
pub fn start(host: &mut dyn ServerHost, me: EntityRef, spec: &Spec, target: EntityRef) -> bool {
    if is_breathing(me.id()) {
        return false;
    }
    let m = mouth(host, me, spec);
    if mouth_underwater(host, me, m) {
        return false;
    }
    let aim = direction_to(host, me, spec, target);
    BREATHS.with(me.id(), |b| {
        b.ticks = spec.windup + spec.flame;
        b.aim = aim;
    });
    let _ = sync::trigger(host, me, "attack.breath");
    match spec.element {
        Element::Ancient => c::sound(host, me, "dndclasses:ancient_breath_inhale", 4.0, 1.0),
        _ => c::sound(host, me, "minecraft:entity.ender_dragon.growl", 2.0, 1.4),
    }
    c::log_action(host, me, "breath", Some(target));
    true
}

/// `FireBreath.tick`: call every server tick of the dragon. `fury` is the Ancient's Molten Fury.
pub fn tick(host: &mut dyn ServerHost, me: EntityRef, spec: &Spec, fury: bool) {
    let ticks = BREATHS.read(me.id(), |b| b.ticks);
    if ticks <= 0 {
        return;
    }
    let duration = spec.flame;
    let m = mouth(host, me, spec);
    let flame = ticks <= duration && !mouth_underwater(host, me, m);
    let target = host
        .mob(me)
        .and_then(|mob| mob.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t));
    if !c::is_alive(host, me) || (ticks > duration && target.is_none()) {
        // Lost its target during the wind-up: don't breathe at nothing.
        BREATHS.with(me.id(), |b| b.ticks = 0);
        return;
    }
    if let Some(t) = target {
        let desired = direction_to(host, me, spec, t);
        BREATHS.with(me.id(), |b| {
            // Snap on during the wind-up, then lag behind so the flame can be outrun.
            b.aim = if ticks > duration {
                desired
            } else {
                normalize(add(b.aim, scale(sub(desired, b.aim), TRACKING)))
            };
        });
    }
    let aim = BREATHS.read(me.id(), |b| b.aim);
    if flame {
        if ticks == duration {
            match spec.element {
                Element::Frost => {
                    c::sound(host, me, "minecraft:entity.player.hurt_freeze", 2.0, 0.5)
                }
                Element::Fire => c::sound(host, me, "minecraft:item.firecharge.use", 2.0, 0.6),
                Element::Ancient => {
                    c::sound(host, me, "dndclasses:ancient_roar", 5.0, 1.2);
                    c::sound(host, me, "minecraft:item.firecharge.use", 3.0, 0.5);
                }
            }
        }
        if ticks % 4 == 0 {
            let pitch = 0.5 + c::rand_f32() * 0.2;
            let sound = if spec.element == Element::Frost {
                "minecraft:block.powder_snow.break"
            } else {
                "minecraft:entity.blaze.shoot"
            };
            c::sound(host, me, sound, 1.5, pitch);
        }
        burn_cone(host, me, spec, m, aim, fury);
        particles(host, me, spec, m, aim);
    } else if ticks > duration && spec.element == Element::Ancient {
        // Embers at the throat while it inhales.
        c::particles(
            host,
            me,
            "minecraft:flame",
            [m[0], m[1] - 1.0, m[2]],
            4,
            [0.8, 0.6, 0.8],
            0.02,
        );
        c::particles(host, me, "minecraft:lava", m, 1, [0.0; 3], 0.0);
        c::particles(host, me, "minecraft:large_smoke", m, 1, [0.0; 3], 0.0);
    }
    BREATHS.with(me.id(), |b| b.ticks = ticks - 1);
}

/// `FireBreath.inCone`: in reach, within the cone (widened by the victim's size) and in plain sight of the mouth.
fn in_cone(
    host: &mut dyn ServerHost,
    me: EntityRef,
    spec: &Spec,
    m: [f64; 3],
    aim: [f64; 3],
    e: EntityRef,
) -> bool {
    let Some([lo, hi]) = e.bounding_box(host) else {
        return false;
    };
    // Anything right in front of the mouth gets burnt even if it's off to the side.
    if (0..3).all(|i| m[i] >= lo[i] - 1.0 && m[i] <= hi[i] + 1.0) {
        return true;
    }
    let center = [
        (lo[0] + hi[0]) / 2.0,
        (lo[1] + hi[1]) / 2.0,
        (lo[2] + hi[2]) / 2.0,
    ];
    let to = sub(center, m);
    let width = hi[0] - lo[0];
    if len(to) > spec.range + width / 2.0 {
        return false;
    }
    let along = dot(to, aim);
    let sideways = len(sub(to, scale(aim, along)));
    if along <= 0.0 || sideways > along * spec.cone_tan() + width / 2.0 + 0.3 {
        return false;
    }
    let Some(level) = me.level(host) else {
        return false;
    };
    level
        .clip(host, m, center, ClipBlock::Collider, ClipFluid::None)
        .is_none_or(|h| h.miss)
}

fn burn_cone(
    host: &mut dyn ServerHost,
    me: EntityRef,
    spec: &Spec,
    m: [f64; 3],
    aim: [f64; 3],
    fury: bool,
) {
    let end = add(m, scale(aim, spec.range));
    let grow = spec.range * 0.45;
    let min = [
        m[0].min(end[0]) - grow,
        m[1].min(end[1]) - grow,
        m[2].min(end[2]) - grow,
    ];
    let max = [
        m[0].max(end[0]) + grow,
        m[1].max(end[1]) + grow,
        m[2].max(end[2]) + grow,
    ];
    for e in c::living_in(host, me, min, max) {
        if e.id() == me.id() || !c::is_alive(host, e) || c::is_untouchable_player(host, e) {
            continue;
        }
        if super::is_ally(host, me, e) || !in_cone(host, me, spec, m, aim, e) {
            continue;
        }
        hit(host, me, spec, e);
    }
    // Scorch the ground where the flame lands.
    let age = me.tick_count(host).unwrap_or(0);
    if age % 5 == 0
        && let Some(level) = me.level(host)
        && super::griefing(host, level)
    {
        // TODO(horizon-api): the Java's ray stops at fluids too (`FluidHandling.ANY`); only `ClipFluid::None` exists.
        if let Some(hitb) = level.clip(host, m, end, ClipBlock::Collider, ClipFluid::None)
            && !hitb.miss
        {
            affect_ground(host, me, spec, hitb, fury);
        }
    }
}

/// `DragonSaves.isUnaffected`: nothing to save against (invulnerable to it, or fire on the fire-proof).
pub fn is_unaffected(host: &mut dyn ServerHost, victim: EntityRef, damage_type: &str) -> bool {
    if victim
        .invulnerable_to_damage(host, damage_type)
        .unwrap_or(false)
    {
        return true;
    }
    if !crate::items::armor::is_fire(damage_type) {
        return false;
    }
    victim.fire_immune(host).unwrap_or(false)
        || host
            .effect_key("minecraft:fire_resistance")
            .is_some_and(|k| {
                LivingRef::new(victim)
                    .effects(host)
                    .unwrap_or_default()
                    .iter()
                    .any(|x| x.id == k)
            })
}

/// `DragonSaves.save`: the victim's DEX save against a dragon attack, one roll per exposure, tagged `tag` and
/// "dragon" (the Red Dragon Scale Mail gives advantage on those), half damage on a success.
#[allow(clippy::too_many_arguments)]
pub fn dex_save(
    host: &mut dyn ServerHost,
    victim: EntityRef,
    dragon: EntityRef,
    label: &str,
    dc: i32,
    effect: &str,
    tag: &str,
    window: i64,
) -> SaveResult {
    crate::d20::saves::of(Creature::of(host, victim), Ability::Dex, dc)
        .label(label)
        .source(Some(dragon))
        .exposure_entity(Some(dragon), tag, window)
        .tags(&[tag, "dragon"])
        .halves_damage()
        .on_success(effect)
        .roll(host)
}

fn set_alight(host: &mut dyn ServerHost, e: EntityRef, seconds: i32) {
    let now = e.fire_ticks(host).unwrap_or(0);
    e.set_remaining_fire_ticks(host, now.max(seconds * 20));
}

/// Something caught in the cone (damage cooldowns limit how often this lands).
fn hit(host: &mut dyn ServerHost, me: EntityRef, spec: &Spec, e: EntityRef) {
    match spec.element {
        Element::Fire => {
            let dt = "minecraft:in_fire";
            if is_unaffected(host, e, dt) {
                return;
            }
            let save = dex_save(
                host,
                e,
                me,
                FIRE_BREATH,
                spec.dc,
                FIRE_BREATH_EFFECT,
                "breath",
                BREATH_WINDOW,
            );
            if e.hurt(host, dt, save.damage(spec.damage), Some(me), Some(me)) == Some(true) {
                set_alight(
                    host,
                    e,
                    if save.succeeded() {
                        BURN_SECONDS_SAVED
                    } else {
                        BURN_SECONDS
                    },
                );
            }
        }
        Element::Frost => {
            let dt = "dndclasses:frost_breath";
            if is_unaffected(host, e, dt) {
                return;
            }
            let save = dex_save(
                host,
                e,
                me,
                FROST_BREATH,
                spec.dc,
                FROST_BREATH_EFFECT,
                "breath",
                BREATH_WINDOW,
            );
            if e.hurt(host, dt, save.damage(spec.damage), Some(me), Some(me)) == Some(true) {
                e.set_remaining_fire_ticks(host, 0);
                c::effect(
                    host,
                    e,
                    "minecraft:slowness",
                    save.duration(SLOWNESS_TICKS),
                    SLOWNESS_AMPLIFIER,
                    false,
                    true,
                );
                if save.failed() {
                    c::effect(host, e, "dndclasses:freeze", FREEZE_TICKS, 0, false, true);
                }
            }
        }
        Element::Ancient => {
            let dt = "dndclasses:ancient_fire_breath";
            if is_unaffected(host, e, dt) {
                return;
            }
            let save = crate::d20::saves::of(Creature::of(host, e), Ability::Dex, spec.dc)
                .label(ANCIENT_FIRE_BREATH)
                .source(Some(me))
                .exposure_entity(Some(me), "breath", ANCIENT_WINDOW)
                .tags(&["breath", "dragon", "fire"])
                .halves_damage()
                .on_success(FIRE_BREATH_EFFECT)
                .roll(host);
            if e.hurt(host, dt, save.damage(spec.damage), Some(me), Some(me)) == Some(true) {
                set_alight(
                    host,
                    e,
                    if save.succeeded() {
                        ANCIENT_BURN_SECONDS_SAVED
                    } else {
                        ANCIENT_BURN_SECONDS
                    },
                );
            }
        }
    }
}

fn face_offset(face: mod_api::BlockFace) -> [i32; 3] {
    use mod_api::BlockFace;
    match face {
        BlockFace::Down => [0, -1, 0],
        BlockFace::Up => [0, 1, 0],
        BlockFace::North => [0, 0, -1],
        BlockFace::South => [0, 0, 1],
        BlockFace::West => [-1, 0, 0],
        _ => [1, 0, 0],
    }
}

fn block_at(host: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3]) -> String {
    level
        .block_state(host, pos)
        .and_then(|s| host.block_state_string(s))
        .unwrap_or_default()
}

fn is_air(id: &str) -> bool {
    id.starts_with("minecraft:air") || id.starts_with("minecraft:cave_air")
}

/// Lights a fire on the face the flame met, where one can sit.
// TODO(horizon-api): no `AbstractFireBlock.canPlaceAt`; fire goes on an air block over a solid top face, or
// against any block's side.
pub fn place_fire(host: &mut dyn ServerHost, level: mod_api::LevelRef, hit: &mod_api::ClipHit) {
    let o = face_offset(hit.face);
    let at = [
        hit.block[0] + o[0],
        hit.block[1] + o[1],
        hit.block[2] + o[2],
    ];
    if !is_air(&block_at(host, level, at)) || hit.face == mod_api::BlockFace::Down {
        return;
    }
    if let Some(fire) = host.block_state_id("minecraft:fire") {
        let _ = level.set_block(
            host,
            at,
            fire,
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        );
    }
}

/// Where the flame meets a block, every 5 ticks with mob griefing on.
fn affect_ground(
    host: &mut dyn ServerHost,
    me: EntityRef,
    spec: &Spec,
    hit: mod_api::ClipHit,
    fury: bool,
) {
    let Some(level) = me.level(host) else {
        return;
    };
    match spec.element {
        Element::Ancient if fury => place_fire(host, level, &hit),
        Element::Fire | Element::Ancient => {
            if c::rand_int(3) == 0 {
                place_fire(host, level, &hit);
            }
        }
        Element::Frost => {
            if c::rand_int(3) != 0 {
                return;
            }
            let water = |id: &str| id == "minecraft:water[level=0]" || id == "minecraft:water";
            if water(&block_at(host, level, hit.block)) {
                // A small patch of the surface round where it lands.
                let Some(ice) = host.block_state_id("minecraft:frosted_ice") else {
                    return;
                };
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        let at = [hit.block[0] + dx, hit.block[1], hit.block[2] + dz];
                        let above = [at[0], at[1] + 1, at[2]];
                        if water(&block_at(host, level, at))
                            && is_air(&block_at(host, level, above))
                        {
                            let _ = level.set_block(
                                host,
                                at,
                                ice,
                                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                            );
                        }
                    }
                }
                return;
            }
            if hit.face == mod_api::BlockFace::Up {
                let above = [hit.block[0], hit.block[1] + 1, hit.block[2]];
                if is_air(&block_at(host, level, above))
                    && let Some(snow) = host.block_state_id("minecraft:snow")
                {
                    let _ = level.set_block(
                        host,
                        above,
                        snow,
                        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                    );
                }
            }
        }
    }
}

fn gaussian() -> f64 {
    let u1 = (c::rand_f32() as f64).max(1.0e-7);
    let u2 = c::rand_f32() as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// `FireBreath.spawnParticles`: puffs launched from the mouth fast enough to just reach the end of the jet, sparks
/// round it, smoke off its end. The Java drew these on each client; the server sends them here.
fn particles(host: &mut dyn ServerHost, me: EntityRef, spec: &Spec, m: [f64; 3], aim: [f64; 3]) {
    let Some(level) = me.level(host) else {
        return;
    };
    let end = add(m, scale(aim, spec.range));
    let hit = level
        .clip(host, m, end, ClipBlock::Collider, ClipFluid::None)
        .filter(|h| !h.miss);
    let length = hit.map_or(spec.range, |h| len(sub(h.location, m)));
    let side = normalize(cross(
        aim,
        if aim[1].abs() > 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        },
    ));
    let up = cross(side, aim);
    let cone_tan = spec.cone_tan();
    let reach = crate::classes::particles::dragon_flame_reach();
    let puff = if spec.element == Element::Frost {
        crate::classes::particles::DRAGON_FROST
    } else {
        crate::classes::particles::DRAGON_FLAME
    };
    for _ in 0..PUFFS {
        let along = c::rand_f32() as f64 * (1.5f64).min(length * 0.15);
        let speed = (length - along) / reach * (0.85 + c::rand_f32() as f64 * 0.25);
        let (a, b) = (gaussian() * cone_tan * 0.6, gaussian() * cone_tan * 0.6);
        let at = add(m, scale(aim, along));
        let dir = add(add(aim, scale(side, a)), scale(up, b));
        c::particles(host, me, puff, at, 0, dir, speed);
    }
    let spark = if spec.element == Element::Frost {
        "minecraft:snowflake"
    } else {
        "minecraft:flame"
    };
    for _ in 0..3 {
        let along = length * c::rand_f32() as f64;
        let radius = 0.3 + along * cone_tan;
        let at = add(
            add(add(m, scale(aim, along)), scale(side, gaussian() * radius)),
            scale(up, gaussian() * radius),
        );
        c::particles(host, me, spark, at, 0, aim, 0.1);
    }
    if spec.element != Element::Frost {
        let at = add(m, scale(aim, length * (0.6 + c::rand_f32() as f64 * 0.4)));
        c::particles(
            host,
            me,
            "minecraft:large_smoke",
            at,
            2,
            [0.3, 0.3, 0.3],
            0.02,
        );
    }
    if let Some(h) = hit {
        let splash = if spec.element == Element::Frost {
            "minecraft:item_snowball"
        } else {
            "minecraft:flame"
        };
        c::particles(host, me, splash, h.location, 4, [0.1, 0.1, 0.1], 0.08);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_faces_south_at_zero_yaw() {
        let f = forward(0.0);
        assert!(f[2] > 0.99);
        let w = forward(90.0);
        assert!(w[0] < -0.99);
    }

    #[test]
    fn cone_widths() {
        let fire = Spec::fire(12.0, 4.0, 12, [3.0, 2.0]);
        assert!((fire.cone_tan() - 10f64.to_radians().tan()).abs() < 1.0e-12);
        assert_eq!(fire.windup + fire.flame, 52);
    }
}
