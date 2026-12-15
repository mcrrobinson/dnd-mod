//! The Gorgon's Temple (Java `GorgonTemple`): one in three desert pyramids and jungle temples (chosen from the
//! world seed and the temple's box, so the same temple always is or isn't one) is the Medusa's lair: the
//! Medusa, 3-6 statues of earlier visitors (indefinitely Petrified mobs facing her) and a few Petrified Remains.
//!
//! TODO(horizon-api): the Java runs [`decorate`] at the end of the vanilla `DesertTempleGenerator` /
//! `JungleTempleGenerator` piece's `generate` (mixins). Horizon has no hook when a vanilla structure piece
//! places (no `StructureType::after_place` for vanilla types, no structure-piece event), so nothing calls it
//! yet; it is ready for a route that hands over the chunk, the piece box and its orientation.

use super::petrified::PETRIFIED_REMAINS;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::{Frame, item_stack};
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::place;
use crate::world::layout::random::JavaRandom;

pub const ONE_IN: i32 = 3;
pub const MIN_STATUES: i32 = 3;
pub const MAX_STATUES: i32 = 6;
pub const STATUE_TAG: &str = "dndclasses.gorgon_statue";

/// Where things go in one kind of temple, in piece-local coordinates.
pub struct Layout {
    pub name: &'static str,
    /// Where the Medusa stands, and the point she faces (the entrance).
    pub boss: [i32; 3],
    pub faces: [i32; 3],
    /// Statue spots, more than `MAX_STATUES`; a seeded few are used.
    pub statues: &'static [[i32; 3]],
    /// Petrified Remains spots; a seeded two or three are used.
    pub remains: &'static [[i32; 3]],
    /// The statues can be husks (desert).
    pub husks: bool,
}

pub const DESERT_PYRAMID: Layout = Layout {
    name: "desert pyramid",
    boss: [10, 1, 10],
    faces: [10, 1, 0],
    statues: &[
        [10, 1, 6],
        [6, 1, 10],
        [14, 1, 10],
        [10, 1, 14],
        [7, 1, 7],
        [13, 1, 7],
        [7, 1, 13],
        [13, 1, 13],
    ],
    remains: &[[9, 1, 13], [11, 1, 7], [6, 1, 8], [14, 1, 12]],
    husks: true,
};

/// The upper floor (y 4-5), the jungle temple's biggest room; her spot is at the far end from the stairs.
pub const JUNGLE_TEMPLE: Layout = Layout {
    name: "jungle temple",
    boss: [5, 4, 11],
    faces: [5, 4, 2],
    statues: &[
        [3, 4, 3],
        [8, 4, 3],
        [3, 4, 7],
        [8, 4, 7],
        [3, 4, 11],
        [8, 4, 11],
        [3, 4, 9],
        [8, 4, 9],
    ],
    remains: &[[6, 4, 3], [2, 4, 5], [9, 4, 10]],
    husks: false,
};

fn seeded(seed: i64, b: &BBox, salt: i64) -> JavaRandom {
    JavaRandom::new(
        seed ^ i64::from(b.min[0]).wrapping_mul(341_873_128_712)
            ^ i64::from(b.min[2]).wrapping_mul(132_897_987_541)
            ^ salt,
    )
}

/// Whether the temple whose box is `piece_box` is a Gorgon's Temple in this world.
pub fn is_gorgon_temple(seed: i64, piece_box: &BBox) -> bool {
    seeded(seed, piece_box, 0x6F_726E).next_int_bound(ONE_IN) == 0
}

/// Minecraft yaw for looking from `from` toward `to`, wrapped to -180..180.
pub fn yaw_toward(from: Pos, to: Pos) -> f32 {
    let dx = f64::from(to[0] - from[0]);
    let dz = f64::from(to[2] - from[2]);
    wrap_degrees((dz.atan2(dx).to_degrees()) as f32 - 90.0)
}

