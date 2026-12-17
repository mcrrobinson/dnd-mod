//! The dungeon run-time systems the layout touches, which belong to other packages: the room ward, class-check
//! gates, the rune puzzle, trap triggers, the vault's Hoard Coffer, the entrance signpost (`campaign`) and
//! obstacle blocks (`d20`). Only what the layout needs is here: the random draws the Java made while building
//! (so layouts match), the blocks it placed, and the block entity data it handed over, under the Java's NBT keys.
// The NBT written here is read back by the `dungeon` package (`dungeon::ward::Ward::from_nbt` and friends).

use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::random::JavaRandom;

use super::theme::RoomRole;

// ---------------------------------------------------------------- obstacles (d20)

/// Obstacle difficulty tier (Java `Obstacles.Tier`), saved by its lower-case name.
pub use crate::obstacles::Tier;

/// `ObstaclePlacer.place`: the obstacle's block, configured with its tier, criticality and group seed.
pub fn place_obstacle(
    c: &mut dyn Canvas,
    pos: Pos,
    block: &'static str,
    tier: Tier,
    critical: bool,
    group_seed: i64,
) {
    crate::obstacles::placer::place(c, pos, block, tier, critical, group_seed);
}

// ---------------------------------------------------------------- class-check gates

/// What bars a class-check gate (Java `dungeon/GateKind`), in the Java's declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateKind {
    ArcaneSeal,
    GreaterSeal,
    Rubble,
    LockedDoor,
    CollapsedPassage,
    HeavyBoulder,
    HolyWard,
    OssuaryGate,
    BloodSeal,
}

impl GateKind {
    const ALL: [GateKind; 9] = [
        GateKind::ArcaneSeal,
        GateKind::GreaterSeal,
        GateKind::Rubble,
        GateKind::LockedDoor,
        GateKind::CollapsedPassage,
        GateKind::HeavyBoulder,
        GateKind::HolyWard,
        GateKind::OssuaryGate,
        GateKind::BloodSeal,
    ];

    /// (bypass, strict, classes with a way through)
    fn traits(self) -> (bool, bool, usize) {
        match self {
            GateKind::ArcaneSeal => (true, false, 2),
            GateKind::GreaterSeal => (false, true, 1),
            GateKind::Rubble => (true, false, 0),
            GateKind::LockedDoor => (true, false, 1),
            GateKind::CollapsedPassage => (true, false, 3),
            GateKind::HeavyBoulder => (true, true, 1),
            GateKind::HolyWard => (true, false, 2),
            GateKind::OssuaryGate => (true, false, 1),
            GateKind::BloodSeal => (true, true, 1),
        }
    }

    pub fn strict(self) -> bool {
        self.traits().1
    }

    /// At least two classes get through, or anyone can force it.
    pub fn main_path_safe(self) -> bool {
        let (bypass, strict, classes) = self.traits();
        !strict && (bypass || classes >= 2 || classes == 0)
    }

    /// The Java enum name, as saved.
    pub fn name(self) -> &'static str {
        match self {
            GateKind::ArcaneSeal => "ARCANE_SEAL",
            GateKind::GreaterSeal => "GREATER_SEAL",
            GateKind::Rubble => "RUBBLE",
            GateKind::LockedDoor => "LOCKED_DOOR",
            GateKind::CollapsedPassage => "COLLAPSED_PASSAGE",
            GateKind::HeavyBoulder => "HEAVY_BOULDER",
            GateKind::HolyWard => "HOLY_WARD",
            GateKind::OssuaryGate => "OSSUARY_GATE",
            GateKind::BloodSeal => "BLOOD_SEAL",
        }
    }

    /// The obstacle block it's built from, or `None` for the vanilla-block ones.
    pub fn obstacle(self) -> Option<&'static str> {
        Some(match self {
            GateKind::ArcaneSeal => "dndclasses:lesser_arcane_seal",
            GateKind::GreaterSeal => "dndclasses:greater_arcane_seal",
            GateKind::CollapsedPassage => "dndclasses:collapsed_passage",
            GateKind::HeavyBoulder => "dndclasses:heavy_boulder",
            GateKind::HolyWard => "dndclasses:holy_ward",
            GateKind::OssuaryGate => "dndclasses:ossuary_gate",
            GateKind::BloodSeal => "dndclasses:blood_seal",
            _ => return None,
        })
    }

    /// `GateKind.pick`: a strict gate for a side vault, otherwise one the main path can rely on.
    pub fn pick(role: RoomRole, random: &mut JavaRandom) -> GateKind {
        let options: Vec<GateKind> = Self::ALL
            .into_iter()
            .filter(|k| {
                if role == RoomRole::SideVault {
                    k.strict()
                } else {
                    k.main_path_safe()
                }
            })
            .collect();
        options[random.next_int_bound(options.len() as i32) as usize]
    }
}

