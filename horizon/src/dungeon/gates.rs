//! Class-check gates at run time (Java `GateKind`, `GateState`, `DungeonGates`). The gate itself does its
//! own work (an obstacle block, plain blocks, an iron door); this only puts it back when the dungeon resets,
//! from the ward's tick: obstacles reseal, rubble refills, the iron door shuts, levers and other power next to
//! it go, and an emptied key chest is restocked.

use mod_api::{Compound, LevelRef, ServerHost, Tag};

use super::access;
use super::state::DungeonState;
use super::ward::{pos_tag, positions, put_positions, tag_pos};
use crate::core::{DndClass, nbt};

/// What bars a class-check gate, in the Java's declaration order.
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
    pub const ALL: [GateKind; 9] = [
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

    /// Something anyone can do to get past (mine, dig, smash the key chest).
    pub fn bypass(self) -> bool {
        self != GateKind::GreaterSeal
    }

    /// Only fit for an optional side room.
    pub fn strict(self) -> bool {
        matches!(self, GateKind::GreaterSeal | GateKind::HeavyBoulder | GateKind::BloodSeal)
    }

    /// Classes with a dedicated way through; empty means every class alike.
    pub fn classes(self) -> &'static [DndClass] {
        match self {
            GateKind::ArcaneSeal => &[DndClass::Wizard, DndClass::Warlock],
            GateKind::GreaterSeal => &[DndClass::Wizard],
            GateKind::Rubble => &[],
            GateKind::LockedDoor => &[DndClass::Rogue],
            GateKind::CollapsedPassage => &[DndClass::Barbarian, DndClass::Fighter, DndClass::Paladin],
            GateKind::HeavyBoulder => &[DndClass::Barbarian],
            GateKind::HolyWard => &[DndClass::Cleric, DndClass::Paladin],
            GateKind::OssuaryGate => &[DndClass::Necromancer],
            GateKind::BloodSeal => &[DndClass::BloodHunter],
        }
    }

    /// At least two classes get through, or anyone can force it.
    pub fn main_path_safe(self) -> bool {
        !self.strict() && (self.bypass() || self.classes().len() >= 2 || self.classes().is_empty())
    }

    /// The obstacle block it's built from, or None for the vanilla-block ones.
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

    pub fn id(self) -> String {
        self.name().to_ascii_lowercase()
    }

    /// Unknown names read as Rubble, like the Java.
    pub fn by_name(name: &str) -> GateKind {
        GateKind::ALL.into_iter().find(|k| k.name() == name).unwrap_or(GateKind::Rubble)
    }
}

/// A class-check gate's blocks, kept in its room's ward (written at worldgen) so the gate can be rebuilt
/// when the dungeon repopulates.
#[derive(Clone, Debug, PartialEq)]
pub struct GateState {
    pub kind: GateKind,
    pub blocks: Vec<[i32; 3]>,
    pub door: Option<[i32; 3]>,
    pub key_chest: Option<[i32; 3]>,
    pub group_seed: i64,
    /// The obstacle tier name (`easy`, `medium`, `hard`, `very_hard`).
    pub tier: String,
    pub resets_seen: i32,
}

impl GateState {
    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        nbt::put_string(&mut c, "Kind", self.kind.name());
        put_positions(&mut c, "Blocks", &self.blocks);
        if let Some(d) = self.door {
            c.insert("Door".into(), pos_tag(d));
        }
        if let Some(k) = self.key_chest {
            c.insert("KeyChest".into(), pos_tag(k));
        }
        c.insert("GroupSeed".into(), Tag::Long(self.group_seed));
        nbt::put_string(&mut c, "Tier", &self.tier);
        nbt::put_int(&mut c, "ResetsSeen", self.resets_seen);
        c
    }

    pub fn from_nbt(c: &Compound) -> Self {
        Self {
            kind: GateKind::by_name(&nbt::string(c, "Kind").unwrap_or_default()),
            blocks: positions(c, "Blocks"),
            door: c.get(&"Door".into()).and_then(tag_pos),
            key_chest: c.get(&"KeyChest".into()).and_then(tag_pos),
            group_seed: super::state::long(c, "GroupSeed", 0),
            tier: nbt::string(c, "Tier").unwrap_or_else(|| "medium".to_owned()),
            resets_seen: nbt::int_or(c, "ResetsSeen", 0),
        }
    }
}

