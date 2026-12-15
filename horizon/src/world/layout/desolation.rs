//! Desolate settlements (Java `world/gen/Desolation`): abandoned copies of the settlements, built by the same
//! pieces with no one living in them. A desolate structure JSON sets `"desolate": true`; its pieces build
//! through [`NoEntities`], which drops every entity (residents, guards, mimics, frames, stands).
// TODO(port): `Withering` (emptying containers, looting gold, wearing the place down to its DesolationLevel)
// is not ported yet; desolate settlements are currently intact but empty of mobs.

use super::block::BlockSpec;
use super::canvas::{BBox, Canvas, Nbt, Pos, Probe};

/// Forwards everything to the wrapped canvas except entities, which it drops.
pub struct NoEntities<'a>(pub &'a mut dyn Canvas);

impl Canvas for NoEntities<'_> {
    fn chunk_box(&self) -> BBox {
        self.0.chunk_box()
    }
    fn min_y(&self) -> i32 {
        self.0.min_y()
    }
    fn set(&mut self, pos: Pos, block: BlockSpec) {
        self.0.set(pos, block);
    }
    fn probe(&mut self, pos: Pos) -> Option<Probe> {
        self.0.probe(pos)
    }
    fn surface(&mut self, x: i32, z: i32, ocean_floor: bool) -> Option<i32> {
        self.0.surface(x, z, ocean_floor)
    }
    fn surface_no_leaves(&mut self, x: i32, z: i32) -> Option<i32> {
        self.0.surface_no_leaves(x, z)
    }
    fn block_entity(&mut self, pos: Pos, nbt: Nbt) {
        self.0.block_entity(pos, nbt);
    }
    fn entity(&mut self, _nbt: Nbt) {}
}
