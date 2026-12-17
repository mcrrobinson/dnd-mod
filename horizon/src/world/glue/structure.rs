//! A `StructureDef` as a Horizon `StructureType`, and its pieces as `StructurePiece`s.

use super::canvas::{Desolate, PieceCanvas};
use super::nbt;
use super::palette::Palette;
use super::site::GenSite;
use crate::world::layout::site::Site;
use crate::world::layout::withering::WitheringPiece;
use crate::world::layout::{Adapt, Piece, PieceData, StructureDef};
use mod_api::{
    BlockMetadata, BoundingBox, Compound, FoundStructure, GenerationContext, PieceBeardifier,
    PieceContext, StructureError, StructurePiece, StructureType, Tag, TerrainAdjustment,
};
use std::sync::Arc;

/// The saved key of a piece's kind (its structure may have several).
const KIND: &str = "dnd_kind";
/// Marks a piece of a desolate start: its containers are emptied as it's built.
const DESOLATE: &str = "dnd_desolate";

pub struct ModStructure {
    def: &'static StructureDef,
    palette: Arc<Palette>,
}

impl ModStructure {
    pub fn new(def: &'static StructureDef, palette: Arc<Palette>) -> Self {
        Self { def, palette }
    }

    fn wrap(&self, piece: Arc<dyn Piece>, desolate: bool) -> Arc<dyn StructurePiece> {
        Arc::new(ModPiece {
            piece,
            palette: self.palette.clone(),
            desolate,
        })
    }
}

impl StructureType for ModStructure {
    fn find_generation_point(&self, context: &mut dyn GenerationContext) -> Option<FoundStructure> {
        let mut site = GenSite::new(context);
        let start = (self.def.locate)(&mut site)?;
        let desolate = site.flag("desolate");
        let chunk = site.chunk();
        let mut pieces: Vec<Arc<dyn StructurePiece>> = Vec::new();
        let mut boxes = Vec::new();
        for p in start.pieces {
            boxes.push((p.kind(), p.bbox(), p.own_ruin()));
            pieces.push(self.wrap(p, desolate));
        }
        // A desolate start withers after its pieces are placed (Java `Desolation.end`): a last piece does it.
        if desolate && let Some(withering) = WitheringPiece::new(chunk, &boxes) {
            pieces.push(Arc::new(Withered {
                piece: withering,
                palette: self.palette.clone(),
            }));
        }
        Some(FoundStructure {
            position: start.pos,
            pieces,
        })
    }

    fn load_piece(
        &self,
        _metadata: &dyn BlockMetadata,
        tag: &Compound,
    ) -> Result<Arc<dyn StructurePiece>, StructureError> {
        let kind = match tag.get(&KIND.into()) {
            Some(Tag::String(s)) => s.to_string_lossy(),
            _ => {
                return Err(StructureError(format!(
                    "{}: piece has no {KIND}",
                    self.def.name
                )));
            }
        };
        let fields = nbt::read_fields(tag);
        if kind == WitheringPiece::KIND {
            let piece = WitheringPiece::load(&fields)
                .map_err(|e| StructureError(format!("{}: {e}", self.def.name)))?;
            return Ok(Arc::new(Withered {
                piece,
                palette: self.palette.clone(),
            }));
        }
        let piece = (self.def.load)(&kind, &fields)
            .map_err(|e| StructureError(format!("{}: {e}", self.def.name)))?;
        let desolate = matches!(tag.get(&DESOLATE.into()), Some(Tag::Byte(1)));
        Ok(self.wrap(piece, desolate))
    }
}

struct ModPiece {
    piece: Arc<dyn Piece>,
    palette: Arc<Palette>,
    desolate: bool,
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
        Some(PieceBeardifier::new(
            BoundingBox::new(b.min, b.max),
            adjustment,
            delta,
        ))
    }

    fn post_process(&self, context: &mut dyn PieceContext) -> Result<(), StructureError> {
        let mut canvas = PieceCanvas::new(context, &self.palette);
        if self.desolate {
            self.piece.build(&mut Desolate(&mut canvas));
        } else {
            self.piece.build(&mut canvas);
        }
        Ok(())
    }

    fn add_additional_save_data(&self, tag: &mut Compound) {
        tag.insert(KIND.into(), Tag::String(self.piece.kind().into()));
        let mut fields = PieceData::default();
        self.piece.save(&mut fields);
        nbt::write_fields(&fields, tag);
        if self.desolate {
            tag.insert(DESOLATE.into(), Tag::Byte(1));
        }
    }
}

/// The withering of a desolate start, as its last piece.
struct Withered {
    piece: WitheringPiece,
    palette: Arc<Palette>,
}

impl std::fmt::Debug for Withered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.piece.fmt(f)
    }
}

impl StructurePiece for Withered {
    fn bounding_box(&self) -> BoundingBox {
        BoundingBox::new(self.piece.bbox.min, self.piece.bbox.max)
    }

    fn post_process(&self, context: &mut dyn PieceContext) -> Result<(), StructureError> {
        let chunk = context.chunk_box();
        let mut canvas = PieceCanvas::new(context, &self.palette);
        let [changed, collapses, fallen] = self.piece.wither(&mut canvas);
        log::debug!(
            "[Desolation] start {:?}: chunk {} {}: {changed} blocks withered, {collapses} collapses, {fallen} fallen unsupported",
            self.piece.start,
            chunk.min[0] >> 4,
            chunk.min[2] >> 4
        );
        Ok(())
    }

    fn add_additional_save_data(&self, tag: &mut Compound) {
        tag.insert(KIND.into(), Tag::String(WitheringPiece::KIND.into()));
        let mut fields = PieceData::default();
        self.piece.save(&mut fields);
        nbt::write_fields(&fields, tag);
    }
}
