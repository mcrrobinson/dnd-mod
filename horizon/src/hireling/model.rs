//! Hireling roles, races, names and prices (Java `HirelingRole`, `HirelingRace`, `HirelingNames`,
//! `HirelingWages`). Pure; the numbers are the ones in `docs/systems/hirelings.md`.

use crate::faction::ReputationTier;
use crate::systems::class_info::PartyRole;

/// A hireling's job: its party role, title, wage, health, melee damage and how far behind its owner it walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Tank,
    Healer,
    Damage,
    Support,
    Utility,
}

/// The hire fee is this many days' wages, paid into the purse up front.
pub const FEE_DAYS: i32 = 3;

impl Role {
    pub const ALL: [Role; 5] = [
        Role::Tank,
        Role::Healer,
        Role::Damage,
        Role::Support,
        Role::Utility,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Role::Tank => "tank",
            Role::Healer => "healer",
            Role::Damage => "damage",
            Role::Support => "support",
            Role::Utility => "utility",
        }
    }

    pub fn party_role(self) -> PartyRole {
        PartyRole::ALL[self.ordinal()]
    }

    pub fn ordinal(self) -> usize {
        Role::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    pub fn title_key(self) -> String {
        let title = match self {
            Role::Tank => "shieldbearer",
            Role::Healer => "acolyte",
            Role::Damage => "sellsword",
            Role::Support => "minstrel",
            Role::Utility => "guide",
        };
        format!("hireling.dndclasses.title.{title}")
    }

    pub fn blurb_key(self) -> String {
        format!("hireling.dndclasses.blurb.{}", self.id())
    }

    /// Gold nuggets a day, before reputation.
    pub fn wage(self) -> i32 {
        match self {
            Role::Healer => 27,
            Role::Utility => 9,
            _ => 18,
        }
    }

    pub fn health(self) -> f32 {
        match self {
            Role::Tank => 40.0,
            Role::Healer => 28.0,
            Role::Damage => 30.0,
            Role::Support => 26.0,
            Role::Utility => 30.0,
        }
    }

    pub fn melee(self) -> f32 {
        match self {
            Role::Tank | Role::Damage => 6.0,
            Role::Utility => 5.0,
            _ => 3.0,
        }
    }

    /// How close it keeps to its owner when following (the Healer hangs back).
    pub fn keep_distance(self) -> f64 {
        match self {
            Role::Tank => 2.0,
            Role::Healer => 4.0,
            _ => 3.0,
        }
    }

    /// The role's gear (Java `HirelingEntity.equipFor`): head, chest, main hand, off hand.
    pub fn gear(self) -> [Option<&'static str>; 4] {
        match self {
            Role::Tank => [
                Some("minecraft:chainmail_helmet"),
                Some("minecraft:chainmail_chestplate"),
                Some("minecraft:iron_sword"),
                Some("minecraft:shield"),
            ],
            Role::Healer => [
                None,
                Some("minecraft:leather_chestplate"),
                Some("minecraft:stick"),
                None,
            ],
            Role::Damage => [
                None,
                Some("minecraft:leather_chestplate"),
                Some("minecraft:bow"),
                None,
            ],
            Role::Support => [
                None,
                Some("minecraft:leather_chestplate"),
                Some("dndclasses:lute"),
                None,
            ],
            Role::Utility => [
                None,
                Some("minecraft:leather_chestplate"),
                Some("minecraft:iron_axe"),
                Some("minecraft:lantern"),
            ],
        }
    }

    pub fn by_id(id: &str) -> Option<Role> {
        Role::ALL
            .into_iter()
            .find(|r| r.id().eq_ignore_ascii_case(id))
    }

    pub fn by_ordinal(n: i32) -> Role {
        Role::ALL[n.rem_euclid(Role::ALL.len() as i32) as usize]
    }
}

/// Who answers the innkeeper's call: Humans (40%), and Elves, Half-Orcs, Tieflings, Dragonborn and Gnomes
/// (12% each). `skins` is how many skins the renderer has for the race.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Race {
    Human,
    Elf,
    HalfOrc,
    Tiefling,
    Dragonborn,
    Gnome,
}

