//! The dungeon's rooms, corridors and stair (Java `StairPiece`, `DungeonCorridorPiece`, `AntechamberPiece`,
//! `EncounterRoomPiece`, `TrapCorridorPiece`, `GateRoomPiece`, `PuzzleRoomPiece`, `ChampionRoomPiece`,
//! `BossRoomPiece`, `VaultPiece`, `SecretRoomPiece`, `ReliquaryPiece`).

use crate::world::layout::block::{AIR, BlockSpec, door, stairs};
use crate::world::layout::canvas::Pos;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::place;

use super::campaign::{self, GateKind, TrapKind};
use super::dressing as dr;
use super::piece::{DOOR_HEIGHT, DOOR_WIDTH, DungeonBuilder, DungeonPiece};
use super::theme::{RoomRole, Theme, dir_from_vector, jround};

pub const ARCANE_SEAL: &str = "dndclasses:arcane_seal";
pub const RUNE_BLOCK: &str = "dndclasses:rune_block";
pub const FLAME_VENT: &str = "dndclasses:flame_vent";
pub const DART_LAUNCHER: &str = "dndclasses:dart_launcher";
pub const CRUMBLING_FLOOR: &str = "dndclasses:crumbling_floor";
pub const PHYLACTERY_PEDESTAL: &str = "dndclasses:phylactery_pedestal";

const COBWEB: BlockSpec = BlockSpec::new("minecraft:cobweb");

fn first_door_side(p: &DungeonPiece, default: Dir) -> Dir {
    p.doors.first().map_or(default, |d| d.side)
}

// ================================================================ Stair

const STAIR_SIZE: i32 = 7;
const CLEAR_ABOVE: i32 = 7;
const RING: [[i32; 2]; 8] = [
    [-1, -1],
    [0, -1],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
];

/// The spiral stair from the surface down to the antechamber.
pub fn stair(p: &DungeonPiece, b: &mut DungeonBuilder) {
    let top_y = p.top - p.info.floor_y;
    let start = match first_door_side(p, Dir::West) {
        Dir::North => 3,
        Dir::East => 5,
        Dir::South => 7,
        _ => 1,
    };
    for x in 0..STAIR_SIZE {
        for z in 0..STAIR_SIZE {
            let dx = x - 3;
            let dz = z - 3;
            let ring = dx.abs().max(dz.abs());
            b.foundation(x, z);
            for y in -1..=top_y + CLEAR_ABOVE {
                let s = stair_block(b, ring, dx, dz, y, top_y, start);
                b.set(x, y, z, s);
            }
        }
    }
    b.doorways();
    b.ward(3, -1, 3);
}

fn stair_block(
    b: &mut DungeonBuilder,
    ring: i32,
    dx: i32,
    dz: i32,
    y: i32,
    top_y: i32,
    start: i32,
) -> BlockSpec {
    let t = b.theme;
    if y == -1 {
        return t.shell();
    }
    if y == 0 {
        return match ring {
            3 => t.shell(),
            2 => t.trim(),
            _ => b.floor(),
        };
    }
    if ring == 3 {
        if y <= top_y {
            return if y > top_y - 3 {
                b.surface()
            } else {
                t.shell()
            };
        }
        // A broken parapet round the top, with gaps to climb out through
        let post = (dx + dz) % 2 == 0;
        let standing = b.chance(0.7);
        return if y == top_y + 1 && post && standing {
            t.surface_wall()
        } else {
            AIR
        };
    }
    if ring == 2 {
        return if y <= top_y { b.wall() } else { AIR };
    }
    if ring == 0 {
        if y <= top_y {
            return t.trim();
        }
        return if y == top_y + 1 { t.light(false) } else { AIR };
    }
    let cell = RING
        .iter()
        .position(|c| c[0] == dx && c[1] == dz)
        .map_or(-1, |i| i as i32);
    let n = RING.len() as i32;
    let step = y - 1;
    if y <= top_y && (step + start).rem_euclid(n) == cell {
        let from = RING[((cell + n - 1) % n) as usize];
        let to = RING[cell as usize];
        let facing = dir_from_vector(to[0] - from[0], to[1] - from[1]).unwrap_or(Dir::North);
        return stairs(t.stairs(), facing, false);
    }
    if y > 4 && (y - 4) % 12 == 0 && y < top_y - 2 && (start + 4).rem_euclid(n) == cell {
        return t.light(true);
    }
    AIR
}

// ================================================================ Corridor

pub const CORRIDOR_WIDTH: i32 = 7;
pub const CORRIDOR_HEIGHT: i32 = 4;

pub fn corridor(p: &DungeonPiece, b: &mut DungeonBuilder) {
    let (w, d) = (p.width(), p.depth());
    let length = if p.axis == Axis::X { w } else { d };
    let t = b.theme;
    for x in 0..w {
        for z in 0..d {
            let lateral = ((if p.axis == Axis::X { z } else { x }) - 3).abs();
            b.foundation(x, z);
            for y in -1..=CORRIDOR_HEIGHT + 2 {
                let s = if y == -1 || y == CORRIDOR_HEIGHT + 2 || lateral == 3 {
                    t.shell()
                } else if y == 0 {
                    if lateral == 2 { t.trim() } else { b.floor() }
                } else if lateral == 2 || y == CORRIDOR_HEIGHT + 1 {
                    if lateral == 2 { b.wall() } else { b.ceiling() }
                } else {
                    AIR
                };
                b.set(x, y, z, s);
            }
        }
    }
    if t == Theme::Crypt {
        dr::corridor_niches(b, p.axis, length, 0.5);
    }
    if length >= 5 {
        let mid = length / 2;
        if p.axis == Axis::X {
            b.light(mid, CORRIDOR_HEIGHT, 3, true);
        } else {
            b.light(3, CORRIDOR_HEIGHT, mid, true);
        }
    }
}

