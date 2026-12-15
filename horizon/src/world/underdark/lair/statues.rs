//! Creatures turned to stone (Java `world/gen/PetrifiedStatues`), for the Basilisk Den: an armour stand in
//! stone-grey leather, arms raised against the gaze, facing what caught it; or the kneeling Petrified Remains.
// TODO(merge): temple — the temple package ports `PetrifiedStatues` for the Beholder's cavern too; keep one copy.

use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{Canvas, Nbt, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::random::JavaRandom;

/// The leather's dye: the grey of weathered stone.
pub const STONE: i32 = 0x8A_8A86;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatueKind {
    /// A surface adventurer: sword, axe, bow or shield, a helmet half the time.
    Adventurer,
    /// A drow: a sword or a crossbow, hooded (no helmet).
    Drow,
    /// A duergar: always helmed, with a pick or an axe, a shield half the time.
    Duergar,
}

fn item(id: &str) -> Nbt {
    Nbt::compound().with("id", Nbt::str(id)).with("count", Nbt::Int(1))
}

fn stone(id: &str) -> Nbt {
    item(id).with("components", Nbt::compound().with("minecraft:dyed_color", Nbt::Int(STONE)))
}

fn rotation(x: f32, y: f32, z: f32) -> Nbt {
    Nbt::List(vec![Nbt::Float(x), Nbt::Float(y), Nbt::Float(z)])
}

/// A petrified `victim` at `at` (world) if it's in this chunk, its gear drawn from `random` either way.
pub fn statue(c: &mut dyn Canvas, at: Pos, face_x: f64, face_z: f64, victim: StatueKind, random: &mut JavaRandom) {
    let lean = (random.next_float() - 0.5) * 30.0;
    let roll = random.next_int_bound(4);
    let helmet = random.next_boolean();
    if !c.contains(at) {
        return;
    }
    let (helmet, main, off) = match victim {
        StatueKind::Adventurer => {
            let held = match roll {
                0 => "minecraft:stone_sword",
                1 => "minecraft:stone_axe",
                2 => "minecraft:bow",
                _ => "minecraft:shield",
            };
            if roll == 3 { (helmet, None, Some(held)) } else { (helmet, Some(held), None) }
        }
        StatueKind::Drow => (false, Some(if roll < 2 { "minecraft:iron_sword" } else { "minecraft:crossbow" }), None),
        StatueKind::Duergar => (
            true,
            Some(if roll == 0 { "minecraft:iron_pickaxe" } else { "minecraft:iron_axe" }),
            (roll >= 2).then_some("minecraft:shield"),
        ),
    };
    place_statue(c, at, face_x, face_z, lean, helmet, main, off);
}

/// An armour stand at `at` in stone-grey leather, arms raised, leaning `lean` degrees, facing column
/// `face_x`, `face_z`.
#[allow(clippy::too_many_arguments)]
pub fn place_statue(
    c: &mut dyn Canvas,
    at: Pos,
    face_x: f64,
    face_z: f64,
    lean: f32,
    helmet: bool,
    main: Option<&str>,
    off: Option<&str>,
) {
    let yaw = ((face_z - f64::from(at[2])).atan2(face_x - f64::from(at[0])).to_degrees()) as f32 - 90.0;
    let mut equipment = Nbt::compound()
        .with("chest", stone("minecraft:leather_chestplate"))
        .with("legs", stone("minecraft:leather_leggings"))
        .with("feet", stone("minecraft:leather_boots"));
    if helmet {
        equipment.put("head", stone("minecraft:leather_helmet"));
    }
    if let Some(m) = main {
        equipment.put("mainhand", item(m));
    }
    if let Some(o) = off {
        equipment.put("offhand", item(o));
    }
    let pose = Nbt::compound()
        .with("Head", rotation(-20.0, lean, 0.0))
        .with("Body", rotation(0.0, lean * 0.3, 0.0))
        .with("RightArm", rotation(-100.0, -10.0, 0.0))
        .with("LeftArm", rotation(-110.0, 25.0, 0.0))
        .with("RightLeg", rotation(-12.0, 0.0, 0.0))
        .with("LeftLeg", rotation(10.0, 0.0, 0.0));
    c.entity(
        Nbt::compound()
            .with("id", Nbt::str("minecraft:armor_stand"))
            .with(
                "Pos",
                Nbt::List(vec![
                    Nbt::Double(f64::from(at[0]) + 0.5),
                    Nbt::Double(f64::from(at[1])),
                    Nbt::Double(f64::from(at[2]) + 0.5),
                ]),
            )
            .with("Rotation", Nbt::List(vec![Nbt::Float(yaw), Nbt::Float(0.0)]))
            .with("ShowArms", Nbt::Byte(1))
            .with("NoBasePlate", Nbt::Byte(1))
            .with("Pose", pose)
            .with("equipment", equipment),
    );
}

pub const REMAINS: &str = "dndclasses:petrified_remains";

/// Petrified Remains at `from` turned to face column `face_x`, `face_z` (Java `remainsFacing`).
pub fn remains_facing(from: [i32; 2], face_x: i32, face_z: i32) -> BlockSpec {
    let dx = face_x - from[0];
    let dz = face_z - from[1];
    let facing = if dx.abs() > dz.abs() {
        if dx > 0 { Dir::East } else { Dir::West }
    } else if dz > 0 {
        Dir::South
    } else {
        Dir::North
    };
    BlockSpec::new(REMAINS).facing(facing)
}
