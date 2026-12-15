//! Racial homes (Java `world/gen/RacialHomes`): the settlements a race calls home, with the faction that lives
//! there and the piece that is its hearth. Other packages ask [`home_at`] whether a position is in one (kin
//! prices, hearth rest bonuses, first-visit gifts).

use mod_api::{Host, LevelRef};

/// One racial home: its structure (`dndclasses:<structure>`), the race it is home to (a `DndRace` id), the
/// faction living there, the piece kind that is its hearth, and whether a first visit gives the Shire's welcome
/// basket (`HomeBonuses.shireWelcomeBasket`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Home {
    pub structure: &'static str,
    pub race: &'static str,
    pub faction: &'static str,
    /// The saved `dnd_kind` of the hearth piece (Java `hearth()` piece type).
    pub hearth: &'static str,
    pub welcome_basket: bool,
}

impl Home {
    /// The structure's registry id.
    pub fn id(&self) -> String {
        format!("{}:{}", crate::core::MOD_ID, self.structure)
    }

    /// The lang key of its display name (`home.dndclasses.<structure>`).
    pub fn name_key(&self) -> String {
        format!("home.{}.{}", crate::core::MOD_ID, self.structure)
    }

    pub fn is_home_of(&self, race: &str) -> bool {
        race != "none" && race == self.race
    }

    /// Kin prices: the Java `priceKin` sets are all empty, so only the home race gets them.
    pub fn gives_kin_prices(&self, race: &str) -> bool {
        self.is_home_of(race)
    }
}

// TODO(merge): campaign — the faction ids are `FactionIds`; check them against the campaign package's.
// TODO(merge): classes — the race ids are `DndRace.id()`; check them against the classes package's.
pub const HOMES: [Home; 7] = [
    Home {
        structure: "hobbit_village",
        race: "halfling",
        faction: "dndclasses:hobbits",
        hearth: "hobbit_inn",
        welcome_basket: true,
    },
    Home {
        structure: "dwarven_fortress",
        race: "dwarf",
        faction: "dndclasses:mountain_dwarves",
        hearth: "great_hall",
        welcome_basket: false,
    },
    Home {
        structure: "elven_enclave",
        race: "elf",
        faction: "dndclasses:sylvan_court",
        hearth: "elven_speakers_hall",
        welcome_basket: false,
    },
    Home {
        structure: "dragon_temple",
        race: "dragonborn",
        faction: "dndclasses:dragonsworn",
        hearth: "dragon_temple_sanctum",
        welcome_basket: false,
    },
    Home {
        structure: "orc_stronghold",
        race: "halforc",
        faction: "dndclasses:bloodtusk_horde",
        hearth: "longhouse",
        welcome_basket: false,
    },
    Home {
        structure: "brimstone_sanctum",
        race: "tiefling",
        faction: "dndclasses:brimstone_covenant",
        hearth: "brimstone_sanctum_pact_hall",
        welcome_basket: false,
    },
    Home {
        structure: "cogsdeep",
        race: "gnome",
        faction: "dndclasses:tinkers_guild",
        hearth: "cogsdeep_commons",
        welcome_basket: false,
    },
];

/// Blocks above a home's box that still count as in it (Java `HEADROOM`), so a player on a roof is home.
pub const HEADROOM: i32 = 16;

/// The home a faction lives in (Java `homeOfMember`, given the NPC's faction id).
pub fn home_of_faction(faction: &str) -> Option<&'static Home> {
    HOMES.iter().find(|h| h.faction == faction)
}

/// The home whose structure id is `id`.
pub fn by_structure(id: &str) -> Option<&'static Home> {
    HOMES.iter().find(|h| h.id() == id)
}

/// The racial home at `pos` in `level` (Java `homeAt`): inside a home's start box, or up to [`HEADROOM`] above it.
pub fn home_at(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<&'static Home> {
    // The start's box is one run in y, so some block from pos down to HEADROOM below it is in the box exactly when
    // the Java's `minY <= y <= maxY + HEADROOM` holds.
    // TODO(horizon-api): `structures_at` gives no start box, so this asks once per block of headroom.
    for d in 0..=HEADROOM {
        let at = level.structures_at(host, [pos[0], pos[1] - d, pos[2]])?;
        if let Some(home) = at
            .iter()
            .filter(|s| s.in_box)
            .find_map(|s| by_structure(&s.structure))
        {
            return Some(home);
        }
    }
    None
}

// TODO(horizon-api): `Visit.inHearth` and `pieceAt` need the start's pieces (kind and box) at a position, and
// `Visit.id` its start chunk; `structures_at` reports neither, so hearth checks can't be answered yet.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_home_is_a_registered_structure() {
        let names: Vec<&str> = crate::world::layout::structures()
            .iter()
            .map(|d| d.name)
            .collect();
        for home in HOMES {
            assert!(
                names.contains(&home.structure),
                "{} is not registered",
                home.structure
            );
        }
        assert_eq!(
            by_structure("dndclasses:cogsdeep").map(|h| h.race),
            Some("gnome")
        );
        assert!(HOMES[0].is_home_of("halfling") && !HOMES[0].is_home_of("none"));
        assert_eq!(
            home_of_faction("dndclasses:dragonsworn").map(|h| h.structure),
            Some("dragon_temple")
        );
    }
}
