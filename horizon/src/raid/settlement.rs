//! A place goblins raid (Java `Settlement`): a hobbit village, a dwarven fortress, an elven enclave, a dragon
//! temple, or (for `/goblinraid start here`) just a spot in the world.
//!
//! TODO(horizon-api): `structures_at` reports neither a structure start's box, its pieces nor its start chunk.
//! The settlement's box is found by probing `structures_at` on a grid round the player (8-block steps), its key
//! is the start chunk `find_nearest_structure` reports, and the rally point is the box's centre on the ground
//! (the Java uses the village green, the fortress gate's terrace, the Moonwell's rim or the temple courtyard,
//! and marches a fortress or temple raid in from the gate side). Buildings are sampled from the whole box.

use mod_api::{LevelRef, ServerHost, StructureSearch};

use crate::dungeon::state::BlockBox;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Village,
    Fortress,
    Enclave,
    Temple,
    Wilds,
}

impl Kind {
    pub const SETTLEMENTS: [Kind; 4] = [Kind::Village, Kind::Fortress, Kind::Enclave, Kind::Temple];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Village => "hobbit_village",
            Kind::Fortress => "dwarven_fortress",
            Kind::Enclave => "elven_enclave",
            Kind::Temple => "dragon_temple",
            Kind::Wilds => "wilds",
        }
    }

    pub fn structure(self) -> String {
        format!("dndclasses:{}", self.id())
    }

    pub fn by_id(id: &str) -> Kind {
        Self::SETTLEMENTS
            .into_iter()
            .find(|k| k.id() == id)
            .unwrap_or(Kind::Wilds)
    }

    fn by_structure(id: &str) -> Option<Kind> {
        Self::SETTLEMENTS.into_iter().find(|k| k.structure() == id)
    }

    /// Translation key of the settlement's name, e.g. "the hobbit village".
    pub fn name_key(self) -> String {
        format!("raid.dndclasses.goblin.place.{}", self.id())
    }

    /// The settlement's fighting folk, sent at the raiders (none at a hobbit village or in the wilds).
    pub fn fighters(self) -> Option<&'static str> {
        match self {
            Kind::Fortress => Some("dndclasses:mountain_dwarf"),
            Kind::Enclave => Some("dndclasses:elf_warden"),
            Kind::Temple => Some("dndclasses:dragonborn_templar"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settlement {
    pub kind: Kind,
    /// Identifies the settlement for raid cooldowns (its structure start chunk).
    pub key: i64,
    /// Where the war party marches to.
    pub rally: [i32; 3],
    pub bounds: BlockBox,
}

/// Java `ChunkPos.toLong`.
pub fn chunk_key(x: i32, z: i32) -> i64 {
    (i64::from(x) & 0xFFFF_FFFF) | ((i64::from(z) & 0xFFFF_FFFF) << 32)
}

/// A raid on open ground round `pos`.
pub fn wilds(pos: [i32; 3]) -> Settlement {
    Settlement {
        kind: Kind::Wilds,
        key: chunk_key(pos[0] >> 4, pos[2] >> 4),
        rally: pos,
        bounds: BlockBox::new(
            [pos[0] - 16, pos[1] - 16, pos[2] - 16],
            [pos[0] + 16, pos[1] + 16, pos[2] + 16],
        ),
    }
}

/// The settlement structure whose box holds `pos`, if any.
fn kind_at(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<Kind> {
    level
        .structures_at(host, pos)?
        .iter()
        .filter(|s| s.in_box)
        .find_map(|s| Kind::by_structure(&s.structure))
}

/// Whether a box of `kind` holds the column at (x, z) within a few blocks of `y`.
fn in_box(host: &mut dyn ServerHost, level: LevelRef, kind: Kind, x: i32, y: i32, z: i32) -> bool {
    [0, 8, -8]
        .into_iter()
        .any(|dy| kind_at(host, level, [x, y + dy, z]) == Some(kind))
}

/// How far the box reaches from `from` along (dx, dz), probing every `step` blocks up to `max`.
fn reach(
    host: &mut dyn ServerHost,
    level: LevelRef,
    kind: Kind,
    from: [i32; 3],
    dir: [i32; 2],
    step: i32,
    max: i32,
) -> i32 {
    let mut d = 0;
    while d + step <= max
        && in_box(
            host,
            level,
            kind,
            from[0] + dir[0] * (d + step),
            from[1],
            from[2] + dir[1] * (d + step),
        )
    {
        d += step;
    }
    d
}

/// The ground under (x, z) near `y`: the highest air block over a sturdy floor within 20 blocks.
pub fn ground(
    host: &mut dyn ServerHost,
    level: LevelRef,
    x: i32,
    y: i32,
    z: i32,
) -> Option<[i32; 3]> {
    use mod_api::{BlockFace, SupportType};
    if !level.is_loaded(host, [x, y, z]) {
        return None;
    }
    for top in (y - 20..=y + 20).rev() {
        let pos = [x, top, z];
        if crate::dungeon::access::is_air(host, level, pos)
            && crate::dungeon::access::is_air(host, level, [x, top + 1, z])
            && level
                .block_face_sturdy(host, [x, top - 1, z], BlockFace::Up, SupportType::Full)
                .unwrap_or(false)
            && level
                .fluid_state(host, [x, top - 1, z])
                .is_none_or(|f| f.is_empty())
        {
            return Some(pos);
        }
    }
    None
}

/// The settlement nearest `pos` whose box, grown by `margin` blocks, reaches it.
pub fn find(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    margin: i32,
) -> Option<Settlement> {
    let mut probes = vec![pos];
    let mut d = 16;
    while d <= margin {
        probes.extend([
            [pos[0] + d, pos[1], pos[2]],
            [pos[0] - d, pos[1], pos[2]],
            [pos[0], pos[1], pos[2] + d],
            [pos[0], pos[1], pos[2] - d],
        ]);
        d += 16;
    }
    let (kind, hit) = probes
        .into_iter()
        .find_map(|p| kind_at(host, level, p).map(|k| (k, p)))?;
    const STEP: i32 = 8;
    const MAX: i32 = 160;
    let east = reach(host, level, kind, hit, [1, 0], STEP, MAX);
    let west = reach(host, level, kind, hit, [-1, 0], STEP, MAX);
    let south = reach(host, level, kind, hit, [0, 1], STEP, MAX);
    let north = reach(host, level, kind, hit, [0, -1], STEP, MAX);
    let min = [hit[0] - west, hit[1] - 16, hit[2] - north];
    let max = [hit[0] + east, hit[1] + 24, hit[2] + south];
    let centre = [(min[0] + max[0]) / 2, hit[1], (min[2] + max[2]) / 2];
    let rally = ground(host, level, centre[0], centre[1], centre[2]).unwrap_or(centre);
    let start = level
        .find_nearest_structure(host, &kind.structure(), StructureSearch::new(centre, 2))
        .map(|r| r.position)
        .unwrap_or(centre);
    Some(Settlement {
        kind,
        key: chunk_key(start[0] >> 4, start[2] >> 4),
        rally,
        bounds: BlockBox::new(min, max),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_keys() {
        assert_eq!(Kind::by_id("dwarven_fortress"), Kind::Fortress);
        assert_eq!(Kind::by_id("nowhere"), Kind::Wilds);
        assert_eq!(
            Kind::by_structure("dndclasses:elven_enclave"),
            Some(Kind::Enclave)
        );
        assert_eq!(chunk_key(1, 2), 1 | (2 << 32));
        assert_eq!(chunk_key(-1, 0), 0xFFFF_FFFF);
        let w = wilds([10, 64, 10]);
        assert_eq!(w.bounds.min, [-6, 48, -6]);
        assert_eq!(w.kind.fighters(), None);
    }
}