/// Every obstacle block a gate can use.
pub const OBSTACLE_BLOCKS: &[&str] = &[
    "dndclasses:lesser_arcane_seal",
    "dndclasses:greater_arcane_seal",
    "dndclasses:collapsed_passage",
    "dndclasses:heavy_boulder",
    "dndclasses:holy_ward",
    "dndclasses:ossuary_gate",
    "dndclasses:blood_seal",
];

/// `DungeonGates.obstacleTier`: one step harder for a side vault.
pub fn obstacle_tier(tier: i32, side_vault: bool) -> Tier {
    let tiers = [Tier::Medium, Tier::Medium, Tier::Hard, Tier::VeryHard];
    let index = (tier.clamp(1, 4) - 1 + i32::from(side_vault)) as usize;
    tiers[index.min(tiers.len() - 1)]
}

/// `DungeonGates.rubble`: gravel along the bottom, cobblestone above.
pub fn rubble(bottom: bool, i: i32) -> BlockSpec {
    BlockSpec::new(if bottom {
        "minecraft:gravel"
    } else if i % 3 == 0 {
        "minecraft:mossy_cobblestone"
    } else {
        "minecraft:cobblestone"
    })
}

/// `DungeonGates.keyTable`.
pub fn key_table(tier: i32) -> String {
    format!("dndclasses:chests/dungeon/gate_key_t{}", tier.clamp(1, 4))
}

fn positions(list: &[Pos]) -> Nbt {
    Nbt::List(list.iter().map(|p| Nbt::pos(*p)).collect())
}

/// The gate's record for the room's ward (Java `GateState.toNbt`).
pub fn gate_state(
    kind: GateKind,
    blocks: &[Pos],
    door: Option<Pos>,
    key_chest: Option<Pos>,
    group_seed: i64,
    tier: Tier,
) -> Nbt {
    let mut nbt = Nbt::compound()
        .with("Kind", Nbt::str(kind.name()))
        .with("Blocks", positions(blocks));
    if let Some(d) = door {
        nbt.put("Door", Nbt::pos(d));
    }
    if let Some(k) = key_chest {
        nbt.put("KeyChest", Nbt::pos(k));
    }
    nbt.with("GroupSeed", Nbt::Long(group_seed))
        .with("Tier", Nbt::str(tier.id()))
}

// ---------------------------------------------------------------- the rune puzzle

pub const PILLARS: usize = 4;
/// A solution slot any glyph satisfies.
pub const FREE: i32 = -1;

/// `PuzzleState.rollSolution`.
pub fn roll_solution(random: &mut JavaRandom, tier: i32) -> [i32; PILLARS] {
    let mut glyphs: Vec<i32> = (0..6).collect();
    let mut solution = [0; PILLARS];
    for slot in &mut solution {
        let i = random.next_int_bound(glyphs.len() as i32) as usize;
        *slot = glyphs.remove(i);
    }
    if tier <= 1 {
        solution[random.next_int_bound(PILLARS as i32) as usize] = FREE;
    }
    solution
}

/// `PuzzleState.rollDefaced`: one of the pillars that has a glyph.
pub fn roll_defaced(random: &mut JavaRandom, solution: &[i32; PILLARS]) -> usize {
    let set: Vec<usize> = (0..PILLARS).filter(|&i| solution[i] != FREE).collect();
    set[random.next_int_bound(set.len() as i32) as usize]
}

