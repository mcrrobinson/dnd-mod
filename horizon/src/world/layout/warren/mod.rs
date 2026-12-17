//! Kobold warrens (Java `world/gen/warren`; docs/structures/kobold-warrens.md): a cave mouth in a cliff or steep
//! slope with a tunnel down to a den and the rooms round it, laid out in the warren's local frame (front, out of
//! the hill, towards +b; y = 0 the mouth floor):
//! ```text
//!   mouth (b 1..-6) - tunnel (12-18 long, down 1 in 3) - den (13 x 9, its middle D)
//!   round D:  shrine (west), nursery (east), workshop (back west), larder (back east),
//!             chief's room (straight back, behind a covered pit), guard hall (great warrens, front east)
//!   bolt-holes: den - shrine, larder - chief, tunnel - the hillside
//! ```
//! The warren law (theft from the hoard, broken egg clutches: Java `KoboldWarrenLaw`, in `entities::kobolds`) and
//! the kobolds' "at home" and bolt-hole lookups (`KoboldWarren`) are runtime behaviour.
// TODO(horizon-api): `KoboldWarrenLaw.protects` (the chief's hoard chest opened or smashed) needs the piece kind at a
// position (`KoboldWarren.pieceAt(.., WarrenChiefPiece.class)`), which `structures_at` can't answer; the egg clutch
// half is enforced (`entities::kobolds::egg_clutch_broken`), the hoard theft isn't.
// TODO(horizon-api): `KoboldWarren.contains`/`refuge` look up loaded structure starts and their pieces at runtime
// (`StructureAccessor.getStructureStarts`); no Horizon host call reads structure starts yet.

mod bolt_hole;
mod pieces;
pub mod traps;

use super::builder::Frame;
use super::burrow::{ANCIENT_LAIRS, COGSDEEPS, DRAGON_LAIRS, DWARVEN_FORTRESSES, ORC_STRONGHOLDS};
use super::canvas::Pos;
use super::dir::Dir;
use super::random::JavaRandom;
use super::site::{Columns, Site};
use super::spread;
use super::{Piece, PieceData, Start, StructureDef};
pub use bolt_hole::BoltHolePiece;
pub use pieces::{Room, WarrenPiece};
use std::sync::Arc;

pub const KOBOLD_WARREN: StructureDef = StructureDef {
    name: "kobold_warren",
    blocks: BLOCKS,
    locate,
    load,
};

pub const SEARCH: i32 = 16;
pub const STEP: i32 = 4;
pub const RISE: i32 = 10;
pub const RISE_DISTANCE: i32 = 10;
pub const ABOVE_SEA: i32 = 4;
/// How far in the hill must still stand over the den's ceiling (depth into the hill, blocks).
const COVER_DEPTHS: [i32; 3] = [20, 30, 40];
/// The hill over those spots must stand at least this far above the mouth floor.
const COVER: i32 = 2;
pub const GREAT_CHANCE_PERCENT: i32 = 20;
pub const ANCIENT_LAIR_CHUNKS: i32 = 12;
/// Chunks kept clear between a warren and other settlements and lairs.
pub const CLEARANCE: i32 = 4;
const KEEP_CLEAR: [&spread::RandomSpread; 6] = [
    &spread::GOBLIN_CAMPS,
    &DWARVEN_FORTRESSES,
    &COGSDEEPS,
    &spread::HOBBIT_VILLAGES,
    &ORC_STRONGHOLDS,
    &DRAGON_LAIRS,
];

pub const TUNNEL_MIN: i32 = 12;
pub const TUNNEL_MAX: i32 = 18;
/// The tunnel starts this far in from the mouth's front.
pub const TUNNEL_START: i32 = 7;
/// Longest the surface bolt-hole may run before it gives up on reaching daylight.
const SURFACE_HOLE_MAX: i32 = 48;

