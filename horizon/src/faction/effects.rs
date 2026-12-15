//! What a reputation tier does to the NPCs of a faction (Java `TierEffects`): prices, gifts, barter,
//! hostility, raids and check DCs. The numbers live here so every NPC reads them the same way; the
//! NPC ports only ask.
//!
//! Everything is per player: an NPC looks up the standing of the player it deals with in its own
//! faction. An NPC with no faction or a player in DM mode counts as Neutral.
//!
//! The NPC behaviours that read these (merchant prices, hobbit gifts, dwarf barter, goblin
//! targeting, raid perks) belong to the mob and settlement packages; this file only ports the
//! numbers and the tier lookups.

use mod_api::{EntityRef, ServerHost};

use super::{Faction, ReputationTier};
use crate::quest::host::LiveEntity;
use crate::quest::util::PlayerId;

/// Goblin standing at or below this is "Marked": raids come twice as often and raiders go for you first.
pub const MARKED: i32 = -800;
/// At goblin Unfriendly, camp goblins and raiders only notice you this close (unless provoked).
pub const PARLEY_RANGE: f64 = 6.0;
/// How long after hitting a member a player still counts as having provoked its kin.
pub const PROVOKED_TICKS: i32 = 20 * 10;
/// Friendly hobbits: the lookouts' horn sounds this many ticks earlier before a raid's first wave.
pub const EARLY_HORN_TICKS: i32 = 20 * 10;
/// Exalted dwarves join their friend's fight against a mob within this many blocks of the dwarf.
pub const DWARF_ALLY_RANGE: f64 = 16.0;
/// How long after a hit (either way) a fight still counts as going on, for dwarves joining it.
pub const ALLY_FIGHT_TICKS: i32 = 20 * 5;

// ------------------------------------------------------------------ looking up the tier

/// `player`'s tier with `npc`'s faction (Neutral without one, or for a DM).
pub fn tier_with_entity(
    host: &mut dyn ServerHost,
    player: PlayerId,
    npc: EntityRef,
) -> ReputationTier {
    let faction = LiveEntity::of(host, npc).and_then(|facts| super::faction_of(&facts));
    tier_with_faction(host, player, faction.as_deref())
}

pub fn tier_with_faction(
    host: &mut dyn ServerHost,
    player: PlayerId,
    faction: Option<&Faction>,
) -> ReputationTier {
    match faction {
        Some(f) => super::tier_with(host, player, f),
        None => ReputationTier::Neutral,
    }
}

/// `player`'s tier with the faction `id` (Neutral if it isn't loaded, or for DMs).
pub fn tier_with_id(host: &mut dyn ServerHost, player: PlayerId, id: &str) -> ReputationTier {
    let faction = super::get(id);
    tier_with_faction(host, player, faction.as_deref())
}

/// Whether `player` is Marked by `faction` (goblins): standing -800 or lower.
pub fn is_marked(host: &mut dyn ServerHost, player: PlayerId, faction: &Faction) -> bool {
    !super::ignored(host, player) && super::value(host, player, faction) <= MARKED
}

// ------------------------------------------------------------------ merchant prices

/// How much to add to a trade's first price (`base` items) for a customer of `tier`: Unfriendly
/// +50% (rounded up, at least +1), Friendly -10%, Honored -25%, Exalted -40% (rounded).
pub fn reputation_price_delta(tier: ReputationTier, base: i32) -> i32 {
    let b = f64::from(base);
    match tier {
        ReputationTier::Unfriendly => 1.max((b * 0.5).ceil() as i32),
        ReputationTier::Friendly => -java_round(b * 0.10),
        ReputationTier::Honored => -java_round(b * 0.25),
        ReputationTier::Exalted => -java_round(b * 0.40),
        _ => 0,
    }
}

