//! What every mob shares: per-mob runtime state (`Brains`), the server random, effects
//! (particles, sounds, knockback), the Java goal sets rebuilt on the template, attributes, and
//! the `[MobAction]` debug log.

pub mod brains;
pub mod melee;
pub mod placed;
pub mod spec;

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use mod_api::{
    ActiveEffect, EntityRef, LivingRef, ParticleKey, ParticleOptions, Registrar, ServerHost,
};

pub use brains::Brains;

// ---- Random ----

/// The mobs' own random stream (SplitMix64), for the draws the Java made from `mob.getRandom()`
/// outside goals (a goal draws from `GoalContext::random`).
fn next_u64() -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut s = STATE.load(Ordering::Relaxed);
    if s == 0 {
        s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64)
            | 1;
    }
    s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    STATE.store(s, Ordering::Relaxed);
    let mut z = s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// `random.nextFloat()`: 0 to 1.
pub fn rand_f32() -> f32 {
    (next_u64() >> 40) as f32 / (1u64 << 24) as f32
}

/// `random.nextInt(bound)`: 0 to bound - 1.
pub fn rand_int(bound: i32) -> i32 {
    if bound <= 0 {
        return 0;
    }
    (next_u64() % bound as u64) as i32
}

/// `random.nextGaussian()`-ish spread, for particle offsets done by hand.
pub fn rand_signed() -> f32 {
    rand_f32() * 2.0 - 1.0
}

// ---- Particles ----

/// Every particle type the mobs send, resolved to keys at registration.
const PARTICLES: &[&str] = &[
    "minecraft:crit",
    "minecraft:damage_indicator",
    "minecraft:poof",
    "minecraft:block",
    "minecraft:flame",
    "minecraft:smoke",
    "minecraft:large_smoke",
    "minecraft:lava",
    "minecraft:soul_fire_flame",
    "minecraft:soul",
    "minecraft:witch",
    "minecraft:enchant",
    "minecraft:portal",
    "minecraft:snowflake",
    "minecraft:item_slime",
    "minecraft:angry_villager",
    "minecraft:happy_villager",
    "minecraft:electric_spark",
    "minecraft:wax_on",
    "minecraft:sweep_attack",
    "minecraft:explosion",
    "minecraft:dragon_breath",
    "minecraft:squid_ink",
    "minecraft:end_rod",
    "minecraft:totem_of_undying",
    "minecraft:cloud",
    "minecraft:falling_dust",
    "minecraft:sonic_boom",
    "minecraft:ash",
    "minecraft:sculk_soul",
    "minecraft:item_snowball",
    "minecraft:campfire_cosy_smoke",
    "minecraft:dust",
    "minecraft:reverse_portal",
    "minecraft:enchanted_hit",
    "minecraft:heart",
    "minecraft:small_flame",
    "minecraft:dripping_lava",
    "minecraft:explosion_emitter",
    "dndclasses:dragon_flame",
    "dndclasses:dragon_frost",
];

fn particle_keys() -> &'static OnceLock<HashMap<&'static str, ParticleKey>> {
    static KEYS: OnceLock<HashMap<&'static str, ParticleKey>> = OnceLock::new();
    &KEYS
}

pub fn register_particles(r: &mut dyn Registrar) {
    let keys = PARTICLES
        .iter()
        .map(|id| (*id, r.particle_key(id)))
        .collect();
    let _ = particle_keys().set(keys);
}

pub fn particle(id: &str) -> Option<ParticleKey> {
    particle_keys().get()?.get(id).copied()
}

/// `ServerWorld.spawnParticles(type, x, y, z, count, dx, dy, dz, speed)` in `entity`'s level.
pub fn particles(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    id: &str,
    at: [f64; 3],
    count: i32,
    spread: [f64; 3],
    speed: f64,
) {
    let (Some(key), Some(level)) = (particle(id), entity.level(host)) else {
        return;
    };
    level.send_particles(
        host,
        &ParticleOptions::simple(key),
        None,
        at,
        spread,
        speed,
        count,
    );
}

/// `DustParticleEffect(rgb, scale)` particles in `entity`'s level.
pub fn dust(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    rgb: [f32; 3],
    scale: f32,
    at: [f64; 3],
    count: i32,
    spread: [f64; 3],
) {
    let (Some(key), Some(level)) = (particle("minecraft:dust"), entity.level(host)) else {
        return;
    };
    level.send_particles(
        host,
        &ParticleOptions::dust(key, rgb, scale),
        None,
        at,
        spread,
        0.0,
        count,
    );
}

