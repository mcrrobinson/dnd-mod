//! Rests (Java `classes/Rest/`): charges, short and long rests, bedrolls, camps.

pub mod charges;

use mod_api::{PlayerRef, ServerHost};

/// Ends the player's short rest in progress, if any, telling them why (Java
/// `RestSession.cancel`).
pub fn cancel_session(host: &mut dyn ServerHost, player: PlayerRef, reason: &str) {
    // TODO(merge): systems-rest — rest sessions.
    let _ = (host, player, reason);
}
