//! Client side of the class traits: fog for Barbarians and Clerics (`BackgroundRendererMixin`),
//! the Ranger's bow zoom (`RangerBowZoomMixin`), the Monk's air jumps (`DoubleJumpMixin`) and the
//! Warlock's empty-hand fireball (`WarlockFireballMixin`).

use std::sync::{Mutex, OnceLock};

use mod_api::ComputeFovModifierEvent;
use mod_api::client::camera::{CameraType, UseItem};
use mod_api::client::fog::FogData;
use mod_api::{ClientHost, Hand, Holder, PayloadCodec, ToServer};

use super::{barbarian, cleric, common, monk, ranger, warlock};
use crate::core::{CHARACTER, DndClass};

/// Client to server: "I jumped in the air" (Monk air jump).
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct AirJumpRequest {}

pub const AIR_JUMP_PAYLOAD: &str = "dndclasses:double_jump";

pub static AIR_JUMP: OnceLock<ToServer<AirJumpRequest>> = OnceLock::new();
pub static FIREBALL: OnceLock<ToServer<warlock::FireballRequest>> = OnceLock::new();
pub static RACIAL_POWER: OnceLock<ToServer<crate::races::breath::RacialPowerRequest>> =
    OnceLock::new();

#[derive(Default)]
struct Local {
    uuid: u128,
    class: DndClass,
    spectator: bool,
    arrow_storm: bool,
    jumps_left: u32,
    jumped_last_tick: bool,
}

fn local() -> &'static Mutex<Local> {
    static L: OnceLock<Mutex<Local>> = OnceLock::new();
    L.get_or_init(Default::default)
}

fn local_class() -> (DndClass, bool, bool) {
    local()
        .lock()
        .map(|l| (l.class, l.spectator, l.arrow_storm))
        .unwrap_or_default()
}

/// The fog range a class's vision allows, if it's limited.
pub fn fog_limit(class: DndClass) -> Option<(f32, f32)> {
    match class {
        DndClass::Barbarian => Some((barbarian::FOG_START, barbarian::FOG_END)),
        DndClass::Cleric => Some((cleric::FOG_START, cleric::FOG_END)),
        _ => None,
    }
}

/// Only ever shortens the fog, so water, lava and blindness still win when they're closer.
pub fn limit_fog(fog: &mut FogData, start: f32, end: f32) {
    if end < fog.environmental_end {
        fog.environmental_start = fog.environmental_start.min(start);
        fog.environmental_end = end;
    }
    if end < fog.render_distance_end {
        fog.render_distance_start = fog.render_distance_start.min(start);
        fog.render_distance_end = end;
    }
    fog.sky_end = fog.sky_end.min(end);
    fog.cloud_end = fog.cloud_end.min(end);
}

/// The Ranger's zoom multiplier after `use_ticks` of drawing (`lerp(pull, 1, 1/2)`).
pub fn ranger_zoom(use_ticks: i32) -> f32 {
    let pull = (use_ticks as f32 / ranger::RANGER_DRAW_TICKS).min(1.0);
    1.0 + pull * (1.0 / ranger::ZOOM - 1.0)
}

/// `render_fog`.
pub fn render_fog(fog: &mut FogData) {
    let (class, spectator, _) = local_class();
    if spectator {
        return;
    }
    if let Some((start, end)) = fog_limit(class) {
        limit_fog(fog, start, end);
    }
}

/// `compute_fov_modifier`.
pub fn compute_fov(host: &dyn ClientHost, event: &mut ComputeFovModifierEvent<'_>) {
    let (class, _, arrow_storm) = local_class();
    if class != DndClass::Ranger || arrow_storm || host.camera_type() != CameraType::FirstPerson {
        // TODO(horizon-api): Java also drops the vanilla bow FOV change during Arrow Storm; the event's
        // base modifier already includes it.
        return;
    }
    if let Some((UseItem::Bow, ticks)) = event.player.using {
        event.modifier *= ranger_zoom(ticks);
    }
}