/// `PuzzleState.shuffled`: starting glyphs, never already the answer.
pub fn shuffled(random: &mut JavaRandom, solution: &[i32; PILLARS]) -> [i32; PILLARS] {
    loop {
        let mut glyphs = [0; PILLARS];
        for g in &mut glyphs {
            *g = random.next_int_bound(6);
        }
        let matches = (0..PILLARS).all(|i| solution[i] == FREE || glyphs[i] == solution[i]);
        if !matches {
            return glyphs;
        }
    }
}

/// `RuneBlock.Glyph`: its paint and its 3x3 mural pattern, top row first.
pub fn glyph(index: i32) -> (&'static str, [&'static str; 3]) {
    match index.rem_euclid(6) {
        0 => ("minecraft:orange_terracotta", [".#.", "###", ".#."]),
        1 => ("minecraft:light_blue_terracotta", ["##.", "#..", "##."]),
        2 => ("minecraft:lime_terracotta", [".#.", "#.#", ".#."]),
        3 => ("minecraft:red_terracotta", [".#.", "##.", "###"]),
        4 => ("minecraft:yellow_terracotta", ["#.#", "###", "###"]),
        _ => ("minecraft:white_terracotta", ["###", "#.#", ".#."]),
    }
}

/// The puzzle's record for the room's ward (Java `PuzzleState.toNbt`).
pub fn puzzle_state(
    solution: &[i32; PILLARS],
    defaced: usize,
    pillars: &[Pos],
    seal: &[Pos],
    vents: &[Pos],
    lectern: Pos,
) -> Nbt {
    Nbt::compound()
        .with("Solution", Nbt::IntArray(solution.to_vec()))
        .with("Defaced", Nbt::Int(defaced as i32))
        .with("Pillars", positions(pillars))
        .with("Seal", positions(seal))
        .with("Vents", positions(vents))
        .with("Lectern", Nbt::pos(lectern))
}

/// The lectern's riddle book (Java `PuzzleRooms.riddleBook`, set at generation by `PuzzleRoomPiece`): the
/// theme's inscription, the rules, and a riddle naming the defaced glyph. `dungeon::puzzle` puts the same
/// book back when the dungeon resets.
pub fn riddle_book(theme: &str, defaced_glyph: i32) -> Nbt {
    let page =
        |key: String| Nbt::compound().with("raw", Nbt::compound().with("translate", Nbt::Str(key)));
    let pages = vec![
        page(format!("puzzle.dndclasses.book.intro.{theme}")),
        page("puzzle.dndclasses.book.rules".to_owned()),
        page(format!(
            "puzzle.dndclasses.riddle.{}",
            crate::dungeon::puzzle::glyph_id(defaced_glyph)
        )),
    ];
    let content = Nbt::compound()
        .with(
            "title",
            Nbt::compound().with("raw", Nbt::str("The Warden's Riddle")),
        )
        .with("author", Nbt::str("a nameless warden"))
        .with("resolved", Nbt::Byte(1))
        .with("pages", Nbt::List(pages));
    let book = Nbt::compound()
        .with("id", Nbt::str("minecraft:written_book"))
        .with("count", Nbt::Int(1))
        .with(
            "components",
            Nbt::compound().with("minecraft:written_book_content", content),
        );
    Nbt::compound()
        .with("id", Nbt::str("minecraft:lectern"))
        .with("Book", book)
        .with("Page", Nbt::Int(0))
}

// ---------------------------------------------------------------- traps

/// Trap kinds (Java `Blocks/TrapKind`), saved by lower-case name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    Dart,
    Flame,
    Pit,
    Needle,
}

impl TrapKind {
    pub fn id(self) -> &'static str {
        match self {
            TrapKind::Dart => "dart",
            TrapKind::Flame => "flame",
            TrapKind::Pit => "pit",
            TrapKind::Needle => "needle",
        }
    }
}

