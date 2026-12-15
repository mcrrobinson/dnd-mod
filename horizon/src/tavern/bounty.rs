//! The bounty table (Java `tavern/Bounty`): what the tavern boards post, with the numbers each pays.
//! Pure data and the weighted draw, so it is unit-tested without a world.

use mod_api::Text;

use crate::quest::util::tr;

/// The loot tier a finished bounty rolls on (Java `Bounty.Tier`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Minor,
    Major,
}

impl Tier {
    pub fn loot_table(self) -> &'static str {
        match self {
            Tier::Minor => "dndclasses:gameplay/bounty_minor",
            Tier::Major => "dndclasses:gameplay/bounty_major",
        }
    }

    pub fn is_major(self) -> bool {
        self == Tier::Major
    }
}

/// A procedural dungeon theme a clearance bounty sends players to (Java `DungeonTheme`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DungeonTheme {
    Crypt,
    GoblinWarren,
    DwarvenRuin,
}

impl DungeonTheme {
    pub fn id(self) -> &'static str {
        match self {
            DungeonTheme::Crypt => "crypt",
            DungeonTheme::GoblinWarren => "goblin_warren",
            DungeonTheme::DwarvenRuin => "dwarven_ruin",
        }
    }
}

/// What a bounty asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Kill `count` mobs in this entity type tag (`dndclasses:goblins`).
    Hunt(&'static str),
    /// Set foot inside this structure.
    Explore(&'static str),
    /// Clear a dungeon of this theme.
    Dungeon(DungeonTheme),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounty {
    pub id: &'static str,
    pub kind: Kind,
    pub count: i32,
    pub emeralds: i32,
    pub tier: Tier,
    pub xp: i32,
    pub class_xp: i32,
    pub weight: i32,
}

#[allow(clippy::too_many_arguments)]
const fn hunt(
    id: &'static str,
    tag: &'static str,
    count: i32,
    emeralds: i32,
    tier: Tier,
    xp: i32,
    class_xp: i32,
    weight: i32,
) -> Bounty {
    Bounty {
        id,
        kind: Kind::Hunt(tag),
        count,
        emeralds,
        tier,
        xp,
        class_xp,
        weight,
    }
}

const fn explore(
    id: &'static str,
    structure: &'static str,
    emeralds: i32,
    xp: i32,
    class_xp: i32,
    weight: i32,
) -> Bounty {
    Bounty {
        id,
        kind: Kind::Explore(structure),
        count: 1,
        emeralds,
        tier: Tier::Major,
        xp,
        class_xp,
        weight,
    }
}

const fn dungeon(
    id: &'static str,
    theme: DungeonTheme,
    emeralds: i32,
    xp: i32,
    class_xp: i32,
    weight: i32,
) -> Bounty {
    Bounty {
        id,
        kind: Kind::Dungeon(theme),
        count: 1,
        emeralds,
        tier: Tier::Major,
        xp,
        class_xp,
        weight,
    }
}

/// Every bounty, in the Java enum's order (the draw walks this order).
pub const ALL: [Bounty; 13] = [
    hunt(
        "goblin_trouble",
        "dndclasses:goblins",
        10,
        8,
        Tier::Minor,
        30,
        50,
        10,
    ),
    hunt(
        "goblin_warlord",
        "dndclasses:bounty/goblin_warlords",
        1,
        16,
        Tier::Major,
        60,
        150,
        4,
    ),
    hunt(
        "wyvern_hunt",
        "dndclasses:wyverns",
        1,
        12,
        Tier::Major,
        50,
        120,
        6,
    ),
    hunt(
        "storm_dragon",
        "dndclasses:bounty/storm_dragons",
        1,
        24,
        Tier::Major,
        100,
        250,
        2,
    ),
    hunt(
        "frost_drake",
        "dndclasses:bounty/frost_drakes",
        1,
        24,
        Tier::Major,
        100,
        250,
        2,
    ),
    hunt(
        "spiders",
        "dndclasses:bounty/spiders",
        8,
        5,
        Tier::Minor,
        20,
        30,
        10,
    ),
    hunt(
        "barrow_wights",
        "dndclasses:bounty/undead",
        15,
        6,
        Tier::Minor,
        25,
        40,
        10,
    ),
    hunt(
        "brigands",
        "dndclasses:bounty/brigands",
        5,
        10,
        Tier::Minor,
        30,
        60,
        6,
    ),
    explore(
        "dwarf_fortress",
        "dndclasses:dwarven_fortress",
        10,
        40,
        100,
        6,
    ),
    explore("dragon_lair", "dndclasses:dragon_lair", 14, 50, 120, 3),
    // Dungeon bounties: posted only if a structure of that theme is registered (see `is_available`).
    dungeon("clear_barrow", DungeonTheme::Crypt, 14, 60, 150, 4),
    dungeon("smoke_warren", DungeonTheme::GoblinWarren, 16, 70, 180, 4),
    dungeon("lost_hold", DungeonTheme::DwarvenRuin, 20, 90, 220, 3),
];

impl Bounty {
    pub fn by_id(id: &str) -> Option<&'static Bounty> {
        ALL.iter().find(|b| b.id == id)
    }

    pub fn is_hunt(&self) -> bool {
        matches!(self.kind, Kind::Hunt(_))
    }

    pub fn is_dungeon(&self) -> bool {
        matches!(self.kind, Kind::Dungeon(_))
    }

    pub fn hunt_tag(&self) -> Option<&'static str> {
        match self.kind {
            Kind::Hunt(t) => Some(t),
            _ => None,
        }
    }

    pub fn destination(&self) -> Option<&'static str> {
        match self.kind {
            Kind::Explore(s) => Some(s),
            _ => None,
        }
    }

    pub fn theme(&self) -> Option<DungeonTheme> {
        match self.kind {
            Kind::Dungeon(t) => Some(t),
            _ => None,
        }
    }

    /// Emeralds for a clearance of a dungeon of `challenge_tier` (1-4): +25% a tier above the first.
    pub fn emeralds_for(&self, challenge_tier: i32) -> i32 {
        (self.emeralds as f32 * (1.0 + 0.25 * (challenge_tier.max(1) - 1) as f32)).round() as i32
    }

    pub fn title(&self) -> Text {
        tr(format!("bounty.dndclasses.{}", self.id), vec![])
    }

    pub fn description(&self) -> Text {
        tr(format!("bounty.dndclasses.{}.desc", self.id), vec![])
    }
}