/// `client_tick_post`: remember the local player's class, and watch for Monk air jumps.
pub fn tick(host: &mut dyn ClientHost) {
    crate::races::passives::client_tick(host);
    crate::races::breath::client_tick(host);
    crate::races::features::client_tick(host);
    // The racial key (B): the server checks race, ancestry and cooldown.
    while host.consume_click("dndclasses", crate::races::breath::KEY_ID) {
        if let Some(token) = RACIAL_POWER.get() {
            let _ = token.send(host, &crate::races::breath::RacialPowerRequest {});
        }
    }
    let Some(p) = host.local_player() else {
        return;
    };
    let uuid = p.uuid();
    let class = CHARACTER
        .get(host, Holder::Player(uuid))
        .map(|c| c.class)
        .unwrap_or_default();
    let spectator = p.is_spectator(host).unwrap_or(false);
    let living = host.living(p.entity());
    let arrow_storm = living.is_some_and(|l| common::has_effect(host, l, ranger::ARROW_STORM));
    common::cache_class(uuid, class);
    let Ok(mut l) = local().lock() else {
        return;
    };
    l.uuid = uuid;
    l.class = class;
    l.spectator = spectator;
    l.arrow_storm = arrow_storm;
    if class != DndClass::Monk {
        return;
    }
    let e = p.entity();
    let jumping = host
        .mapping("key.jump")
        .ok()
        .flatten()
        .is_some_and(|k| k.down);
    let climbing = living.is_some_and(|l| l.is_climbing(host).unwrap_or(false));
    if e.on_ground(host).unwrap_or(true) || climbing {
        l.jumps_left = monk::AIR_JUMPS;
    } else if !l.jumped_last_tick
        && l.jumps_left > 0
        && e.velocity(host).is_some_and(|v| v[1] < 0.0)
        && jumping
    {
        let may_fly = p.abilities(host).is_some_and(|a| a.may_fly);
        let blocked = may_fly
            || living.is_some_and(|l| {
                l.is_gliding(host).unwrap_or(false)
                    || common::has_effect(host, l, "minecraft:levitation")
            })
            || e.is_passenger(host).unwrap_or(false)
            || e.is_in_water(host).unwrap_or(false);
        if !blocked && let Some(token) = AIR_JUMP.get() {
            // The server checks it, sets the jump motion and resets fall distance.
            l.jumps_left -= 1;
            let _ = token.send(host, &AirJumpRequest {});
        }
    }
    l.jumped_last_tick = jumping;
}

/// `right_click_empty`: a Warlock's empty main hand throws a fireball.
pub fn right_click_empty(host: &mut dyn ClientHost, hand: Hand) {
    let (class, spectator, _) = local_class();
    if class != DndClass::Warlock || spectator || hand != Hand::Main {
        return;
    }
    if let Some(token) = FIREBALL.get() {
        let _ = token.send(host, &warlock::FireballRequest {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_only_shortens() {
        let mut fog = FogData {
            color: [0.0; 4],
            environmental_start: 10.0,
            environmental_end: 200.0,
            render_distance_start: 150.0,
            render_distance_end: 200.0,
            sky_end: 200.0,
            cloud_end: 200.0,
        };
        limit_fog(&mut fog, 4.0, 24.0);
        assert_eq!(
            (fog.environmental_start, fog.environmental_end),
            (4.0, 24.0)
        );
        assert_eq!(
            (fog.render_distance_start, fog.render_distance_end),
            (4.0, 24.0)
        );
        let mut water = FogData {
            environmental_start: -8.0,
            environmental_end: 12.0,
            ..fog
        };
        water.render_distance_end = 200.0;
        limit_fog(&mut water, 16.0, 48.0);
        assert_eq!(water.environmental_end, 12.0);
    }

    #[test]
    fn zoom() {
        assert_eq!(ranger_zoom(0), 1.0);
        assert_eq!(ranger_zoom(3), 0.5);
        assert_eq!(ranger_zoom(30), 0.5);
    }
}
