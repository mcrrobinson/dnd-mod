//! The Underdark's feature types (`world::underdark::fungi`) as Horizon `FeatureType`s.

use super::palette::Palette;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::Pos;
use crate::world::layout::dir::Dir;
use crate::world::underdark::fungi::{self, FungusWorld};
use mod_api::{
    BlockState, BlockUpdateFlags, DatapackField, DatapackFieldKind, DatapackValue, FeatureContext,
    FeatureError, FeatureType, Registrar, StateConstraint,
};
use std::collections::HashMap;
use std::sync::Arc;

struct World<'a> {
    ctx: &'a mut dyn FeatureContext,
    palette: &'a Palette,
    states: HashMap<BlockSpec, Option<BlockState>>,
}

impl<'a> World<'a> {
    fn new(ctx: &'a mut dyn FeatureContext, palette: &'a Palette) -> Self {
        Self {
            ctx,
            palette,
            states: HashMap::new(),
        }
    }
}

/// Shapes that never have a full face (an approximation of `isSideSolidFullSquare`).
// TODO(horizon-api): FeatureContext has no face-shape read; this name test stands in for it.
fn partial(name: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        "_slab",
        "_stairs",
        "_fence",
        "_fence_gate",
        "_wall",
        "_pane",
        "_door",
        "_trapdoor",
        "_carpet",
        "_button",
        "_pressure_plate",
        "_sign",
        "_banner",
        "_candle",
        "_torch",
        "_lantern",
        "_rail",
        "_bars",
        "chain",
        "_lichen",
        "_vine",
        "_vines",
        "_roots",
        "_sapling",
        "_mushroom",
        "_fungus",
        "dripstone",
        "_bud",
        "_cluster",
        "_head",
        "_skull",
        "_bed",
    ];
    SUFFIXES.iter().any(|s| name.ends_with(s))
}

impl FungusWorld for World<'_> {
    fn name(&mut self, pos: Pos) -> Option<String> {
        let state = self.ctx.block(pos)?;
        self.ctx
            .metadata()
            .name(state.block())
            .ok()
            .map(str::to_string)
    }

    fn fluid(&mut self, pos: Pos) -> bool {
        let Some(state) = self.ctx.block(pos) else {
            return false;
        };
        let metadata = self.ctx.metadata();
        let waterlogged = matches!(state.property(metadata, "waterlogged"), Ok(Some("true")));
        waterlogged
            || matches!(
                metadata.name(state.block()),
                Ok("minecraft:water" | "minecraft:lava" | "minecraft:bubble_column")
            )
    }

    fn solid_face(&mut self, pos: Pos, _face: Dir) -> bool {
        let Some(state) = self.ctx.block(pos) else {
            return false;
        };
        if self.ctx.is_air(state) || self.fluid(pos) {
            return false;
        }
        let name = self.name(pos).unwrap_or_default();
        !partial(&name) && !fungi::can_replace(self, pos)
    }

    fn set(&mut self, pos: Pos, block: BlockSpec, notify_all: bool) {
        let state = match self.states.get(&block) {
            Some(s) => *s,
            None => {
                let resolved = self.palette.key(block.name).and_then(|key| {
                    let constraints: Vec<StateConstraint> = block
                        .props()
                        .iter()
                        .map(|(k, v)| StateConstraint::new(*k, *v))
                        .collect();
                    BlockState::of(self.ctx.metadata(), key, &constraints).ok()
                });
                self.states.insert(block, resolved);
                resolved
            }
        };
        let Some(state) = state else {
            eprintln!("[dndclasses] feature block {block:?} could not be resolved");
            return;
        };
        let flags = if notify_all {
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS
        } else {
            BlockUpdateFlags::CLIENTS
        };
        self.ctx.set_block(pos, state, flags);
    }

    fn out_of_height(&mut self, y: i32) -> bool {
        let below = self.ctx.min_y().is_some_and(|min| y < min);
        let above = self.ctx.max_y().is_some_and(|max| y > max);
        below || above
    }

    fn in_settlement(&mut self, _pos: Pos) -> bool {
        // TODO(horizon-api): a feature can't read the structure starts/references of the chunks round it, so the
        // giant fungi may grow through an Underdark settlement built in an earlier step.
        false
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        self.ctx.random().next_int_bound(bound)
    }

    fn next_float(&mut self) -> f32 {
        self.ctx.random().next_float()
    }
}

struct GiantZurkhwood(Arc<Palette>);
struct NightlightTower(Arc<Palette>);
struct ShelfFungus(Arc<Palette>);

impl FeatureType for GiantZurkhwood {
    fn place(
        &self,
        context: &mut dyn FeatureContext,
        origin: [i32; 3],
    ) -> Result<bool, FeatureError> {
        Ok(fungi::zurkhwood::place_at(
            &mut World::new(context, &self.0),
            origin,
        ))
    }
}

impl FeatureType for NightlightTower {
    fn place(
        &self,
        context: &mut dyn FeatureContext,
        origin: [i32; 3],
    ) -> Result<bool, FeatureError> {
        let int = |ctx: &dyn FeatureContext, key: &str| match ctx.config().get(key) {
            Some(DatapackValue::Int(v)) => *v as i32,
            _ => 3,
        };
        let (min, max) = (int(context, "min_height"), int(context, "max_height"));
        Ok(fungi::nightlight::place_at(
            &mut World::new(context, &self.0),
            origin,
            min,
            max,
        ))
    }
}

impl FeatureType for ShelfFungus {
    fn place(
        &self,
        context: &mut dyn FeatureContext,
        origin: [i32; 3],
    ) -> Result<bool, FeatureError> {
        Ok(fungi::shelf::place_at(
            &mut World::new(context, &self.0),
            origin,
        ))
    }
}

pub fn register(registrar: &mut dyn Registrar, palette: Arc<Palette>) {
    registrar.register_feature_type(
        "giant_zurkhwood",
        Vec::new(),
        GiantZurkhwood(palette.clone()),
    );
    let height = DatapackFieldKind::Int { min: 3, max: 40 };
    registrar.register_feature_type(
        "nightlight_tower",
        vec![
            DatapackField::required("min_height", height.clone()),
            DatapackField::required("max_height", height),
        ],
        NightlightTower(palette.clone()),
    );
    registrar.register_feature_type("shelf_fungus", Vec::new(), ShelfFungus(palette));
}
