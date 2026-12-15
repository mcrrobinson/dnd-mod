use super::*;
use crate::world::layout::canvas::{BBox, Nbt, Recorder};
use crate::world::layout::site::FlatSite;
use crate::world::layout::testing;

fn village(seed: i64) -> Start {
    let mut site = FlatSite::new([5, 5], seed, 70);
    locate(&mut site).expect("flat dry ground is a good village site")
}

#[test]
fn every_block_is_declared() {
    let mut missing = std::collections::BTreeSet::new();
    for seed in 0..40 {
        let start = village(seed);
        let rec = testing::build_all(&start);
        for name in rec.names() {
            if !HOBBIT_VILLAGE.blocks.contains(&name) {
                missing.insert(name);
            }
        }
    }
    assert!(missing.is_empty(), "undeclared blocks: {missing:?}");
}

#[test]
fn builds_a_whole_village() {
    let start = village(1);
    let rec = testing::build_all(&start);
    testing::assert_round_trip(&HOBBIT_VILLAGE, &start);
    let kinds: Vec<_> = start.pieces.iter().map(|p| p.kind()).collect();
    assert_eq!(kinds[0], "hobbit_village_grounds");
    assert!(kinds.contains(&"hobbit_village_green"));
    assert!(kinds.contains(&"hobbit_inn"));
    assert!(kinds.iter().filter(|k| **k == "hobbit_smial").count() >= 2);
    assert!(kinds.contains(&"hobbit_path"));
    // The inn's innkeeper and the elder are there.
    let has = |id: &str| {
        rec.entities
            .iter()
            .any(|e| e.get("id") == Some(&Nbt::str(id)))
    };
    assert!(has("dndclasses:innkeeper"));
    assert!(rec.entities.iter().any(
        |e| matches!(e.get("Tags"), Some(Nbt::List(t)) if t.contains(&Nbt::str(hobbit::ELDER_TAG)))
    ));
    assert!(
        rec.block_entities
            .values()
            .any(|n| n.get("LootTable") == Some(&Nbt::str(hobbit::ALE)))
    );
}

#[test]
fn same_seed_same_village_in_every_chunk() {
    let start = village(11);
    let whole = testing::build_all(&start);
    let area = whole.area;
    let mut merged = std::collections::HashMap::new();
    let mut entities = 0;
    for cx in area.min[0].div_euclid(16)..=area.max[0].div_euclid(16) {
        for cz in area.min[2].div_euclid(16)..=area.max[2].div_euclid(16) {
            let chunk = BBox::new(
                [cx * 16, area.min[1], cz * 16],
                [cx * 16 + 15, area.max[1], cz * 16 + 15],
            );
            let mut rec = Recorder::new(chunk, start.pos[1]);
            for p in &start.pieces {
                if p.bbox().intersects(&BBox::new(
                    [chunk.min[0], i32::MIN, chunk.min[2]],
                    [chunk.max[0], i32::MAX, chunk.max[2]],
                )) {
                    p.build(&mut rec);
                }
            }
            entities += rec.entities.len();
            merged.extend(rec.blocks);
        }
    }
    assert_eq!(merged.len(), whole.blocks.len());
    assert_eq!(merged, whole.blocks);
    assert_eq!(entities, whole.entities.len());
}

#[test]
fn desolate_village_has_no_one_in_it() {
    let start = village(4);
    let mut rec = testing::build_all(&start);
    assert!(!rec.entities.is_empty());
    rec.entities.clear();
    for p in &start.pieces {
        let mut f = PieceData::default();
        p.save(&mut f);
        f.int("Desolate", 1);
        let p = load(p.kind(), &f).expect("loads");
        p.build(&mut rec);
    }
    assert!(rec.entities.is_empty());
}

#[test]
fn wet_ground_is_refused() {
    let mut site = FlatSite::new([5, 5], 1, 70);
    site.water = |x, _| x % 3 == 0;
    assert!(locate(&mut site).is_none());
}

#[test]
fn smial_door_is_its_entrance() {
    let start = village(2);
    for p in &start.pieces {
        if p.kind() == "hobbit_smial" {
            let mut f = PieceData::default();
            p.save(&mut f);
            let h = hobbit::load(Kind::Smial, &f).unwrap();
            let x = h.entrance_x();
            assert!(x > 10 && x < h.width() - 10);
        }
    }
}