const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:stone",
    "minecraft:sandstone",
    "minecraft:red_sandstone",
    "minecraft:coarse_dirt",
    "minecraft:packed_mud",
    "minecraft:rooted_dirt",
    "minecraft:cobblestone",
    "minecraft:mossy_cobblestone",
    "minecraft:wall_torch",
    "minecraft:bone_block",
    "minecraft:skeleton_skull",
    "minecraft:red_wall_banner",
    "minecraft:campfire",
    "minecraft:hay_block",
    "minecraft:brown_carpet",
    "minecraft:red_carpet",
    "minecraft:red_terracotta",
    "minecraft:red_nether_bricks",
    "minecraft:magma_block",
    "minecraft:nether_brick_fence",
    "minecraft:red_candle",
    "minecraft:crafting_table",
    "minecraft:fletching_table",
    "minecraft:chest",
    "minecraft:barrel",
    "minecraft:tripwire_hook",
    "minecraft:cobweb",
    "minecraft:lantern",
    "minecraft:composter",
    "minecraft:brown_mushroom",
    "minecraft:gold_block",
    "minecraft:pointed_dripstone",
    "minecraft:ladder",
    "minecraft:sweet_berry_bush",
    "minecraft:dead_bush",
    "dndclasses:treasury_coin_pile",
    "dndclasses:dragon_tribute_bowl",
    "dndclasses:kobold_egg_clutch",
    "dndclasses:kobold_snare",
    "dndclasses:trap_trigger",
    "dndclasses:spike_trap",
    "dndclasses:kobold_tripline",
    "dndclasses:loose_ceiling",
    "dndclasses:dart_launcher",
    "dndclasses:crumbling_floor",
];

/// Where the mouth is cut, which way is into the hill, whether it's a great warren, and the slope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouth {
    pub pos: Pos,
    pub inward: Dir,
    pub great: bool,
    pub rise: i32,
}

/// The site check (Java `KoboldWarrenStructure.getStructurePosition`).
fn locate(site: &mut dyn Site) -> Option<Start> {
    let [chunk_x, chunk_z] = site.chunk();
    let seed = site.seed();
    let [cx, cz] = site.center();
    let min_y = site.sea_level() + ABOVE_SEA;
    let mut columns = Columns::new(site);
    if !any_biome_allowed(&mut columns, cx, cz) {
        return None;
    }
    if KEEP_CLEAR
        .iter()
        .any(|set| set.near(seed, chunk_x, chunk_z, CLEARANCE))
    {
        return None;
    }
    let found = find_site(&mut columns, cx, cz, min_y)?;
    let roll = columns.site().next_int_bound(100);
    // TODO(horizon-api): the Java counts only an Ancient's lair that really generates (`nearGenerating`); any
    // grid start of the set counts here.
    let great = roll < GREAT_CHANCE_PERCENT
        || ANCIENT_LAIRS.near(seed, chunk_x, chunk_z, ANCIENT_LAIR_CHUNKS);
    let mouth = Mouth { great, ..found };
    let piece_seed = columns.site().next_long();
    let desolate = columns.site().flag("desolate");
    Some(Start {
        pos: mouth.pos,
        pieces: plan(piece_seed, mouth, Some(&mut columns), desolate),
    })
}

/// Whether the middle or a corner of the search square is in an allowed biome.
fn any_biome_allowed(columns: &mut Columns, cx: i32, cz: i32) -> bool {
    columns.biome_allowed(cx, cz)
        || columns.biome_allowed(cx - SEARCH, cz - SEARCH)
        || columns.biome_allowed(cx + SEARCH, cz - SEARCH)
        || columns.biome_allowed(cx - SEARCH, cz + SEARCH)
        || columns.biome_allowed(cx + SEARCH, cz + SEARCH)
}

/// The best mouth site round x/z (Java `findSite`).
pub fn find_site(columns: &mut Columns, cx: i32, cz: i32, min_y: i32) -> Option<Mouth> {
    let mut best = None;
    let mut best_score = i32::MIN;
    for dx in (-SEARCH..=SEARCH).step_by(STEP as usize) {
        for dz in (-SEARCH..=SEARCH).step_by(STEP as usize) {
            let (x, z) = (cx + dx, cz + dz);
            if columns.water(x, z) {
                continue;
            }
            let y = columns.ground(x, z);
            if y < min_y {
                continue;
            }
            for inward in [Dir::North, Dir::East, Dir::South, Dir::West] {
                let (ox, oz) = (inward.dx(), inward.dz());
                let rise = columns.ground(x + ox * RISE_DISTANCE, z + oz * RISE_DISTANCE) - y;
                if rise < RISE {
                    continue;
                }
                // Open ground in front of the mouth, not a wall or water.
                let front = columns.ground(x - ox * 3, z - oz * 3);
                if front > y + 2 || columns.water(x - ox * 3, z - oz * 3) {
                    continue;
                }
                let cover = COVER_DEPTHS
                    .iter()
                    .map(|depth| columns.ground(x + ox * depth, z + oz * depth) - y)
                    .min()
                    .unwrap_or(i32::MAX);
                if cover < COVER {
                    continue;
                }
                let score = rise.min(30) + cover.min(20) - (dx.abs() + dz.abs()) / 4;
                if score > best_score && columns.biome_allowed(x, z) {
                    best_score = score;
                    best = Some(Mouth {
                        pos: [x, y, z],
                        inward,
                        great: false,
                        rise,
                    });
                }
            }
        }
    }
    best
}