fn wrap_degrees(d: f32) -> f32 {
    let mut f = d % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

/// `Direction.fromRotation(yaw)`.
fn from_rotation(yaw: f32) -> Dir {
    Dir::from_horizontal(((f64::from(yaw) / 90.0 + 0.5).floor() as i32) & 3)
}

/// Decorates one chunk of a vanilla temple piece with box `piece_box`, laid out by `local` (the piece's own
/// `offsetPos`, a [`Frame::Facing`] on its box and facing).
pub fn decorate(c: &mut dyn Canvas, seed: i64, piece_box: &BBox, local: &Frame, layout: &Layout) {
    let boss = local.pos(layout.boss[0], layout.boss[1], layout.boss[2]);
    if !is_gorgon_temple(seed, piece_box) {
        return;
    }
    let faces = local.pos(layout.faces[0], layout.faces[1], layout.faces[2]);
    if c.contains(boss) {
        // `StructureBosses.placeMedusa`: worldgen can't see the difficulty, so it always leaves the marker, and
        // `entities::boss::structures` raises the Medusa from it when the world isn't on Peaceful.
        let mut nbt = place::mob_nbt("minecraft:marker", boss, yaw_toward(boss, faces), false);
        if let Nbt::Compound(entries) = &mut nbt {
            entries.retain(|(k, _)| k != "horizon:finalize");
        }
        place::tag(&mut nbt, "dndclasses.pending_boss");
        place::tag(&mut nbt, "dndclasses.pending_boss.medusa");
        c.entity(nbt);
    }

    let mut random = seeded(seed, piece_box, 0x57_47A7);
    let mut spots: Vec<[i32; 3]> = layout.statues.to_vec();
    JavaRandom::new(random.next_long()).shuffle(&mut spots);
    let count = MIN_STATUES + random.next_int_bound(MAX_STATUES - MIN_STATUES + 1);
    for s in spots.iter().take(count.max(0) as usize) {
        let pos = local.pos(s[0], s[1], s[2]);
        let kind = random.next_int_bound(if layout.husks { 4 } else { 3 });
        if c.contains(pos) && open(c, pos) {
            statue(c, pos, yaw_toward(pos, boss), kind, layout.husks);
        }
    }

    let mut remains: Vec<[i32; 3]> = layout.remains.to_vec();
    JavaRandom::new(random.next_long()).shuffle(&mut remains);
    let remains_count = 2 + random.next_int_bound(2);
    for r in remains.iter().take(remains_count as usize) {
        let pos = local.pos(r[0], r[1], r[2]);
        if c.contains(pos) && c.probe(pos).is_some_and(|p| p.air) {
            let facing = from_rotation(yaw_toward(pos, boss));
            c.set(pos, BlockSpec::new(PETRIFIED_REMAINS).facing(facing));
        }
    }
}

fn open(c: &mut dyn Canvas, pos: Pos) -> bool {
    let here = c.probe(pos).is_some_and(|p| p.air);
    here && c.probe([pos[0], pos[1] + 1, pos[2]]).is_some_and(|p| p.air)
}

/// An earlier visitor turned to stone: a zombie, a pillager, a zombie in iron armour or (desert) a husk,
/// facing her, indefinitely Petrified (persistent and silent: a statue).
fn statue(c: &mut dyn Canvas, pos: Pos, yaw: f32, kind: i32, husks: bool) {
    let id = match kind {
        1 => "minecraft:pillager",
        3 if husks => "minecraft:husk",
        _ => "minecraft:zombie",
    };
    // No finalizeSpawn: a zombie's could make a baby on a chicken. Gear by hand.
    let mut nbt = place::mob_nbt(id, pos, yaw, true);
    if let Nbt::Compound(entries) = &mut nbt {
        entries.retain(|(k, _)| k != "horizon:finalize");
    }
    let mut equipment = Nbt::compound();
    if kind == 1 {
        equipment.put("mainhand", item_stack("minecraft:crossbow", 1));
    } else if kind == 2 {
        equipment.put("head", item_stack("minecraft:iron_helmet", 1));
        equipment.put("chest", item_stack("minecraft:iron_chestplate", 1));
        equipment.put("legs", item_stack("minecraft:iron_leggings", 1));
        equipment.put("feet", item_stack("minecraft:iron_boots", 1));
        equipment.put("mainhand", item_stack("minecraft:iron_sword", 1));
    }
    nbt.put("equipment", equipment);
    place::tag(&mut nbt, STATUE_TAG);
    // `Conditions.preset(mob, PETRIFIED)`: an indefinite Petrified condition, read by `d20::conditions::CONDITIONS`.
    place::attach(
        &mut nbt,
        "conditions",
        Nbt::compound().with(
            "list",
            Nbt::List(vec![
                Nbt::compound()
                    .with("Id", Nbt::str("petrified"))
                    .with("Key", Nbt::str("preset"))
                    .with("Applied", Nbt::Long(0))
                    .with("Ends", Nbt::Long(-1)),
            ]),
        ),
    );
    c.entity(nbt);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::Recorder;

    #[test]
    fn about_one_in_three_temples_is_a_gorgon_temple() {
        let gorgons = (0..300)
            .filter(|i| {
                is_gorgon_temple(
                    1234,
                    &BBox::new([i * 400, 64, -i * 160], [i * 400 + 20, 80, 20]),
                )
            })
            .count();
        assert!((60..=140).contains(&gorgons), "{gorgons}");
    }

    #[test]
    fn a_gorgon_temple_gets_her_and_her_statues() {
        let seed = 99;
        let bbox = (0..)
            .map(|i| BBox::new([i * 512, 64, 0], [i * 512 + 20, 78, 20]))
            .find(|b| is_gorgon_temple(seed, b))
            .unwrap();
        let mut rec = Recorder::new(
            BBox::new([bbox.min[0] - 2, 0, -2], [bbox.max[0] + 2, 120, 22]),
            64,
        );
        let frame = Frame::Facing {
            bbox,
            facing: Dir::North,
        };
        decorate(&mut rec, seed, &bbox, &frame, &DESERT_PYRAMID);
        let medusa = rec
            .entities
            .iter()
            .filter(|e| {
                e.get("Tags")
                    .is_some_and(|t| format!("{t:?}").contains("pending_boss.medusa"))
            })
            .count();
        assert_eq!(medusa, 1);
        let statues = rec.entities.len() - 1;
        assert!((MIN_STATUES as usize..=MAX_STATUES as usize).contains(&statues));
        assert!(!rec.blocks.is_empty());
    }
}