/// Block crumbs of the block under `entity` (`BlockStateParticleEffect(BLOCK, state)`).
pub fn block_particles_below(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    at: [f64; 3],
    count: i32,
    spread: [f64; 3],
    speed: f64,
) {
    let (Some(key), Some(level), Some(pos)) = (
        particle("minecraft:block"),
        entity.level(host),
        entity.block_position(host),
    ) else {
        return;
    };
    let Some(state) = level.block_state(host, [pos[0], pos[1] - 1, pos[2]]) else {
        return;
    };
    level.send_particles(
        host,
        &ParticleOptions::simple(key),
        Some(state),
        at,
        spread,
        speed,
        count,
    );
}

// ---- Entities ----

pub fn pos(host: &mut dyn ServerHost, e: EntityRef) -> [f64; 3] {
    e.position(host).unwrap_or([0.0; 3])
}

pub fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

/// The entity's width (`getWidth`).
pub fn width(host: &mut dyn ServerHost, e: EntityRef) -> f64 {
    e.dimensions(host).map_or(0.6, |d| d[0])
}

/// `getEyeY()`.
pub fn eye_y(host: &mut dyn ServerHost, e: EntityRef) -> f64 {
    e.eye_position(host)
        .map_or_else(|| pos(host, e)[1] + 1.0, |p| p[1])
}

/// `getBodyY(fraction)`.
pub fn body_y(host: &mut dyn ServerHost, e: EntityRef, fraction: f64) -> f64 {
    let y = pos(host, e)[1];
    y + e.dimensions(host).map_or(1.0, |d| d[1]) * fraction
}

pub fn is_alive(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    LivingRef::new(e).alive(host).unwrap_or(false)
}

/// Whether `e` is a player in creative or spectator (`getAbilities().invulnerable` / spectator).
pub fn is_untouchable_player(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let Some(uuid) = e.known_uuid(host) else {
        return false;
    };
    let Some(player) = host.player(uuid) else {
        return false;
    };
    if player.entity().id() != e.id() {
        return false;
    }
    player.is_creative(host).unwrap_or(false) || player.is_spectator(host).unwrap_or(false)
}

/// The player handle when `e` is a player.
pub fn as_player(host: &mut dyn ServerHost, e: EntityRef) -> Option<mod_api::PlayerRef> {
    let uuid = e.known_uuid(host)?;
    let player = host.player(uuid)?;
    (player.entity().id() == e.id()).then_some(player)
}

/// `LivingEntity.takeKnockback(strength, x, z)`: pushed away from `(x, z)`'s direction.
pub fn knockback(host: &mut dyn ServerHost, target: EntityRef, strength: f64, x: f64, z: f64) {
    let living = LivingRef::new(target);
    let resist = living
        .attribute_value(host, "minecraft:knockback_resistance")
        .unwrap_or(0.0);
    let strength = strength * (1.0 - resist);
    if strength <= 0.0 {
        return;
    }
    let len = (x * x + z * z).sqrt();
    if len < 1.0e-5 {
        return;
    }
    let (dx, dz) = (x / len * strength, z / len * strength);
    let v = target.velocity(host).unwrap_or([0.0; 3]);
    let on_ground = target.on_ground(host).unwrap_or(false);
    let y = if on_ground {
        (v[1] / 2.0 + strength).min(0.4)
    } else {
        v[1]
    };
    target.set_velocity(host, [v[0] / 2.0 - dx, y, v[2] / 2.0 - dz]);
}

/// `addVelocity(x, y, z)` with `velocityModified`.
pub fn add_velocity(host: &mut dyn ServerHost, target: EntityRef, by: [f64; 3]) {
    let v = target.velocity(host).unwrap_or([0.0; 3]);
    target.set_velocity(host, [v[0] + by[0], v[1] + by[1], v[2] + by[2]]);
}

/// The yaw that faces from `from` to `to`, as the Java's `atan2(dz, dx) - 90`.
pub fn yaw_towards(from: [f64; 3], to: [f64; 3]) -> f32 {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    (dz.atan2(dx).to_degrees() as f32) - 90.0
}

/// Turns the mob's body and head to face `to` (the Java's `setYaw/setBodyYaw/setHeadYaw`).
pub fn face_towards(host: &mut dyn ServerHost, mob: EntityRef, to: [f64; 3]) {
    let from = pos(host, mob);
    let yaw = yaw_towards(from, to);
    let pitch = mob.rotation(host).map_or(0.0, |r| r[1]);
    mob.set_rotation(host, yaw, pitch);
    mob.set_head_yaw(host, yaw);
}

