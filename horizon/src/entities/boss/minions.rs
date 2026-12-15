//! Mobs a boss summons mid-fight (the Lich's raised dead, the Goblin Warlord's warriors). Like an
//! evoker's vexes they drop no loot or experience and earn no class XP or bounty progress, so a
//! boss kept alive can't be farmed for them (Java `BossMinions` and `BossMinionDropMixin`).

use mod_api::{EntityRef, Host, ServerHost};

pub const TAG: &str = "dndclasses.boss_minion";
/// Mobs of a `"loot": false` DM encounter (Java `EncounterSpawner.NO_LOOT_TAG`).
pub const NO_LOOT_TAG: &str = "dndclasses.no_loot";

pub fn mark(host: &mut dyn ServerHost, minion: EntityRef) {
    minion.add_tag(host, TAG);
}

pub fn is_minion(host: &dyn Host, entity: EntityRef) -> bool {
    has_tag(host, entity, TAG)
}

/// Drops nothing and earns nothing: boss minions and no-loot encounter mobs. Other packages
/// (progression, quests, bounties, factions) check this before rewarding a kill.
pub fn gives_nothing(host: &dyn Host, entity: EntityRef) -> bool {
    is_minion(host, entity) || has_tag(host, entity, NO_LOOT_TAG)
}

fn has_tag(host: &dyn Host, entity: EntityRef, tag: &str) -> bool {
    entity
        .tags(host)
        .is_some_and(|tags| tags.iter().any(|t| t == tag))
}
