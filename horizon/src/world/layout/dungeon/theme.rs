//! Dungeon themes and their palettes (Java `DungeonTheme`), room roles (Java `dungeon/RoomRole`) and the
//! data every piece of one dungeon shares.

use crate::world::layout::block::{BlockSpec, lantern, soul_lantern};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{
    CRACKED_RUNIC_DEEPSLATE_BRICKS, MOSSY_RUNIC_DEEPSLATE_BRICKS, OSSUARY_BRICKS,
    RUNIC_DEEPSLATE_BRICKS, SCRAP_LASHED_PLANKS, TARNISHED_GILDING,
};
use crate::world::layout::random::JavaRandom;

/// A deep theme's floor is at a random level in this range.
pub const DEEP_MIN_Y: i32 = -30;
pub const DEEP_MAX_Y: i32 = 0;

pub const GRAVE_MOSS: &str = "dndclasses:grave_moss";
pub const CRUDE_GLYPH_DAUB: &str = "dndclasses:crude_glyph_daub";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Theme {
    Crypt,
    GoblinWarren,
    DwarvenRuin,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Crypt, Theme::GoblinWarren, Theme::DwarvenRuin];

    pub fn id(self) -> &'static str {
        match self {
            Theme::Crypt => "crypt",
            Theme::GoblinWarren => "goblin_warren",
            Theme::DwarvenRuin => "dwarven_ruin",
        }
    }

    /// `DungeonTheme.byId`: unknown ids are the Crypt.
    pub fn by_id(id: &str) -> Theme {
        Self::ALL
            .into_iter()
            .find(|t| t.id() == id)
            .unwrap_or(Theme::Crypt)
    }

    pub fn min_tier(self) -> i32 {
        match self {
            Theme::DwarvenRuin => 2,
            _ => 1,
        }
    }

    /// The highest tier it rolls nearer than `FAR_OUT` blocks from spawn.
    pub fn max_near_tier(self) -> i32 {
        match self {
            Theme::Crypt => 3,
            _ => 4,
        }
    }

    /// The Crypt: its Lich keeps a phylactery in a reliquary off the boss room.
    pub fn has_reliquary(self) -> bool {
        self == Theme::Crypt
    }

    /// The Dwarven Ruin: floor at y -30..0, and a domed boss room.
    pub fn deep(self) -> bool {
        self == Theme::DwarvenRuin
    }

    /// `DungeonLoot.prefix`.
    pub fn loot_prefix(self) -> &'static str {
        match self {
            Theme::Crypt => "crypt",
            Theme::GoblinWarren => "warren",
            Theme::DwarvenRuin => "ruin",
        }
    }

    // --- Palette (Java `DungeonTheme.Palette` and its Warren / Ruin subclasses) ---

    /// The outer, waterproof skin of every room.
    pub fn shell(self) -> BlockSpec {
        BlockSpec::new("minecraft:deepslate_tiles")
    }

    pub fn wall(self, r: &mut JavaRandom) -> BlockSpec {
        let f = r.next_float();
        BlockSpec::new(match self {
            Theme::Crypt => {
                if f < 0.3 {
                    OSSUARY_BRICKS.base
                } else if f < 0.35 {
                    GRAVE_MOSS
                } else if f < 0.43 {
                    "minecraft:mossy_stone_bricks"
                } else if f < 0.55 {
                    "minecraft:cracked_stone_bricks"
                } else {
                    "minecraft:stone_bricks"
                }
            }
            Theme::GoblinWarren => {
                if f < 0.45 {
                    "minecraft:cobblestone"
                } else if f < 0.62 {
                    "minecraft:stone"
                } else if f < 0.76 {
                    "minecraft:mossy_cobblestone"
                } else if f < 0.86 {
                    "minecraft:andesite"
                } else if f < 0.93 {
                    SCRAP_LASHED_PLANKS.base
                } else if f < 0.97 {
                    "minecraft:tuff"
                } else {
                    CRUDE_GLYPH_DAUB
                }
            }
            Theme::DwarvenRuin => {
                if f < 0.1 {
                    RUNIC_DEEPSLATE_BRICKS.base
                } else if f < 0.34 {
                    CRACKED_RUNIC_DEEPSLATE_BRICKS.base
                } else if f < 0.5 {
                    MOSSY_RUNIC_DEEPSLATE_BRICKS.base
                } else if f < 0.64 {
                    "minecraft:cracked_deepslate_bricks"
                } else if f < 0.74 {
                    "minecraft:deepslate_tiles"
                } else if f < 0.82 {
                    "minecraft:cracked_deepslate_tiles"
                } else if f < 0.94 {
                    "minecraft:cobbled_deepslate"
                } else {
                    "minecraft:mossy_cobblestone"
                }
            }
        })
    }

    /// The ceiling: the wall, except the Warren's bare rock (one draw either way).
    pub fn ceiling(self, r: &mut JavaRandom) -> BlockSpec {
        if self != Theme::GoblinWarren {
            return self.wall(r);
        }
        let f = r.next_float();
        BlockSpec::new(if f < 0.5 {
            "minecraft:cobblestone"
        } else if f < 0.7 {
            "minecraft:stone"
        } else if f < 0.85 {
            "minecraft:mossy_cobblestone"
        } else if f < 0.95 {
            "minecraft:andesite"
        } else {
            "minecraft:tuff"
        })
    }

    pub fn floor(self, r: &mut JavaRandom) -> BlockSpec {
        let f = r.next_float();
        BlockSpec::new(match self {
            Theme::Crypt => {
                if f < 0.06 {
                    GRAVE_MOSS
                } else if f < 0.15 {
                    "minecraft:andesite"
                } else if f < 0.25 {
                    "minecraft:cracked_stone_bricks"
                } else {
                    "minecraft:polished_andesite"
                }
            }
            Theme::GoblinWarren => {
                if f < 0.45 {
                    "minecraft:coarse_dirt"
                } else if f < 0.65 {
                    "minecraft:packed_mud"
                } else if f < 0.8 {
                    "minecraft:rooted_dirt"
                } else if f < 0.92 {
                    "minecraft:cobblestone"
                } else {
                    "minecraft:dirt"
                }
            }
            Theme::DwarvenRuin => {
                if f < 0.45 {
                    "minecraft:polished_deepslate"
                } else if f < 0.65 {
                    "minecraft:deepslate_tiles"
                } else if f < 0.8 {
                    "minecraft:cracked_deepslate_tiles"
                } else if f < 0.92 {
                    "minecraft:cobbled_deepslate"
                } else {
                    "minecraft:tuff"
                }
            }
        })
    }

    /// The band along the foot of the walls and round doorways.
    pub fn trim(self) -> BlockSpec {
        BlockSpec::new(match self {
            Theme::Crypt => "minecraft:polished_deepslate",
            Theme::GoblinWarren => "minecraft:spruce_log",
            Theme::DwarvenRuin => "minecraft:polished_blackstone_bricks",
        })
    }

    pub fn accent(self) -> BlockSpec {
        BlockSpec::new(match self {
            Theme::Crypt => "minecraft:chiseled_stone_bricks",
            Theme::GoblinWarren => "minecraft:stripped_spruce_log",
            Theme::DwarvenRuin => "minecraft:chiseled_deepslate",
        })
    }

    pub fn door_frame(self) -> BlockSpec {
        match self {
            Theme::DwarvenRuin => TARNISHED_GILDING.base(),
            _ => self.trim(),
        }
    }

    /// The pillar block id (placed in its default state).
    pub fn pillar(self) -> &'static str {
        match self {
            Theme::Crypt => "minecraft:stone_bricks",
            Theme::GoblinWarren => "minecraft:spruce_log",
            Theme::DwarvenRuin => TARNISHED_GILDING.base,
        }
    }

    /// What a hidden doorway is bricked up with.
    pub fn secret_wall(self) -> BlockSpec {
        BlockSpec::new(match self {
            Theme::Crypt => "minecraft:cracked_stone_bricks",
            Theme::GoblinWarren => "minecraft:coarse_dirt",
            Theme::DwarvenRuin => CRACKED_RUNIC_DEEPSLATE_BRICKS.base,
        })
    }

    pub fn light(self, hanging: bool) -> BlockSpec {
        match self {
            Theme::Crypt => soul_lantern(hanging),
            _ => lantern(hanging),
        }
    }

    /// Props floors up over caves.
    pub fn foundation(self) -> BlockSpec {
        BlockSpec::new(match self {
            Theme::GoblinWarren => "minecraft:cobblestone",
            _ => "minecraft:cobbled_deepslate",
        })
    }

    /// Stonework where it shows at the surface.
    pub fn surface(self, r: &mut JavaRandom) -> BlockSpec {
        let f = r.next_float();
        BlockSpec::new(match self {
            Theme::Crypt => {
                if f < 0.5 {
                    "minecraft:mossy_stone_bricks"
                } else {
                    "minecraft:mossy_cobblestone"
                }
            }
            Theme::GoblinWarren => {
                if f < 0.4 {
                    "minecraft:cobblestone"
                } else if f < 0.7 {
                    "minecraft:mossy_cobblestone"
                } else {
                    "minecraft:stone"
                }
            }
            Theme::DwarvenRuin => {
                if f < 0.35 {
                    "minecraft:polished_blackstone_bricks"
                } else if f < 0.6 {
                    "minecraft:cracked_polished_blackstone_bricks"
                } else if f < 0.8 {
                    MOSSY_RUNIC_DEEPSLATE_BRICKS.base
                } else {
                    CRACKED_RUNIC_DEEPSLATE_BRICKS.base
                }
            }
        })
    }

    pub fn surface_wall(self) -> BlockSpec {
        BlockSpec::new(match self {
            Theme::Crypt => "minecraft:mossy_stone_brick_wall",
            Theme::GoblinWarren => "minecraft:spruce_fence",
            Theme::DwarvenRuin => "minecraft:polished_blackstone_brick_wall",
        })
    }

    /// The steps of the entrance's spiral stair (block id).
    pub fn stairs(self) -> &'static str {
        match self {
            Theme::Crypt => "minecraft:stone_brick_stairs",
            Theme::GoblinWarren => "minecraft:cobblestone_stairs",
            Theme::DwarvenRuin => CRACKED_RUNIC_DEEPSLATE_BRICKS.stairs,
        }
    }
}

