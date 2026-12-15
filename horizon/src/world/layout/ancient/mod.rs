//! Ancient dragons' lairs (Java `world/gen/ancient`): a volcanic caldera raised on a rise or mesa, with the hoard
//! hall under it. One structure type, `dndclasses:ancient_lair`, whose `color` config picks the dragon (only the
//! Red's lair exists: `ancient_red_lair` in the `ancient_lairs` set, spacing 32, separation 12).
//!
//! Not ported here (runtime, not worldgen): `AncientLairs` (the slain state is `entities::dragons`'; the tremor
//! dust isn't ported), `AncientLairGuards` (raising kobolds at the guard post markers) and `AncientHoardLaw` (it
//! would call `entities::dragons::ancient::wake_for_hoard`).

mod caldera;
mod hall;
mod layout;

use super::canvas::{Canvas, Nbt, Pos, Probe};
use super::lair::{self, DRAGON_LAIRS, FROST_LAIRS};
use super::site::{self, Columns, Site};
pub use super::spread::{ANCIENT_LAIRS, DRAGON_TEMPLES, ORC_STRONGHOLDS};
use super::{Piece, PieceData, Start, StructureDef};
use caldera::CalderaPiece;
use hall::HoardHallPiece;
use layout::{BASE_RADIUS, CRATER_DEPTH, FLOOR_RADIUS, Layout, RISE, color_of};
use std::sync::Arc;

pub const ANCIENT_LAIR: StructureDef = StructureDef {
    name: "ancient_lair",
    blocks: BLOCKS,
    locate,
    load,
};

const BLOCKS: &[&str] = &[
    "dndclasses:crumbling_floor",
    "dndclasses:dart_launcher",
    "dndclasses:red_scale_pile",
    "dndclasses:trap_trigger",
    "dndclasses:treasury_coin_pile",
    "minecraft:air",
    "minecraft:amethyst_cluster",
    "minecraft:barrel",
    "minecraft:basalt",
    "minecraft:blackstone",
    "minecraft:bone_block",
    "minecraft:chest",
    "minecraft:chiseled_polished_blackstone",
    "minecraft:cobweb",
    "minecraft:cracked_polished_blackstone_bricks",
    "minecraft:crafting_table",
    "minecraft:crying_obsidian",
    "minecraft:diamond_block",
    "minecraft:dispenser",
    "minecraft:emerald_block",
    "minecraft:fletching_table",
    "minecraft:gilded_blackstone",
    "minecraft:gold_block",
    "minecraft:hay_block",
    "minecraft:iron_chain",
    "minecraft:ladder",
    "minecraft:lantern",
    "minecraft:lava",
    "minecraft:magma_block",
    "minecraft:obsidian",
    "minecraft:pointed_dripstone",
    "minecraft:polished_basalt",
    "minecraft:polished_blackstone",
    "minecraft:polished_blackstone_brick_stairs",
    "minecraft:polished_blackstone_bricks",
    "minecraft:polished_blackstone_wall",
    "minecraft:raw_gold_block",
    "minecraft:skeleton_skull",
    "minecraft:smooth_basalt",
    "minecraft:stonecutter",
    "minecraft:tuff",
];

/// How far from the chunk's middle allowed land is looked for (the pieces must stay within 8 chunks of it).
const BIOME_SEARCH: i32 = 48;
const SEARCH: i32 = 20;
const STEP: i32 = 4;
const MIN_HEIGHT: i32 = 20;
const MIN_DROP: i32 = 6;
const CLEARANCE: i32 = 10;
const RING_SAMPLES: i32 = 16;

