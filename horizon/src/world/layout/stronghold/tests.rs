use super::*;
use crate::world::layout::canvas::Recorder;
use crate::world::layout::site::FlatSite;
use crate::world::layout::testing;

fn hold(seed: i64) -> Start {
    locate(&mut FlatSite::new([4, -2], seed, 70)).expect("flat ground takes a hold")
}

#[test]
fn builds_a_whole_hold() {
    let start = hold(2);
    assert_eq!(start.pieces.len(), 8);
    let rec = testing::build_all(&start);
    testing::assert_declared(&ORC_STRONGHOLD, &rec);
    testing::assert_round_trip(&ORC_STRONGHOLD, &start);
    let count = |id: &str| {
        rec.entities
            .iter()
            .filter(|e| e.get("id") == Some(&Nbt::str(id)))
            .count()
    };
    assert!((6..=9).contains(&count("dndclasses:orc_warrior")));
    assert_eq!(count("dndclasses:orc_war_chief"), 1);
    assert_eq!(count("dndclasses:orc_archer"), 2);
    assert_eq!(count("dndclasses:orc_quartermaster"), 1);
    let hoards = rec
        .block_entities
        .values()
        .filter(|n| n.get("LootTable") == Some(&Nbt::str(HOARD_LOOT)))
        .count();
    assert_eq!(hoards, 1);
    // Every orc knows its hold.
    let key = chunk_key([4, -2]);
    for e in rec
        .entities
        .iter()
        .filter(|e| e.get("id") != Some(&Nbt::str("minecraft:item_frame")))
    {
        let home = e
            .get("horizon:attachments")
            .and_then(|a| a.get("dndclasses"))
            .and_then(|d| d.get("orc_home"));
        assert_eq!(
            home.and_then(|h| h.get("value"))
                .and_then(|v| v.get("hold")),
            Some(&Nbt::Long(key))
        );
    }
}

#[test]
fn same_hold_built_chunk_by_chunk() {
    let start = hold(17);
    let whole = testing::build_all(&start);
    let mut area = start.pieces[0].bbox();
    for p in &start.pieces {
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
            let mut rec = Recorder::new(chunk, start.pos[1]);
            for p in &start.pieces {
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
fn hilly_ground_is_refused() {
    let mut site = FlatSite::new([0, 0], 1, 70);
    site.rise = |x, z| ((x * 7 + z * 3).rem_euclid(13)) * 2;
    assert!(locate(&mut site).is_none());
}

#[test]
fn desolate_hold_has_no_orcs() {
    let start = hold(4);
    let pieces: Vec<Arc<dyn Piece>> = start
        .pieces
        .iter()
        .map(|p| {
            let mut f = PieceData::default();
            p.save(&mut f);
            f.int("Desolate", 1);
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
fn facing_matches_vanilla_ties() {
    assert_eq!(get_facing(1.0, 0.0, 1.0), Dir::South);
    assert_eq!(get_facing(-1.0, 0.0, -1.0), Dir::North);
    assert_eq!(get_facing(0.0, 0.0, 0.0), Dir::North);
    assert_eq!(get_facing(3.0, 0.0, -1.0), Dir::East);
}
