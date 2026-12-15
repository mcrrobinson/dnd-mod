//! The Drow Outpost structure (Java `DrowOutposts`, `DrowOutpostStructure`, `DrowOutpostPlanner`).
//!
//! The site is a cavern floor found with [`Rules::SETTLEMENT`] (between y -220 and -110, flat to 4 blocks over 16
//! of 25 points, with 12 blocks of air), kept [`CLEARANCE`] chunks from the rift landings. Keeping apart is
//! one-sided: the later settlements (the Duergar Holds, the Drow Spire) check the outposts; the outposts don't
//! check them back, or the checks would recurse.
//!
//! The layout, about 50 blocks across round the site's centre: the spider shrine in the middle, its back towards
//! the side farthest from the pen and the barracks; 3-5 towers on a ring 19-20 blocks out, doors facing the
//! shrine, platforms all at the cavern's headroom less 3 (10-13 up) so the web bridges between neighbours run
//! level, 1-2 of them lookouts; the captive pen 12 out between the first two towers and the barracks 14 out
//! between the next two; and under it all the grounds. Pieces go grounds first and bridges last: later pieces
//! build over earlier ones.

use super::barracks::{self, BarracksPiece};
use super::bridge::BridgePiece;
use super::common::{self, DREAD_WARD, Oriented, round, wrap_degrees};
use super::grounds::GroundsPiece;
use super::pen::{self, PenPiece};
use super::shrine::ShrinePiece;
use super::tower::{self, TowerPiece};
use crate::world::layout::canvas::{Pos, add};
use crate::world::layout::dir::Dir;
use crate::world::layout::random::JavaRandom;
use crate::world::layout::site::Site;
use crate::world::layout::{Piece, PieceData, Start, StructureDef};
use crate::world::underdark::site::{Floors, Found, Rules};
use std::f64::consts::PI;
use std::sync::Arc;

pub const DROW_OUTPOST: StructureDef = StructureDef {
    name: "drow_outpost",
    blocks: BLOCKS,
    locate,
    load,
};

/// Chunks kept clear of the rift landings.
pub const CLEARANCE: i32 = 10;

pub const TOWER_RING: i32 = 19;
pub const TOWER_RING_MAX: i32 = 20;
pub const PEN_RING: i32 = 12;
pub const BARRACKS_RING: i32 = 14;
pub const GROUNDS_RADIUS: i32 = 25;
pub const MIN_PLATFORM: i32 = 10;
pub const MAX_PLATFORM: i32 = 13;

/// Every block the outposts (and the Spire, which reuses their towers and bridges) place.
pub const BLOCKS: &[&str] = &[
    "minecraft:air",
    crate::world::underdark::piece::CHAIN,
    "minecraft:deepslate",
    "minecraft:deepslate_tiles",
    "minecraft:cobbled_deepslate",
    "minecraft:dripstone_block",
    "minecraft:pointed_dripstone",
    "minecraft:tuff",
    "minecraft:cobweb",
    "minecraft:iron_bars",
    "minecraft:crying_obsidian",
    "minecraft:chest",
    "minecraft:barrel",
    "minecraft:light_gray_bed",
    "minecraft:gold_block",
    "minecraft:bookshelf",
    "minecraft:lectern",
    "minecraft:spawner",
    super::FUNGAL_LOAM,
    super::FAERZRESS_STONE,
    super::BLUECAP,
    super::SPIDER_SIGIL_STONE,
    super::FAERIE_LANTERN,
    super::SPIDERSILK_BLOCK,
    super::SPIDERSILK_CARPET,
    super::SPIDERSILK_CURTAIN,
    super::WEB_BRIDGE,
    super::CHAIN_CAGE,
    super::TRAP_TRIGGER,
    super::DART_LAUNCHER,
    DREAD_WARD,
    common::LESSER_ARCANE_SEAL,
    "dndclasses:drowstone_bricks",
    "dndclasses:drowstone_brick_stairs",
    "dndclasses:drowstone_brick_slab",
    "dndclasses:drowstone_brick_wall",
    "dndclasses:drowstone_brick_pillar",
    "dndclasses:polished_faerzress",
    "dndclasses:polished_faerzress_stairs",
    "dndclasses:polished_faerzress_slab",
    "dndclasses:polished_faerzress_wall",
];

/// The outpost's own site check, without drawing randoms (what the Holds and the Spire ask of it).
pub fn site(site: &mut dyn Site) -> Option<Found> {
    if !common::underdark_generator(site) {
        return None; // not the Underdark's generator
    }
    let found = Floors::new(site).find(Rules::SETTLEMENT)?;
    if common::near_rift_landing(site, CLEARANCE) {
        return None;
    }
    Some(found)
}

/// Whether an outpost generates at this site's chunk.
pub fn generates(s: &mut dyn Site) -> bool {
    site(s).is_some()
}