// ================================================================ Antechamber

pub fn antechamber(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    b.set(
        w / 2,
        1,
        d / 2,
        BlockSpec::new("minecraft:campfire").flag("lit", false),
    );
    b.light(2, 1, 2, false);
    b.light(w - 3, 1, 2, false);
    b.light(2, 1, d - 3, false);
    b.light(w - 3, 1, d - 3, false);
    match b.theme {
        Theme::Crypt => {
            // The dead laid out along the walls, either side of the doorways
            dr::wall_sarcophagi(b, w, d, 3, 0.5);
            dr::moss_patches(b, w, d, 2);
            dr::corner_cobwebs(b, w, d, p.height, 0.6);
        }
        Theme::GoblinWarren => {
            // The goblins' sleeping den: hide lean-tos along the walls
            dr::warren_wall_props(b, w, d, 3, 0.6, false);
            dr::war_orders(b, w);
            dr::corner_cobwebs(b, w, d, p.height, 0.4);
        }
        Theme::DwarvenRuin => {
            // The gate guards' hall: cracked anvils, barrels and fallen stone along the walls
            dr::ruin_wall_props(b, w, d, 3, 0.6);
            dr::corner_cobwebs(b, w, d, p.height, 0.6);
        }
    }
}

// ================================================================ Secret room

pub fn secret(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    let (mx, mz) = (w / 2, d / 2);
    let to_door = first_door_side(p, Dir::North);
    b.chest(mx, 1, mz, to_door, &p.loot("secret"));
    b.set(mx - 1, p.height, mz - 1, COBWEB);
    b.set(mx + 1, 1, mz + 1, COBWEB);
    let corners = dr::corners(w, d);
    match b.theme {
        Theme::Crypt => {
            // Whoever hid this didn't get out
            let c = corners[b.dressing.next_int_bound(4) as usize];
            dr::bone_pile(b, c[0], c[1]);
        }
        Theme::GoblinWarren => {
            // A goblin's private stash, and its bed
            let c = corners[b.dressing.next_int_bound(4) as usize];
            dr::bedroll(b, c[0], c[1], Dir::East);
        }
        Theme::DwarvenRuin => {
            // A dwarf's last hiding place: their bones and their anvil
            let i = b.dressing.next_int_bound(4) as usize;
            dr::bone_pile(b, corners[i][0], corners[i][1]);
            let o = corners[(i + 2) % 4];
            let facing = Dir::from_horizontal(b.dressing.next_int_bound(4));
            dr::anvil(b, o[0], o[1], facing);
        }
    }
}

// ================================================================ Encounter room

pub fn encounter(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    let top = p.height;
    let inn = 4;
    b.column(inn, inn, top);
    b.column(w - 1 - inn, inn, top);
    b.column(inn, d - 1 - inn, top);
    b.column(w - 1 - inn, d - 1 - inn, top);
    b.light(w / 2, top, d / 2, true);
    for x in [3, w / 2, w - 4] {
        b.spawn_point(x, 1, 3);
        b.spawn_point(x, 1, d - 4);
    }
    // Supplies in a corner, against the wall, facing into the room
    let corner = b.random().next_int_bound(4) as usize;
    let east = corner & 1 != 0;
    let south = corner & 2 != 0;
    b.chest(
        if east { w - 3 } else { 2 },
        1,
        if south { d - 3 } else { 2 },
        if south { Dir::North } else { Dir::South },
        &p.loot("encounter"),
    );
    let corners = dr::corners(w, d);
    match b.theme {
        Theme::Crypt => {
            for (i, c) in corners.iter().enumerate() {
                // Not in the chest's corner: a mimic there is an entity, so the air check can't see it.
                if i != corner && b.dressing.next_float() < 0.7 {
                    dr::bone_pile(b, c[0], c[1]);
                }
            }
            for c in [
                [inn + 1, inn + 1],
                [w - 2 - inn, inn + 1],
                [inn + 1, d - 2 - inn],
                [w - 2 - inn, d - 2 - inn],
            ] {
                if b.dressing.next_float() < 0.5 {
                    dr::candles(b, c[0], 1, c[1]);
                }
            }
            dr::wall_reliefs(b, w, d, 3, &[-4, 4], 0.4);
            dr::moss_patches(b, w, d, 2);
            dr::corner_cobwebs(b, w, d, top, 0.6);
        }
        Theme::GoblinWarren => {
            for (i, c) in corners.iter().enumerate() {
                if i != corner && b.dressing.next_float() < 0.75 {
                    dr::corner_prop(
                        b,
                        c[0],
                        c[1],
                        if i & 1 != 0 { Dir::West } else { Dir::East },
                    );
                }
            }
            // A refuse pit beside one of the columns
            let pits = [
                [inn + 1, inn + 1],
                [w - 3 - inn, inn + 1],
                [inn + 1, d - 3 - inn],
                [w - 3 - inn, d - 3 - inn],
            ];
            let pit = pits[b.dressing.next_int_bound(4) as usize];
            dr::refuse_pit(b, pit[0], pit[1]);
            dr::corner_cobwebs(b, w, d, top, 0.5);
        }
        Theme::DwarvenRuin => {
            for (i, c) in corners.iter().enumerate() {
                if i != corner && b.dressing.next_float() < 0.7 {
                    dr::rubble(b, c[0], c[1]);
                }
            }
            // Half the time one of the columns has come down
            if b.dressing.next_boolean() {
                let columns = [
                    [inn, inn],
                    [w - 1 - inn, inn],
                    [inn, d - 1 - inn],
                    [w - 1 - inn, d - 1 - inn],
                ];
                let c = columns[b.dressing.next_int_bound(4) as usize];
                dr::broken_column(b, c[0], c[1], top);
            }
            dr::corner_cobwebs(b, w, d, top, 0.7);
        }
    }
}