/// Java `AncientLairStructure.getStructurePosition`.
fn locate(site: &mut dyn Site) -> Option<Start> {
    let color = color_of(site.text("color").as_deref().unwrap_or("red"));
    let [ccx, ccz] = site.center();
    let sea_level = site.sea_level();
    let mut columns = Columns::new(site);
    // The allowed land nearest the chunk's middle, within a few chunks.
    let (mut near_x, mut near_z, mut nearest) = (0, 0, i32::MAX);
    let mut dx = -BIOME_SEARCH;
    while dx <= BIOME_SEARCH {
        let mut dz = -BIOME_SEARCH;
        while dz <= BIOME_SEARCH {
            let distance = dx * dx + dz * dz;
            if distance < nearest && columns.biome_allowed(ccx + dx, ccz + dz) {
                nearest = distance;
                near_x = ccx + dx;
                near_z = ccz + dz;
            }
            dz += 16;
        }
        dx += 16;
    }
    if nearest == i32::MAX {
        return None;
    }
    // The highest ground round there...
    let (mut best_x, mut best_z, mut top) = (0, 0, i32::MIN);
    let mut dx = -SEARCH;
    while dx <= SEARCH {
        let mut dz = -SEARCH;
        while dz <= SEARCH {
            let (x, z) = (near_x + dx, near_z + dz);
            let y = columns.ground(x, z);
            if y > top {
                top = y;
                best_x = x;
                best_z = z;
            }
            dz += STEP;
        }
        dx += STEP;
    }
    if top < sea_level + MIN_HEIGHT {
        return None;
    }
    if columns.water(best_x, best_z) || !columns.biome_allowed(best_x, best_z) {
        return None;
    }
    // ...on a rise: the ground round the cone's foot falls away, and it's all dry land.
    let mut sum = 0;
    for i in 0..RING_SAMPLES {
        let angle = std::f64::consts::PI * 2.0 * f64::from(i) / f64::from(RING_SAMPLES);
        let x = best_x + (angle.cos() * f64::from(BASE_RADIUS)).round() as i32;
        let z = best_z + (angle.sin() * f64::from(BASE_RADIUS)).round() as i32;
        if columns.water(x, z) {
            return None;
        }
        sum += columns.ground(x, z);
        let mx = best_x + (angle.cos() * f64::from(FLOOR_RADIUS)).round() as i32;
        let mz = best_z + (angle.sin() * f64::from(FLOOR_RADIUS)).round() as i32;
        if columns.water(mx, mz) {
            return None;
        }
    }
    // Java Math.round(float): floor(x + 0.5).
    let base = (sum as f32 / RING_SAMPLES as f32 + 0.5).floor() as i32;
    if top - base < MIN_DROP {
        return None;
    }
    // The mouth opens on the lowest side.
    let (mut front, mut lowest) = (super::dir::Dir::North, i32::MAX);
    for i in 0..4 {
        let direction = super::dir::Dir::from_horizontal(i);
        let right = direction.cw();
        let mut height = 0;
        for s in -1..=1 {
            let x = best_x + direction.dx() * BASE_RADIUS + right.dx() * s * 8;
            let z = best_z + direction.dz() * BASE_RADIUS + right.dz() * s * 8;
            height += columns.ground(x, z);
        }
        if height < lowest {
            lowest = height;
            front = direction;
        }
    }
    drop(columns);
    if near_other_structure(site) {
        return None;
    }
    let rim = (base + RISE).max(top + 2);
    let center = [best_x, rim - CRATER_DEPTH, best_z];
    let layout = Layout {
        color,
        center,
        base,
        front,
        seed: site.next_long(),
    };
    Some(Start {
        pos: center,
        pieces: vec![
            Arc::new(CalderaPiece::new(layout)),
            Arc::new(HoardHallPiece { layout }),
        ],
    })
}

/// Whether an orc stronghold, dragon or frost lair, dwarven fortress or dragon temple really starts within
/// `CLEARANCE` chunks. The Java checked this before choosing the front, which only reads heights: same result.
fn near_other_structure(site: &mut dyn Site) -> bool {
    use crate::world::layout::{fortress, spread, stronghold, temple};
    site::near_generating(site, &DRAGON_LAIRS, CLEARANCE, lair::locate_storm).is_some()
        || site::near_generating(site, &FROST_LAIRS, CLEARANCE, lair::locate_frost).is_some()
        || site::near_generating(
            site,
            &spread::ORC_STRONGHOLDS,
            CLEARANCE,
            stronghold::locate,
        )
        .is_some()
        || site::near_generating(
            site,
            &spread::DWARVEN_FORTRESSES,
            CLEARANCE,
            fortress::locate,
        )
        .is_some()
        || site::near_generating(site, &spread::DRAGON_TEMPLES, CLEARANCE, temple::locate).is_some()
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    let layout = Layout::load(f)?;
    match kind {
        "caldera" => Ok(Arc::new(CalderaPiece::new(layout))),
        "hoard_hall" => Ok(Arc::new(HoardHallPiece { layout })),
        _ => Err(format!("unknown ancient lair piece {kind}")),
    }
}

