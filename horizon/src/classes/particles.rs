//! The mod's own particle types (Java `particle/ModParticles`): their motion and colour on the
//! client. The sprite sets are `assets/dndclasses/particles/<name>.json`; the servers send them by
//! the keys `fx::register` requests.

use std::sync::Arc;

use mod_api::{ModParticle, ParticleProvider, RegisterParticleProvidersEvent};

pub const TRANSLUCENT_FLAME: &str = "dndclasses:translucent_flame";
pub const DRAGON_FLAME: &str = "dndclasses:dragon_flame";
pub const DRAGON_FROST: &str = "dndclasses:dragon_frost";
pub const SPEECH_BUBBLE: &str = "dndclasses:speech_bubble";

/// Java `ModParticles.DRAGON_FLAME_DRAG`: the breath puffs keep this much of their speed each tick.
pub const DRAGON_FLAME_DRAG: f64 = 0.9;
/// Java `ModParticles.DRAGON_FLAME_AGE`: a puff's average lifetime.
pub const DRAGON_FLAME_AGE: i32 = 12;

/// How far a puff thrown at unit speed flies before it dies: the sum of its slowing steps.
pub fn dragon_flame_reach() -> f64 {
    (1.0 - DRAGON_FLAME_DRAG.powi(DRAGON_FLAME_AGE)) / (1.0 - DRAGON_FLAME_DRAG)
}

/// Registers the four providers; from `Hooks::register_particle_providers`.
pub fn register_providers(event: &mut RegisterParticleProvidersEvent<'_>) {
    event
        .providers
        .register(DRAGON_FLAME.into(), Arc::new(DragonFlame { frost: false }));
    event
        .providers
        .register(DRAGON_FROST.into(), Arc::new(DragonFlame { frost: true }));
    event
        .providers
        .register(TRANSLUCENT_FLAME.into(), Arc::new(TranslucentFlame));
    event
        .providers
        .register(SPEECH_BUBBLE.into(), Arc::new(SpeechBubble));
}