// ================================================================ Trap corridor

const FIRST_ROW: i32 = 3;
const LAST_ROW: i32 = 12;
const FLOOR_TRAPS: [TrapKind; 3] = [TrapKind::Dart, TrapKind::Flame, TrapKind::Pit];

/// Rows along the corridor from its entry, columns across it.
struct TrapFrame {
    along_x: bool,
    length: i32,
    entry: Dir,
    reversed: bool,
}

impl TrapFrame {
    fn new(p: &DungeonPiece) -> Self {
        let along_x = p.width() > p.depth();
        let length = if along_x { p.width() } else { p.depth() };
        let side = match p.doors.first() {
            Some(d) if (d.side.axis() == Axis::X) == along_x => d.side,
            _ => {
                if along_x {
                    Dir::West
                } else {
                    Dir::North
                }
            }
        };
        Self {
            along_x,
            length,
            entry: side,
            reversed: side == Dir::East || side == Dir::South,
        }
    }

    fn x(&self, row: i32, col: i32) -> i32 {
        if self.along_x {
            if self.reversed {
                self.length - 1 - row
            } else {
                row
            }
        } else {
            col
        }
    }

    fn z(&self, row: i32, col: i32) -> i32 {
        if self.along_x {
            col
        } else if self.reversed {
            self.length - 1 - row
        } else {
            row
        }
    }

    fn set(&self, b: &mut DungeonBuilder, row: i32, col: i32, y: i32, s: BlockSpec) {
        b.set(self.x(row, col), y, self.z(row, col), s);
    }

    fn pos(&self, b: &DungeonBuilder, row: i32, col: i32, y: i32) -> Pos {
        b.pos(self.x(row, col), y, self.z(row, col))
    }

    fn inward(&self, col: i32) -> Dir {
        let plus = if self.along_x { Dir::South } else { Dir::East };
        if col <= 3 { plus } else { plus.opposite() }
    }
}

fn footprint(kind: TrapKind) -> i32 {
    if kind == TrapKind::Pit { 3 } else { 1 }
}

fn trap_rows(kinds: &[TrapKind]) -> i32 {
    kinds.len() as i32 - 1 + kinds.iter().map(|&k| footprint(k)).sum::<i32>()
}

pub fn trap_corridor(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let along_x = p.width() > p.depth();
    let length = if along_x { p.width() } else { p.depth() };
    let mut i = 4;
    while i < length - 3 {
        if along_x {
            b.light(i, p.height, p.depth() / 2, true);
        } else {
            b.light(p.width() / 2, p.height, i, true);
        }
        i += 7;
    }
    traps(p, b);
    // Cobwebs along the top of the hall, out of the way of the darts
    for i in 1..length - 1 {
        for side in [2, 4] {
            if b.dressing.next_float() < 0.15 {
                let (x, z) = if along_x { (i, side) } else { (side, i) };
                b.set_if_air(x, p.height, z, COBWEB);
            }
        }
    }
}

fn traps(p: &DungeonPiece, b: &mut DungeonBuilder) {
    let f = TrapFrame::new(p);
    let n = FLOOR_TRAPS.len() as i32;
    let count = 3 + b.random().next_int_bound(3);
    let mut kinds = Vec::new();
    let first = b.random().next_int_bound(n);
    kinds.push(FLOOR_TRAPS[first as usize]);
    let second = (first + 1 + b.random().next_int_bound(n - 1)) % n;
    kinds.push(FLOOR_TRAPS[second as usize]);
    while (kinds.len() as i32) < count {
        let mut kind = FLOOR_TRAPS[b.random().next_int_bound(n) as usize];
        if kind == TrapKind::Pit && kinds.contains(&TrapKind::Pit) {
            kind = if b.random().next_boolean() {
                TrapKind::Dart
            } else {
                TrapKind::Flame
            };
        }
        kinds.push(kind);
    }
    let space = LAST_ROW - FIRST_ROW + 1;
    while trap_rows(&kinds) > space {
        kinds.pop();
    }
    for i in (1..kinds.len()).rev() {
        let j = b.random().next_int_bound(i as i32 + 1) as usize;
        kinds.swap(i, j);
    }
    let mut slack = space - trap_rows(&kinds);
    let mut row = FIRST_ROW;
    for kind in kinds {
        let extra = b.random().next_int_bound(slack.min(2) + 1);
        slack -= extra;
        row += extra;
        match kind {
            TrapKind::Dart => dart(b, &f, row),
            TrapKind::Flame => flame(b, &f, row),
            TrapKind::Pit => pit(b, &f, row),
            TrapKind::Needle => {}
        }
        row += footprint(kind) + 1;
    }
}

fn dart(b: &mut DungeonBuilder, f: &TrapFrame, row: i32) {
    let col = 2 + b.random().next_int_bound(3);
    let wall = if b.random().next_boolean() { 1 } else { 5 };
    let launcher_row = if row + 2 <= LAST_ROW {
        row + 2
    } else {
        row - 2
    };
    f.set(
        b,
        launcher_row,
        wall,
        2,
        BlockSpec::new(DART_LAUNCHER).facing(f.inward(wall)),
    );
    let trigger = f.pos(b, row, col, 0);
    let launcher = f.pos(b, launcher_row, wall, 2);
    b.trap(trigger, TrapKind::Dart, &[launcher], &[], None, f.entry);
}

fn flame(b: &mut DungeonBuilder, f: &TrapFrame, row: i32) {
    f.set(b, row, 2, 0, BlockSpec::new(FLAME_VENT));
    f.set(b, row, 4, 0, BlockSpec::new(FLAME_VENT));
    let trigger = f.pos(b, row, 3, 0);
    let vents = [f.pos(b, row, 2, 0), f.pos(b, row, 4, 0)];
    b.trap(trigger, TrapKind::Flame, &vents, &[], None, f.entry);
}

