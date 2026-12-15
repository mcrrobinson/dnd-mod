//! The innkeeper's prices and stock (Java `InnkeeperTrades` and `TierEffects.reputationPriceDelta`).
//! The innkeeper entity itself (dialogue, trade screen, the Honored round and free daily key) belongs to
//! the NPC package; this is the data and the price rules it trades with.
//!
//! TODO(horizon-api): no merchant offers API on a mod mob, so the trade list isn't applied to a live
//! innkeeper yet.

use crate::faction::ReputationTier;

/// One offer: `emeralds` for `count` of `item` (a sale), or `count` of `item` for one emerald (a purchase).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Sell {
        emeralds: i32,
        item: &'static str,
        count: i32,
    },
    Buy {
        item: &'static str,
        count: i32,
    },
}

/// The standing stock, in the Java order.
pub const TRADES: [Offer; 13] = [
    // Food and drink.
    Offer::Sell {
        emeralds: 1,
        item: super::ALE,
        count: 2,
    },
    Offer::Sell {
        emeralds: 1,
        item: "minecraft:bread",
        count: 4,
    },
    Offer::Sell {
        emeralds: 1,
        item: "minecraft:cooked_chicken",
        count: 3,
    },
    Offer::Sell {
        emeralds: 1,
        item: "minecraft:pumpkin_pie",
        count: 2,
    },
    Offer::Sell {
        emeralds: 1,
        item: "minecraft:cookie",
        count: 8,
    },
    Offer::Sell {
        emeralds: 1,
        item: "minecraft:honey_bottle",
        count: 2,
    },
    Offer::Sell {
        emeralds: 2,
        item: "minecraft:rabbit_stew",
        count: 1,
    },
    Offer::Sell {
        emeralds: 3,
        item: "minecraft:cake",
        count: 1,
    },
    // Produce for the kitchen.
    Offer::Buy {
        item: "minecraft:wheat",
        count: 20,
    },
    Offer::Buy {
        item: "minecraft:potato",
        count: 24,
    },
    Offer::Buy {
        item: "minecraft:carrot",
        count: 22,
    },
    Offer::Buy {
        item: "minecraft:brown_mushroom",
        count: 10,
    },
    Offer::Buy {
        item: "minecraft:pumpkin",
        count: 6,
    },
];

/// Added when missing (Java `addMissing`): a room for the night, and thatch as on the inn's roof.
pub const ROOM_OFFER: Offer = Offer::Sell {
    emeralds: super::rooms::PRICE,
    item: super::ROOM_KEY,
    count: 1,
};
pub const THATCH_OFFER: Offer = Offer::Sell {
    emeralds: 1,
    item: "dndclasses:thatch",
    count: 8,
};

/// The Honored round: 3 ale for 1 emerald.
pub const HONORED_ROUND: Offer = Offer::Sell {
    emeralds: 1,
    item: super::ALE,
    count: 3,
};

/// How much to add to a trade's first price of `base` for a customer of `tier`: Unfriendly +50%
/// (rounded up, at least +1), Friendly -10%, Honored -25%, Exalted -40% (rounded).
pub fn reputation_price_delta(tier: ReputationTier, base: i32) -> i32 {
    let base = f64::from(base);
    match tier {
        ReputationTier::Unfriendly => ((base * 0.5).ceil() as i32).max(1),
        ReputationTier::Friendly => -((base * 0.10).round() as i32),
        ReputationTier::Honored => -((base * 0.25).round() as i32),
        ReputationTier::Exalted => -((base * 0.40).round() as i32),
        _ => 0,
    }
}

/// The price a customer pays: never below 1.
pub fn adjusted_price(tier: ReputationTier, base: i32) -> i32 {
    (base + reputation_price_delta(tier, base)).max(1)
}

/// Hostile customers get no trade, no bounty payout and no notices.
pub fn refuses_service(tier: ReputationTier) -> bool {
    tier == ReputationTier::Hostile
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reputation_moves_prices() {
        assert_eq!(adjusted_price(ReputationTier::Unfriendly, 1), 2);
        assert_eq!(adjusted_price(ReputationTier::Unfriendly, 3), 5);
        assert_eq!(adjusted_price(ReputationTier::Neutral, 3), 3);
        assert_eq!(adjusted_price(ReputationTier::Friendly, 10), 9);
        assert_eq!(adjusted_price(ReputationTier::Honored, 3), 2);
        assert_eq!(adjusted_price(ReputationTier::Exalted, 3), 2);
        assert_eq!(
            adjusted_price(ReputationTier::Exalted, 1),
            1,
            "never below 1"
        );
        assert!(
            refuses_service(ReputationTier::Hostile)
                && !refuses_service(ReputationTier::Unfriendly)
        );
    }
}
