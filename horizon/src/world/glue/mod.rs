//! Horizon glue for `world::layout`: registers each [`StructureDef`](super::layout::StructureDef) as a Horizon
//! `StructureType`, and adapts `GenerationContext`/`PieceContext` to the pure `Site`/`Canvas` traits.

mod canvas;
mod features;
mod nbt;
mod palette;
mod site;
mod structure;

use mod_api::{Registrar, RegistrationContext};
use std::sync::Arc;

/// Registers every structure type (call from `Hooks::register`).
pub fn register(registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
    super::underdark::dimension::register(registrar);
    super::spawns::register(registrar);
    super::underdark::travel::register(registrar);
    super::traps::register(registrar);
    let mut defs = super::layout::structures();
    defs.extend(super::underdark::structures());
    let palette = Arc::new(palette::Palette::request(
        registrar,
        defs.iter()
            .flat_map(|d| d.blocks.iter().copied())
            .chain(super::underdark::fungi::BLOCKS.iter().copied())
            .chain(super::layout::withering::BLOCKS.iter().copied()),
    ));
    features::register(registrar, palette.clone());
    for def in defs {
        registrar
            .register_structure_type(def.name, structure::ModStructure::new(def, palette.clone()));
    }
}