fn pit(b: &mut DungeonBuilder, f: &TrapFrame, row: i32) {
    let shell = b.theme.shell();
    let spike = BlockSpec::new("minecraft:pointed_dripstone")
        .with("vertical_direction", "up")
        .with("thickness", "tip");
    let ladder = BlockSpec::new("minecraft:ladder").facing(f.entry);
    let ladder_row = row + 2;
    let mut crumbles = Vec::new();
    for r in row..=row + 3 {
        for c in 1..=5 {
            let open = r > row && r < row + 3 && (2..=4).contains(&c);
            for y in -5..=-1 {
                let s = if !open || y == -5 {
                    shell
                } else if r == ladder_row && c == 3 {
                    ladder
                } else if y == -4 {
                    spike
                } else {
                    AIR
                };
                f.set(b, r, c, y, s);
            }
            if open {
                f.set(b, r, c, 0, BlockSpec::new(CRUMBLING_FLOOR));
                crumbles.push(f.pos(b, r, c, 0));
            }
        }
    }
    let trigger = f.pos(b, row, 3, 0);
    let ladder_pos = f.pos(b, ladder_row, 3, 0);
    b.trap(
        trigger,
        TrapKind::Pit,
        &[],
        &crumbles,
        Some(ladder_pos),
        f.entry,
    );
}

// ================================================================ Gate room

fn gate_set(b: &mut DungeonBuilder, along_x: bool, along: i32, t: i32, y: i32, s: BlockSpec) {
    if along_x {
        b.set(along, y, t, s);
    } else {
        b.set(t, y, along, s);
    }
}

fn gate_pos(b: &DungeonBuilder, along_x: bool, along: i32, t: i32, y: i32) -> Pos {
    if along_x {
        b.pos(along, y, t)
    } else {
        b.pos(t, y, along)
    }
}

pub fn gate_room(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    // The path runs between the two doors; the gate wall stands across it, halfway.
    let entry = first_door_side(p, Dir::West);
    let along_x = entry.axis() == Axis::X;
    let across = if along_x { d } else { w };
    let mid = (if along_x { w } else { d }) / 2;
    let centre = across / 2;
    for t in 2..across - 2 {
        let gateway = (t - centre).abs() <= 1;
        let jamb = (t - centre).abs() == 2;
        for y in 1..=p.height {
            if gateway && y <= DOOR_HEIGHT {
                continue;
            }
            let s = if jamb || (gateway && y == DOOR_HEIGHT + 1) {
                b.theme.accent()
            } else {
                b.wall()
            };
            gate_set(b, along_x, mid, t, y, s);
        }
    }
    b.light(
        if along_x { mid - 2 } else { centre },
        p.height,
        if along_x { centre } else { mid - 2 },
        true,
    );
    b.light(
        if along_x { mid + 2 } else { centre },
        p.height,
        if along_x { centre } else { mid + 2 },
        true,
    );
    gate(p, b, along_x, mid, centre, entry);
    let corners = dr::corners(w, d);
    match b.theme {
        Theme::Crypt => {
            for c in corners {
                if b.dressing.next_float() < 0.6 {
                    dr::candles(b, c[0], 1, c[1]);
                }
            }
            dr::corner_cobwebs(b, w, d, p.height, 0.5);
        }
        Theme::GoblinWarren => {
            // Skull totems warn off whoever comes this way
            for c in corners {
                if b.dressing.next_float() < 0.6 {
                    dr::totem(b, c[0], c[1]);
                }
            }
            dr::corner_cobwebs(b, w, d, p.height, 0.4);
        }
        Theme::DwarvenRuin => {
            // Fallen stone heaped in the corners
            for c in corners {
                if b.dressing.next_float() < 0.6 {
                    dr::rubble(b, c[0], c[1]);
                }
            }
            dr::corner_cobwebs(b, w, d, p.height, 0.5);
        }
    }
}

fn gate(
    p: &DungeonPiece,
    b: &mut DungeonBuilder,
    along_x: bool,
    mid: i32,
    centre: i32,
    entry: Dir,
) {
    // TODO(merge): campaign — the gate's mechanics (GateState, DungeonGates) live in the campaign package.
    let kind = GateKind::pick(RoomRole::Gate, b.random());
    let group_seed = b.random().next_long();
    let loot_seed = b.random().next_long();
    let tier = campaign::obstacle_tier(p.info.tier, false);
    let mut blocks = Vec::new();
    let mut door_pos = None;
    let mut key_chest = None;
    if let Some(obstacle) = kind.obstacle() {
        for t in centre - 1..=centre + 1 {
            for y in 1..=DOOR_HEIGHT {
                let (x, z) = if along_x { (mid, t) } else { (t, mid) };
                blocks.push(b.obstacle(x, y, z, obstacle, tier, kind.main_path_safe(), group_seed));
            }
        }
    } else if kind == GateKind::Rubble {
        let mut i = 0;
        for t in centre - 1..=centre + 1 {
            for y in 1..=DOOR_HEIGHT {
                gate_set(b, along_x, mid, t, y, campaign::rubble(y == 1, i));
                i += 1;
                blocks.push(gate_pos(b, along_x, mid, t, y));
            }
        }
    } else {
        // An iron door in the middle of the gateway, wall either side of it and over it.
        let facing = entry.opposite();
        gate_set(
            b,
            along_x,
            mid,
            centre,
            1,
            door("minecraft:iron_door", facing, false),
        );
        gate_set(
            b,
            along_x,
            mid,
            centre,
            2,
            door("minecraft:iron_door", facing, true),
        );
        let accent = b.theme.accent();
        gate_set(b, along_x, mid, centre, 3, accent);
        door_pos = Some(gate_pos(b, along_x, mid, centre, 1));
        blocks.push(gate_pos(b, along_x, mid, centre, 3));
        for t in [centre - 1, centre + 1] {
            for y in 1..=DOOR_HEIGHT {
                let s = if y == 2 { b.theme.trim() } else { b.wall() };
                gate_set(b, along_x, mid, t, y, s);
                blocks.push(gate_pos(b, along_x, mid, t, y));
            }
        }
        // The key chest stands against the side wall on the near side of the gate.
        let entry_low = entry == Dir::West || entry == Dir::North;
        let chest_along = mid + if entry_low { -2 } else { 2 };
        let chest_facing = if along_x { Dir::South } else { Dir::East };
        let chest = gate_pos(b, along_x, chest_along, 2, 1);
        place::container(
            b.canvas(),
            chest,
            BlockSpec::new("minecraft:chest").facing(chest_facing),
            &campaign::key_table(p.info.tier),
            loot_seed,
        );
        key_chest = Some(chest);
    }
    b.gate = Some(campaign::gate_state(
        kind, &blocks, door_pos, key_chest, group_seed, tier,
    ));
}