/// Gives `target` an effect (`addStatusEffect(new StatusEffectInstance(...))`).
pub fn effect(
    host: &mut dyn ServerHost,
    target: EntityRef,
    id: &str,
    ticks: i32,
    amplifier: i32,
    ambient: bool,
    visible: bool,
) {
    let Some(key) = host.effect_key(id) else {
        return;
    };
    LivingRef::new(target).add_effect(
        host,
        &ActiveEffect::new(key, ticks, amplifier, ambient, visible, visible),
    );
}

/// `entity.playSound(sound, volume, pitch)`.
pub fn sound(host: &mut dyn ServerHost, at: EntityRef, sound: &str, volume: f32, pitch: f32) {
    at.play_sound(host, sound, volume, pitch);
}

/// Living entities (not spectators) whose boxes meet `min..max`.
pub fn living_in(
    host: &mut dyn ServerHost,
    around: EntityRef,
    min: [f64; 3],
    max: [f64; 3],
) -> Vec<EntityRef> {
    let Some(level) = around.level(host) else {
        return Vec::new();
    };
    let found = level.entities_in(host, min, max).unwrap_or_default();
    found
        .into_iter()
        .filter(|e| host.living(*e).is_some() && !e.spectator(host).unwrap_or(false))
        .collect()
}

/// The entity's box grown by `by` on every side.
pub fn box_grown(host: &mut dyn ServerHost, e: EntityRef, by: f64) -> ([f64; 3], [f64; 3]) {
    let [lo, hi] = e.bounding_box(host).unwrap_or_else(|| {
        let p = pos(host, e);
        [p, p]
    });
    (
        [lo[0] - by, lo[1] - by, lo[2] - by],
        [hi[0] + by, hi[1] + by, hi[2] + by],
    )
}

/// `MobActions.log`: `[MobAction] <name> <action> -> <target> (<hp>/<max> HP, t=<time>)` at debug.
pub fn log_action(
    host: &mut dyn ServerHost,
    mob: EntityRef,
    action: &str,
    target: Option<EntityRef>,
) {
    if !log::log_enabled!(log::Level::Debug) {
        return;
    }
    let name = mob.name(host).unwrap_or_default();
    let target_name = target
        .and_then(|t| t.name(host))
        .unwrap_or_else(|| "-".into());
    let living = LivingRef::new(mob);
    let hp = living.health(host).unwrap_or(0.0).round();
    let max = living.max_health(host).unwrap_or(0.0).round();
    let time = mob.level(host).and_then(|l| l.game_time(host)).unwrap_or(0);
    log::debug!("[MobAction] {name} {action} -> {target_name} ({hp}/{max} HP, t={time})");
}

/// The level's game time (`world.getTime()`).
pub fn game_time(host: &mut dyn ServerHost, e: EntityRef) -> i64 {
    e.level(host).and_then(|l| l.game_time(host)).unwrap_or(0)
}

/// Java `StandingRoom.around`: tries `attempts` random spots `min`..`max` blocks (horizontally)
/// round `at`, each column scanned from `up` blocks above to `down` below for a floor where a box
/// `half_width` wide each way and `height` tall fits. The spot's feet position, if any.
#[allow(clippy::too_many_arguments)]
pub fn standing_room(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    at: [f64; 3],
    min: f64,
    max: f64,
    attempts: i32,
    up: i32,
    down: i32,
    half_width: f64,
    height: f64,
) -> Option<[f64; 3]> {
    for _ in 0..attempts {
        let angle = rand_f32() as f64 * std::f64::consts::TAU;
        let distance = min + rand_f32() as f64 * (max - min);
        let column = [
            (at[0] + angle.cos() * distance).floor() as i32,
            at[1].floor() as i32,
            (at[2] + angle.sin() * distance).floor() as i32,
        ];
        for dy in (-down..=up).rev() {
            let y = (column[1] + dy) as f64;
            let (x, z) = (column[0] as f64 + 0.5, column[2] as f64 + 0.5);
            // A floor: the top of the block below is solid across the middle.
            let floor = [x - 0.25, y - 0.05, z - 0.25, x + 0.25, y - 0.01, z + 0.25];
            if !level.has_collisions(host, floor).unwrap_or(false) {
                continue;
            }
            let space = [
                x - half_width,
                y + 0.01,
                z - half_width,
                x + half_width,
                y + height,
                z + half_width,
            ];
            if level.has_collisions(host, space) == Some(false) {
                return Some([x, y, z]);
            }
        }
    }
    None
}

/// `instanceof Monster`: the entity's type is in the monster spawn category.
pub fn is_monster(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    e.classification(host) == Some(mod_api::MobCategory::Monster)
}

