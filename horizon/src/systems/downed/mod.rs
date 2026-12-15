//! Downed and death saves (Java `classes/Downed/`). These signatures are the contract other code
//! calls; the downed part fills them in.

use mod_api::{PlayerRef, ServerHost};

/// Whether the player is Downed (Java `Downed.is`).
pub fn is_downed(host: &mut dyn ServerHost, player: u128) -> bool {
    // TODO(merge): systems-downed — Downed state.
    let _ = (host, player);
    false
}

/// Whether the Downed player is stable (Java `Downed.isStable`).
pub fn is_stable(host: &mut dyn ServerHost, player: u128) -> bool {
    // TODO(merge): systems-downed
    let _ = (host, player);
    false
}

/// Stands a Downed player up at `health` (Java `Downed.revive`).
pub fn revive(host: &mut dyn ServerHost, player: PlayerRef, health: f32) {
    // TODO(merge): systems-downed
    let _ = (host, player, health);
}

/// Runs `f` with `player` as the healer, so heals it lands on Downed players revive them (Java
/// `Revives.asHealer`).
pub fn as_healer(host: &mut dyn ServerHost, player: PlayerRef, f: impl FnOnce(&mut dyn ServerHost) -> bool) -> bool {
    // TODO(merge): systems-downed — revives.
    let _ = player;
    f(host)
}

/// A Downed player's death saves so far: (passes, fails) (Java `Downed.snapshot`).
pub fn saves(host: &mut dyn ServerHost, player: u128) -> (i32, i32) {
    // TODO(merge): systems-downed
    let _ = (host, player);
    (0, 0)
}