// ================================================================ Puzzle room

const PILLAR_OFFSET: i32 = 3;
const PUZZLE_CORNERS: [[i32; 2]; 4] = [[-1, -1], [1, -1], [1, 1], [-1, 1]];

pub fn puzzle(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    let (mx, mz) = (w / 2, d / 2);
    // TODO(merge): campaign — PuzzleState (solution, checks, riddle book) belongs to the campaign package.
    let solution = campaign::roll_solution(b.random(), p.info.tier);
    let defaced = campaign::roll_defaced(b.random(), &solution);
    let mut pillars = Vec::new();
    let mut vents = Vec::new();
    for (i, [sx, sz]) in PUZZLE_CORNERS.into_iter().enumerate() {
        let px = mx + sx * PILLAR_OFFSET;
        let pz = mz + sz * PILLAR_OFFSET;
        let t = b.theme;
        b.set(px, 1, pz, t.trim());
        pillars.push(b.pos(px, 2, pz));
        b.set(px, 3, pz, t.accent());
        // A flame vent in the floor between the pillar and the middle.
        let vx = mx + sx * (PILLAR_OFFSET - 1);
        let vz = mz + sz * (PILLAR_OFFSET - 1);
        b.set(vx, 0, vz, BlockSpec::new(FLAME_VENT));
        vents.push(b.pos(vx, 0, vz));
        mural(p, b, sx, sz, solution[i], i == defaced);
    }
    // The far doorway (the main path's way on) is sealed until the runes are right.
    let mut seal = Vec::new();
    if p.doors.len() > 1 {
        for [x, z] in b.doorway_columns(&p.doors[1], 1) {
            for y in 1..=DOOR_HEIGHT {
                b.set(x, y, z, BlockSpec::new(ARCANE_SEAL));
                seal.push(b.pos(x, y, z));
            }
        }
    }
    let entry = first_door_side(p, Dir::North);
    let lectern = b.pos(mx, 1, mz);
    let start = campaign::shuffled(b.random(), &solution);
    for (i, [sx, sz]) in PUZZLE_CORNERS.into_iter().enumerate() {
        let facing = if sx < 0 { Dir::East } else { Dir::West };
        b.set(
            mx + sx * PILLAR_OFFSET,
            2,
            mz + sz * PILLAR_OFFSET,
            BlockSpec::new(RUNE_BLOCK)
                .facing(facing)
                .int("glyph", start[i]),
        );
    }
    // TODO(merge): campaign — the lectern's riddle book (`PuzzleRooms.riddleBook`) is not written.
    b.set(
        mx,
        1,
        mz,
        BlockSpec::new("minecraft:lectern")
            .facing(entry)
            .flag("has_book", true),
    );
    b.light(mx, p.height, mz, true);
    b.puzzle = Some(campaign::puzzle_state(
        &solution, defaced, &pillars, &seal, &vents, lectern,
    ));
    let corners = dr::corners(w, d);
    match b.theme {
        Theme::Crypt => {
            // Candles under the murals, so they're easy to read
            for c in corners {
                dr::candles(b, c[0], 1, c[1]);
            }
            dr::corner_cobwebs(b, w, d, p.height, 0.5);
        }
        Theme::GoblinWarren | Theme::DwarvenRuin => {
            // Lanterns on the floor under the murals
            for c in corners {
                let l = b.theme.light(false);
                b.set_if_air(c[0], 1, c[1], l);
            }
            let chance = if b.theme == Theme::GoblinWarren {
                0.4
            } else {
                0.6
            };
            dr::corner_cobwebs(b, w, d, p.height, chance);
        }
    }
}

fn mural(p: &DungeonPiece, b: &mut DungeonBuilder, sx: i32, sz: i32, glyph: i32, defaced: bool) {
    let (w, d) = (p.width(), p.depth());
    let wall_x = if sx < 0 { 1 } else { w - 2 };
    let wall_z = if sz < 0 { 1 } else { d - 2 };
    let corner_x = if sx < 0 { 2 } else { w - 3 };
    let corner_z = if sz < 0 { 2 } else { d - 3 };
    for row in 0..3 {
        let y = 5 - row;
        for col in 0..3 {
            let paint = mural_block(glyph, defaced, row, col);
            // On the west/east wall, running along z from the corner.
            b.set(wall_x, y, corner_z - sz * col, paint);
            // On the north/south wall, running along x.
            b.set(corner_x - sx * col, y, wall_z, paint);
        }
    }
}

fn mural_block(glyph: i32, defaced: bool, row: i32, col: i32) -> BlockSpec {
    if defaced {
        return BlockSpec::new(if (row + col) % 2 == 0 {
            "minecraft:cobblestone"
        } else {
            "minecraft:mossy_cobblestone"
        });
    }
    if glyph == campaign::FREE {
        return BlockSpec::new("minecraft:black_terracotta");
    }
    let (paint, pattern) = campaign::glyph(glyph);
    let painted = pattern[row as usize].as_bytes()[col as usize] == b'#';
    BlockSpec::new(if painted {
        paint
    } else {
        "minecraft:black_terracotta"
    })
}