impl Race {
    pub const ALL: [Race; 6] = [
        Race::Human,
        Race::Elf,
        Race::HalfOrc,
        Race::Tiefling,
        Race::Dragonborn,
        Race::Gnome,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Race::Human => "human",
            Race::Elf => "elf",
            Race::HalfOrc => "half_orc",
            Race::Tiefling => "tiefling",
            Race::Dragonborn => "dragonborn",
            Race::Gnome => "gnome",
        }
    }

    pub fn ordinal(self) -> usize {
        Race::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    pub fn weight(self) -> i32 {
        if self == Race::Human { 40 } else { 12 }
    }

    pub fn skins(self) -> i32 {
        match self {
            Race::Human | Race::Elf | Race::HalfOrc => 6,
            _ => 5,
        }
    }

    pub fn text_key(self) -> String {
        format!("hireling.dndclasses.race.{}", self.id())
    }

    /// `roll` in `0..100` (the weights' total).
    pub fn pick(roll: i32) -> Race {
        let mut roll = roll;
        for race in Race::ALL {
            roll -= race.weight();
            if roll < 0 {
                return race;
            }
        }
        Race::Human
    }

    pub fn total_weight() -> i32 {
        Race::ALL.iter().map(|r| r.weight()).sum()
    }

    pub fn by_id(id: &str) -> Option<Race> {
        Race::ALL.into_iter().find(|r| {
            r.id().eq_ignore_ascii_case(id) || r.id().replace('_', "").eq_ignore_ascii_case(id)
        })
    }

    pub fn by_ordinal(n: i32) -> Race {
        Race::ALL[n.rem_euclid(Race::ALL.len() as i32) as usize]
    }
}

const FIRST: [&[&str]; 6] = [
    &[
        "Brannoc", "Aldric", "Maren", "Tobias", "Elsbeth", "Garrick", "Wenna", "Rowan", "Hollis",
        "Isolde", "Corwin", "Bryony", "Edric", "Linnet", "Osric", "Talia", "Jory", "Merrin",
        "Hugh", "Annick",
    ],
    &[
        "Aelar", "Thalia", "Ilyndra", "Faelan", "Soveliss", "Naivara", "Erevan", "Sariel", "Lia",
        "Theren",
    ],
    &[
        "Dench", "Grukka", "Holg", "Ovak", "Shautha", "Thokk", "Volen", "Yevelda", "Krusk", "Baggi",
    ],
    &[
        "Akmenos", "Damakos", "Kallista", "Mordai", "Nemeia", "Orianna", "Skamos", "Rieta",
        "Ekemon", "Leucis",
    ],
    &[
        "Arjhan", "Balasar", "Kava", "Medrash", "Nala", "Pandjed", "Sora", "Torinn", "Thava",
        "Kriv",
    ],
    &[
        "Alston",
        "Bimpnottin",
        "Dimble",
        "Ellyjobell",
        "Fonkin",
        "Nissa",
        "Orryn",
        "Roywyn",
        "Wrenn",
        "Zook",
    ],
];
const LAST: [&[&str]; 6] = [
    &[
        "Ashdown",
        "Blackwater",
        "Thorne",
        "Hale",
        "Marsh",
        "Fairweather",
        "Crane",
        "Holloway",
        "Stroud",
        "Wren",
        "Brightwood",
        "Cobb",
        "Harrow",
        "Penrose",
    ],
    &[
        "Amakiir",
        "Galanodel",
        "Liadon",
        "Meliamne",
        "Siannodel",
        "Xiloscient",
        "Ilphelkiir",
        "Nailo",
    ],
    &[
        "Bonecleaver",
        "Ironjaw",
        "Grimtusk",
        "Ashfist",
        "Redmane",
        "Stonehide",
        "Skullsplitter",
    ],
    &[
        "Ashborn",
        "Nightsong",
        "Cinderwake",
        "Duskmantle",
        "Emberveil",
        "Hollowheart",
    ],
    &[
        "Kerrhylon",
        "Myastan",
        "Daardendrian",
        "Delmirev",
        "Fenkenkabradon",
        "Nemmonis",
        "Yarjerit",
    ],
    &[
        "Beren", "Daergel", "Folkor", "Garrick", "Nackle", "Murnig", "Scheppen", "Turen", "Timbers",
    ],
];

