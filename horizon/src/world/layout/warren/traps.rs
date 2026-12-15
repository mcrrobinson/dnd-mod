//! Kobold traps (Java `KoboldTrapRigs`): the trigger block and its record, and the covered pit. The record is the
//! trigger's block entity with the Java's NBT keys (`TrapTriggerBlockEntity.setup`), run by [`crate::world::traps`];
//! the drow shrine and the ancient hall write theirs here too.

use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::{Canvas, Nbt, Pos, add};
use crate::world::layout::dir::Dir;

/// `TrapKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    Dart,
    Pit,
    Rockfall,
    Spikes,
}

impl TrapKind {
    pub fn id(self) -> &'static str {
        match self {
            TrapKind::Dart => "dart",
            TrapKind::Pit => "pit",
            TrapKind::Rockfall => "rockfall",
            TrapKind::Spikes => "spikes",
        }
    }
}

/// What the trigger is hidden under (Java `CrumblingFloorBlock.Covering`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Covering {
    Stone,
    Straw,
}

pub struct Trap<'a> {
    pub kind: TrapKind,
    pub tier: i32,
    pub linked: &'a [Pos],
    pub crumbles: &'a [Pos],
    pub rubble: &'a [Pos],
    pub ladder: Option<Pos>,
    pub ladder_facing: Dir,
    pub covering: Covering,
    pub buried: bool,
    /// Whose trap it is: `dndclasses:kobolds` spares kobolds and their Honored friends.
    pub faction: Option<&'a str>,
    /// A drow trap: its darts carry drow poison, and drow walk over it.
    pub drow_poison: bool,
}

impl Trap<'static> {
    /// A trap with only a trigger, of no faction: add its blocks with struct update syntax.
    pub fn new(kind: TrapKind, tier: i32) -> Trap<'static> {
        Trap {
            kind,
            tier,
            linked: &[],
            crumbles: &[],
            rubble: &[],
            ladder: None,
            ladder_facing: Dir::North,
            covering: Covering::Stone,
            buried: false,
            faction: None,
            drow_poison: false,
        }
    }
}

fn positions(list: &[Pos]) -> Nbt {
    Nbt::List(list.iter().map(|p| Nbt::IntArray(p.to_vec())).collect())
}

/// `BlockPos.asLong`.
fn as_long([x, y, z]: Pos) -> i64 {
    ((i64::from(x) & 0x3FF_FFFF) << 38)
        | ((i64::from(z) & 0x3FF_FFFF) << 12)
        | (i64::from(y) & 0xFFF)
}

/// `KoboldTrapRigs.setup` (`TrapTriggerBlockEntity.setup`, start key 0): puts down a trap's trigger at `trigger` (world) and records the trap in it, if the
/// trigger is in this chunk. The trap's other blocks are placed by the caller.
pub fn setup(c: &mut dyn Canvas, trigger: Pos, trap: &Trap) {
    if !c.contains(trigger) {
        return;
    }
    c.set(trigger, BlockSpec::new("dndclasses:trap_trigger"));
    let mut nbt = Nbt::compound()
        .with("id", Nbt::str("dndclasses:trap_trigger"))
        .with("Kind", Nbt::str(trap.kind.id()))
        .with("StartKey", Nbt::Long(0))
        .with("Tier", Nbt::Int(trap.tier))
        .with("Armed", Nbt::Byte(1))
        .with("Disarmed", Nbt::Byte(0))
        .with("Linked", positions(trap.linked))
        .with("Crumbles", positions(trap.crumbles));
    if let Some(faction) = trap.faction {
        nbt.put("Faction", Nbt::str(faction));
    }
    if trap.drow_poison {
        nbt.put("DrowPoison", Nbt::Byte(1));
    }
    if let Some(ladder) = trap.ladder {
        nbt.put("Ladder", Nbt::Long(as_long(ladder)));
        nbt.put("LadderFacing", Nbt::str(trap.ladder_facing.name()));
    }
    if trap.buried {
        nbt.put("Buried", Nbt::Byte(1));
    }
    if trap.covering == Covering::Straw {
        nbt.put("Covering", Nbt::str("straw"));
    }
    if !trap.rubble.is_empty() {
        nbt.put("Rubble", positions(trap.rubble));
    }
    c.block_entity(trigger, nbt);
}

fn offset(p: Pos, d: Dir, n: i32) -> Pos {
    add(p, [d.dx() * n, 0, d.dz() * n])
}

/// `KoboldTrapRigs.pit`: a covered pit 3 wide and 2 long, its near row at `near` (floor level): straw-lidded
/// crumbling floor over a 4-deep shaft lined in stone, pointed dripstone on its floor and a ladder up the far wall
/// at `ladder`'s column. Returns the crumbling tiles. Writes outside the chunk are skipped.
pub fn pit(
    c: &mut dyn Canvas,
    near: Pos,
    forward: Dir,
    side: Dir,
    ladder: Pos,
    ladder_facing: Dir,
) -> Vec<Pos> {
    let lid = BlockSpec::new("dndclasses:crumbling_floor").with("covering", "straw");
    let spike = BlockSpec::new("minecraft:pointed_dripstone")
        .with("vertical_direction", "up")
        .with("thickness", "tip");
    let rung = BlockSpec::new("minecraft:ladder").facing(ladder_facing);
    let stone = BlockSpec::new("minecraft:stone");
    let mut crumbles = Vec::new();
    for f in -1..=2 {
        for s in -2..=2 {
            let column = offset(offset(near, forward, f), side, s);
            let open = (0..=1).contains(&f) && s.abs() <= 1;
            for y in -5..=-1 {
                let p = [column[0], column[1] + y, column[2]];
                let state = if !open || y == -5 {
                    stone
                } else if column[0] == ladder[0] && column[2] == ladder[2] {
                    rung
                } else if y == -4 {
                    spike
                } else {
                    AIR
                };
                c.set(p, state);
            }
            if open {
                c.set(column, lid);
                crumbles.push(column);
            }
        }
    }
    crumbles
}
