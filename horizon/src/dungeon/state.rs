//! What the server remembers about one dungeon (Java `DungeonState`, `RoomRole`, `RoomState`, and the
//! runtime half of `DungeonTheme`).

use std::collections::{BTreeMap, BTreeSet};

use mod_api::{Compound, Tag, Text};

use crate::core::nbt;
use crate::quest::util::{self, PlayerId, tr};

pub const TIER_NUMERALS: [&str; 4] = ["I", "II", "III", "IV"];

/// A procedural dungeon theme (the runtime half of Java `DungeonTheme`; palettes are worldgen's).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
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

    /// The lowest tier it generates at.
    pub fn min_tier(self) -> i32 {
        match self {
            Theme::Crypt | Theme::GoblinWarren => 1,
            Theme::DwarvenRuin => 2,
        }
    }

    /// The highest tier it generates at near spawn.
    pub fn max_near_tier(self) -> i32 {
        match self {
            Theme::Crypt => 3,
            Theme::GoblinWarren | Theme::DwarvenRuin => 4,
        }
    }

    pub fn place_count(self) -> i64 {
        match self {
            Theme::Crypt => 6,
            Theme::GoblinWarren | Theme::DwarvenRuin => 4,
        }
    }

    pub fn name_count(self) -> i64 {
        match self {
            Theme::Crypt => 16,
            Theme::GoblinWarren | Theme::DwarvenRuin => 8,
        }
    }

    pub fn has_reliquary(self) -> bool {
        self == Theme::Crypt
    }

    pub fn translation_key(self) -> String {
        format!("dungeon.dndclasses.{}", self.id())
    }

    /// Unknown ids read as the Crypt, like the Java.
    pub fn by_id(id: &str) -> Theme {
        Theme::ALL.into_iter().find(|t| t.id() == id).unwrap_or(Theme::Crypt)
    }

    /// The theme byte the music gets: ordinal + 1.
    pub fn music_id(self) -> u8 {
        match self {
            Theme::Crypt => 1,
            Theme::GoblinWarren => 2,
            Theme::DwarvenRuin => 3,
        }
    }
}

/// What a dungeon room is for (Java `RoomRole`).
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
    /// Crypt only: the side room off the boss room where the Lich keeps its phylactery.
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

    /// The Java enum constant name, as saved.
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

    pub fn label(self) -> &'static str {
        match self {
            RoomRole::Entrance => "Entrance",
            RoomRole::Antechamber => "Antechamber",
            RoomRole::EncounterSmall => "Encounter (small)",
            RoomRole::TrapCorridor => "Trap corridor",
            RoomRole::EncounterLarge => "Encounter (large)",
            RoomRole::Gate => "Class-check gate",
            RoomRole::Puzzle => "Puzzle room",
            RoomRole::Champion => "Mid-boss room",
            RoomRole::Boss => "Boss room",
            RoomRole::Vault => "Treasure vault",
            RoomRole::Secret => "Secret room",
            RoomRole::SideVault => "Side vault",
            RoomRole::Reliquary => "Reliquary",
        }
    }

    /// Rooms whose ward spawns an encounter when a party walks in.
    pub fn combat(self) -> bool {
        matches!(self, RoomRole::EncounterSmall | RoomRole::EncounterLarge | RoomRole::Champion | RoomRole::Boss)
    }

    /// Side rooms hang off the main path rather than lying on it.
    pub fn branch(self) -> bool {
        matches!(self, RoomRole::Secret | RoomRole::SideVault | RoomRole::Reliquary)
    }

    /// Unknown names read as a small encounter, like the Java.
    pub fn by_name(name: &str) -> RoomRole {
        RoomRole::ALL.into_iter().find(|r| r.name() == name).unwrap_or(RoomRole::EncounterSmall)
    }
}

/// Where a room's ward is in its encounter (Java `RoomState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RoomState {
    #[default]
    Untouched,
    Active,
    Cleared,
}

impl RoomState {
    pub fn name(self) -> &'static str {
        match self {
            RoomState::Untouched => "UNTOUCHED",
            RoomState::Active => "ACTIVE",
            RoomState::Cleared => "CLEARED",
        }
    }

    pub fn by_name(name: &str) -> RoomState {
        match name {
            "ACTIVE" => RoomState::Active,
            "CLEARED" => RoomState::Cleared,
            _ => RoomState::Untouched,
        }
    }
}

/// An inclusive block box (Java `BlockBox`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct BlockBox {
    pub min: [i32; 3],
    pub max: [i32; 3],
}

