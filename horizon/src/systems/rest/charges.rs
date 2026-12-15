//! Charges (Java `Rest/Charges`): major actives cost charges only rests restore.

use mod_api::{PlayerRef, ServerHost};

use crate::systems::progression::SkillNode;

/// Whether the player can pay for the active; always true with rests off or no class.
pub fn can_afford(host: &mut dyn ServerHost, player: PlayerRef, node: Option<&SkillNode>) -> bool {
    // TODO(merge): systems-rest — charges.
    let _ = (host, player, node);
    true
}

/// Takes the active's charges.
pub fn spend(host: &mut dyn ServerHost, player: PlayerRef, node: Option<&SkillNode>) {
    // TODO(merge): systems-rest — charges.
    let _ = (host, player, node);
}