/// A full name for the race; `next(bound)` draws `0..bound`.
pub fn pick_name(race: Race, mut next: impl FnMut(i32) -> i32) -> String {
    let first = FIRST[race.ordinal()];
    let last = LAST[race.ordinal()];
    format!(
        "{} {}",
        first[next(first.len() as i32) as usize],
        last[next(last.len() as i32) as usize]
    )
}

pub fn surname(race: Race, mut next: impl FnMut(i32) -> i32) -> &'static str {
    let last = LAST[race.ordinal()];
    last[next(last.len() as i32) as usize]
}

/// "Brannoc" of "Brannoc Ashdown".
pub fn first_name(name: &str) -> &str {
    name.split(' ').next().unwrap_or(name)
}

// ---- Wages ----

pub const INGOT: i32 = 9;
pub const BLOCK: i32 = 81;
/// The purse holds at most this many days' wages.
pub const MAX_PURSE_DAYS: i32 = 7;

/// `base` nuggets for a customer of `tier`, rounded up: Unfriendly +50%, Friendly -10%, Honored -25%, Exalted -40%.
pub fn adjust(base: i32, tier: ReputationTier) -> i32 {
    let factor = match tier {
        ReputationTier::Unfriendly => 1.5,
        ReputationTier::Friendly => 0.9,
        ReputationTier::Honored => 0.75,
        ReputationTier::Exalted => 0.6,
        _ => 1.0,
    };
    1.max((f64::from(base) * factor - 1.0e-6).ceil() as i32)
}

/// "54 gold nuggets (6 ingots)": the ingot count only when it comes out even.
pub fn describe(nuggets: i32) -> String {
    let mut text = format!(
        "{nuggets} gold nugget{}",
        if nuggets == 1 { "" } else { "s" }
    );
    if nuggets >= INGOT && nuggets % INGOT == 0 {
        let ingots = nuggets / INGOT;
        text += &format!(" ({ingots} ingot{})", if ingots == 1 { "" } else { "s" });
    }
    text
}

/// What one item is worth in nuggets (0 for anything but gold).
pub fn value_of(item: &str) -> i32 {
    match item {
        "minecraft:gold_nugget" => 1,
        "minecraft:gold_ingot" => INGOT,
        "minecraft:gold_block" => BLOCK,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wages_follow_the_hobbits() {
        assert_eq!(adjust(18, ReputationTier::Neutral), 18);
        assert_eq!(adjust(18, ReputationTier::Unfriendly), 27);
        assert_eq!(adjust(18, ReputationTier::Friendly), 17);
        assert_eq!(adjust(27, ReputationTier::Honored), 21);
        assert_eq!(adjust(9, ReputationTier::Exalted), 6);
        assert_eq!(Role::Healer.wage() * FEE_DAYS, 81);
    }

    #[test]
    fn gold_is_described() {
        assert_eq!(describe(1), "1 gold nugget");
        assert_eq!(describe(54), "54 gold nuggets (6 ingots)");
        assert_eq!(describe(9), "9 gold nuggets (1 ingot)");
        assert_eq!(describe(10), "10 gold nuggets");
    }

    #[test]
    fn races_by_weight() {
        assert_eq!(Race::total_weight(), 100);
        assert_eq!(Race::pick(0), Race::Human);
        assert_eq!(Race::pick(39), Race::Human);
        assert_eq!(Race::pick(40), Race::Elf);
        assert_eq!(Race::pick(99), Race::Gnome);
    }

    #[test]
    fn roles_and_names() {
        assert_eq!(Role::Support.party_role(), PartyRole::Support);
        assert_eq!(Role::by_ordinal(-1), Role::Utility);
        assert_eq!(Role::by_id("HEALER"), Some(Role::Healer));
        assert_eq!(Race::by_id("halforc"), Some(Race::HalfOrc));
        assert_eq!(pick_name(Race::Human, |_| 0), "Brannoc Ashdown");
        assert_eq!(first_name("Brannoc Ashdown"), "Brannoc");
    }
}