/// `TrapCorridorPiece.place`: the trigger tile at `pos`, recording the trap (if it's in this chunk).
pub fn trap_trigger(
    c: &mut dyn Canvas,
    pos: Pos,
    kind: TrapKind,
    start_key: i64,
    tier: i32,
    linked: &[Pos],
    crumbles: &[Pos],
    ladder: Option<Pos>,
    ladder_facing: Dir,
) {
    if !c.contains(pos) {
        return;
    }
    c.set(pos, BlockSpec::new("dndclasses:trap_trigger"));
    let mut nbt = Nbt::compound()
        .with("id", Nbt::str("dndclasses:trap_trigger"))
        .with("Kind", Nbt::str(kind.id()))
        .with("StartKey", Nbt::Long(start_key))
        .with("Tier", Nbt::Int(tier))
        .with("Armed", Nbt::Byte(1))
        .with("Linked", positions(linked))
        .with("Crumbles", positions(crumbles));
    if let Some(l) = ladder {
        nbt.put("Ladder", Nbt::pos(l));
        nbt.put("LadderFacing", Nbt::str(ladder_facing.name()));
    }
    c.block_entity(pos, nbt);
}

// ---------------------------------------------------------------- ward, coffer, signpost

/// The room's ward block entity data (Java `DungeonWardBlockEntity.setup` + `setGate`/`setPuzzle`).
pub fn ward(
    start_key: i64,
    room_id: i32,
    role: Option<RoomRole>,
    bbox: BBox,
    spawn_points: &[Pos],
    gate: Option<&Nbt>,
    puzzle: Option<&Nbt>,
) -> Nbt {
    let role = role.unwrap_or(RoomRole::EncounterSmall);
    let mut nbt = Nbt::compound()
        .with("id", Nbt::str("dndclasses:dungeon_ward"))
        .with("StartKey", Nbt::Long(start_key))
        .with("RoomId", Nbt::Int(room_id))
        .with("Role", Nbt::str(role.name()))
        .with(
            "Box",
            Nbt::IntArray(vec![
                bbox.min[0],
                bbox.min[1],
                bbox.min[2],
                bbox.max[0],
                bbox.max[1],
                bbox.max[2],
            ]),
        )
        .with("SpawnPoints", positions(spawn_points));
    // No "Dungeon" summary (the Java handed every ward the whole plan): `dungeon::learn_room` builds the
    // dungeon up room by room from its wards instead.
    if let Some(g) = gate {
        nbt.put("Gate", g.clone());
    }
    if let Some(p) = puzzle {
        nbt.put("Puzzle", p.clone());
    }
    nbt
}

/// The Hoard Coffer's data (Java `HoardCofferBlockEntity.setup`).
pub fn hoard_coffer(start_key: i64) -> Nbt {
    Nbt::compound()
        .with("id", Nbt::str("dndclasses:hoard_coffer"))
        .with("StartKey", Nbt::Long(start_key))
}

/// The entrance signpost's data (Java `SignpostBlockEntity.setDungeon`; the campaign package names the dungeon
/// from its start key and theme, `DungeonState.name`).
pub fn signpost(start_key: i64, theme: &str, tier: i32) -> Nbt {
    Nbt::compound()
        .with("id", Nbt::str("dndclasses:adventurers_signpost"))
        .with("Dungeon", Nbt::Long(start_key))
        .with("Theme", Nbt::str(theme))
        .with("Tier", Nbt::Int(tier))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riddle_book_names_the_defaced_glyph() {
        let nbt = riddle_book("crypt", 4);
        let book = nbt.get("Book").unwrap();
        assert_eq!(book.get("id"), Some(&Nbt::str("minecraft:written_book")));
        let content = book
            .get("components")
            .and_then(|c| c.get("minecraft:written_book_content"))
            .unwrap();
        let Some(Nbt::List(pages)) = content.get("pages") else {
            panic!("no pages");
        };
        assert_eq!(pages.len(), 3);
        let key = |i: usize| {
            pages[i]
                .get("raw")
                .and_then(|r| r.get("translate"))
                .cloned()
        };
        assert_eq!(key(0), Some(Nbt::str("puzzle.dndclasses.book.intro.crypt")));
        assert_eq!(key(2), Some(Nbt::str("puzzle.dndclasses.riddle.crown")));
    }
}