/// The den's middle for a tunnel of `length`, in the mouth's local frame (a, y, b).
pub fn den_offset(length: i32) -> [i32; 3] {
    [0, -((length - 1) / 3), -(TUNNEL_START + 4 + length)]
}

/// Lays out the warren (Java `KoboldWarrenPlanner.plan`).
pub fn plan(
    seed: i64,
    mouth: Mouth,
    columns: Option<&mut Columns>,
    desolate: bool,
) -> Vec<Arc<dyn Piece>> {
    let mut random = JavaRandom::new(seed);
    let front = mouth.inward.opposite();
    let tier = if mouth.great { 2 } else { 1 };
    let length = TUNNEL_MIN + random.next_int_bound(TUNNEL_MAX - TUNNEL_MIN + 1);
    let d = den_offset(length);
    let den = Frame::oriented(mouth.pos, front).pos(d[0], d[1], d[2]);
    let mut pieces: Vec<Arc<dyn Piece>> = Vec::new();
    let room = |random: &mut JavaRandom, room: Room, center: Pos, extra: i32| -> Arc<dyn Piece> {
        Arc::new(WarrenPiece {
            room,
            center,
            front,
            seed: random.next_long(),
            tier,
            extra,
            desolate,
        })
    };
    pieces.push(room(
        &mut random,
        Room::Mouth,
        mouth.pos,
        i32::from(mouth.great),
    ));
    pieces.push(room(&mut random, Room::Tunnel, mouth.pos, length));
    // The den first: the rooms dig their corridors into its edge afterwards.
    pieces.push(room(
        &mut random,
        Room::Den,
        den,
        pieces::den_extra(false, mouth.great),
    ));
    if mouth.great {
        let guard = Frame::oriented(den, front).pos(pieces::GUARD_A, 0, pieces::GUARD_B);
        pieces.push(room(
            &mut random,
            Room::Den,
            guard,
            pieces::den_extra(true, true),
        ));
    }
    for r in [
        Room::Shrine,
        Room::Nursery,
        Room::Workshop,
        Room::Larder,
        Room::Chief,
    ] {
        pieces.push(room(&mut random, r, den, 0));
    }

    // Bolt-holes last, so nothing walls them up.
    let at = |a, y, b| Frame::oriented(den, front).pos(a, y, b);
    let shrine_hole: Vec<Pos> = (-10..=-5).rev().map(|a| at(a, 1, 3)).collect();
    pieces.push(Arc::new(BoltHolePiece::new(
        random.next_long(),
        shrine_hole,
        None,
    )));
    let mut chief_hole: Vec<Pos> = (-16..=-11).rev().map(|b| at(8, 1, b)).collect();
    chief_hole.push(at(7, 1, -16));
    chief_hole.push(at(6, 1, -16));
    pieces.push(Arc::new(BoltHolePiece::new(
        random.next_long(),
        chief_hole,
        None,
    )));
    if let Some(columns) = columns {
        let mut surface = Vec::new();
        let exit = surface_hole(columns, mouth.pos, front, &mut surface);
        if !surface.is_empty() {
            pieces.push(Arc::new(BoltHolePiece::new(
                random.next_long(),
                surface,
                exit,
            )));
        }
    }
    pieces
}

