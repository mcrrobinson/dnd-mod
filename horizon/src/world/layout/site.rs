//! What a structure's site check sees (Java `Structure.Context`): the chunk, the seed, the start's random and
//! the terrain the noise generator will make. The Horizon side implements [`Site`] over a
//! `GenerationContext`; tests use [`FlatSite`].

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Heightmap {
    WorldSurfaceWg,
    OceanFloorWg,
}

/// One block of a noise column (before carvers and features).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Air,
    Water,
    Lava,
    Solid,
}

impl Cell {
    pub fn is_fluid(self) -> bool {
        matches!(self, Cell::Water | Cell::Lava)
    }
}

/// One block of a noise column (before surface rules): air, a liquid, or anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noise {
    Air,
    Liquid,
    Solid,
}

pub trait Site {
    fn chunk(&self) -> [i32; 2];
    fn seed(&self) -> i64;
    fn sea_level(&self) -> i32;
    fn min_y(&self) -> i32;
    fn max_y(&self) -> i32;
    /// The first free y above the column's surface (Java `ChunkGenerator.getHeight`).
    fn height(&mut self, x: i32, z: i32, kind: Heightmap) -> i32;
    /// Whether the biome at x/y/z is one the structure may stand in (Java `biomePredicate`).
    fn biome_ok(&mut self, x: i32, y: i32, z: i32) -> bool;
    /// The column's solid blocks from `min_y()` up (Java `getColumnSample`), for underground sites.
    fn solid_column(&mut self, x: i32, z: i32) -> Vec<bool>;
    /// The column's blocks from `min_y()` up (Java `getColumnSample`), telling air from liquids.
    fn column(&mut self, x: i32, z: i32) -> Vec<Cell> {
        self.solid_column(x, z)
            .into_iter()
            .map(|solid| if solid { Cell::Solid } else { Cell::Air })
            .collect()
    }
    /// The column's noise blocks from `min_y()` up (Java `getColumnSample`), telling air from liquids.
    fn noise_column(&mut self, x: i32, z: i32) -> Vec<Noise> {
        self.solid_column(x, z)
            .into_iter()
            .map(|s| if s { Noise::Solid } else { Noise::Air })
            .collect()
    }
    /// A boolean key of the structure JSON (e.g. `desolate`), false when missing.
    fn flag(&self, key: &str) -> bool;

    fn next_long(&mut self) -> i64;
    fn next_int_bound(&mut self, bound: i32) -> i32;
    fn next_float(&mut self) -> f32;
    fn next_double(&mut self) -> f64;
    fn next_boolean(&mut self) -> bool;

    /// The middle block of the chunk (`ChunkPos.getCenterX/Z`).
    fn center(&self) -> [i32; 2] {
        let [cx, cz] = self.chunk();
        [cx * 16 + 8, cz * 16 + 8]
    }
}

/// The Java `TerrainColumns`: cached ground / water / biome samples for one site check.
pub struct Columns<'a> {
    site: &'a mut dyn Site,
    ground: HashMap<(i32, i32), i32>,
    water: HashMap<(i32, i32), bool>,
}

impl<'a> Columns<'a> {
    pub fn new(site: &'a mut dyn Site) -> Self {
        Self {
            site,
            ground: HashMap::new(),
            water: HashMap::new(),
        }
    }

    pub fn site(&mut self) -> &mut dyn Site {
        self.site
    }

    /// y of the top block (a water surface included).
    pub fn ground(&mut self, x: i32, z: i32) -> i32 {
        if let Some(&y) = self.ground.get(&(x, z)) {
            return y;
        }
        let y = self.site.height(x, z, Heightmap::WorldSurfaceWg) - 1;
        self.ground.insert((x, z), y);
        y
    }

    /// Whether the top of the column is a liquid: the ocean floor lies below the surface.
    pub fn water(&mut self, x: i32, z: i32) -> bool {
        if let Some(&w) = self.water.get(&(x, z)) {
            return w;
        }
        let ground = self.ground(x, z);
        let w = self.site.height(x, z, Heightmap::OceanFloorWg) < ground + 1;
        self.water.insert((x, z), w);
        w
    }

    /// Whether the biome at the top of the column is allowed.
    pub fn biome_allowed(&mut self, x: i32, z: i32) -> bool {
        let y = self.ground(x, z);
        self.site.biome_ok(x, y, z)
    }
}

/// A test site: flat ground at `ground` (top block y), water where `water` says, every biome allowed.
pub struct FlatSite {
    pub chunk: [i32; 2],
    pub seed: i64,
    pub ground: i32,
    pub water: fn(i32, i32) -> bool,
    pub rise: fn(i32, i32) -> i32,
    pub random: super::random::JavaRandom,
    pub min_y: i32,
    pub max_y: i32,
}

impl FlatSite {
    pub fn new(chunk: [i32; 2], seed: i64, ground: i32) -> Self {
        Self {
            chunk,
            seed,
            ground,
            water: |_, _| false,
            rise: |_, _| 0,
            random: super::random::JavaRandom::new(seed ^ 0x1234),
            min_y: -64,
            max_y: 319,
        }
    }
}

impl Site for FlatSite {
    fn chunk(&self) -> [i32; 2] {
        self.chunk
    }
    fn seed(&self) -> i64 {
        self.seed
    }
    fn sea_level(&self) -> i32 {
        63
    }
    fn min_y(&self) -> i32 {
        self.min_y
    }
    fn max_y(&self) -> i32 {
        self.max_y
    }
    fn height(&mut self, x: i32, z: i32, kind: Heightmap) -> i32 {
        let top = self.ground + (self.rise)(x, z) + 1;
        if kind == Heightmap::OceanFloorWg && (self.water)(x, z) {
            top - 3
        } else {
            top
        }
    }
    fn biome_ok(&mut self, _x: i32, _y: i32, _z: i32) -> bool {
        true
    }
    fn solid_column(&mut self, x: i32, z: i32) -> Vec<bool> {
        let top = self.ground + (self.rise)(x, z);
        (self.min_y()..=self.max_y()).map(|y| y <= top).collect()
    }
    fn flag(&self, _key: &str) -> bool {
        false
    }
    fn next_long(&mut self) -> i64 {
        self.random.next_long()
    }
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        self.random.next_int_bound(bound)
    }
    fn next_float(&mut self) -> f32 {
        self.random.next_float()
    }
    fn next_double(&mut self) -> f64 {
        self.random.next_double()
    }
    fn next_boolean(&mut self) -> bool {
        self.random.next_boolean()
    }
}