/// Ground for the caldera to build on: a solid full block that isn't a tree.
pub(super) fn is_terrain(p: &Probe) -> bool {
    let n = p.name.as_str();
    p.solid
        && !p.leaves
        && !n.ends_with("_log")
        && !n.ends_with("_wood")
        && !n.ends_with("_stem")
        && !n.ends_with("_hyphae")
}

/// A kobold guard post (Java `AncientLairGuards.placePost`): a marker the lair's guards are raised at.
// TODO(port): `AncientLairGuards`' runtime, which raises kobolds at markers tagged
// `dndclasses.lair_guard_post`, reading `data: {Role, Lair: {X, Y, Z}}`.
pub(super) fn guard_post(c: &mut dyn Canvas, at: Pos, role: &str, lair: Pos) {
    if !c.contains(at) {
        return;
    }
    let nbt = Nbt::compound()
        .with("id", Nbt::str("minecraft:marker"))
        .with(
            "Pos",
            Nbt::List(vec![
                Nbt::Double(f64::from(at[0]) + 0.5),
                Nbt::Double(f64::from(at[1])),
                Nbt::Double(f64::from(at[2]) + 0.5),
            ]),
        )
        .with(
            "Tags",
            Nbt::List(vec![Nbt::str("dndclasses.lair_guard_post")]),
        )
        .with(
            "data",
            Nbt::compound().with("Role", Nbt::str(role)).with(
                "Lair",
                Nbt::compound()
                    .with("X", Nbt::Int(lair[0]))
                    .with("Y", Nbt::Int(lair[1]))
                    .with("Z", Nbt::Int(lair[2])),
            ),
        );
    c.entity(nbt);
}

#[cfg(test)]
mod tests {
    use super::super::canvas::{BBox, Recorder};
    use super::super::dir::Dir;
    use super::super::testing::{assert_declared, assert_round_trip, build_all};
    use super::*;

    fn start(front: Dir) -> Start {
        let layout = Layout {
            color: "red",
            center: [100, 120, -40],
            base: 90,
            front,
            seed: 0x5EED_1234_5678,
        };
        Start {
            pos: layout.center,
            pieces: vec![
                Arc::new(CalderaPiece::new(layout)),
                Arc::new(HoardHallPiece { layout }),
            ],
        }
    }

    #[test]
    fn builds_a_whole_lair() {
        for front in [Dir::North, Dir::East] {
            let start = start(front);
            let rec = build_all(&start);
            assert_declared(&ANCIENT_LAIR, &rec);
            assert_round_trip(&ANCIENT_LAIR, &start);
            let chests = rec
                .block_entities
                .values()
                .filter(|n| n.get("LootTable").is_some())
                .count();
            assert_eq!(
                chests, 6,
                "four hoard chests, the coffer and the workshop chest"
            );
            let posts = rec
                .entities
                .iter()
                .filter(|n| format!("{n:?}").contains("dndclasses.lair_guard_post"))
                .count();
            assert!(posts >= 6, "barracks and stair-foot posts at least");
            let bosses = rec
                .entities
                .iter()
                .filter(|n| format!("{n:?}").contains("pending_boss.ancient.red"))
                .count();
            assert_eq!(bosses, 1);
            assert!(rec.names().contains("dndclasses:trap_trigger"));
        }
    }

    #[test]
    fn same_lair_in_every_chunk() {
        let start = start(Dir::West);
        let whole = build_all(&start);
        let mut merged = std::collections::HashMap::new();
        let mut entities = 0;
        let bbox = whole.area;
        for cx in bbox.min[0].div_euclid(16)..=bbox.max[0].div_euclid(16) {
            for cz in bbox.min[2].div_euclid(16)..=bbox.max[2].div_euclid(16) {
                let area = BBox::new(
                    [cx * 16, bbox.min[1], cz * 16],
                    [cx * 16 + 15, bbox.max[1], cz * 16 + 15],
                );
                let mut rec = Recorder::new(area, start.pos[1]);
                for p in &start.pieces {
                    p.build(&mut rec);
                }
                entities += rec.entities.len();
                merged.extend(rec.blocks.into_iter().filter(|(p, _)| bbox.contains(*p)));
            }
        }
        assert_eq!(merged, whole.blocks);
        assert_eq!(entities, whole.entities.len());
    }
}
