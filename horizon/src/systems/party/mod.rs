//! Parties (Java `classes/Party/`). These signatures are the contract the rest, downed and
//! progression parts call; the party part fills them in.

use mod_api::{PlayerRef, ServerHost};

/// `PartyManager.MAX_PARTY_SIZE`.
pub const MAX_PARTY_SIZE: usize = 8;
/// `PartyManager.SHARE_RADIUS`: XP sharing and synergy range, in blocks.
pub const SHARE_RADIUS: f64 = 48.0;

/// Every member of the player's party, the player included and the leader first; empty with no
/// party (Java `PartyManager.getParty(...).getMembers()`).
pub fn members(host: &mut dyn ServerHost, player: u128) -> Vec<u128> {
    // TODO(merge): systems-party
    let _ = (host, player);
    Vec::new()
}

/// The party's leader, if the player is in one.
pub fn leader(host: &mut dyn ServerHost, player: u128) -> Option<u128> {
    members(host, player).first().copied()
}

/// Whether both players are in the same party (Java `PartyManager.areInSameParty`).
pub fn same_party(host: &mut dyn ServerHost, a: u128, b: u128) -> bool {
    a != b && members(host, a).contains(&b)
}

/// Online party members within `radius` blocks in the same dimension, the player excluded (Java
/// `PartyManager.nearbyMembers`).
pub fn nearby_members(host: &mut dyn ServerHost, player: PlayerRef, radius: f64) -> Vec<PlayerRef> {
    // TODO(merge): systems-party
    let _ = (host, player, radius);
    Vec::new()
}
