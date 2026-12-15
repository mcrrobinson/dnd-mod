//! Downed and death saves (Java `classes/Downed/`).

use mod_api::{PlayerRef, ServerHost};

/// Whether the player is Downed.
pub fn is_downed(host: &mut dyn ServerHost, player: u128) -> bool {
    // TODO(merge): systems-downed — Downed state.
    let _ = (host, player);
    false
}

/// Runs `f` with `player` as the healer, so heals it lands on Downed players revive them (Java
/// `Revives.asHealer`).
pub fn as_healer(host: &mut dyn ServerHost, player: PlayerRef, f: impl FnOnce(&mut dyn ServerHost) -> bool) -> bool {
    // TODO(merge): systems-downed — revives.
    let _ = player;
    f(host)
}
