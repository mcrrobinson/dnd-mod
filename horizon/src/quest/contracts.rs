//! The other packages' APIs the campaign systems call, in one place. What is still a stub names its
//! owner with `TODO(merge)`.

use mod_api::{EntityRef, ItemStack, ServerHost};

use super::util::PlayerId;

/// Java `PartyManager.SHARE_RADIUS`: party members within this many blocks share a quest start.
pub const SHARE_RADIUS: f64 = 48.0;

/// The members of `player`'s party (the player included, leader first), or None without one.
pub fn party_members(host: &mut dyn ServerHost, player: PlayerId) -> Option<Vec<PlayerId>> {
    let members = crate::systems::party::members(host, player);
    (!members.is_empty()).then_some(members)
}

/// The party leader of `player`'s party.
pub fn party_leader(host: &mut dyn ServerHost, player: PlayerId) -> Option<PlayerId> {
    crate::systems::party::leader(host, player)
}

/// Party members online, in the same dimension and within `radius` blocks, the player excluded
/// (Java `PartyManager.nearbyMembers`).
pub fn nearby_party_members(
    host: &mut dyn ServerHost,
    player: PlayerId,
    radius: f64,
) -> Vec<PlayerId> {
    let Some(members) = party_members(host, player) else {
        return Vec::new();
    };
    let Some(me) = host.player(player) else {
        return Vec::new();
    };
    let my_dim = me.dimension(host);
    let my_pos = me.entity().position(host);
    members
        .into_iter()
        .filter(|m| *m != player)
        .filter(|m| {
            let Some(p) = host.player(*m) else {
                return false;
            };
            if p.dimension(host) != my_dim {
                return false;
            }
            match (my_pos, p.entity().position(host)) {
                (Some(a), Some(b)) => {
                    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
                    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= radius * radius
                }
                _ => false,
            }
        })
        .collect()
}

/// Class XP (Java `Progression.addXp`).
pub fn add_class_xp(host: &mut dyn ServerHost, player: PlayerId, amount: i32) {
    if let Some(p) = host.player(player) {
        crate::systems::progression::add_xp(host, p, amount);
    }
}

/// Class XP shared with the party nearby (Java `PartyEvents.shareXp(player, xp, channel, Progression::addXp)`).
pub fn share_class_xp(host: &mut dyn ServerHost, player: PlayerId, amount: i32, channel: &str) {
    let Some(p) = host.player(player) else { return };
    crate::systems::party::events::share_xp(host, p, amount, channel, &mut |host, member, xp| {
        crate::systems::progression::add_xp(host, member, xp)
    });
}

/// A magic item of a rarity for the player, or None to use the fallback loot table
/// `dndclasses:gameplay/quest_reward_<rarity>` (Java `QuestHooks.magicItem`).
///
/// Java never set `QuestHooks.magicItem`, so quest rewards always use the fallback table; kept as the
/// hook point.
pub fn magic_item(_host: &mut dyn ServerHost, _player: PlayerId, _rarity: &str) -> Option<ItemStack> {
    None
}

/// Whether a kill earns nothing: a boss's summoned minion (Java `BossMinions.isMinion`) or a mob of a
/// `"loot": false` DM encounter.
pub fn is_boss_minion(host: &dyn ServerHost, entity: EntityRef) -> bool {
    crate::entities::boss::minions::gives_nothing(host, entity)
}

/// Whether a Lich death is its soul fleeing to the phylactery, not its final death
/// (Java `LichEntity.soulFled()`).
// TODO(merge): entities — the Lich's soul-fled state.
pub fn lich_soul_fled(_host: &dyn ServerHost, _entity: EntityRef) -> bool {
    false
}

/// The owner of a tamed pet, so its kills credit the player.
pub fn pet_owner(host: &dyn ServerHost, entity: EntityRef) -> Option<PlayerId> {
    let living = host.living(entity)?;
    if living.is_tamed(host)? {
        living.owner(host)
    } else {
        None
    }
}
