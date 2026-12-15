use super::*;
use crate::world::layout::canvas::Recorder;
use crate::world::layout::site::FlatSite;
use crate::world::layout::testing;

/// A valley floor at y 70 with a mountain rising steeply to the east of x = 12.
fn mountain_site(seed: i64) -> FlatSite {
    let mut site = FlatSite::new([0, 0], seed, 70);
    site.rise = |x, _| if x > 12 { ((x - 12) * 2).min(60) } else { 0 };
    site
}

fn fortress(seed: i64) -> Start {
    locate(&mut mountain_site(seed)).expect("a fortress site under the mountain")
}

#[test]
fn finds_a_gate_facing_the_mountain() {
    let start = fortress(5);
    let gate = start.pieces[0].bbox();
    // The gate looks out west, so the fortress runs east into the rock.
    let mut pieces = PieceData::default();
    start.pieces[0].save(&mut pieces);
    assert_eq!(pieces.get_int("Facing").unwrap(), Dir::East.horizontal());
    assert!(gate.min[0] >= start.pos[0]);
    // Gate, hall, throne, treasury, a corridor and room per exit, cladding.
    let exits = start.pieces.len() - 5;
    assert!(exits == 8 || exits == 12, "{exits}");
}

#[test]
fn flat_ground_has_no_site() {
    assert!(locate(&mut FlatSite::new([0, 0], 1, 70)).is_none());
}

#[test]
fn builds_a_whole_fortress() {
    let start = fortress(11);
    let rec = testing::build_all(&start);
    testing::assert_declared(&DWARVEN_FORTRESS, &rec);
    testing::assert_round_trip(&DWARVEN_FORTRESS, &start);
    let treasury_chests = rec
        .block_entities
        .values()
        .filter(|n| n.get("LootTable") == Some(&Nbt::str(TREASURY)))
        .count();
    let mimics = rec
        .entities
        .iter()
        .filter(|e| e.get("id") == Some(&Nbt::str("dndclasses:mimic")))
        .count();
    assert!(treasury_chests + mimics >= 4);
    assert!(
        rec.entities
            .iter()
            .any(|e| e.get("id") == Some(&Nbt::str("dndclasses:mountain_dwarf")))
    );
    assert!(rec.names().contains("dndclasses:clan_crest"));
}

#[test]
fn every_room_kind_builds_and_round_trips() {
    for room in Room::ALL {
        let bbox = box_from(
            [0, 64, 0],
            Dir::West,
            room.size().0,
            room.size().1,
            room.size().2.max(31),
        );
        let piece = FortressPiece {
            room,
            bbox,
            facing: Dir::West,
            seed: 3,
            desolate: false,
        };
        let mut rec = Recorder::new(BBox::new([-80, 0, -80], [80, 120, 80]), 63);
        piece.build(&mut rec);
        assert!(!rec.blocks.is_empty(), "{room:?}");
        for name in rec.names() {
            assert!(BLOCKS.contains(&name), "{room:?} places undeclared {name}");
        }
    }
}

#[test]
fn rooms_are_the_same_built_chunk_by_chunk() {
    let start = fortress(23);
    let rooms: Vec<_> = start
        .pieces
        .iter()
        .filter(|p| p.kind() != "cladding")
        .cloned()
        .collect();
    let rooms = Start {
        pos: start.pos,
        pieces: rooms,
    };
    let whole = testing::build_all(&rooms);
    let mut area = rooms.pieces[0].bbox();
    for p in &rooms.pieces {
        area.encapsulate(&p.bbox());
    }
    let mut merged = std::collections::HashMap::new();
    let mut entities = 0;
    for cx in area.min[0].div_euclid(16)..=area.max[0].div_euclid(16) {
        for cz in area.min[2].div_euclid(16)..=area.max[2].div_euclid(16) {
            let chunk = BBox::new(
                [cx * 16, whole.area.min[1], cz * 16],
                [cx * 16 + 15, whole.area.max[1], cz * 16 + 15],
            );
            let mut rec = Recorder::new(chunk, rooms.pos[1]);
            for p in &rooms.pieces {
                p.build(&mut rec);
            }
            entities += rec.entities.len();
            merged.extend(rec.blocks);
        }
    }
    assert_eq!(merged, whole.blocks);
    assert_eq!(entities, whole.entities.len());
}

#[test]
fn desolate_fortress_has_no_dwarves() {
    let mut site = mountain_site(9);
    let start = locate(&mut site).unwrap();
    let pieces: Vec<Arc<dyn Piece>> = start
        .pieces
        .iter()
        .map(|p| {
            let mut f = PieceData::default();
            p.save(&mut f);
            if p.kind() != "cladding" {
                f.int("Desolate", 1);
            }
            load(p.kind(), &f).unwrap()
        })
        .collect();
    let rec = testing::build_all(&Start {
        pos: start.pos,
        pieces,
    });
    assert!(rec.entities.is_empty());
}

#[test]
fn hash_matches_minecraft() {
    // MathHelper.hashCode(0, 0, 0) = 0; small inputs computed by hand from the Java formula.
    assert_eq!(mc_hash(0, 0, 0), 0);
    let l: i64 = 3_129_871;
    assert_eq!(
        mc_hash(1, 0, 0),
        l.wrapping_mul(l)
            .wrapping_mul(42_317_861)
            .wrapping_add(l * 11)
            >> 16
    );
}