impl BlockBox {
    pub fn new(min: [i32; 3], max: [i32; 3]) -> Self {
        Self { min, max }
    }

    pub fn contains(&self, p: [i32; 3]) -> bool {
        (0..3).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i])
    }

    /// Whether a point is inside the box grown by `grow` blocks (a mob on a doorway still counts).
    pub fn contains_f(&self, p: [f64; 3], grow: f64) -> bool {
        (0..3).all(|i| p[i] >= f64::from(self.min[i]) - grow && p[i] <= f64::from(self.max[i]) + 1.0 + grow)
    }

    pub fn center(&self) -> [i32; 3] {
        [
            self.min[0] + (self.max[0] - self.min[0] + 1) / 2,
            self.min[1] + (self.max[1] - self.min[1] + 1) / 2,
            self.min[2] + (self.max[2] - self.min[2] + 1) / 2,
        ]
    }

    pub fn to_tag(self) -> Tag {
        Tag::IntArray(vec![self.min[0], self.min[1], self.min[2], self.max[0], self.max[1], self.max[2]])
    }

    pub fn from_tag(tag: Option<&Tag>) -> Self {
        match tag {
            Some(Tag::IntArray(a)) if a.len() == 6 => Self::new([a[0], a[1], a[2]], [a[3], a[4], a[5]]),
            _ => Self::default(),
        }
    }

    pub fn short(&self) -> String {
        format!(
            "{}, {}, {} -> {}, {}, {}",
            self.min[0], self.min[1], self.min[2], self.max[0], self.max[1], self.max[2]
        )
    }
}

/// One room: its place on the route, what it's for and how far its encounter has got.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub id: i32,
    pub role: RoomRole,
    pub bbox: BlockBox,
    pub state: RoomState,
}

/// What the Hoard Coffer gives a player who opens it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CofferClaim {
    /// The dungeon isn't cleared: the coffer stays shut.
    Locked,
    /// First time for this player in this dungeon: the full vault roll.
    Full,
    /// Already had a roll here, but the dungeon has been cleared again since: the salvage roll.
    Salvage,
    /// Already had this clear's roll.
    None,
}

/// Java `ChunkPos(long)`: x in the low 32 bits, z in the high.
pub fn chunk_of_key(key: i64) -> (i32, i32) {
    (key as i32, (key >> 32) as i32)
}

/// Java `ChunkPos.toLong`.
pub fn chunk_key(x: i32, z: i32) -> i64 {
    (i64::from(x) & 0xFFFF_FFFF) | ((i64::from(z) & 0xFFFF_FFFF) << 32)
}

/// Java `MathHelper.hashCode(int, int, int)`.
pub fn mc_hash(x: i32, y: i32, z: i32) -> i64 {
    let mut l = i64::from(x.wrapping_mul(3_129_871)) ^ (i64::from(z).wrapping_mul(116_129_781)) ^ i64::from(y);
    l = l.wrapping_mul(l).wrapping_mul(42_317_861).wrapping_add(l.wrapping_mul(11));
    l >> 16
}

fn name_hash(start_key: i64) -> i64 {
    let (x, z) = chunk_of_key(start_key);
    mc_hash(x, 0x5EED, z)
}

fn place_of(start_key: i64, theme: Theme) -> i64 {
    name_hash(start_key).rem_euclid(theme.place_count())
}

fn name_index_of(start_key: i64, theme: Theme) -> i64 {
    (((name_hash(start_key) as u64) >> 16) as i64).rem_euclid(theme.name_count())
}

/// "The Barrow of Ashmoor", picked from the theme's word lists, seeded by the start position.
pub fn dungeon_name(start_key: i64, theme: Theme) -> Text {
    let base = theme.translation_key();
    tr(
        "dungeon.dndclasses.name",
        vec![
            tr(format!("{base}.place.{}", place_of(start_key, theme)), vec![]),
            tr(format!("{base}.name.{}", name_index_of(start_key, theme)), vec![]),
        ],
    )
}

/// The tier a dungeon at (x, z) generates at, without the planner's 25% nudge up or down (Java
/// `DungeonPlanner.tier`).
pub fn estimated_tier(theme: Theme, x: i32, z: i32) -> i32 {
    use crate::world::layout::dungeon::planner::{FAR_OUT, TIER_STEP};
    let distance = (f64::from(x).powi(2) + f64::from(z).powi(2)).sqrt();
    let tier = 1 + (distance / f64::from(TIER_STEP)) as i32;
    let max = if distance >= f64::from(FAR_OUT) { 4 } else { theme.max_near_tier() };
    tier.max(theme.min_tier()).min(max).clamp(1, 4)
}