/// A room's place on the route (Java `dungeon/RoomRole`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoomRole {
    Entrance,
    Antechamber,
    EncounterSmall,
    TrapCorridor,
    EncounterLarge,
    Gate,
    Puzzle,
    Champion,
    Boss,
    Vault,
    Secret,
    SideVault,
    Reliquary,
}

impl RoomRole {
    pub const ALL: [RoomRole; 13] = [
        RoomRole::Entrance,
        RoomRole::Antechamber,
        RoomRole::EncounterSmall,
        RoomRole::TrapCorridor,
        RoomRole::EncounterLarge,
        RoomRole::Gate,
        RoomRole::Puzzle,
        RoomRole::Champion,
        RoomRole::Boss,
        RoomRole::Vault,
        RoomRole::Secret,
        RoomRole::SideVault,
        RoomRole::Reliquary,
    ];

    /// The Java enum constant's name, as saved.
    pub fn name(self) -> &'static str {
        match self {
            RoomRole::Entrance => "ENTRANCE",
            RoomRole::Antechamber => "ANTECHAMBER",
            RoomRole::EncounterSmall => "ENCOUNTER_SMALL",
            RoomRole::TrapCorridor => "TRAP_CORRIDOR",
            RoomRole::EncounterLarge => "ENCOUNTER_LARGE",
            RoomRole::Gate => "GATE",
            RoomRole::Puzzle => "PUZZLE",
            RoomRole::Champion => "CHAMPION",
            RoomRole::Boss => "BOSS",
            RoomRole::Vault => "VAULT",
            RoomRole::Secret => "SECRET",
            RoomRole::SideVault => "SIDE_VAULT",
            RoomRole::Reliquary => "RELIQUARY",
        }
    }

    pub fn by_name(name: &str) -> Option<RoomRole> {
        Self::ALL.into_iter().find(|r| r.name() == name)
    }

    /// Side rooms hang off the main path.
    pub fn branch(self) -> bool {
        matches!(
            self,
            RoomRole::Secret | RoomRole::SideVault | RoomRole::Reliquary
        )
    }
}

