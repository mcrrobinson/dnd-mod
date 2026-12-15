//! `Site` over a Horizon `GenerationContext`.

use super::nbt;
use crate::world::layout::site::{Cell, Heightmap, Noise, Site};
use mod_api::{GenerationContext, HeightmapType, NoiseBlock, Tag};
use std::sync::Arc;

pub struct GenSite<'a> {
    ctx: &'a mut dyn GenerationContext,
    config: Arc<Tag>,
}

impl<'a> GenSite<'a> {
    pub fn new(ctx: &'a mut dyn GenerationContext) -> Self {
        let config = ctx.config();
        Self { ctx, config }
    }
}

impl Site for GenSite<'_> {
    fn chunk(&self) -> [i32; 2] {
        let c = self.ctx.chunk();
        [c.x, c.z]
    }
    fn seed(&self) -> i64 {
        self.ctx.seed()
    }
    fn sea_level(&self) -> i32 {
        self.ctx.sea_level()
    }
    fn min_y(&self) -> i32 {
        self.ctx.min_y()
    }
    fn max_y(&self) -> i32 {
        self.ctx.max_y()
    }
    fn height(&mut self, x: i32, z: i32, kind: Heightmap) -> i32 {
        let kind = match kind {
            Heightmap::WorldSurfaceWg => HeightmapType::WorldSurfaceWg,
            Heightmap::OceanFloorWg => HeightmapType::OceanFloorWg,
        };
        self.ctx.base_height(x, z, kind)
    }
    fn biome_ok(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.ctx.column_has_valid_biome(x, z, y, y)
    }
    fn solid_column(&mut self, x: i32, z: i32) -> Vec<bool> {
        let column = self.ctx.noise_column(x, z);
        (self.ctx.min_y()..=self.ctx.max_y())
            .map(|y| column.get(y) == NoiseBlock::Solid)
            .collect()
    }
    fn column(&mut self, x: i32, z: i32) -> Vec<Cell> {
        let column = self.ctx.noise_column(x, z);
        (self.ctx.min_y()..=self.ctx.max_y())
            .map(|y| match column.get(y) {
                NoiseBlock::Solid | NoiseBlock::Other => Cell::Solid,
                NoiseBlock::Water => Cell::Water,
                NoiseBlock::Lava => Cell::Lava,
                _ => Cell::Air,
            })
            .collect()
    }
    fn noise_column(&mut self, x: i32, z: i32) -> Vec<Noise> {
        let column = self.ctx.noise_column(x, z);
        (self.ctx.min_y()..=self.ctx.max_y())
            .map(|y| match column.get(y) {
                NoiseBlock::Air => Noise::Air,
                NoiseBlock::Water | NoiseBlock::Lava => Noise::Liquid,
                _ => Noise::Solid,
            })
            .collect()
    }
    fn flag(&self, key: &str) -> bool {
        nbt::config_flag(&self.config, key)
    }
    fn text(&self, key: &str) -> Option<String> {
        nbt::config_text(&self.config, key)
    }
    fn next_long(&mut self) -> i64 {
        self.ctx.random().next_long()
    }
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        self.ctx.random().next_int_bound(bound)
    }
    fn next_float(&mut self) -> f32 {
        self.ctx.random().next_float()
    }
    fn next_double(&mut self) -> f64 {
        self.ctx.random().next_double()
    }
    fn next_boolean(&mut self) -> bool {
        self.ctx.random().next_boolean()
    }
}