/// "Challenge II" for tier 2.
pub fn tier_text(tier: i32) -> Text {
    tr("dungeon.dndclasses.challenge", vec![util::lit(TIER_NUMERALS[(tier.clamp(1, 4) - 1) as usize])])
}

#[derive(Clone, Debug, PartialEq)]
pub struct DungeonState {
    pub start_key: i64,
    pub theme: Theme,
    tier: i32,
    pub bounds: BlockBox,
    /// The top of the entrance stair, at the surface.
    pub entrance: [i32; 3],
    /// y of the dungeon's floor blocks.
    pub floor_y: i32,
    pub rooms: Vec<Room>,
    boss_defeated: bool,
    cleared_at: i64,
    clears: i32,
    last_occupied: i64,
    resets: i32,
    visitors: BTreeSet<PlayerId>,
    cleared_at_day: i64,
    coffer: BTreeMap<PlayerId, i32>,
    /// Set by any change; the registry saves and clears it.
    pub dirty: bool,
}

impl DungeonState {
    pub fn new(
        start_key: i64,
        theme: Theme,
        tier: i32,
        bounds: BlockBox,
        entrance: [i32; 3],
        floor_y: i32,
        rooms: Vec<Room>,
    ) -> Self {
        Self {
            start_key,
            theme,
            tier: tier.clamp(1, 4),
            bounds,
            entrance,
            floor_y,
            rooms,
            boss_defeated: false,
            cleared_at: -1,
            clears: 0,
            last_occupied: 0,
            resets: 0,
            visitors: BTreeSet::new(),
            cleared_at_day: -1,
            coffer: BTreeMap::new(),
            dirty: true,
        }
    }

    pub fn tier(&self) -> i32 {
        self.tier
    }

    pub fn set_tier(&mut self, tier: i32) {
        self.tier = tier.clamp(1, 4);
        self.dirty = true;
    }

    pub fn name(&self) -> Text {
        dungeon_name(self.start_key, self.theme)
    }

    pub fn tier_text(&self) -> Text {
        tier_text(self.tier)
    }

    pub fn room(&self, id: i32) -> Option<&Room> {
        self.rooms.iter().find(|r| r.id == id)
    }

    /// The room whose box holds `pos` (corridors and the surface aren't rooms).
    pub fn room_at(&self, pos: [i32; 3]) -> Option<&Room> {
        self.rooms.iter().find(|r| r.bbox.contains(pos))
    }

    pub fn rooms_of(&self, role: RoomRole) -> impl Iterator<Item = &Room> {
        self.rooms.iter().filter(move |r| r.role == role)
    }

    pub fn contains(&self, pos: [i32; 3]) -> bool {
        self.bounds.contains(pos)
    }

    /// Cleared means the boss is dead (or an admin said so).
    pub fn is_cleared(&self) -> bool {
        self.boss_defeated
    }

    pub fn cleared_at(&self) -> i64 {
        self.cleared_at
    }

    pub fn cleared_at_day(&self) -> i64 {
        self.cleared_at_day
    }

    pub fn clears(&self) -> i32 {
        self.clears
    }

    pub fn resets(&self) -> i32 {
        self.resets
    }

    pub fn last_occupied(&self) -> i64 {
        self.last_occupied
    }

    pub fn coffer_claims(&self) -> usize {
        self.coffer.len()
    }

    pub fn visitors(&self) -> usize {
        self.visitors.len()
    }

    pub fn coffer_claim_for(&self, player: PlayerId) -> CofferClaim {
        if !self.boss_defeated {
            return CofferClaim::Locked;
        }
        match self.coffer.get(&player) {
            None => CofferClaim::Full,
            Some(c) if *c < self.clears => CofferClaim::Salvage,
            Some(_) => CofferClaim::None,
        }
    }

    /// Records the player's coffer roll for this clear and says which roll it is.
    pub fn claim_coffer(&mut self, player: PlayerId) -> CofferClaim {
        let claim = self.coffer_claim_for(player);
        if matches!(claim, CofferClaim::Full | CofferClaim::Salvage) {
            self.coffer.insert(player, self.clears);
            self.dirty = true;
        }
        claim
    }

    pub fn set_room_state(&mut self, room: i32, state: RoomState) {
        if let Some(r) = self.rooms.iter_mut().find(|r| r.id == room)
            && r.state != state
        {
            r.state = state;
            self.dirty = true;
        }
    }

    /// The boss is down and every room opens.
    pub fn mark_cleared(&mut self, time: i64, day_time: i64) {
        for r in &mut self.rooms {
            r.state = RoomState::Cleared;
        }
        self.boss_defeated = true;
        self.cleared_at = time;
        self.cleared_at_day = day_time;
        self.clears += 1;
        self.dirty = true;
    }

