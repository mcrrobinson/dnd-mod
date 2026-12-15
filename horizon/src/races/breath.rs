//! Dragonborn Breath Weapon (Java `Race/BreathWeapon`): the racial key breathes the ancestry's element
//! in a 6-block, 60-degree cone. 6 + half the class level damage, 60 s cooldown.
//!
//! - Ember: fire damage and 5 s of burning.
//! - Frost: freezing damage, puts out fire, 3 s of Freeze on a failed save.
//! - Storm: lightning damage, Glowing for 2 s, and an arc to the nearest other target within 4 blocks
//!   of the first for half damage.

use mod_api::{LivingRef, PayloadCodec, PlayerRef, ServerHost, Tag, Text};

use super::{DragonAncestry, ancestry_of, data, get_long, now, remaining, save_data};
use crate::classes::common;
use crate::classes::fx;
use crate::core::DndRace;

pub const RANGE: f64 = 6.0;
pub const HALF_ANGLE_DEG: f64 = 30.0;
pub const BASE_DAMAGE: f32 = 6.0;
pub const COOLDOWN_TICKS: i64 = 60 * 20;
pub const BURN_TICKS: i32 = 5 * 20;
pub const FREEZE_TICKS: i32 = 3 * 20;
pub const ARC_RANGE: f64 = 4.0;
pub const GLOW_TICKS: i32 = 2 * 20;
pub const READY_AT_KEY: &str = "breathReadyAt";
pub const TOTAL_KEY: &str = "breathCooldown";
/// The racial key's id under this mod on Options > Controls.
/// Registered by the shared key list (`client::keys::RACIAL`).
pub const KEY_ID: &str = crate::client::keys::RACIAL;
pub const KEY_LABEL: &str = "key.dnd-classes.racial";
pub const PAYLOAD: &str = "dndclasses:racial_power";

/// Client to server: the racial key was pressed.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct RacialPowerRequest {}

/// 6 + floor(class level / 2).
pub fn base_damage(class_level: u8) -> f32 {
    BASE_DAMAGE + f32::from(class_level / 2)
}

/// Whether `point` is within the cone's half-angle of `look` from `eye`.
pub fn within_angle(eye: [f64; 3], look: [f64; 3], point: [f64; 3]) -> bool {
    let to = [point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]];
    let length = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    length < 1.0e-4
        || (to[0] * look[0] + to[1] * look[1] + to[2] * look[2]) / length
            >= HALF_ANGLE_DEG.to_radians().cos()
}

fn damage_type(ancestry: DragonAncestry) -> &'static str {
    match ancestry {
        DragonAncestry::Frost => "dndclasses:frost_breath",
        DragonAncestry::Storm => "dndclasses:dragonborn_lightning",
        _ => "dndclasses:dragonborn_fire",
    }
}

/// The racial key (`useRacialPower`).
pub fn use_racial_power(host: &mut dyn ServerHost, player: u128) {
    let Some(p) = host.player(player) else {
        return;
    };
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    if !common::is_alive(host, living) || p.is_spectator(host).unwrap_or(false) {
        return;
    }
    // TODO(merge): systems — conditions (`Conditions.canAct`).
    let ancestry = ancestry_of(host, player);
    if common::race_of(host, player) != DndRace::Dragonborn || ancestry == DragonAncestry::None {
        common::action_bar(
            host,
            p,
            common::msg("racial.none", "Your race has no racial power", "gray"),
        );
        return;
    }
    let left = remaining(
        get_long(&data(host, p), READY_AT_KEY),
        now(host, p),
        COOLDOWN_TICKS,
    );
    if left > 0 && !p.is_creative(host).unwrap_or(false) {
        let text = common::msg_args(
            "breath.cooldown",
            "Breath Weapon recharges in %s s",
            "red",
            vec![Text::literal(((left + 19) / 20).to_string())],
        );
        common::action_bar(host, p, text);
        return;
    }
    breathe(host, p, ancestry);
}