/// Java's `Math.round`: halves round up.
fn java_round(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

/// Hostile customers get no trade, no bounty payout and no notices.
pub fn refuses_service(tier: ReputationTier) -> bool {
    tier == ReputationTier::Hostile
}

// ------------------------------------------------------------------ hobbits

/// Ticks a hobbit waits before sharing food again after giving to a player of `tier`; -1 = never.
pub fn gift_cooldown(tier: ReputationTier) -> i32 {
    match tier {
        ReputationTier::Hostile => -1,
        ReputationTier::Unfriendly => 20 * 60 * 15,
        ReputationTier::Honored | ReputationTier::Exalted => 20 * 150,
        _ => 20 * 60 * 5,
    }
}

/// Whether members flee from this player (hobbits at Hostile).
pub fn flees_from(tier: ReputationTier) -> bool {
    tier == ReputationTier::Hostile
}

/// Honored with the hobbits: the innkeeper's extra trade (1 emerald: 3 ale and a cake) and a free room.
pub fn innkeeper_favours(tier: ReputationTier) -> bool {
    tier.at_least(ReputationTier::Honored)
}

/// Friendly with the hobbits who own `settlement`: the lookouts warn you earlier of a raid.
pub fn early_raid_warning(host: &mut dyn ServerHost, player: PlayerId, settlement: &str) -> bool {
    hobbit_settlement(host, player, settlement, ReputationTier::Friendly)
}

/// Exalted with the hobbits who own `settlement`: the victory loot is rolled twice for you.
pub fn raid_loot_rolls(host: &mut dyn ServerHost, player: PlayerId, settlement: &str) -> i32 {
    if hobbit_settlement(host, player, settlement, ReputationTier::Exalted) {
        2
    } else {
        1
    }
}

fn hobbit_settlement(
    host: &mut dyn ServerHost,
    player: PlayerId,
    settlement: &str,
    tier: ReputationTier,
) -> bool {
    let Some(hobbits) = super::get(super::ids::HOBBITS) else {
        return false;
    };
    super::owns_settlement(host, &hobbits, settlement)
        && super::tier_with(host, player, &hobbits).at_least(tier)
}

// ------------------------------------------------------------------ dwarves

/// Honored with the dwarves: opening a barrel in sight of a dwarf no longer counts as theft.
pub fn trusted_with_barrels(tier: ReputationTier) -> bool {
    tier.at_least(ReputationTier::Honored)
}

/// Exalted with the dwarves: dwarves fight at your side and identify magic items for free.
pub fn dwarf_friend(tier: ReputationTier) -> bool {
    tier == ReputationTier::Exalted
}

/// Every dwarf attacks a Hostile player on sight.
pub fn attacks_on_sight(tier: ReputationTier) -> bool {
    tier == ReputationTier::Hostile
}

/// Unfriendly: half the time a dwarf won't barter (`coin` is the random boolean).
pub fn refuses_barter(tier: ReputationTier, coin: bool) -> bool {
    tier == ReputationTier::Hostile || tier == ReputationTier::Unfriendly && coin
}

/// Chance of a second barter roll: Friendly 15%, Honored 30%, Exalted 50%.
pub fn second_barter_roll_chance(tier: ReputationTier) -> f32 {
    match tier {
        ReputationTier::Friendly => 0.15,
        ReputationTier::Honored => 0.30,
        ReputationTier::Exalted => 0.50,
        _ => 0.0,
    }
}

/// Honored and up barter from the better table (`gameplay/dwarf_barter_honored`).
pub fn honored_barter(tier: ReputationTier) -> bool {
    tier.at_least(ReputationTier::Honored)
}

/// How far away a dwarf notices a player at the hoard: 24 blocks at Unfriendly or worse, else 16.
pub fn witness_range(tier: ReputationTier) -> f64 {
    if tier.at_least(ReputationTier::Neutral) {
        16.0
    } else {
        24.0
    }
}

// ------------------------------------------------------------------ goblins

/// Whether a goblin may go after a player of `tier`. Hostile: always. Unfriendly: within
/// [`PARLEY_RANGE`] (`distance_sqr`), when `engaged`, or once provoked. Neutral and up: only once provoked.
pub fn goblin_may_target(
    tier: ReputationTier,
    provoked: bool,
    engaged: bool,
    distance_sqr: f64,
) -> bool {
    tier == ReputationTier::Hostile
        || provoked
        || tier == ReputationTier::Unfriendly
            && (engaged || distance_sqr <= PARLEY_RANGE * PARLEY_RANGE)
}

/// Natural raid chance: 1 in `base` per check; Marked players draw raids twice as often.
pub fn raid_chance(marked: bool, base: i32) -> i32 {
    if marked { 1.max(base / 2) } else { base }
}

// ------------------------------------------------------------------ checks

/// The persuasion DC shift for `player` with `npc`'s faction (Java `TierEffects.dcShift(player, npc)`),
/// handed to `d20::persuasion::set_dc_shift`.
pub fn dc_shift_with(host: &mut dyn ServerHost, player: mod_api::PlayerRef, npc: EntityRef) -> i32 {
    dc_shift(tier_with_entity(host, player.uuid(), npc))
}

/// DC shift for a Charisma check (Persuasion, dialogue) against a member of a faction: Hostile +5,
/// Unfriendly +3, Neutral 0, Friendly -2, Honored -4, Exalted -6.
pub fn dc_shift(tier: ReputationTier) -> i32 {
    match tier {
        ReputationTier::Hostile => 5,
        ReputationTier::Unfriendly => 3,
        ReputationTier::Neutral => 0,
        ReputationTier::Friendly => -2,
        ReputationTier::Honored => -4,
        ReputationTier::Exalted => -6,
    }
}

/// A check's DC against a member: `base` shifted by the tier, at least 1 (Java `Persuasion.dc`).
pub fn shifted_dc(base: i32, tier: ReputationTier) -> i32 {
    1.max(base + dc_shift(tier))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ReputationTier::*;

    #[test]
    fn dc_shifts() {
        let shifts: Vec<i32> = ReputationTier::ALL.iter().map(|t| dc_shift(*t)).collect();
        assert_eq!(shifts, [5, 3, 0, -2, -4, -6]);
        assert_eq!(shifted_dc(14, Hostile), 19);
        assert_eq!(shifted_dc(14, Exalted), 8);
        assert_eq!(shifted_dc(3, Exalted), 1);
    }

    #[test]
    fn prices() {
        assert_eq!(reputation_price_delta(Unfriendly, 1), 1);
        assert_eq!(reputation_price_delta(Unfriendly, 5), 3);
        assert_eq!(reputation_price_delta(Friendly, 10), -1);
        assert_eq!(reputation_price_delta(Friendly, 4), 0);
        assert_eq!(reputation_price_delta(Honored, 10), -3);
        assert_eq!(reputation_price_delta(Exalted, 10), -4);
        assert_eq!(reputation_price_delta(Neutral, 10), 0);
    }

    #[test]
    fn perks() {
        assert_eq!(gift_cooldown(Hostile), -1);
        assert_eq!(gift_cooldown(Unfriendly), 18000);
        assert_eq!(gift_cooldown(Exalted), 3000);
        assert_eq!(gift_cooldown(Neutral), 6000);
        assert!(refuses_barter(Hostile, false));
        assert!(!refuses_barter(Unfriendly, false));
        assert!(refuses_barter(Unfriendly, true));
        assert_eq!(witness_range(Unfriendly), 24.0);
        assert_eq!(witness_range(Neutral), 16.0);
        assert!(goblin_may_target(Unfriendly, false, false, 25.0));
        assert!(!goblin_may_target(Unfriendly, false, false, 49.0));
        assert!(!goblin_may_target(Neutral, false, true, 1.0));
        assert_eq!(raid_chance(true, 7), 3);
        assert_eq!(raid_chance(true, 1), 1);
    }
}