// ================================================================ Champion room

/// The Ruin's gallery: the first this many shuffled spots are the champion's mimics.
pub const GALLERY_MIMICS: usize = 3;
const GALLERY_SPOTS: [[i32; 2]; 8] = [
    [2, 4],
    [2, 10],
    [12, 4],
    [12, 10],
    [4, 2],
    [10, 2],
    [4, 12],
    [10, 12],
];

/// The gallery's chest spots (local x, z) and facings, scaled to the room.
pub fn gallery_spots(w: i32, d: i32) -> Vec<(i32, i32, Dir)> {
    GALLERY_SPOTS
        .iter()
        .map(|s| {
            let x = s[0] * (w - 1) / 14;
            let z = s[1] * (d - 1) / 14;
            let facing = if x <= 2 {
                Dir::East
            } else if x >= w - 3 {
                Dir::West
            } else if z <= 2 {
                Dir::South
            } else {
                Dir::North
            };
            (x, z, facing)
        })
        .collect()
}

pub fn champion(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    for x in [3, w - 4] {
        for z in [3, d / 2, d - 4] {
            if z == d / 2 {
                continue;
            }
            b.column(x, z, p.height);
        }
    }
    b.column(w / 2, 3, p.height);
    b.column(w / 2, d - 4, p.height);
    b.light(w / 2, p.height, d / 2, true);
    for [x, z] in [
        [4, 5],
        [w - 5, 5],
        [4, d - 6],
        [w - 5, d - 6],
        [w / 2, 5],
        [w / 2, d - 6],
        [5, d / 2],
        [w - 6, d / 2],
    ] {
        b.spawn_point(x, 1, z);
    }
    match b.theme {
        Theme::Crypt => ossuary(p, b, w, d),
        Theme::GoblinWarren => pen(p, b, w, d),
        Theme::DwarvenRuin => gallery(p, b, w, d),
    }
}

fn gallery(p: &DungeonPiece, b: &mut DungeonBuilder, w: i32, d: i32) {
    let mut order: Vec<usize> = (0..8).collect();
    for i in (1..order.len()).rev() {
        let j = b.random().next_int_bound(i as i32 + 1) as usize;
        order.swap(i, j);
    }
    let spots = gallery_spots(w, d);
    // TODO(merge): campaign — the first GALLERY_MIMICS spots are the champion's mimics, placed by the
    // campaign's champion mechanics, not by the layout.
    for (i, &o) in order.iter().enumerate() {
        if i >= GALLERY_MIMICS {
            let (x, z, facing) = spots[o];
            b.plain_chest(x, 1, z, facing, &p.loot("gallery"));
        }
    }
    let (mx, mz) = (w / 2, d / 2);
    for x in mx - 1..=mx + 1 {
        for z in mz - 1..=mz + 1 {
            b.set_if_air(x, 1, z, BlockSpec::new("minecraft:red_carpet"));
        }
    }
    dr::corner_cobwebs(b, w, d, p.height, 0.8);
}

fn side_spots(w: i32, d: i32) -> [[i32; 2]; 8] {
    [
        [2, 5],
        [2, d - 6],
        [w - 3, 5],
        [w - 3, d - 6],
        [5, 2],
        [w - 6, 2],
        [5, d - 3],
        [w - 6, d - 3],
    ]
}

fn ossuary(p: &DungeonPiece, b: &mut DungeonBuilder, w: i32, d: i32) {
    let (mx, mz) = (w / 2, d / 2);
    for c in dr::corners(w, d) {
        dr::bone_pile(b, c[0], c[1]);
    }
    for s in side_spots(w, d) {
        if b.dressing.next_float() < 0.5 {
            dr::bone_pile(b, s[0], s[1]);
        }
    }
    // Skulls on the floor, off the straight lines through the doorways
    for _ in 0..10 {
        let x = 2 + b.dressing.next_int_bound(w - 4);
        let z = 2 + b.dressing.next_int_bound(d - 4);
        if (x - mx).abs() > 1 && (z - mz).abs() > 1 {
            dr::skull(b, x, 1, z);
        }
    }
    dr::corner_cobwebs(b, w, d, p.height, 0.8);
}

fn pen(p: &DungeonPiece, b: &mut DungeonBuilder, w: i32, d: i32) {
    let (mx, mz) = (w / 2, d / 2);
    for [ox, oz] in [[-2, -2], [2, -2], [-2, 2], [2, 2]] {
        dr::chain(b, mx + ox, mz + oz, p.height);
    }
    for c in dr::corners(w, d) {
        dr::bone_pile(b, c[0], c[1]);
    }
    for s in side_spots(w, d) {
        let r = b.dressing.next_float();
        if r < 0.35 {
            b.set_if_air(s[0], 1, s[1], BlockSpec::new("minecraft:hay_block"));
        } else if r < 0.55 {
            dr::stores(b, s[0], s[1]);
        } else if r < 0.75 {
            dr::bone_pile(b, s[0], s[1]);
        }
    }
    let x = 2 + b.dressing.next_int_bound(2);
    let z = mz + 2 + b.dressing.next_int_bound(2);
    dr::refuse_pit(b, x, z);
    dr::corner_cobwebs(b, w, d, p.height, 0.6);
}

// ================================================================ Boss room

pub const DOME_RADIUS: i32 = 14;
const DOME_RIM: i32 = 4;
const BOSS_SPAWNS: [[i32; 2]; 8] = [
    [-6, -6],
    [6, -6],
    [-6, 6],
    [6, 6],
    [0, -9],
    [0, 9],
    [-9, 0],
    [9, 0],
];