/// The site check (Java `DrowOutpostStructure.getStructurePosition`).
fn locate(s: &mut dyn Site) -> Option<Start> {
    let found = site(s)?;
    let [x, y, z] = found.center;
    if !s.biome_ok(x, y, z) {
        return None;
    }
    let seed = s.next_long();
    Some(Start {
        pos: found.center,
        pieces: plan(&mut JavaRandom::new(seed), &found),
    })
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    Ok(match kind {
        "grounds" => Arc::new(GroundsPiece::load(f)?),
        "pen" => Arc::new(PenPiece {
            base: Oriented::load(f)?,
        }),
        "barracks" => Arc::new(BarracksPiece {
            base: Oriented::load(f)?,
        }),
        "shrine" => Arc::new(ShrinePiece {
            base: Oriented::load(f)?,
        }),
        "tower" => Arc::new(TowerPiece::load(f)?),
        "bridge" => Arc::new(BridgePiece::load(f)?),
        other => return Err(format!("unknown drow outpost piece {other}")),
    })
}

/// `DrowOutpostPlanner.plan`.
pub fn plan(random: &mut JavaRandom, site: &Found) -> Vec<Arc<dyn Piece>> {
    let center = site.center;
    let platform = (site.headroom - 3).clamp(MIN_PLATFORM, MAX_PLATFORM);
    let towers = 3 + random.next_int_bound(3);
    let n = towers as usize;
    let start = random.next_double() * PI * 2.0;
    let mut angles = vec![0.0; n];
    let mut spots = vec![[0; 3]; n];
    for i in 0..n {
        angles[i] =
            start + i as f64 * PI * 2.0 / f64::from(towers) + (random.next_double() - 0.5) * 0.3;
        let r = TOWER_RING + random.next_int_bound(TOWER_RING_MAX - TOWER_RING + 1);
        spots[i] = ring(center, angles[i], r);
    }
    let lookouts = 1 + random.next_int_bound(2);
    let first_lookout = random.next_int_bound(towers);
    let mage_tower = if random.next_boolean() {
        random.next_int_bound(towers)
    } else {
        -1
    };
    let pen_angle = mid(angles[0], angles[1]);
    let barracks_angle = mid(angles[1], angles[2]);
    let pen = ring(center, pen_angle, PEN_RING);
    let barracks = ring(center, barracks_angle, BARRACKS_RING);
    let pen_front = toward(pen, center);
    let barracks_front = toward(barracks, center);
    let shrine_front = shrine_front(pen_angle, barracks_angle);
    // Where the paths from the shrine lead: just outside each door.
    let mut entrances = vec![
        offset(pen, pen_front, pen::DEPTH + 2),
        offset(barracks, barracks_front, barracks::RADIUS + 2),
    ];
    let mut doors = vec![Dir::South; n];
    for i in 0..n {
        doors[i] = toward(spots[i], center);
        entrances.push(offset(spots[i], doors[i], tower::DOOR_OUT));
    }
    let mut pieces: Vec<Arc<dyn Piece>> = vec![
        Arc::new(GroundsPiece::new(center, random.next_long(), &entrances)),
        Arc::new(PenPiece::new(pen, pen_front, random.next_long())),
        Arc::new(BarracksPiece::new(
            barracks,
            barracks_front,
            random.next_long(),
        )),
        Arc::new(ShrinePiece::new(center, shrine_front, random.next_long())),
    ];
    for i in 0..n {
        let tip = (platform + 3 + random.next_int_bound(9)).clamp(14, 24);
        let lookout = (i as i32 - first_lookout).rem_euclid(towers) < lookouts;
        pieces.push(Arc::new(TowerPiece::new(
            spots[i],
            doors[i],
            random.next_long(),
            platform,
            tip,
            lookout,
            i as i32 == mage_tower,
        )));
    }
    for i in 0..n {
        pieces.push(Arc::new(BridgePiece::new(
            spots[i],
            spots[(i + 1) % n],
            platform,
            random.next_long(),
        )));
    }
    pieces
}

fn offset(p: Pos, d: Dir, n: i32) -> Pos {
    add(p, [d.dx() * n, 0, d.dz() * n])
}

/// The shrine's front: the reliquary niche behind the idol reaches 9 blocks back, so its back points the way (of
/// the four) farthest from both the pen and the barracks.
pub fn shrine_front(pen_angle: f64, barracks_angle: f64) -> Dir {
    let mut best = Dir::South;
    let mut best_gap = -1.0;
    for back in common::HORIZONTAL_NESW {
        let angle = f64::from(back.dz()).atan2(f64::from(back.dx()));
        let gap = apart(angle, pen_angle).min(apart(angle, barracks_angle));
        if gap > best_gap {
            best_gap = gap;
            best = back.opposite();
        }
    }
    best
}