/// Breathes now and starts the cooldown.
pub fn breathe(host: &mut dyn ServerHost, p: PlayerRef, ancestry: DragonAncestry) {
    let me = p.entity();
    let (Some(eye), Some(look), Some(level)) =
        (me.eye_position(host), me.view_vector(host), p.level(host))
    else {
        return;
    };
    let mut d = data(host, p);
    // TODO(merge): items — `BreathWeapon.MODIFY` (racial gear) can change damage and cooldown.
    d.insert(
        READY_AT_KEY.into(),
        Tag::Long(now(host, p) + COOLDOWN_TICKS),
    );
    d.insert(TOTAL_KEY.into(), Tag::Int(COOLDOWN_TICKS as i32));
    save_data(host, p, d);
    let damage = base_damage(common::class_level(host, p.uuid()));

    let r = RANGE + 1.0;
    let mut targets: Vec<(f64, LivingRef)> = common::living_in_box(
        host,
        me,
        [eye[0] - r, eye[1] - r, eye[2] - r],
        [eye[0] + r, eye[1] + r, eye[2] + r],
    )
    .into_iter()
    .filter(|l| l.entity() != me && common::is_alive(host, *l) && !is_friendly(host, p.uuid(), *l))
    .collect::<Vec<_>>()
    .into_iter()
    .filter_map(|l| {
        let e = l.entity();
        let target_eye = e.eye_position(host)?;
        let pos = e.position(host)?;
        let h = e.dimensions(host).map_or(1.8, |d| d[1]);
        let middle = [pos[0], pos[1] + h / 2.0, pos[2]];
        let d2 = (middle[0] - eye[0]).powi(2)
            + (middle[1] - eye[1]).powi(2)
            + (middle[2] - eye[2]).powi(2);
        let in_cone = d2 <= (RANGE + h / 2.0).powi(2)
            && (within_angle(eye, look, target_eye) || within_angle(eye, look, middle));
        (in_cone && level.line_of_sight(host, eye, target_eye).unwrap_or(false)).then_some((d2, l))
    })
    .collect();
    targets.sort_by(|a, b| a.0.total_cmp(&b.0));
    let hit_list: Vec<LivingRef> = targets.iter().map(|t| t.1).collect();
    for target in &hit_list {
        hit(host, p, ancestry, *target, damage);
    }
    if ancestry == DragonAncestry::Storm
        && let Some(first) = hit_list.first().copied()
        && let Some(arc) = arc_target(host, p, first, &hit_list)
    {
        hit(host, p, ancestry, arc, damage / 2.0);
        arc_particles(host, first, arc);
    }
    // TODO(merge): world — Ember lights flammable blocks (15% per ray) and Frost turns water in the cone
    // to frosted ice; block edits are left for now.
    cone_particles(host, p, ancestry, eye, look);
    match ancestry {
        DragonAncestry::Frost => {
            fx::sound_pitched(host, me, "minecraft:entity.player.hurt_freeze", 1.0, 0.6)
        }
        DragonAncestry::Storm => {
            fx::sound_pitched(host, me, "minecraft:entity.lightning_bolt.impact", 0.8, 1.4)
        }
        _ => fx::sound_pitched(host, me, "minecraft:entity.blaze.shoot", 1.0, 0.7),
    }
}

fn is_friendly(host: &mut dyn ServerHost, player: u128, target: LivingRef) -> bool {
    common::same_party(host, player, target.entity()) || common::is_pet_of(host, target, player)
}

