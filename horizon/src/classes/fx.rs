//! Particles and sounds the class features play. Particle keys are requested once in `register`.

use std::collections::HashMap;
use std::sync::OnceLock;

use mod_api::{EntityRef, ParticleKey, ParticleOptions, Registrar, ServerHost, SoundSource};

/// Every particle the classes and races send.
const PARTICLES: &[&str] = &[
    "minecraft:heart",
    "minecraft:note",
    "minecraft:soul",
    "minecraft:flame",
    "minecraft:enchanted_hit",
    "minecraft:end_rod",
    "minecraft:sweep_attack",
    "minecraft:crit",
    "minecraft:explosion",
    "minecraft:cloud",
    "minecraft:smoke",
    "minecraft:large_smoke",
    "minecraft:end_rod",
    "minecraft:electric_spark",
    "minecraft:dragon_breath",
    "minecraft:snowflake",
    "minecraft:witch",
    "minecraft:composter",
    "minecraft:happy_villager",
    "minecraft:angry_villager",
    "minecraft:totem_of_undying",
    "minecraft:poof",
    "minecraft:sonic_boom",
    "minecraft:portal",
    "minecraft:campfire_cosy_smoke",
    "minecraft:item_slime",
    "minecraft:item_snowball",
    "minecraft:enchant",
    "minecraft:lava",
    "minecraft:wax_off",
    "minecraft:wax_on",
    "minecraft:squid_ink",
    "minecraft:crimson_spore",
    "minecraft:damage_indicator",
    "minecraft:sculk_soul",
    super::particles::TRANSLUCENT_FLAME,
    super::particles::DRAGON_FLAME,
    super::particles::DRAGON_FROST,
    super::particles::SPEECH_BUBBLE,
];

fn keys() -> &'static OnceLock<HashMap<&'static str, ParticleKey>> {
    static K: OnceLock<HashMap<&'static str, ParticleKey>> = OnceLock::new();
    &K
}

/// Requests the particle keys; call from `Hooks::register`.
pub fn register(r: &mut dyn Registrar) {
    let map = PARTICLES
        .iter()
        .map(|id| (*id, r.particle_key(id)))
        .collect();
    let _ = keys().set(map);
}

pub fn particle(id: &str) -> Option<ParticleOptions> {
    keys().get()?.get(id).map(|k| ParticleOptions::simple(*k))
}

/// `world.spawnParticles(type, x, y, z, count, dx, dy, dz, speed)`.
pub fn particles_at(
    host: &mut dyn ServerHost,
    around: EntityRef,
    id: &str,
    at: [f64; 3],
    count: i32,
    spread: [f64; 3],
    speed: f64,
) {
    let (Some(level), Some(options)) = (around.level(host), particle(id)) else {
        return;
    };
    level.send_particles(host, &options, None, at, spread, speed, count);
}

/// Particles in a level, with no entity to place them by.
pub fn particles_in(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    id: &str,
    at: [f64; 3],
    count: i32,
    spread: [f64; 3],
    speed: f64,
) {
    if let Some(options) = particle(id) {
        level.send_particles(host, &options, None, at, spread, speed, count);
    }
}

/// Particles around an entity's middle, as the Java skill `effects` helper sends them.
pub fn particles(host: &mut dyn ServerHost, entity: EntityRef, id: &str, count: i32, spread: f64) {
    let Some(pos) = entity.position(host) else {
        return;
    };
    let h = entity.dimensions(host).map(|d| d[1]).unwrap_or(1.8);
    particles_at(
        host,
        entity,
        id,
        [pos[0], pos[1] + h / 2.0, pos[2]],
        count,
        [spread; 3],
        0.0,
    );
}

/// A sound at the entity, heard by everyone nearby.
pub fn sound(host: &mut dyn ServerHost, entity: EntityRef, sound: &str) {
    sound_pitched(host, entity, sound, 1.0, 1.0);
}

pub fn sound_pitched(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    sound: &str,
    volume: f32,
    pitch: f32,
) {
    let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) else {
        return;
    };
    level.play_sound(host, sound, pos, SoundSource::Players, volume, pitch);
}

/// `DnDClasses.createParticleRing`: `points` enchanted-hit particles in a circle of `radius`
/// around `center`, a `1/phases` share of them each tick so each point redraws every `phases` ticks.
pub fn ring(
    host: &mut dyn ServerHost,
    around: EntityRef,
    center: [f64; 3],
    radius: f64,
    points: usize,
    phases: usize,
    tick: u64,
) {
    let (Some(level), Some(options)) = (around.level(host), particle("minecraft:enchanted_hit"))
    else {
        return;
    };
    let phase = (tick % phases as u64) as usize;
    let positions: Vec<[f64; 3]> = (0..points)
        .filter(|i| i % phases == phase)
        .map(|i| {
            let angle = std::f64::consts::TAU * i as f64 / points as f64;
            [
                center[0] + radius * angle.cos(),
                center[1] + 0.1,
                center[2] + radius * angle.sin(),
            ]
        })
        .collect();
    level.send_particles_at(host, &options, None, &positions, [0.0; 3], 0.0, 1);
}
