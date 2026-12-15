//! Creatures turned to stone (Java `world/gen/PetrifiedStatues`), for the lairs of monsters that petrify (the
//! Beholder's cavern, the Underdark's Basilisk Dens): an armour stand in stone-grey leather, arms raised
//! against the gaze, facing what caught it; or the kneeling Petrified Remains block. Positions are world ones.

use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::item_stack;
use crate::world::layout::canvas::{Canvas, Nbt, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::random::JavaRandom;

/// The leather's dye: the grey of weathered stone.
pub const STONE: i32 = 0x8A_8A86;
pub const PETRIFIED_REMAINS: &str = "dndclasses:petrified_remains";

/// Who the statue was: their gear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoneVictim {
    /// A surface adventurer: sword, axe, bow or shield, a helmet half the time.
    Adventurer,
    /// A drow: a sword or a hand crossbow, hooded (no helmet).
    Drow,
    /// A duergar: always helmed, with a pick, an axe or a shield.
    Duergar,
}

/// A petrified adventurer: `weapon` 0-3 picks a sword, an axe, a bow or a shield.
pub fn adventurer(
    c: &mut dyn Canvas,
    at: Pos,
    face_x: f64,
    face_z: f64,
    weapon: i32,
    helmet: bool,
    lean: f32,
) {
    let held = match weapon {
        0 => "minecraft:stone_sword",
        1 => "minecraft:stone_axe",
        2 => "minecraft:bow",
        _ => "minecraft:shield",
    };
    let (main, off) = if weapon == 3 { ("", held) } else { (held, "") };
    stand(c, at, face_x, face_z, lean, helmet, main, off);
}

/// A petrified `victim` at `at` if it's in this chunk, its gear drawn from `random` either way.
pub fn statue(
    c: &mut dyn Canvas,
    at: Pos,
    face_x: f64,
    face_z: f64,
    victim: StoneVictim,
    random: &mut JavaRandom,
) {
    let lean = (random.next_float() - 0.5) * 30.0;
    let roll = random.next_int_bound(4);
    let helmet = random.next_boolean();
    if !c.contains(at) {
        return;
    }
    match victim {
        StoneVictim::Adventurer => adventurer(c, at, face_x, face_z, roll, helmet, lean),
        StoneVictim::Drow => stand(
            c,
            at,
            face_x,
            face_z,
            lean,
            false,
            if roll < 2 {
                "minecraft:iron_sword"
            } else {
                "minecraft:crossbow"
            },
            "",
        ),
        StoneVictim::Duergar => stand(
            c,
            at,
            face_x,
            face_z,
            lean,
            true,
            if roll == 0 {
                "minecraft:iron_pickaxe"
            } else {
                "minecraft:iron_axe"
            },
            if roll >= 2 { "minecraft:shield" } else { "" },
        ),
    }
}

/// Minecraft yaw looking from `from` to the column (`face_x`, `face_z`).
pub fn yaw_toward(from: Pos, face_x: f64, face_z: f64) -> f32 {
    ((face_z - f64::from(from[2]))
        .atan2(face_x - f64::from(from[0]))
        .to_degrees()) as f32
        - 90.0
}

fn rotation(x: f32, y: f32, z: f32) -> Nbt {
    Nbt::List(vec![Nbt::Float(x), Nbt::Float(y), Nbt::Float(z)])
}

/// `item` dyed stone grey.
pub fn stone(item: &str) -> Nbt {
    item_stack(item, 1).with(
        "components",
        Nbt::compound().with("minecraft:dyed_color", Nbt::Int(STONE)),
    )
}

/// An armour stand at `at` in stone-grey leather, arms raised, leaning `lean` degrees, facing the column
/// (`face_x`, `face_z`), holding `main` and `off` (item ids, "" for none).
pub fn stand(
    c: &mut dyn Canvas,
    at: Pos,
    face_x: f64,
    face_z: f64,
    lean: f32,
    helmet: bool,
    main: &str,
    off: &str,
) {
    if !c.contains(at) {
        return;
    }
    let yaw = yaw_toward(at, face_x, face_z);
    let mut equipment = Nbt::compound()
        .with("chest", stone("minecraft:leather_chestplate"))
        .with("legs", stone("minecraft:leather_leggings"))
        .with("feet", stone("minecraft:leather_boots"));
    if helmet {
        equipment.put("head", stone("minecraft:leather_helmet"));
    }
    if !main.is_empty() {
        equipment.put("mainhand", item_stack(main, 1));
    }
    if !off.is_empty() {
        equipment.put("offhand", item_stack(off, 1));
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
            .with(
                "Rotation",
                Nbt::List(vec![Nbt::Float(yaw), Nbt::Float(0.0)]),
            )
            .with("ShowArms", Nbt::Byte(1))
            .with("NoBasePlate", Nbt::Byte(1))
            .with("Pose", pose)
            .with("equipment", equipment),
    );
}

/// Petrified Remains, kneeling, turned to face `facing` (a world direction: place it unturned).
pub fn remains(facing: Dir) -> BlockSpec {
    BlockSpec::new(PETRIFIED_REMAINS).facing(facing)
}

/// Petrified Remains at `from` turned to face the column (`face_x`, `face_z`).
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::{BBox, Recorder};

    #[test]
    fn statue_faces_its_gazer_and_draws_outside_the_chunk() {
        let mut rec = Recorder::new(BBox::new([0, 0, 0], [15, 100, 15]), 60);
        let mut r = JavaRandom::new(5);
        statue(
            &mut rec,
            [100, 64, 100],
            0.0,
            0.0,
            StoneVictim::Duergar,
            &mut r,
        );
        assert!(rec.entities.is_empty());
        // Three draws were made even so.
        let mut fresh = JavaRandom::new(5);
        fresh.next_float();
        fresh.next_int_bound(4);
        fresh.next_boolean();
        assert_eq!(r.next_long(), fresh.next_long());
        statue(
            &mut rec,
            [5, 64, 5],
            5.0,
            20.0,
            StoneVictim::Adventurer,
            &mut r,
        );
        assert_eq!(rec.entities.len(), 1);
        // Looking south (+z) is yaw 0.
        assert!(yaw_toward([5, 64, 5], 5.0, 20.0).abs() < 1e-4);
    }
}