    /// Back to fresh: every room untouched and the boss available again. Clears, visitors and coffer claims
    /// are kept.
    pub fn reset(&mut self) {
        for r in &mut self.rooms {
            r.state = RoomState::Untouched;
        }
        self.boss_defeated = false;
        self.cleared_at = -1;
        self.resets += 1;
        self.cleared_at_day = -1;
        self.dirty = true;
    }

    /// Saved with the next real change; losing it on a crash only delays a repopulation.
    pub fn set_last_occupied(&mut self, time: i64) {
        self.last_occupied = time;
    }

    /// True the first time a player is seen inside.
    pub fn add_visitor(&mut self, player: PlayerId) -> bool {
        let added = self.visitors.insert(player);
        if added {
            self.dirty = true;
        }
        added
    }

    pub fn has_visited(&self, player: PlayerId) -> bool {
        self.visitors.contains(&player)
    }

    /// Ticks until a cleared dungeon may repopulate (0 = due, once it's empty), or -1 if it isn't cleared.
    /// Counts on both the game clock and the day clock, so sleeping brings it closer.
    pub fn repopulates_in(&self, time: i64, day_time: i64) -> i64 {
        if !self.boss_defeated {
            return -1;
        }
        let mut elapsed = time - self.cleared_at;
        if self.cleared_at_day >= 0 {
            elapsed = elapsed.max(day_time - self.cleared_at_day);
        }
        (super::REPOPULATE_TICKS - elapsed).max(0)
    }

    /// The saved form; a fresh dungeon's is also what generation writes into every ward.
    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        c.insert("StartKey".into(), Tag::Long(self.start_key));
        nbt::put_string(&mut c, "Theme", self.theme.id());
        nbt::put_int(&mut c, "Tier", self.tier);
        c.insert("Bounds".into(), self.bounds.to_tag());
        c.insert("Entrance".into(), Tag::IntArray(self.entrance.to_vec()));
        nbt::put_int(&mut c, "FloorY", self.floor_y);
        c.insert("BossDefeated".into(), Tag::Byte(i8::from(self.boss_defeated)));
        c.insert("ClearedAt".into(), Tag::Long(self.cleared_at));
        nbt::put_int(&mut c, "Clears", self.clears);
        c.insert("LastOccupied".into(), Tag::Long(self.last_occupied));
        nbt::put_int(&mut c, "Resets", self.resets);
        let rooms = self
            .rooms
            .iter()
            .map(|r| {
                let mut t = Compound::new();
                nbt::put_int(&mut t, "Id", r.id);
                nbt::put_string(&mut t, "Role", r.role.name());
                nbt::put_string(&mut t, "State", r.state.name());
                t.insert("Box".into(), r.bbox.to_tag());
                Tag::Compound(t)
            })
            .collect();
        c.insert("Rooms".into(), Tag::List(rooms));
        let visitors = self.visitors.iter().map(|u| Tag::String(util::uuid_string(*u).as_str().into())).collect();
        c.insert("Visitors".into(), Tag::List(visitors));
        c.insert("ClearedAtDay".into(), Tag::Long(self.cleared_at_day));
        let coffer = self
            .coffer
            .iter()
            .map(|(p, clear)| {
                let mut t = Compound::new();
                nbt::put_string(&mut t, "Player", &util::uuid_string(*p));
                nbt::put_int(&mut t, "Clear", *clear);
                Tag::Compound(t)
            })
            .collect();
        c.insert("Coffer".into(), Tag::List(coffer));
        c
    }

    pub fn from_nbt(c: &Compound) -> Self {
        let rooms = list(c, "Rooms")
            .filter_map(|t| match t {
                Tag::Compound(r) => Some(Room {
                    id: nbt::int_or(r, "Id", 0),
                    role: RoomRole::by_name(&nbt::string(r, "Role").unwrap_or_default()),
                    bbox: BlockBox::from_tag(r.get(&"Box".into())),
                    state: RoomState::by_name(&nbt::string(r, "State").unwrap_or_default()),
                }),
                _ => None,
            })
            .collect();
        let entrance = match c.get(&"Entrance".into()) {
            Some(Tag::IntArray(a)) if a.len() == 3 => [a[0], a[1], a[2]],
            _ => [0, 0, 0],
        };
        let mut s = Self::new(
            long(c, "StartKey", 0),
            Theme::by_id(&nbt::string(c, "Theme").unwrap_or_default()),
            nbt::int_or(c, "Tier", 1),
            BlockBox::from_tag(c.get(&"Bounds".into())),
            entrance,
            nbt::int_or(c, "FloorY", 0),
            rooms,
        );
        s.boss_defeated = nbt::int_or(c, "BossDefeated", 0) != 0;
        s.cleared_at = long(c, "ClearedAt", -1);
        s.clears = nbt::int_or(c, "Clears", 0);
        s.last_occupied = long(c, "LastOccupied", 0);
        s.resets = nbt::int_or(c, "Resets", 0);
        s.visitors = list(c, "Visitors")
            .filter_map(|t| match t {
                Tag::String(u) => util::parse_uuid(&u.to_string_lossy()),
                _ => None,
            })
            .collect();
        s.cleared_at_day = long(c, "ClearedAtDay", -1);
        s.coffer = list(c, "Coffer")
            .filter_map(|t| match t {
                Tag::Compound(e) => Some((util::parse_uuid(&nbt::string(e, "Player")?)?, nbt::int_or(e, "Clear", 0))),
                _ => None,
            })
            .collect();
        s.dirty = false;
        s
    }
}