/// Java `Blink.blink`: teleports `mob` to a random spot `min`..`max` blocks round `center` (within
/// two blocks up or down, on a floor no more than 3 blocks below the try), with a puff of
/// `particle` and a mirror-move sound at both ends. With `must_see`, only a spot with a line of
/// sight to it counts. Returns whether it moved.
pub fn blink(
    host: &mut dyn ServerHost,
    mob: EntityRef,
    center: [i32; 3],
    min: f64,
    max: f64,
    must_see: Option<EntityRef>,
    particle: &str,
) -> bool {
    const ATTEMPTS: i32 = 16;
    const MAX_DROP: i32 = 3;
    let Some(level) = mob.level(host) else {
        return false;
    };
    let from = pos(host, mob);
    let half = width(host, mob) / 2.0;
    let height = mob.dimensions(host).map_or(1.8, |d| d[1]);
    for _ in 0..ATTEMPTS {
        let angle = rand_f32() as f64 * std::f64::consts::TAU;
        let distance = min + rand_f32() as f64 * (max - min);
        let x = center[0] as f64 + 0.5 + angle.cos() * distance;
        let z = center[2] as f64 + 0.5 + angle.sin() * distance;
        let y = center[1] + rand_int(5) - 2;
        // `teleport` drops to the first floor below the spot.
        let mut spot = None;
        for dy in 0..=MAX_DROP {
            let fy = (y - dy) as f64;
            let floor = [x - 0.25, fy - 0.05, z - 0.25, x + 0.25, fy - 0.01, z + 0.25];
            let space = [
                x - half,
                fy + 0.01,
                z - half,
                x + half,
                fy + height,
                z + half,
            ];
            if level.has_collisions(host, space) != Some(false) {
                if dy == 0 {
                    break;
                }
                continue;
            }
            if level.has_collisions(host, floor) == Some(true) {
                spot = Some([x, fy, z]);
                break;
            }
        }
        let Some(to) = spot else {
            continue;
        };
        if !mob.teleport_to(host, to, None) {
            continue;
        }
        if let Some(target) = must_see
            && !LivingRef::new(mob)
                .has_line_of_sight(host, target)
                .unwrap_or(false)
        {
            mob.teleport_to(host, from, None);
            continue;
        }
        particles(
            host,
            mob,
            particle,
            [from[0], from[1] + 1.2, from[2]],
            25,
            [0.3, 0.8, 0.3],
            0.02,
        );
        particles(
            host,
            mob,
            particle,
            [to[0], to[1] + 1.2, to[2]],
            25,
            [0.3, 0.8, 0.3],
            0.02,
        );
        if let Some(level) = mob.level(host) {
            level.play_sound(
                host,
                "minecraft:entity.illusioner.mirror_move",
                from,
                mod_api::SoundSource::Hostile,
                1.5,
                0.8,
            );
        }
        sound(
            host,
            mob,
            "minecraft:entity.illusioner.mirror_move",
            1.5,
            0.8,
        );
        if let Some(m) = host.mob(mob) {
            m.stop(host);
        }
        return true;
    }
    false
}

/// Vanilla's `AbstractHurtingProjectile(type, owner, dir, level)` constructor: summons `kind` at
/// `at`, heading along `dir` at the vanilla acceleration power (0.1), owned by `owner`. `extra`
/// is merged into the spawn NBT (e.g. a wither skull's `dangerous`).
pub fn summon_hurting_projectile(
    host: &mut dyn ServerHost,
    dimension: &str,
    kind: &str,
    at: [f64; 3],
    dir: [f64; 3],
    owner: EntityRef,
    extra: mod_api::Compound,
) -> Option<u32> {
    use mod_api::Tag;
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
        .sqrt()
        .max(1.0e-9);
    let motion: Vec<Tag> = dir
        .iter()
        .map(|d| Tag::Double((d / len * 0.1).to_bits()))
        .collect();
    let mut nbt = extra;
    nbt.insert("Motion".into(), Tag::List(motion));
    nbt.insert("acceleration_power".into(), Tag::Double(0.1f64.to_bits()));
    let id = host.summon(dimension, kind, at, nbt)?;
    if let Some(projectile) = host.entity(id).and_then(|e| host.projectile(e)) {
        projectile.set_owner(host, Some(owner));
    }
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaw_matches_java_convention() {
        // Facing +z (south) is yaw 0; facing -x (west) is yaw 90.
        assert!((yaw_towards([0.0; 3], [0.0, 0.0, 1.0]) - 0.0).abs() < 1e-4);
        assert!((yaw_towards([0.0; 3], [-1.0, 0.0, 0.0]) - 90.0).abs() < 1e-4);
    }

    #[test]
    fn random_stays_in_range() {
        for _ in 0..1000 {
            let f = rand_f32();
            assert!((0.0..1.0).contains(&f));
            assert!((0..7).contains(&rand_int(7)));
        }
    }
}