/// Draws up to `n` distinct bounties by weight from those `available` lets through. `next_int(bound)`
/// answers in `0..bound`, as `Random.nextInt` does.
pub fn draw(
    mut next_int: impl FnMut(i32) -> i32,
    n: usize,
    available: impl Fn(&Bounty) -> bool,
) -> Vec<&'static Bounty> {
    let mut pool: Vec<&'static Bounty> = ALL.iter().filter(|b| available(b)).collect();
    let mut drawn = Vec::new();
    while drawn.len() < n && !pool.is_empty() {
        let total: i32 = pool.iter().map(|b| b.weight).sum();
        let mut roll = next_int(total);
        for i in 0..pool.len() {
            roll -= pool[i].weight;
            if roll < 0 {
                drawn.push(pool.remove(i));
                break;
            }
        }
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_the_java_enum() {
        assert_eq!(ALL.len(), 13);
        let b = Bounty::by_id("goblin_trouble").unwrap();
        assert_eq!(
            (b.count, b.emeralds, b.tier, b.xp, b.class_xp, b.weight),
            (10, 8, Tier::Minor, 30, 50, 10)
        );
        let d = Bounty::by_id("lost_hold").unwrap();
        assert!(d.is_dungeon());
        assert_eq!(
            (d.count, d.emeralds, d.tier, d.xp, d.class_xp, d.weight),
            (1, 20, Tier::Major, 90, 220, 3)
        );
        assert_eq!(
            Bounty::by_id("dragon_lair").unwrap().destination(),
            Some("dndclasses:dragon_lair")
        );
        assert!(Bounty::by_id("nope").is_none());
    }

    #[test]
    fn emeralds_scale_by_challenge_tier() {
        let b = Bounty::by_id("clear_barrow").unwrap();
        assert_eq!(b.emeralds_for(0), 14);
        assert_eq!(b.emeralds_for(1), 14);
        assert_eq!(b.emeralds_for(2), 18); // 17.5 rounds up
        assert_eq!(b.emeralds_for(4), 25); // 24.5 rounds up
    }

    #[test]
    fn draw_is_distinct_weighted_and_filtered() {
        // Always roll 0: the first bounty of the pool each time.
        let drawn = draw(|_| 0, 3, |_| true);
        let ids: Vec<_> = drawn.iter().map(|b| b.id).collect();
        assert_eq!(ids, ["goblin_trouble", "goblin_warlord", "wyvern_hunt"]);
        // Roll the last ticket: the last bounty.
        let drawn = draw(|total| total - 1, 1, |b| !b.is_dungeon());
        assert_eq!(drawn[0].id, "dragon_lair");
        // Weight 10 for goblin_trouble: ticket 10 lands on goblin_warlord.
        assert_eq!(draw(|_| 10, 1, |_| true)[0].id, "goblin_warlord");
        // More than the pool holds.
        assert_eq!(draw(|_| 0, 20, |b| b.is_dungeon()).len(), 3);
    }
}