fn list<'a>(c: &'a Compound, key: &str) -> impl Iterator<Item = &'a Tag> {
    match c.get(&key.into()) {
        Some(Tag::List(l)) => l.iter(),
        _ => [].iter(),
    }
}

pub fn long(c: &Compound, key: &str, default: i64) -> i64 {
    match c.get(&key.into()) {
        Some(Tag::Long(v)) => *v,
        Some(Tag::Int(v)) => i64::from(*v),
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DungeonState {
        DungeonState::new(
            chunk_key(-3, 7),
            Theme::GoblinWarren,
            2,
            BlockBox::new([0, -20, 0], [80, 70, 60]),
            [5, 70, 5],
            -18,
            vec![
                Room { id: 0, role: RoomRole::Entrance, bbox: BlockBox::new([0, -20, 0], [10, -14, 10]), state: RoomState::Untouched },
                Room { id: 1, role: RoomRole::Boss, bbox: BlockBox::new([20, -20, 0], [40, -10, 20]), state: RoomState::Untouched },
            ],
        )
    }

    #[test]
    fn coffer_claims_follow_clears() {
        let mut d = sample();
        let p = 7;
        assert_eq!(d.claim_coffer(p), CofferClaim::Locked);
        d.mark_cleared(100, 100);
        assert_eq!(d.claim_coffer(p), CofferClaim::Full);
        assert_eq!(d.claim_coffer(p), CofferClaim::None);
        d.reset();
        assert_eq!(d.claim_coffer(p), CofferClaim::Locked);
        d.mark_cleared(200, 200);
        assert_eq!(d.claim_coffer(p), CofferClaim::Salvage);
        assert_eq!(d.claim_coffer(p), CofferClaim::None);
        assert_eq!(d.resets(), 1);
        assert_eq!(d.clears(), 2);
    }

    #[test]
    fn round_trips_and_rooms() {
        let mut d = sample();
        d.add_visitor(42);
        d.set_room_state(1, RoomState::Active);
        d.mark_cleared(5, 6);
        d.claim_coffer(42);
        let back = DungeonState::from_nbt(&d.to_nbt());
        assert_eq!(back.rooms, d.rooms);
        assert_eq!(back.coffer_claim_for(42), CofferClaim::None);
        assert!(back.has_visited(42) && back.is_cleared());
        assert_eq!(back.room_at([30, -15, 10]).map(|r| r.role), Some(RoomRole::Boss));
        assert_eq!(RoomRole::by_name("nope"), RoomRole::EncounterSmall);
        assert_eq!(chunk_of_key(chunk_key(-3, 7)), (-3, 7));
    }

    #[test]
    fn repopulation_counts_both_clocks() {
        let mut d = sample();
        assert_eq!(d.repopulates_in(0, 0), -1);
        d.mark_cleared(1000, 1000);
        assert_eq!(d.repopulates_in(1000, 1000), super::super::REPOPULATE_TICKS);
        // Sleeping moves the day clock on.
        assert_eq!(d.repopulates_in(1000, 1000 + super::super::REPOPULATE_TICKS), 0);
    }

    #[test]
    fn java_hash() {
        // MathHelper.hashCode(0, 0x5EED, 0) = (24301^2 * 42317861 + 24301 * 11) >> 16
        let l: i64 = 0x5EED;
        assert_eq!(mc_hash(0, 0x5EED, 0), (l * l * 42_317_861 + l * 11) >> 16);
    }
}
