//! A `StructureDef` as a Horizon `StructureType`, and its pieces as `StructurePiece`s.

use super::canvas::PieceCanvas;
use super::nbt;
use super::palette::Palette;
use super::site::GenSite;
use crate::world::layout::{Adapt, PieceData, Piece, StructureDef};
use mod_api::{
    BlockMetadata, BoundingBox, Compound, FoundStructure, GenerationContext, PieceBeardifier, PieceContext,
    StructureError, StructurePiece, StructureType, Tag, TerrainAdjustment,
};
use std::sync::Arc;

/// The saved key of a piece's kind (its structure may have several).
const KIND: &str = "dnd_kind";

pub struct ModStructure {
    def: &'static StructureDef,
    palette: Arc<Palette>,
}

impl ModStructure {
    pub fn new(def: &'static StructureDef, palette: Arc<Palette>) -> Self {
        Self { def, palette }
    }

    fn wrap(&self, piece: Arc<dyn Piece>) -> Arc<dyn StructurePiece> {
        Arc::new(ModPiece {
            piece,
            palette: self.palette.clone(),
        })
    }
}

impl StructureType for ModStructure {
    fn find_generation_point(&self, context: &mut dyn GenerationContext) -> Option<FoundStructure> {
        let start = (self.def.locate)(&mut GenSite::new(context))?;
        Some(FoundStructure {
            position: start.pos,
            pieces: start.pieces.into_iter().map(|p| self.wrap(p)).collect(),
        })
    }

    fn load_piece(
        &self,
        _metadata: &dyn BlockMetadata,
        tag: &Compound,
    ) -> Result<Arc<dyn StructurePiece>, StructureError> {
        let kind = match tag.get(&KIND.into()) {
            Some(Tag::String(s)) => s.to_string_lossy(),
            _ => return Err(StructureError(format!("{}: piece has no {KIND}", self.def.name))),
        };
        let piece = (self.def.load)(&kind, &nbt::read_fields(tag))
            .map_err(|e| StructureError(format!("{}: {e}", self.def.name)))?;
        Ok(self.wrap(piece))
    }
}

struct ModPiece {
    piece: Arc<dyn Piece>,
    palette: Arc<Palette>,
}

impl std::fmt::Debug for ModPiece {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.piece.fmt(f)
    }
}

impl StructurePiece for ModPiece {
    fn bounding_box(&self) -> BoundingBox {
        let b = self.piece.bbox();
        BoundingBox::new(b.min, b.max)
    }

    fn beardifier(&self) -> Option<PieceBeardifier> {
        let (b, adapt, delta) = self.piece.terrain()?;
        let adjustment = match adapt {
            Adapt::None => TerrainAdjustment::None,
            Adapt::Bury => TerrainAdjustment::Bury,
            Adapt::BeardThin => TerrainAdjustment::BeardThin,
            Adapt::BeardBox => TerrainAdjustment::BeardBox,
            Adapt::Encapsulate => TerrainAdjustment::Encapsulate,
        };
        Some(PieceBeardifier::new(BoundingBox::new(b.min, b.max), adjustment, delta))
    }

    fn post_process(&self, context: &mut dyn PieceContext) -> Result<(), StructureError> {
        let mut canvas = PieceCanvas::new(context, &self.palette);
        self.piece.build(&mut canvas);
        Ok(())
    }

    fn add_additional_save_data(&self, tag: &mut Compound) {
        tag.insert(KIND.into(), Tag::String(self.piece.kind().into()));
        let mut fields = PieceData::default();
        self.piece.save(&mut fields);
        nbt::write_fields(&fields, tag);
    }
}
