use super::*;
use crate::world::layout::canvas::Recorder;
use crate::world::layout::site::FlatSite;
use crate::world::layout::testing;

/// A temple on a mountain side rising a block every two to the east.
fn temple(seed: i64) -> Start {
    let mut site = FlatSite::new([0, 0], seed, 70);
    site.rise = |x, _| x.div_euclid(2);
    for cz in 0..60 {
        site.chunk = [0, cz];
        // A flat test site grows no lairs, so any lair grid slot near counts.
        let grid = |s: &mut dyn Site| {
            let [cx, cz] = s.chunk();
            terrain::lair_near(s.seed(), cx, cz)
        };
        if let Some(start) = locate_near(&mut site, grid) {
            return start;
        }
    }
    panic!("no temple site found");
}

#[test]
fn plans_every_piece_climbing_the_slope() {
    let start = temple(11);
    assert_eq!(start.pieces.len(), 10);
    let kinds: Vec<_> = start.pieces.iter().map(|p| p.kind()).collect();
    assert_eq!(kinds[0], "dragon_temple_slope");
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == "dragon_temple_statue")
            .count(),
        3
    );
    testing::assert_round_trip(&DRAGON_TEMPLE, &start);
}

#[test]
fn builds_a_whole_temple() {
    let start = temple(11);
    let rec = testing::build_all(&start);
    testing::assert_declared(&DRAGON_TEMPLE, &rec);
    // The three altars' tops, and one reliquary.
    let names = rec.names();
    for top in [
        "minecraft:campfire",
        "minecraft:soul_campfire",
        "minecraft:lightning_rod",
    ] {
        assert!(names.contains(top), "{top}");
    }
    let reliquaries = rec
        .block_entities
        .values()
        .filter(|n| n.get("LootTable") == Some(&Nbt::str(RELIQUARY)))
        .count();
    assert_eq!(reliquaries, 1);
    // 5 to 7 Templars and the Elder (the Java doc's count), but not all if a spot fell outside.
    let dragonborn = rec
        .entities
        .iter()
        .filter(
            |e| matches!(e.get("id"), Some(Nbt::Str(s)) if s.starts_with("dndclasses:dragonborn")),
        )
        .count();
    assert!((6..=8).contains(&dragonborn), "{dragonborn}");
    assert_eq!(
        rec.entities
            .iter()
            .filter(|e| e.get("id") == Some(&Nbt::str("minecraft:armor_stand")))
            .count(),
        3
    );
}

#[test]
fn same_seed_same_temple_in_every_chunk() {
    let start = temple(5);
    let whole = testing::build_all(&start);
    let mut merged = std::collections::HashMap::new();
    let mut entities = 0;
    let area = whole.area;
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
            merged.extend(rec.blocks);
        }
    }
    assert_eq!(merged, whole.blocks);
    assert_eq!(entities, whole.entities.len());
}

#[test]
fn flat_ground_has_no_site() {
    let mut site = FlatSite::new([0, 0], 3, 70);
    assert!((0..30).all(|cz| {
        site.chunk = [0, cz];
        locate(&mut site).is_none()
    }));
}

#[test]
fn hash_is_stable_and_position_sensitive() {
    let h = hash(1, 2, 3, 42);
    assert_eq!(hash(1, 2, 3, 42), h);
    assert_ne!(hash(1, 2, 4, 42), h);
}