/// The bolt-hole from the tunnel's side (3 blocks in) up to the hillside: west and out by turns, one up every
/// second block, until it comes out above the ground. Returns the opening, or `None` if it ends blind.
fn surface_hole(
    columns: &mut Columns,
    mouth: Pos,
    front: Dir,
    cells: &mut Vec<Pos>,
) -> Option<Pos> {
    let frame = Frame::oriented(mouth, front);
    let (mut a, mut y, mut b) = (-2, 1, -(TUNNEL_START + 2));
    for i in 0..SURFACE_HOLE_MAX {
        let cell = frame.pos(a, y, b);
        if cell[1] > columns.ground(cell[0], cell[2]) {
            return Some(cell);
        }
        cells.push(cell);
        if i % 2 == 1 {
            // A step up: headroom over this cell so a kobold can hop up.
            cells.push([cell[0], cell[1] + 1, cell[2]]);
            y += 1;
        }
        if i < 2 || i % 2 == 0 {
            a -= 1;
        } else {
            b += 1;
        }
    }
    None
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    if kind == bolt_hole::KIND {
        return Ok(Arc::new(BoltHolePiece::load(f)?));
    }
    Ok(Arc::new(WarrenPiece::load(kind, f)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::{BBox, Nbt, Recorder};
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;
    use std::collections::HashMap;

    fn cliff_site(seed: i64) -> FlatSite {
        let mut site = FlatSite::new([0, 0], seed, 70);
        // A slope rising one block per block eastwards from x = 0.
        site.rise = |x, _| x.clamp(0, 60);
        site
    }

    fn start(seed: i64) -> Start {
        let mut site = cliff_site(seed);
        for cz in 0..400 {
            site.chunk = [0, cz * 2];
            if let Some(start) = locate(&mut site) {
                return start;
            }
        }
        panic!("no warren site found");
    }

    fn by_chunks(start: &Start) -> (HashMap<Pos, crate::world::layout::block::BlockSpec>, usize) {
        let whole = testing::build_all(start);
        let a = whole.area;
        let mut merged = HashMap::new();
        let mut entities = 0;
        for cx in a.min[0].div_euclid(16)..=a.max[0].div_euclid(16) {
            for cz in a.min[2].div_euclid(16)..=a.max[2].div_euclid(16) {
                let area = BBox::new(
                    [cx * 16, a.min[1], cz * 16],
                    [cx * 16 + 15, a.max[1], cz * 16 + 15],
                );
                let mut rec = Recorder::new(area, start.pos[1]);
                for p in &start.pieces {
                    p.build(&mut rec);
                }
                entities += rec.entities.len();
                merged.extend(rec.blocks);
            }
        }
        (merged, entities)
    }

    #[test]
    fn finds_a_mouth_in_the_cliff_facing_out() {
        let start = start(3);
        let mouth = start.pieces[0].bbox();
        assert!(mouth.contains(start.pos));
        // The slope rises to the east, so the warren digs east and the mouth faces west.
        let tunnel = start.pieces[1].bbox();
        assert!(tunnel.max[0] > start.pos[0]);
    }

    #[test]
    fn builds_a_whole_warren() {
        let start = start(4);
        let rec = testing::build_all(&start);
        testing::assert_declared(&KOBOLD_WARREN, &rec);
        testing::assert_round_trip(&KOBOLD_WARREN, &start);
        let hoard = rec
            .block_entities
            .values()
            .filter(|n| n.get("LootTable") == Some(&Nbt::str(pieces::HOARD)))
            .count();
        assert_eq!(hoard, 1);
        let traps = rec
            .block_entities
            .values()
            .filter(|n| n.get("id") == Some(&Nbt::str("dndclasses:trap_trigger")))
            .count();
        assert_eq!(traps, 4);
        assert!(
            rec.entities
                .iter()
                .any(|e| e.get("id") == Some(&Nbt::str("dndclasses:kobold_dragonshield")))
        );
    }

    #[test]
    fn great_warren_has_a_guard_hall() {
        let mouth = Mouth {
            pos: [0, 80, 0],
            inward: Dir::East,
            great: true,
            rise: 12,
        };
        let pieces = plan(77, mouth, None, false);
        let dens = pieces
            .iter()
            .filter(|p| p.kind() == Room::Den.kind())
            .count();
        assert_eq!(dens, 2);
        let start = Start {
            pos: mouth.pos,
            pieces,
        };
        testing::assert_round_trip(&KOBOLD_WARREN, &start);
    }

    #[test]
    fn same_warren_in_every_chunk() {
        let start = start(8);
        let whole = testing::build_all(&start);
        let (merged, entities) = by_chunks(&start);
        assert_eq!(merged, whole.blocks);
        assert_eq!(entities, whole.entities.len());
    }

    #[test]
    fn flat_ground_has_no_warren() {
        let mut site = FlatSite::new([0, 0], 1, 70);
        assert!((0..50).all(|cz| {
            site.chunk = [0, cz];
            locate(&mut site).is_none()
        }));
    }
}