/// How far apart two angles are, in radians (0 to pi).
pub fn apart(a: f64, b: f64) -> f64 {
    wrap_degrees((a - b).to_degrees()).to_radians().abs()
}

/// The spot `radius` blocks from `center` at `angle` (radians, 0 = east).
pub fn ring(center: Pos, angle: f64, radius: i32) -> Pos {
    add(
        center,
        [
            round(angle.cos() * f64::from(radius)),
            0,
            round(angle.sin() * f64::from(radius)),
        ],
    )
}

/// The angle halfway from `a` to `b` going the short way round.
pub fn mid(a: f64, b: f64) -> f64 {
    let d = wrap_degrees((b - a).to_degrees());
    a + d.to_radians() / 2.0
}

/// The horizontal direction nearest the way from `from` to `to`.
pub fn toward(from: Pos, to: Pos) -> Dir {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    if dx == 0 && dz == 0 {
        return Dir::South;
    }
    if dx.abs() > dz.abs() {
        if dx > 0 { Dir::East } else { Dir::West }
    } else if dz > 0 {
        Dir::South
    } else {
        Dir::North
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::world::layout::canvas::{BBox, Nbt, Recorder};
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;

    pub(crate) fn underdark_site(seed: i64) -> FlatSite {
        let mut site = FlatSite::new([0, 0], seed, -150);
        (site.min_y, site.max_y) = (-256, -65);
        site
    }

    fn outpost(seed: i64) -> Start {
        let mut site = underdark_site(seed);
        for cx in 0..60 {
            site.chunk = [cx, 5];
            if let Some(start) = locate(&mut site) {
                return start;
            }
        }
        panic!("no outpost site found");
    }

    #[test]
    fn builds_a_whole_outpost() {
        let start = outpost(1);
        let rec = testing::build_all(&start);
        testing::assert_declared(&DROW_OUTPOST, &rec);
        testing::assert_round_trip(&DROW_OUTPOST, &start);
        let towers = start.pieces.iter().filter(|p| p.kind() == "tower").count();
        assert!((3..=5).contains(&towers));
        assert_eq!(
            start.pieces.iter().filter(|p| p.kind() == "bridge").count(),
            towers
        );
        assert!(
            rec.block_entities
                .values()
                .any(|n| n.get("LootTable") == Some(&Nbt::str(super::super::SHRINE_LOOT)))
        );
        assert!(rec.names().contains(DREAD_WARD));
        let ids: Vec<_> = rec.entities.iter().filter_map(|e| e.get("id")).collect();
        assert!(ids.contains(&&Nbt::str(super::super::DROW_PRIESTESS)));
        assert!(
            ids.iter()
                .filter(|i| ***i == Nbt::str(super::super::DROW_WARRIOR))
                .count()
                >= towers
        );
    }

    #[test]
    fn same_seed_same_outpost_in_every_chunk() {
        let start = outpost(7);
        assert_chunks_match(&start);
    }

    #[test]
    fn needs_the_underdark() {
        let mut site = FlatSite::new([0, 0], 1, -150);
        (site.min_y, site.max_y) = (-64, 319);
        assert!(site_ok(&mut site).is_none());
    }

    fn site_ok(s: &mut dyn Site) -> Option<Found> {
        site(s)
    }

    /// Builds every piece chunk by chunk and checks it matches building them whole.
    pub(crate) fn assert_chunks_match(start: &Start) {
        let whole = testing::build_all(start);
        let area = whole.area;
        let mut merged = std::collections::HashMap::new();
        let mut entities = 0;
        let mut block_entities = 0;
        for cx in area.min[0].div_euclid(16)..=area.max[0].div_euclid(16) {
            for cz in area.min[2].div_euclid(16)..=area.max[2].div_euclid(16) {
                let chunk = BBox::new(
                    [
                        (cx * 16).max(area.min[0]),
                        area.min[1],
                        (cz * 16).max(area.min[2]),
                    ],
                    [
                        (cx * 16 + 15).min(area.max[0]),
                        area.max[1],
                        (cz * 16 + 15).min(area.max[2]),
                    ],
                );
                let mut rec = Recorder::new(chunk, start.pos[1]);
                for p in &start.pieces {
                    p.build(&mut rec);
                }
                entities += rec.entities.len();
                block_entities += rec.block_entities.len();
                merged.extend(rec.blocks);
            }
        }
        assert_eq!(merged, whole.blocks);
        assert_eq!(entities, whole.entities.len());
        assert_eq!(block_entities, whole.block_entities.len());
    }

    #[test]
    fn angles_match_java() {
        assert!((apart(0.0, PI) - PI).abs() < 1e-9);
        assert!((mid(0.1, 2.0 * PI - 0.1) - 0.0).abs() < 1e-9);
        assert_eq!(toward([0, 0, 0], [5, 0, -2]), Dir::East);
        assert_eq!(ring([0, 0, 0], 0.0, 19), [19, 0, 0]);
    }
}
