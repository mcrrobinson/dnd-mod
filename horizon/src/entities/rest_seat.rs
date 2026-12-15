//! The invisible seat a player rides during a campfire short rest (Java `RestSeatEntity`), so they sit on the
//! ground facing the fire. The seat is never saved, can't be hit, and goes as soon as it has no rider or its rider
//! is no longer resting; getting off it (sneaking) ends the rest.
//!
//! TODO(horizon-api): no code-registered entity types, so the seat is an invisible, invulnerable marker armour stand
//! (`dndclasses.rest_seat` tag) rather than the Java's own type; its rider height is the armour stand's, and
//! vanilla's sneak-to-dismount isn't turned off (the Java waited for the sitting sneak to be let go,
//! `RestSeatDismountMixin`), so any sneak gets up.

use mod_api::{Compound, EntityRef, PlayerRef, ServerHost, Tag};

use crate::entities::common::{self as c, Brains};

pub const TAG: &str = "dndclasses.rest_seat";
/// How high the sitting player's hips are above the ground.
pub const HIP_HEIGHT: f64 = 0.1;
/// A rider's feet are this far below their vehicle.
const RIDER_OFFSET: f64 = 0.35;
/// A full-size player's hips are this far above their feet.
const HIPS: f64 = 0.75;
const PLAYER_HEIGHT: f64 = 1.8;

#[derive(Clone, Debug, Default)]
struct Seat {
    rider: u128,
    stand_pos: [f64; 3],
}

static SEATS: Brains<Seat> = Brains::new();

/// Hands the seat to the rest session.
pub fn register() {
    crate::systems::rest::session::set_seat(sit, stand_up);
}

/// `sitDrop`: how far below the player's feet the seat goes so their hips rest [`HIP_HEIGHT`] above the ground
/// (0.3 for a full-size player, less for the smaller races).
pub fn sit_drop(height: f64) -> f64 {
    HIPS * (height / PLAYER_HEIGHT) - HIP_HEIGHT - RIDER_OFFSET
}

/// The yaw that faces `to` from `from` (Minecraft's: 0 is south).
pub fn yaw_to(from: [f64; 3], to: [f64; 3]) -> f32 {
    ((to[2] - from[2]).atan2(to[0] - from[0]).to_degrees() - 90.0) as f32
}

/// `RestSeatEntity.sit`: a new seat where the player stands, turned to face `campfire`.
fn sit(host: &mut dyn ServerHost, player: PlayerRef, campfire: [i32; 3]) {
    stand_up(host, player);
    let pe = player.entity();
    let (Some(dimension), Some(at)) = (
        pe.level(host).and_then(|l| l.dimension().id(host)),
        pe.position(host),
    ) else {
        return;
    };
    let fire = [
        campfire[0] as f64 + 0.5,
        campfire[1] as f64 + 0.5,
        campfire[2] as f64 + 0.5,
    ];
    let yaw = yaw_to(at, fire);
    let height = pe.dimensions(host).map_or(PLAYER_HEIGHT, |d| d[1]);
    let mut nbt = Compound::new();
    for key in [
        "Marker",
        "Invisible",
        "NoGravity",
        "Invulnerable",
        "Silent",
        "NoBasePlate",
    ] {
        nbt.insert(key.into(), Tag::Byte(1));
    }
    nbt.insert("Tags".into(), Tag::List(vec![Tag::String(TAG.into())]));
    let seat_at = [at[0], at[1] - sit_drop(height), at[2]];
    let Some(seat) = host
        .summon(&dimension, "minecraft:armor_stand", seat_at, nbt)
        .and_then(|id| host.entity(id))
    else {
        return;
    };
    let _ = seat.set_saved(host, false);
    let _ = seat.set_rotation(host, yaw, 0.0);
    let pitch = pe.rotation(host).map_or(0.0, |r| r[1]);
    // Turning the player needs a teleport: their own client owns their rotation.
    let _ = pe.teleport_to(host, at, Some([yaw, pitch]));
    let _ = pe.set_head_yaw(host, yaw);
    if !pe.start_riding(host, seat, true) {
        let _ = seat.discard(host);
        return;
    }
    SEATS.with(seat.id(), |s| {
        s.rider = player.uuid();
        s.stand_pos = at;
    });
}

fn seat_of(host: &mut dyn ServerHost, player: PlayerRef) -> Option<EntityRef> {
    player
        .entity()
        .vehicle(host)
        .filter(|v| SEATS.contains(v.id()))
}

/// `RestSeatEntity.standUp`: off the seat, back where they sat down; the seat goes.
fn stand_up(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(seat) = seat_of(host, player) else {
        return;
    };
    let stand = SEATS.read(seat.id(), |s| s.stand_pos);
    let _ = player.entity().stop_riding(host);
    remove(host, seat);
    let _ = player.entity().teleport_to(host, stand, None);
}

fn remove(host: &mut dyn ServerHost, seat: EntityRef) {
    SEATS.forget(seat.id());
    let _ = seat.discard(host);
}

/// `RestSeatEntity.tick`, for every seat: gone with no resting rider; a rider who got off has got up.
pub fn server_tick(host: &mut dyn ServerHost) {
    for id in SEATS.ids() {
        let Some(seat) = host.entity(id) else {
            SEATS.forget(id);
            continue;
        };
        let (rider, stand) = SEATS.read(id, |s| (s.rider, s.stand_pos));
        let player = host.player(rider);
        let riding = player.is_some_and(|p| p.entity().vehicle(host).is_some_and(|v| v.id() == id));
        let alive = player.is_some_and(|p| c::is_alive(host, p.entity()));
        let resting = crate::systems::rest::session::is_resting(rider);
        if riding && alive && resting {
            continue;
        }
        remove(host, seat);
        if let Some(p) = player {
            if riding {
                let _ = p.entity().stop_riding(host);
            }
            if alive && resting {
                // Off the seat (a sneak): `RestSession.cancel(player, "you got up")`.
                let _ = p.entity().teleport_to(host, stand, None);
                crate::systems::rest::session::cancel(host, p, Some("you got up"));
            }
        }
    }
}

pub fn clear() {
    SEATS.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seat_height() {
        assert!((sit_drop(1.8) - 0.3).abs() < 1e-9);
        assert!(sit_drop(1.2) < 0.3);
    }

    #[test]
    fn faces_the_fire() {
        // A fire due south (+z) is yaw 0; due east (+x) is -90.
        assert!(yaw_to([0.0, 0.0, 0.0], [0.0, 0.0, 5.0]).abs() < 1e-4);
        assert!((yaw_to([0.0, 0.0, 0.0], [5.0, 0.0, 0.0]) + 90.0).abs() < 1e-4);
    }
}