/// The key chest's table, `dndclasses:chests/dungeon/gate_key_t<tier>` (locked at the tier's DC).
pub fn key_table(tier: i32) -> String {
    format!("dndclasses:chests/dungeon/gate_key_t{}", tier.clamp(1, 4))
}

/// Rubble: gravel along the bottom (so it doesn't fall), cobblestone above.
pub fn rubble(bottom: bool, i: usize) -> &'static str {
    if bottom {
        "minecraft:gravel"
    } else if i.is_multiple_of(3) {
        "minecraft:mossy_cobblestone"
    } else {
        "minecraft:cobblestone"
    }
}

/// The ward's tick: rebuild the gate once per dungeon reset, when all its blocks are loaded.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef, room_id: i32, gate: &mut GateState, dungeon: &DungeonState) {
    if gate.resets_seen == dungeon.resets() {
        return;
    }
    if !gate.blocks.iter().all(|p| access::loaded(host, level, *p)) {
        return;
    }
    rebuild(host, level, gate, dungeon.tier());
    gate.resets_seen = dungeon.resets();
    log::info!("[Gate] {} gate of room #{room_id} rebuilt with the dungeon (reset {})", gate.kind.id(), dungeon.resets());
}

/// Puts the gate back as generated.
pub fn rebuild(host: &mut dyn ServerHost, level: LevelRef, gate: &GateState, tier: i32) {
    if let Some(obstacle) = gate.kind.obstacle() {
        use crate::obstacles::{At, Tier, groups};
        let obstacle_tier = Tier::by_name(&gate.tier, Tier::Medium);
        let mut origin = None;
        for &p in &gate.blocks {
            if crate::obstacles::type_at(host, At { level, pos: p }).is_some() {
                origin = origin.or(Some(p));
            } else if access::is_air(host, level, p) && !access::occupied(host, level, p) {
                // Java `ObstaclePlacer.place(world, null, pos, type, tier, mainPathSafe, groupSeed)`.
                access::set(host, level, p, obstacle);
                groups::configure(host, At { level, pos: p }, obstacle_tier, gate.kind.main_path_safe(), gate.group_seed);
                origin = origin.or(Some(p));
            }
        }
        if let Some(pos) = origin {
            groups::reset(host, At { level, pos });
        }
        return;
    }
    if gate.kind == GateKind::Rubble {
        let bottom = gate.blocks.iter().map(|p| p[1]).min().unwrap_or(0);
        for (i, &p) in gate.blocks.iter().enumerate() {
            if access::is_air(host, level, p) && !access::occupied(host, level, p) {
                access::set(host, level, p, rubble(p[1] == bottom, i));
            }
        }
        return;
    }
    // LOCKED_DOOR: take away whatever powers the door, shut it, restock the key chest.
    for &p in &gate.blocks {
        unpower(host, level, p);
    }
    if let Some(door) = gate.door {
        unpower(host, level, door);
        unpower(host, level, [door[0], door[1] + 1, door[2]]);
        for p in [door, [door[0], door[1] + 1, door[2]]] {
            access::set_prop(host, level, p, "open", "false");
        }
    }
    if let Some(chest) = gate.key_chest
        && access::loaded(host, level, chest)
    {
        if !access::is_block(host, level, chest, "minecraft:chest") {
            access::set(host, level, chest, "minecraft:chest");
        }
        // Only a chest already opened and emptied is restocked: one still waiting has its table.
        let dim = super::dim_of(host, level);
        let data = host.block_entity(level, chest).and_then(|b| b.data(host)).unwrap_or_default();
        let waiting = data.contains_key(&"LootTable".into());
        let empty = !matches!(data.get(&"Items".into()), Some(Tag::List(l)) if !l.is_empty());
        if !waiting && empty {
            host.commands().run_command(&format!(
                "execute in {dim} run data merge block {} {} {} {{LootTable:\"{}\",LootTableSeed:{}L}}",
                chest[0],
                chest[1],
                chest[2],
                key_table(tier),
                crate::quest::util::random_u64() as i64
            ));
        }
    }
}

