//! Creatures turned to stone (Java `world/gen/PetrifiedStatues`), the parts the Beholder's cavern uses: armour
//! stands in stone-grey leather with arms raised against the gaze, and the kneeling Petrified Remains block.
// TODO(merge): if another world fork ports `PetrifiedStatues` as a shared module (the Underdark's basilisk dens use
// it too), switch to that one.

use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::item_stack;
use crate::world::layout::canvas::{Canvas, Nbt, Pos};
use crate::world::layout::dir::Dir;

/// The leather's dye: the grey of weathered stone.
pub const STONE: i32 = 0x8A8A86;

/// `item` dyed stone grey.
fn stone(item: &str) -> Nbt {
    item_stack(item, 1).with("components", Nbt::compound().with("minecraft:dyed_color", Nbt::Int(STONE)))
}

fn rotation(x: f32, y: f32, z: f32) -> Nbt {
    Nbt::List(vec![Nbt::Float(x), Nbt::Float(y), Nbt::Float(z)])
}

/// A petrified adventurer: `weapon` 0-3 picks a sword, an axe, a bow or a shield.
pub fn adventurer(c: &mut dyn Canvas, at: Pos, face_x: f64, face_z: f64, weapon: i32, helmet: bool, lean: f32) {
    let held = match weapon {
        0 => "minecraft:stone_sword",
        1 => "minecraft:stone_axe",
        2 => "minecraft:bow",
        _ => "minecraft:shield",
    };
    let (main, off) = if weapon == 3 { (None, Some(held)) } else { (Some(held), None) };
    statue(c, at, face_x, face_z, lean, helmet, main, off);
}

/// An armour stand at `at` in stone-grey leather, arms raised, leaning `lean` degrees, facing the column
/// `face_x`, `face_z`, holding `main` and `off`.
pub fn statue(
    c: &mut dyn Canvas,
    at: Pos,
    face_x: f64,
    face_z: f64,
    lean: f32,
    helmet: bool,
    main: Option<&str>,
    off: Option<&str>,
) {
    if !c.contains(at) {
        return;
    }
    let yaw = ((face_z - f64::from(at[2])).atan2(face_x - f64::from(at[0])).to_degrees()) as f32 - 90.0;
    let mut equipment = Nbt::compound()
        .with("chest", stone("minecraft:leather_chestplate"))
        .with("legs", stone("minecraft:leather_leggings"))
        .with("feet", stone("minecraft:leather_boots"));
    if helmet {
        equipment.put("head", stone("minecraft:leather_helmet"));
    }
    if let Some(item) = main {
        equipment.put("mainhand", item_stack(item, 1));
    }
    if let Some(item) = off {
        equipment.put("offhand", item_stack(item, 1));
    }
    let pose = Nbt::compound()
        .with("Head", rotation(-20.0, lean, 0.0))
        .with("Body", rotation(0.0, lean * 0.3, 0.0))
        .with("RightArm", rotation(-100.0, -10.0, 0.0))
        .with("LeftArm", rotation(-110.0, 25.0, 0.0))
        .with("RightLeg", rotation(-12.0, 0.0, 0.0))
        .with("LeftLeg", rotation(10.0, 0.0, 0.0));
    let nbt = Nbt::compound()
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
        .with("equipment", equipment);
    c.entity(nbt);
}

/// Petrified Remains, kneeling, turned to face `facing`.
pub fn remains(facing: Dir) -> BlockSpec {
    BlockSpec::new("dndclasses:petrified_remains").facing(facing)
}

/// Petrified Remains at `from` turned to face the column `face_x`, `face_z`.
pub fn remains_facing(from: Pos, face_x: i32, face_z: i32) -> BlockSpec {
    let dx = face_x - from[0];
    let dz = face_z - from[2];
    let facing = if dx.abs() > dz.abs() {
        if dx > 0 { Dir::East } else { Dir::West }
    } else if dz > 0 {
        Dir::South
    } else {
        Dir::North
    };
    remains(facing)
}
