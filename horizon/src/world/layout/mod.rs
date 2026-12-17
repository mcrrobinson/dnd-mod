//! Pure structure layout: everything here is plain Rust with no Horizon types, so pieces can be built into a
//! [`canvas::Recorder`] and checked in unit tests. `world::glue` adapts it to Horizon's structure types.
//!
//! A piece (the Java `ModPiece`) keeps only its origin, orientation and seed; it rebuilds itself from those
//! for every chunk it overlaps, drawing every random whether or not the block it is for lies in the chunk, so
//! all chunks see the same piece. Saved pieces store the same fields and rebuild the same way.

// The Java builders take box corners as six ints; the ports keep their shapes.
#![allow(clippy::too_many_arguments)]

pub mod ancient;
pub mod beholder;
pub mod block;
pub mod builder;
pub mod burrow;
pub mod camp;
pub mod canvas;
pub mod desolation;
pub mod dir;
pub mod dungeon;
pub mod enclave;
pub mod families;
pub mod fortress;
pub mod lair;
pub mod obstacles;
pub mod petrified;
pub mod place;
pub mod random;
pub mod sanctum;
pub mod site;
pub mod spread;
pub mod stronghold;
pub mod temple;
pub mod village;
pub mod warren;
pub mod withering;

use canvas::{BBox, Canvas, Pos};
use std::fmt::Debug;
use std::sync::Arc;

/// A saved field of a piece.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Int(i32),
    Long(i64),
    Pos(Pos),
    Str(String),
    Ints(Vec<i32>),
    /// A list of positions (saved as one flat int array; reads back as `Ints`, or `Pos` when it holds one).
    PosList(Vec<Pos>),
}

/// A piece's saved fields (beside the engine's own box), read back by its structure's loader.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PieceData(pub Vec<(String, Field)>);

impl PieceData {
    pub fn int(&mut self, key: &str, v: i32) -> &mut Self {
        self.0.push((key.into(), Field::Int(v)));
        self
    }
    pub fn long(&mut self, key: &str, v: i64) -> &mut Self {
        self.0.push((key.into(), Field::Long(v)));
        self
    }
    pub fn pos(&mut self, key: &str, v: Pos) -> &mut Self {
        self.0.push((key.into(), Field::Pos(v)));
        self
    }
    pub fn ints(&mut self, key: &str, v: &[i32]) -> &mut Self {
        self.0.push((key.into(), Field::Ints(v.to_vec())));
        self
    }
    pub fn str(&mut self, key: &str, v: &str) -> &mut Self {
        self.0.push((key.into(), Field::Str(v.into())));
        self
    }
    pub fn pos_list(&mut self, key: &str, v: &[Pos]) -> &mut Self {
        self.0.push((key.into(), Field::PosList(v.to_vec())));
        self
    }
    fn find(&self, key: &str) -> Result<&Field, String> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .ok_or_else(|| format!("missing saved {key}"))
    }
    pub fn get_int(&self, key: &str) -> Result<i32, String> {
        match self.find(key)? {
            Field::Int(v) => Ok(*v),
            _ => Err(format!("saved {key} is not an int")),
        }
    }
    pub fn get_long(&self, key: &str) -> Result<i64, String> {
        match self.find(key)? {
            Field::Long(v) => Ok(*v),
            Field::Int(v) => Ok(i64::from(*v)),
            _ => Err(format!("saved {key} is not a long")),
        }
    }
    pub fn get_pos(&self, key: &str) -> Result<Pos, String> {
        match self.find(key)? {
            Field::Pos(v) => Ok(*v),
            _ => Err(format!("saved {key} is not a position")),
        }
    }
    /// An int array (a saved array of three reads back as a position, so both are accepted).
    pub fn get_ints(&self, key: &str) -> Result<Vec<i32>, String> {
        match self.find(key)? {
            Field::Ints(v) => Ok(v.clone()),
            Field::Pos(p) => Ok(p.to_vec()),
            _ => Err(format!("saved {key} is not an int array")),
        }
    }
    pub fn get_str(&self, key: &str) -> Result<&str, String> {
        match self.find(key)? {
            Field::Str(v) => Ok(v),
            _ => Err(format!("saved {key} is not a string")),
        }
    }
    /// A saved position list (a one-element list may come back as a single position).
    pub fn get_pos_list(&self, key: &str) -> Result<Vec<Pos>, String> {
        match self.find(key)? {
            Field::PosList(v) => Ok(v.clone()),
            Field::Ints(v) if v.len() % 3 == 0 => Ok(v.as_chunks::<3>().0.to_vec()),
            Field::Pos(p) => Ok(vec![*p]),
            _ => Err(format!("saved {key} is not a position list")),
        }
    }
    pub fn has(&self, key: &str) -> bool {
        self.find(key).is_ok()
    }
    pub fn get_bool(&self, key: &str) -> bool {
        matches!(self.find(key), Ok(Field::Int(1)))
    }
}