/// Removes levers, buttons and other redstone sources next to `pos`.
fn unpower(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
    const SOURCES: [&str; 7] = [
        "minecraft:lever",
        "minecraft:redstone_torch",
        "minecraft:redstone_wall_torch",
        "minecraft:redstone_block",
        "minecraft:stone_button",
        "minecraft:stone_pressure_plate",
        "minecraft:redstone_wire",
    ];
    for d in [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]] {
        let p = [pos[0] + d[0], pos[1] + d[1], pos[2] + d[2]];
        if access::block_id(host, level, p).is_some_and(|id| SOURCES.contains(&id.as_str())) {
            let _ = level.destroy_block(host, p, true, None, false);
        }
    }
}

/// "arcane_seal (sealed 2/6; [WIZARD, WARLOCK] or anyone the hard way)" for /dungeon info.
pub fn describe(host: &mut dyn ServerHost, level: LevelRef, gate: &GateState) -> String {
    let status = match gate.blocks.first() {
        None => "not loaded".to_owned(),
        Some(first) if !access::loaded(host, level, *first) => "not loaded".to_owned(),
        Some(_) if gate.kind.obstacle().is_some() => {
            let sealed = gate.blocks.iter().filter(|p| !access::is_air(host, level, **p)).count();
            if sealed > 0 { format!("sealed ({sealed}/{})", gate.blocks.len()) } else { "open".to_owned() }
        }
        Some(_) if gate.kind == GateKind::Rubble => {
            let left = gate.blocks.iter().filter(|p| !access::is_air(host, level, **p)).count();
            if left > 0 { format!("{left}/{} rubble left", gate.blocks.len()) } else { "dug through".to_owned() }
        }
        Some(_) => match gate.door.map(|d| access::prop(host, level, d, "open")) {
            Some(Some(open)) => if open == "true" { "door open" } else { "door shut" }.to_owned(),
            _ => "door gone".to_owned(),
        },
    };
    let classes: Vec<String> = gate.kind.classes().iter().map(|c| format!("{c:?}").to_ascii_uppercase()).collect();
    format!(
        "{} ({status}; {classes:?}{})",
        gate.kind.id(),
        if gate.kind.bypass() { " or anyone the hard way" } else { " only" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_path_gates_never_need_one_class() {
        let safe: Vec<_> = GateKind::ALL.into_iter().filter(|k| k.main_path_safe()).collect();
        assert_eq!(
            safe,
            [GateKind::ArcaneSeal, GateKind::Rubble, GateKind::LockedDoor, GateKind::CollapsedPassage, GateKind::HolyWard, GateKind::OssuaryGate]
        );
        let strict: Vec<_> = GateKind::ALL.into_iter().filter(|k| k.strict()).collect();
        assert_eq!(strict, [GateKind::GreaterSeal, GateKind::HeavyBoulder, GateKind::BloodSeal]);
    }

    #[test]
    fn gate_round_trips() {
        let g = GateState {
            kind: GateKind::LockedDoor,
            blocks: vec![[1, 2, 3], [1, 3, 3]],
            door: Some([1, 2, 3]),
            key_chest: Some([4, 2, 3]),
            group_seed: -5,
            tier: "hard".into(),
            resets_seen: 2,
        };
        assert_eq!(GateState::from_nbt(&g.to_nbt()), g);
        assert_eq!(GateKind::by_name("nope"), GateKind::Rubble);
    }
}