fn hit(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    ancestry: DragonAncestry,
    target: LivingRef,
    damage: f32,
) {
    let me = p.entity();
    let e = target.entity();
    // TODO(merge): systems — DEX save (DC 8 + CON modifier + proficiency) for half damage and a lighter
    // rider (`DragonSaves.save`); every target fails until the d20 package lands.
    if e.hurt(host, damage_type(ancestry), damage, Some(me), Some(me)) != Some(true) {
        return;
    }
    match ancestry {
        DragonAncestry::Ember => {
            let current = e.fire_ticks(host).unwrap_or(0);
            e.set_remaining_fire_ticks(host, current.max(BURN_TICKS));
        }
        DragonAncestry::Frost => {
            e.extinguish_fire(host);
            common::add_effect(host, target, "dndclasses:freeze", FREEZE_TICKS, 0);
        }
        DragonAncestry::Storm => {
            common::add_effect_flags(
                host,
                target,
                "minecraft:glowing",
                GLOW_TICKS,
                0,
                false,
                false,
                true,
            );
        }
        DragonAncestry::None => {}
    }
}

fn arc_target(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    first: LivingRef,
    hit: &[LivingRef],
) -> Option<LivingRef> {
    let from = first.entity().position(host)?;
    let level = first.entity().level(host)?;
    let from_eye = first.entity().eye_position(host)?;
    common::living_within(host, first.entity(), from, ARC_RANGE)
        .into_iter()
        .filter(|l| {
            l.entity() != p.entity()
                && *l != first
                && !hit.contains(l)
                && common::is_alive(host, *l)
                && !is_friendly(host, p.uuid(), *l)
                && l.entity()
                    .eye_position(host)
                    .is_some_and(|to| level.line_of_sight(host, from_eye, to).unwrap_or(false))
        })
        .collect::<Vec<_>>()
        .into_iter()
        .min_by(|a, b| {
            let da = a.entity().distance_to_sqr(host, from).unwrap_or(f64::MAX);
            let db = b.entity().distance_to_sqr(host, from).unwrap_or(f64::MAX);
            da.total_cmp(&db)
        })
}

fn arc_particles(host: &mut dyn ServerHost, from: LivingRef, to: LivingRef) {
    let (Some(a), Some(b)) = (from.entity().position(host), to.entity().position(host)) else {
        return;
    };
    let distance = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let steps = ((distance * 4.0) as i32).max(4);
    for i in 0..=steps {
        let t = f64::from(i) / f64::from(steps);
        let at = [
            a[0] + (b[0] - a[0]) * t,
            a[1] + 1.0 + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ];
        fx::particles_at(
            host,
            from.entity(),
            "minecraft:electric_spark",
            at,
            2,
            [0.05; 3],
            0.0,
        );
    }
}

/// Java draws the cone on each client (`S2C_BREATH`); here the server sends particles along it.
// TODO(merge): client — a client-drawn cone like Java's.
fn cone_particles(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    ancestry: DragonAncestry,
    eye: [f64; 3],
    look: [f64; 3],
) {
    let particle = match ancestry {
        DragonAncestry::Frost => "minecraft:snowflake",
        DragonAncestry::Storm => "minecraft:electric_spark",
        _ => "minecraft:flame",
    };
    for step in 1..=RANGE as i32 {
        let d = f64::from(step);
        let spread = d * HALF_ANGLE_DEG.to_radians().tan() * 0.5;
        let at = [
            eye[0] + look[0] * d,
            eye[1] + look[1] * d,
            eye[2] + look[2] * d,
        ];
        fx::particles_at(
            host,
            p.entity(),
            particle,
            at,
            6 + step * 2,
            [spread, spread * 0.6, spread],
            0.02,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_by_level() {
        assert_eq!(base_damage(0), 6.0);
        assert_eq!(base_damage(10), 11.0);
        assert_eq!(base_damage(11), 11.0);
    }

    #[test]
    fn cone() {
        let eye = [0.0, 0.0, 0.0];
        let look = [1.0, 0.0, 0.0];
        assert!(within_angle(eye, look, [5.0, 0.0, 1.0]));
        assert!(!within_angle(eye, look, [1.0, 0.0, 1.0]));
        assert!(!within_angle(eye, look, [-3.0, 0.0, 0.0]));
    }
}