/// How terrain is blended round a piece (Java `StructureTerrainAdaptation` on a single piece).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapt {
    None,
    Bury,
    BeardThin,
    BeardBox,
    Encapsulate,
}

/// A structure piece: rebuilt from its saved fields for each chunk it overlaps.
pub trait Piece: Debug + Send + Sync {
    /// The discriminator saved with the piece, so a structure with several piece kinds can load each.
    fn kind(&self) -> &'static str;
    fn bbox(&self) -> BBox;
    /// Builds this chunk's slice into `c`.
    fn build(&self, c: &mut dyn Canvas);
    fn save(&self, out: &mut PieceData);
    /// A per-piece terrain override: box, adaptation, ground offset from the box's bottom.
    fn terrain(&self) -> Option<(BBox, Adapt, i32)> {
        None
    }
    /// Whether a desolate start's withering leaves this piece to plan its own collapse (Java `Ruinable`).
    fn own_ruin(&self) -> withering::OwnRuin {
        withering::OwnRuin::None
    }
}

/// A structure start: where it is and its pieces.
pub struct Start {
    pub pos: Pos,
    pub pieces: Vec<Arc<dyn Piece>>,
}

/// Rebuilds a saved piece from its kind and saved data.
pub type LoadPiece = fn(&str, &PieceData) -> Result<Arc<dyn Piece>, String>;

/// One structure type the mod registers (`dndclasses:<name>`, named by the structure JSON's `"type"`).
pub struct StructureDef {
    pub name: &'static str,
    /// Every block id its pieces place, requested from the registry at startup.
    pub blocks: &'static [&'static str],
    /// The site check and layout: `None` to skip this chunk.
    pub locate: fn(&mut dyn site::Site) -> Option<Start>,
    /// Rebuilds a saved piece from its kind and fields.
    pub load: LoadPiece,
}

/// Every structure type, in registration order.
pub fn structures() -> Vec<&'static StructureDef> {
    vec![
        &camp::GOBLIN_CAMP,
        &temple::DRAGON_TEMPLE,
        &village::HOBBIT_VILLAGE,
        &enclave::ELVEN_ENCLAVE,
        &sanctum::BRIMSTONE_SANCTUM,
        &fortress::DWARVEN_FORTRESS,
        &stronghold::ORC_STRONGHOLD,
        &lair::DRAGON_LAIR,
        &lair::FROST_LAIR,
        &beholder::BEHOLDER_LAIR,
        &ancient::ANCIENT_LAIR,
        &burrow::COGSDEEP,
        &warren::KOBOLD_WARREN,
        &dungeon::DUNGEON,
    ]
}

#[cfg(test)]
pub(crate) mod testing {
    use super::canvas::{BBox, Recorder};
    use super::*;

    /// Builds every piece of `start` into one recorder covering them all, on flat ground at the start's y.
    pub fn build_all(start: &Start) -> Recorder {
        let mut area = start.pieces[0].bbox();
        for p in &start.pieces {
            area.encapsulate(&p.bbox());
        }
        let area = BBox::new(
            [area.min[0] - 2, area.min[1] - 16, area.min[2] - 2],
            [area.max[0] + 2, area.max[1] + 4, area.max[2] + 2],
        );
        let mut rec = Recorder::new(area, start.pos[1]);
        for p in &start.pieces {
            p.build(&mut rec);
        }
        rec
    }

    /// Fails if a piece placed a block its structure doesn't request at startup.
    pub fn assert_declared(def: &StructureDef, rec: &Recorder) {
        for name in rec.names() {
            assert!(
                def.blocks.contains(&name),
                "{} places {name} but doesn't list it in its blocks",
                def.name
            );
        }
    }

    /// Fails if a piece doesn't come back the same from its saved fields.
    pub fn assert_round_trip(def: &StructureDef, start: &Start) {
        for p in &start.pieces {
            let mut fields = PieceData::default();
            p.save(&mut fields);
            let loaded = (def.load)(p.kind(), &fields).expect("piece loads");
            assert_eq!(format!("{p:?}"), format!("{loaded:?}"));
        }
    }
}
