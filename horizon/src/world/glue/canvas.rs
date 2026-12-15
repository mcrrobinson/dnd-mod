//! `Canvas` over a Horizon `PieceContext`.

use super::nbt;
use super::palette::Palette;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos, Probe};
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
                eprintln!("[dndclasses] structure block {} was not requested at startup", block.name);
                None
            }
        };
        self.states.insert(block, state);
        state
    }
}

/// `minecraft:replaceable` (26.3) minus air and the liquids, which the probe reports on their own.
// TODO(horizon-api): PieceContext has no block-tag test; this list stands in for `isReplaceable()`.
const REPLACEABLE: &[&str] = &[
    "minecraft:short_grass",
    "minecraft:tall_grass",
    "minecraft:fern",
    "minecraft:large_fern",
    "minecraft:dead_bush",
    "minecraft:bush",
    "minecraft:short_dry_grass",
    "minecraft:tall_dry_grass",
    "minecraft:seagrass",
    "minecraft:tall_seagrass",
    "minecraft:vine",
    "minecraft:glow_lichen",
    "minecraft:snow",
    "minecraft:fire",
    "minecraft:soul_fire",
    "minecraft:light",
    "minecraft:structure_void",
    "minecraft:crimson_roots",
    "minecraft:warped_roots",
    "minecraft:nether_sprouts",
    "minecraft:hanging_roots",
    "minecraft:leaf_litter",
    "minecraft:resin_clump",
];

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
            || matches!(name.as_str(), "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column");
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
        let kind = if ocean_floor { HeightmapType::OceanFloorWg } else { HeightmapType::WorldSurfaceWg };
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
