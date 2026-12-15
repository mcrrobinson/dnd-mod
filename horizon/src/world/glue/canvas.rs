//! `Canvas` over a Horizon `PieceContext`.

use super::nbt;
use super::palette::Palette;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos, Probe};
use crate::world::layout::desolation::strip_contents;
use crate::world::layout::withering::{REPLACEABLE, Region};
use mod_api::{BlockState, HeightmapType, PieceContext, StateConstraint};
use std::collections::HashMap;

pub struct PieceCanvas<'a> {
    ctx: &'a mut dyn PieceContext,
    palette: &'a Palette,
    states: HashMap<BlockSpec, Option<BlockState>>,
    chunk_box: BBox,
}

impl<'a> PieceCanvas<'a> {
    pub fn new(ctx: &'a mut dyn PieceContext, palette: &'a Palette) -> Self {
        let b = ctx.chunk_box();
        Self {
            ctx,
            palette,
            states: HashMap::new(),
            chunk_box: BBox::new(b.min, b.max),
        }
    }

    fn resolve(&mut self, block: BlockSpec) -> Option<BlockState> {
        if let Some(state) = self.states.get(&block) {
            return *state;
        }
        let state = match self.palette.key(block.name) {
            Some(key) => {
                let constraints: Vec<StateConstraint> = block
                    .props()
                    .iter()
                    .map(|(k, v)| StateConstraint::new(*k, *v))
                    .collect();
                match BlockState::of(self.ctx.metadata(), key, &constraints) {
                    Ok(state) => Some(state),
                    Err(error) => {
                        eprintln!("[dndclasses] structure block {block:?}: {error:?}");
                        None
                    }
                }
            }
            None => {
                eprintln!(
                    "[dndclasses] structure block {} was not requested at startup",
                    block.name
                );
                None
            }
        };
        self.states.insert(block, state);
        state
    }
}

// TODO(horizon-api): PieceContext has no block-tag test; `REPLACEABLE` stands in for `isReplaceable()`.

impl Canvas for PieceCanvas<'_> {
    fn chunk_box(&self) -> BBox {
        self.chunk_box
    }

    fn min_y(&self) -> i32 {
        // TODO(horizon-api): PieceContext doesn't say the level's lowest y; the pieces' downward loops are
        // all bounded, and reads below the world answer air, which they skip.
        -2048
    }

    fn set(&mut self, pos: Pos, block: BlockSpec) {
        if !self.chunk_box.contains(pos) {
            return;
        }
        if let Some(state) = self.resolve(block) {
            self.ctx.set_block(pos, state);
        }
        // TODO(horizon-api): no route to `markBlockForPostProcessing`, so fences, walls, panes and stairs
        // placed here keep the connections the piece wrote instead of joining up with their neighbours.
    }

    fn probe(&mut self, pos: Pos) -> Option<Probe> {
        if !self.chunk_box.contains(pos) {
            return None;
        }
        let state = self.ctx.block(pos)?;
        let metadata = self.ctx.metadata();
        let name = metadata.name(state.block()).ok()?.to_string();
        let waterlogged = matches!(state.property(metadata, "waterlogged"), Ok(Some("true")));
        let air = self.ctx.is_air(state);
        let fluid = waterlogged
            || matches!(
                name.as_str(),
                "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
            );
        let replaceable = air || fluid || REPLACEABLE.contains(&name.as_str());
        let leaves = name.ends_with("_leaves");
        let persistent = matches!(state.property(metadata, "persistent"), Ok(Some("true")));
        let solid = self.ctx.solid_render(state);
        Some(Probe {
            name,
            air,
            fluid,
            replaceable,
            leaves,
            persistent,
            solid,
        })
    }

    fn surface(&mut self, x: i32, z: i32, ocean_floor: bool) -> Option<i32> {
        let kind = if ocean_floor {
            HeightmapType::OceanFloorWg
        } else {
            HeightmapType::WorldSurfaceWg
        };
        self.ctx.height(kind, x, z)
    }

    fn surface_no_leaves(&mut self, x: i32, z: i32) -> Option<i32> {
        self.ctx.height(HeightmapType::MotionBlockingNoLeaves, x, z)
    }

    fn block_entity(&mut self, pos: Pos, data: Nbt) {
        if self.chunk_box.contains(pos) {
            self.ctx.block_entity(pos, nbt::to_compound(&data));
        }
    }

    fn entity(&mut self, data: Nbt) {
        self.ctx.entity(nbt::to_compound(&data));
    }
}

impl PieceCanvas<'_> {
    fn state_at(&mut self, pos: Pos) -> Option<BlockState> {
        if self.chunk_box.contains(pos) {
            self.ctx.block(pos)
        } else {
            None
        }
    }
}

/// The withering reads and writes any block by name.
impl Region for PieceCanvas<'_> {
    fn chunk_box(&self) -> BBox {
        self.chunk_box
    }

    fn name(&mut self, pos: Pos) -> String {
        self.state_at(pos)
            .and_then(|s| self.ctx.metadata().name(s.block()).ok().map(str::to_string))
            .unwrap_or_else(|| "minecraft:air".into())
    }

    fn prop(&mut self, pos: Pos, key: &str) -> Option<String> {
        let state = self.state_at(pos)?;
        state
            .property(self.ctx.metadata(), key)
            .ok()
            .flatten()
            .map(str::to_string)
    }

    fn solid(&mut self, pos: Pos) -> bool {
        self.state_at(pos).is_some_and(|s| self.ctx.solid_render(s))
    }

    fn put(&mut self, pos: Pos, name: &str, props: &[(&str, &str)]) -> bool {
        if !self.chunk_box.contains(pos) {
            return false;
        }
        let Some(key) = self.palette.key(name) else {
            return false;
        };
        let constraints: Vec<StateConstraint> = props
            .iter()
            .map(|(k, v)| StateConstraint::new(*k, *v))
            .collect();
        match BlockState::of(self.ctx.metadata(), key, &constraints) {
            Ok(state) => self.ctx.set_block(pos, state),
            Err(_) => false,
        }
    }

    fn put_prop(&mut self, pos: Pos, key: &str, value: &str) {
        if let Some(state) = self.state_at(pos)
            && let Ok(new) = state.with(self.ctx.metadata(), key, value)
        {
            self.ctx.set_block(pos, new);
        }
    }

    fn known(&self, name: &str) -> bool {
        self.palette.key(name).is_some()
    }
}

/// A desolate settlement's piece: no entities, and its containers written empty (Java `DesolateSpawnMixin` and
/// `Withering.witherBlock`'s emptying).
pub struct Desolate<'a, 'b>(pub &'a mut PieceCanvas<'b>);

impl Canvas for Desolate<'_, '_> {
    fn chunk_box(&self) -> BBox {
        Canvas::chunk_box(self.0)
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
    fn block_entity(&mut self, pos: Pos, mut nbt: Nbt) {
        strip_contents(&mut nbt);
        self.0.block_entity(pos, nbt);
    }
    fn entity(&mut self, _nbt: Nbt) {}
}