/// A number in `0..1` drawn from a particle's spawn position: a provider has no random, and
/// `state` starts at zero, so the first tick seeds the particle from where it was born.
fn seed(p: &ModParticle, salt: u64) -> f64 {
    let mut x = p.previous[0].to_bits()
        ^ p.previous[1].to_bits().rotate_left(21)
        ^ p.previous[2].to_bits().rotate_left(42)
        ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x = x.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^= x >> 33;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// Vanilla `Particle.tick`'s motion: gravity, the move, then drag.
fn step(p: &mut ModParticle, gravity: f64, drag: f64) {
    p.velocity[1] -= 0.04 * gravity;
    for i in 0..3 {
        p.position[i] += p.velocity[i];
        p.velocity[i] *= drag;
    }
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + (b - a) * t
}

/// Java `DragonFlameParticle`: flies where it was aimed, slowing, swelling and fading.
struct DragonFlame {
    frost: bool,
}

impl ParticleProvider for DragonFlame {
    fn tick(&self, p: &mut ModParticle) {
        if p.state[3] == 0.0 {
            // state: [start size, end size, -, seeded]
            p.state = [0.12 + seed(p, 1) * 0.08, 0.55 + seed(p, 2) * 0.3, 0.0, 1.0];
            p.lifetime = DRAGON_FLAME_AGE - 2 + (seed(p, 3) * 5.0) as i32;
            // The frost puff is a random frame of the generic smoke, kept
            p.frame = if self.frost {
                (seed(p, 4) * 8.0) as u32
            } else {
                0
            };
        }
        // Hot air rises a little, cold air sinks
        step(p, if self.frost { 0.02 } else { -0.02 }, DRAGON_FLAME_DRAG);
        let t = (p.age as f32 / p.lifetime.max(1) as f32).clamp(0.0, 1.0);
        p.size = lerp(t.sqrt(), p.state[0] as f32, p.state[1] as f32);
        p.rgba = flame_colour(t, self.frost);
    }
}

/// Java `DragonFlameParticle.updateColor`: white-yellow to orange to dark red, or white to pale
/// cyan to icy blue for frost, fading out at the end.
pub fn flame_colour(t: f32, frost: bool) -> [f32; 4] {
    let c = |v: f32| v.clamp(0.0, 1.0);
    if frost {
        let k = c(t / 0.8);
        let alpha = if t < 0.6 {
            0.85
        } else {
            0.85 * (1.0 - (t - 0.6) / 0.4)
        };
        return [lerp(k, 0.95, 0.55), lerp(k, 0.98, 0.8), 1.0, c(alpha)];
    }
    let alpha = if t < 0.65 {
        0.95
    } else {
        0.95 * (1.0 - (t - 0.65) / 0.35)
    };
    [
        1.0 - 0.45 * c((t - 0.6) / 0.4),
        lerp(c(t / 0.7), 0.95, 0.35) - 0.2 * c((t - 0.7) / 0.3),
        lerp(c(t / 0.3), 0.7, 0.1),
        c(alpha),
    ]
}

/// Java `TranslucentFlameParticle`: a small, faint flame that stays where it is put.
struct TranslucentFlame;

impl ParticleProvider for TranslucentFlame {
    fn tick(&self, p: &mut ModParticle) {
        if p.age <= 1 {
            p.lifetime = 20;
            p.size = 0.1;
            p.rgba = [1.0, 1.0, 1.0, 0.2];
        }
        p.velocity = [0.0; 3];
    }
}

/// Java `SpeechBubbleParticle`: hangs over the speaker, drifts up a little and fades.
struct SpeechBubble;

const SPEECH_BUBBLE_AGE: i32 = 60;
const SPEECH_BUBBLE_FADE: i32 = 15;

impl ParticleProvider for SpeechBubble {
    fn tick(&self, p: &mut ModParticle) {
        if p.age <= 1 {
            p.lifetime = SPEECH_BUBBLE_AGE;
            p.size = 0.35;
            p.velocity = [0.0, 0.004, 0.0];
        }
        step(p, 0.0, 0.98);
        p.rgba[3] = speech_bubble_alpha(p.lifetime - p.age);
    }
}

/// The bubble is opaque until its last `SPEECH_BUBBLE_FADE` ticks.
pub fn speech_bubble_alpha(left: i32) -> f32 {
    if left < SPEECH_BUBBLE_FADE {
        left.max(0) as f32 / SPEECH_BUBBLE_FADE as f32
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_is_the_sum_of_steps() {
        let sum: f64 = (0..DRAGON_FLAME_AGE)
            .map(|i| DRAGON_FLAME_DRAG.powi(i))
            .sum();
        assert!((dragon_flame_reach() - sum).abs() < 1e-9);
    }

    #[test]
    fn flame_fades_from_white_hot() {
        let start = flame_colour(0.0, false);
        let end = flame_colour(1.0, false);
        assert_eq!(start, [1.0, 0.95, 0.7, 0.95]);
        assert!(end[3].abs() < 1e-6 && (end[0] - 0.55).abs() < 1e-6);
        let frost = flame_colour(0.0, true);
        assert_eq!(frost, [0.95, 0.98, 1.0, 0.85]);
    }

    #[test]
    fn bubble_fades_at_the_end() {
        assert_eq!(speech_bubble_alpha(30), 1.0);
        assert!((speech_bubble_alpha(5) - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!(speech_bubble_alpha(-2), 0.0);
    }

    #[test]
    fn seeds_stay_in_range() {
        let mut p = ModParticle {
            position: [0.0; 3],
            previous: [0.0; 3],
            velocity: [0.0; 3],
            age: 0,
            lifetime: 1,
            size: 0.1,
            rgba: [1.0; 4],
            frame: 0,
            removed: false,
            state: [0.0; 4],
        };
        for i in 0..50 {
            p.previous = [f64::from(i) * 0.37, 64.0, -f64::from(i)];
            let s = seed(&p, i as u64);
            assert!((0.0..1.0).contains(&s));
        }
    }
}