pub fn boss(p: &DungeonPiece, b: &mut DungeonBuilder) {
    if p.theme().deep() {
        dome(p, b);
        return;
    }
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    let (mx, mz) = (w / 2, d / 2);
    // Two rings of columns, leaving the lines through the doorways clear
    let mut x = 5;
    while x < w - 4 {
        let mut z = 5;
        while z < d - 4 {
            let ring = x == 5 || z == 5 || x >= w - 6 || z >= d - 6;
            let near_middle = (x - mx).abs() <= 3 || (z - mz).abs() <= 3;
            if ring && !near_middle {
                b.column(x, z, p.height);
            }
            z += 5;
        }
        x += 5;
    }
    // The dais
    let t = b.theme;
    b.fill(mx - 3, 1, mz - 3, mx + 3, 1, mz + 3, t.trim());
    // The Lich's dais is topped with its sigil
    let top = if t == Theme::Crypt {
        BlockSpec::new(dr::LICH_SIGIL_FLOOR)
    } else {
        t.accent()
    };
    b.fill(mx - 1, 2, mz - 1, mx + 1, 2, mz + 1, top);
    for [ox, oz] in [[-8, -8], [8, -8], [-8, 8], [8, 8]] {
        b.light(mx + ox, p.height, mz + oz, true);
    }
    for [ox, oz] in BOSS_SPAWNS {
        b.spawn_point(mx + ox, 1, mz + oz);
    }
    match t {
        Theme::Crypt => tomb(p, b, w, d, mx, mz),
        Theme::GoblinWarren => war_hall(p, b, w, d, mx, mz),
        Theme::DwarvenRuin => {}
    }
}

fn tomb(p: &DungeonPiece, b: &mut DungeonBuilder, w: i32, d: i32, mx: i32, mz: i32) {
    dr::wall_sarcophagi(b, w, d, 11, 0.75);
    dr::wall_reliefs(b, w, d, 3, &[0], 1.0);
    for [ox, oz] in [[-3, -3], [3, -3], [-3, 3], [3, 3]] {
        dr::candle_cluster(b, mx + ox, 2, mz + oz);
    }
    dr::moss_patches(b, w, d, 5);
    for c in dr::corners(w, d) {
        dr::bone_pile(b, c[0], c[1]);
    }
    for [ox, oz] in [
        [-6, -5],
        [6, -5],
        [-6, 5],
        [6, 5],
        [-5, -6],
        [5, -6],
        [-5, 6],
        [5, 6],
    ] {
        if b.dressing.next_float() < 0.4 {
            dr::skull(b, mx + ox, 1, mz + oz);
        }
    }
    dr::corner_cobwebs(b, w, d, p.height, 0.9);
}

fn war_hall(p: &DungeonPiece, b: &mut DungeonBuilder, w: i32, d: i32, mx: i32, mz: i32) {
    dr::platform(b, mx - 3, mz - 3, mx + 3, mz + 3, 1);
    dr::warren_wall_props(b, w, d, 11, 0.8, true);
    for [ox, oz] in [[-4, -4], [4, -4], [-4, 4], [4, 4]] {
        dr::totem(b, mx + ox, mz + oz);
    }
    for [ox, oz] in [[-8, -8], [8, -8], [-8, 8], [8, 8]] {
        dr::fire_pit(b, mx + ox, mz + oz);
    }
    for c in dr::corners(w, d) {
        dr::junk_pile(b, c[0], c[1], if c[0] < mx { Dir::East } else { Dir::West });
    }
    for [ox, oz] in [[-12, -4], [12, 3], [-3, 12], [4, -12]] {
        if b.dressing.next_float() < 0.6 {
            dr::refuse_pit(b, mx + ox, mz + oz);
        }
    }
    dr::corner_cobwebs(b, w, d, p.height, 0.7);
}

/// The dome's ceiling height `r` blocks out from its middle.
pub fn dome_ceiling(height: i32, r: f64) -> i32 {
    let t = (r / (f64::from(DOME_RADIUS) + 1.0)).min(1.0);
    DOME_RIM.max(height.min(jround(f64::from(height) * (1.0 - t * t).sqrt())))
}

fn dome(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    let (mx, mz) = (w / 2, d / 2);
    let h = p.height;
    for x in 2..w - 2 {
        for z in 2..d - 2 {
            let r = f64::from((x - mx) * (x - mx) + (z - mz) * (z - mz)).sqrt();
            let ceiling = if r <= f64::from(DOME_RADIUS) + 0.5 {
                dome_ceiling(h, r)
            } else if in_passage(p, x, z, w, d) {
                DOOR_HEIGHT + 1
            } else {
                0
            };
            for y in ceiling + 1..=h {
                let s = if y == 1 && ceiling == 0 {
                    b.theme.trim()
                } else {
                    b.wall()
                };
                b.set(x, y, z, s);
            }
        }
    }
    // The dais
    let t = b.theme;
    b.fill(mx - 3, 1, mz - 3, mx + 3, 1, mz + 3, t.trim());
    b.fill(mx - 1, 2, mz - 1, mx + 1, 2, mz + 1, t.accent());
    for [ox, oz] in [[-6, -6], [6, -6], [-6, 6], [6, 6]] {
        b.light(mx + ox, dome_ceiling(h, 72f64.sqrt()), mz + oz, true);
    }
    for [ox, oz] in BOSS_SPAWNS {
        b.spawn_point(mx + ox, 1, mz + oz);
    }
    // Eight pillars round the dome, between the lines in from the doorways
    let mut pillars = [[0; 2]; 8];
    for (i, pillar) in pillars.iter_mut().enumerate() {
        let angle = std::f64::consts::PI / 8.0 + i as f64 * std::f64::consts::PI / 4.0;
        let x = mx + jround(angle.cos() * 11.0);
        let z = mz + jround(angle.sin() * 11.0);
        *pillar = [x, z];
        b.column(x, z, dome_ceiling(h, 11.0));
    }
    if t == Theme::DwarvenRuin {
        for [x, z] in pillars {
            if b.dressing.next_float() < 0.4 {
                dr::broken_column(b, x, z, dome_ceiling(h, 11.0));
            }
        }
        for [ox, oz] in [[-5, -5], [5, -5], [-5, 5], [5, 5]] {
            dr::statue(b, mx + ox, mz + oz);
        }
        for _ in 0..10 {
            let angle = b.dressing.next_double() * std::f64::consts::PI * 2.0;
            let r = 12.0 + b.dressing.next_double() * 1.5;
            dr::rubble(
                b,
                mx + jround(angle.cos() * r),
                mz + jround(angle.sin() * r),
            );
        }
        dr::corner_cobwebs(b, w, d, DOOR_HEIGHT + 1, 0.5);
    }
}

