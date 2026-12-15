//! A player's class and race (Java `DndCharacter`, `DndRace`, `Ability`). The numeric ids are the
//! Java ones, so saved data and commands keep their meaning.

use mod_api::{AttachmentCodec, AttachmentType, Compound};

use super::nbt;

macro_rules! id_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $value:literal => $id:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            #[default]
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn value(self) -> i32 {
                match self { $($name::$variant => $value),+ }
            }

            pub fn from_value(value: i32) -> Option<Self> {
                match value { $($value => Some($name::$variant),)+ _ => None }
            }

            /// The lower-case command and lang name.
            pub fn id(self) -> &'static str {
                match self { $($name::$variant => $id),+ }
            }

            pub fn by_id(id: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.id().eq_ignore_ascii_case(id))
            }
        }
    };
}

id_enum!(
    /// Java `DndCharacter`. `None` is a player who hasn't picked yet.
    DndClass {
        None = 0 => "none",
        Barbarian = 1 => "barbarian",
        Bard = 2 => "bard",
        Cleric = 3 => "cleric",
        Druid = 4 => "druid",
        Fighter = 5 => "fighter",
        Monk = 6 => "monk",
        Paladin = 7 => "paladin",
        Ranger = 8 => "ranger",
        Rogue = 9 => "rogue",
        Necromancer = 10 => "necromancer",
        Warlock = 11 => "warlock",
        Wizard = 12 => "wizard",
        Artificer = 13 => "artificer",
        BloodHunter = 14 => "bloodhunter",
        Alchemist = 15 => "alchemist",
    }
);

id_enum!(
    /// Java `DndRace`.
    DndRace {
        None = 0 => "none",
        Human = 1 => "human",
        Elf = 2 => "elf",
        Dwarf = 3 => "dwarf",
        Halfling = 4 => "halfling",
        Gnome = 5 => "gnome",
        HalfOrc = 6 => "halforc",
        Tiefling = 7 => "tiefling",
        Dragonborn = 8 => "dragonborn",
    }
);

impl DndRace {
    pub fn has_ancestry(self) -> bool {
        self == DndRace::Dragonborn
    }
}

/// The six ability scores, in sheet order (Java `Ability`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ability {
    Str,
    Dex,
    Con,
    Int,
    Wis,
    Cha,
}

impl Ability {
    pub const ALL: [Ability; 6] = [
        Ability::Str,
        Ability::Dex,
        Ability::Con,
        Ability::Int,
        Ability::Wis,
        Ability::Cha,
    ];

    /// "STR", as used in class_info.json and commands.
    pub fn short_key(self) -> &'static str {
        match self {
            Ability::Str => "STR",
            Ability::Dex => "DEX",
            Ability::Con => "CON",
            Ability::Int => "INT",
            Ability::Wis => "WIS",
            Ability::Cha => "CHA",
        }
    }

    pub fn id(self) -> String {
        self.short_key().to_ascii_lowercase()
    }

    pub fn translation_key(self) -> String {
        format!("ability.dndclasses.{}", self.id())
    }
}

/// The identity part of a character: class and race. Other systems keep their own attachments
/// (mana, progression, scores, ...) beside this one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Character {
    pub class: DndClass,
    pub race: DndRace,
}

fn encode(c: &Character) -> Result<Compound, mod_api::AttachmentError> {
    let mut data = Compound::new();
    nbt::put_int(&mut data, "class", c.class.value());
    nbt::put_int(&mut data, "race", c.race.value());
    Ok(data)
}

fn decode(data: &Compound) -> Result<Character, mod_api::AttachmentError> {
    Ok(Character {
        class: DndClass::from_value(nbt::int_or(data, "class", 0)).unwrap_or_default(),
        race: DndRace::from_value(nbt::int_or(data, "race", 0)).unwrap_or_default(),
    })
}

/// Saved with the player, kept on death, and synced so the client can draw class UI.
pub static CHARACTER: AttachmentType<Character> = AttachmentType {
    namespace: "dndclasses",
    name: "character",
    default: Character::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for c in DndClass::ALL {
            assert_eq!(DndClass::from_value(c.value()), Some(*c));
            assert_eq!(DndClass::by_id(c.id()), Some(*c));
        }
        assert_eq!(DndRace::by_id("HalfOrc"), Some(DndRace::HalfOrc));
    }

    #[test]
    fn codec_round_trips() {
        let c = Character {
            class: DndClass::Paladin,
            race: DndRace::Dwarf,
        };
        assert_eq!(decode(&encode(&c).unwrap()).unwrap(), c);
    }
}