/// What every piece of one dungeon shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub start_key: i64,
    pub theme: Theme,
    pub tier: i32,
    pub floor_y: i32,
}

impl Info {
    /// `dndclasses:chests/dungeon/<theme>_<room>_t<tier>` (Java `DungeonLoot.chestTable`).
    pub fn loot(&self, room: &str) -> String {
        format!(
            "dndclasses:chests/dungeon/{}_{room}_t{}",
            self.theme.loot_prefix(),
            self.tier.clamp(1, 4)
        )
    }
}

/// An opening in a room's wall on `side`, centred on world coordinate `along` (x for north/south walls, z for
/// east/west ones). A hidden door is bricked up from the inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Door {
    pub side: Dir,
    pub along: i32,
    pub hidden: bool,
}

/// `ChunkPos.toLong`.
pub fn chunk_key(cx: i32, cz: i32) -> i64 {
    (i64::from(cx) & 0xFFFF_FFFF) | ((i64::from(cz) & 0xFFFF_FFFF) << 32)
}

/// `Math.round(double)` as Java does it (halves round up, not away from zero).
pub fn jround(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

/// `Direction.fromVector(x, 0, z)` for unit horizontal vectors; `None` otherwise.
pub fn dir_from_vector(dx: i32, dz: i32) -> Option<Dir> {
    match (dx, dz) {
        (0, -1) => Some(Dir::North),
        (0, 1) => Some(Dir::South),
        (-1, 0) => Some(Dir::West),
        (1, 0) => Some(Dir::East),
        _ => None,
    }
}

/// `Direction.Type.HORIZONTAL` iteration order.
pub const HORIZONTAL: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];