fn in_passage(p: &DungeonPiece, x: i32, z: i32, w: i32, d: i32) -> bool {
    p.doors.iter().any(|door| {
        let along_x = door.side.axis() == Axis::Z;
        let centre = if along_x {
            door.along - p.bbox.min[0]
        } else {
            door.along - p.bbox.min[2]
        };
        let lateral = if along_x { x } else { z };
        if (lateral - centre).abs() > DOOR_WIDTH / 2 {
            return false;
        }
        match door.side {
            Dir::North => z < d / 2,
            Dir::South => z > d / 2,
            Dir::West => x < w / 2,
            _ => x > w / 2,
        }
    })
}

// ================================================================ Vault and side vault

pub fn vault(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    let (mx, mz) = (w / 2, d / 2);
    let to_door = first_door_side(p, Dir::North);
    let accent = b.theme.accent();
    b.set(mx, 1, mz, accent);
    if p.role == Some(RoomRole::Vault) {
        b.hoard_coffer(mx, 2, mz, to_door);
    } else {
        b.chest(mx, 2, mz, to_door, &p.loot("side_vault"));
    }
    b.light(mx - 2, p.height, mz, true);
    b.light(mx + 2, p.height, mz, true);
    if p.role == Some(RoomRole::SideVault)
        && let Some(&door) = p.doors.first()
    {
        // TODO(merge): campaign — the side vault's class-check gate (GateState).
        let kind = GateKind::pick(RoomRole::SideVault, b.random());
        let group_seed = b.random().next_long();
        let tier = campaign::obstacle_tier(p.info.tier, true);
        if let Some(obstacle) = kind.obstacle() {
            let mut blocks = Vec::new();
            for [x, z] in b.doorway_columns(&door, 1) {
                for y in 1..=DOOR_HEIGHT {
                    blocks.push(b.obstacle(x, y, z, obstacle, tier, false, group_seed));
                }
            }
            b.gate = Some(campaign::gate_state(
                kind, &blocks, None, None, group_seed, tier,
            ));
        }
    }
    let corners = dr::corners(w, d);
    match b.theme {
        Theme::Crypt => {
            for c in corners {
                dr::candles(b, c[0], 1, c[1]);
            }
            dr::corner_cobwebs(b, w, d, p.height, 0.5);
        }
        Theme::GoblinWarren => {
            // The Warlord's plunder room: stores in the corners
            for c in corners {
                dr::stores(b, c[0], c[1]);
            }
            dr::corner_cobwebs(b, w, d, p.height, 0.4);
        }
        Theme::DwarvenRuin => {
            // The last of the hold's wealth: gilded stone in the corners
            for c in corners {
                dr::hoard_scraps(b, c[0], c[1]);
            }
            dr::corner_cobwebs(b, w, d, p.height, 0.6);
        }
    }
}

// ================================================================ Reliquary

pub fn reliquary(p: &DungeonPiece, b: &mut DungeonBuilder) {
    b.room(p);
    let (w, d) = (p.width(), p.depth());
    let (mx, mz) = (w / 2, d / 2);
    // TODO(merge): campaign — the Lich's phylactery goes on this pedestal (ReliquaryPiece.phylacterySpot).
    b.set(mx, 1, mz, BlockSpec::new(PHYLACTERY_PEDESTAL));
    for [ox, oz] in [[-1, 0], [1, 0], [0, -1], [0, 1]] {
        let facing = dir_from_vector(-ox, -oz).unwrap_or(Dir::North);
        b.set(
            mx + ox,
            1,
            mz + oz,
            stairs("minecraft:polished_deepslate_stairs", facing, false),
        );
    }
    for [ox, oz] in [[-3, -3], [3, -3], [-3, 3], [3, 3]] {
        b.column(mx + ox, mz + oz, p.height);
    }
    b.light(mx, p.height, mz - 3, true);
    b.light(mx, p.height, mz + 3, true);
    b.light(mx - 3, p.height, mz, true);
    b.light(mx + 3, p.height, mz, true);
    if b.theme == Theme::Crypt {
        dr::sigil_ring(b, mx, mz, 1.5, 2.9);
        for [ox, oz] in [[-1, -1], [1, -1], [-1, 1], [1, 1]] {
            dr::candle_cluster(b, mx + ox, 1, mz + oz);
        }
        dr::wall_reliefs(b, w, d, 3, &[-3, 3], 0.75);
        dr::moss_patches(b, w, d, 2);
        for c in dr::corners(w, d) {
            dr::bone_pile(b, c[0], c[1]);
        }
        dr::corner_cobwebs(b, w, d, p.height, 0.8);
        for [ox, oz] in [
            [-2, -4],
            [2, -4],
            [-2, 4],
            [2, 4],
            [-4, -2],
            [-4, 2],
            [4, -2],
            [4, 2],
        ] {
            if b.dressing.next_float() < 0.3 {
                dr::skull(b, mx + ox, 1, mz + oz);
            }
        }
    }
}
