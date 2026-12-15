//! A Beholder's lair (Java `world/gen/beholder`): a great domed cavern deep in the deepslate, reached by a spiral
//! stair from the surface. Two pieces: [`CavernPiece`] and [`ShaftPiece`].

use super::petrified as statues;

use super::block::{AIR, BlockSpec};
use super::canvas::{BBox, Canvas, Nbt, Pos};
use super::dir::Dir;
use super::families::RAY_GLAZED_STONE;
use super::lair::obstacle_box;
use super::obstacles::Tier;
use super::place;
use super::random::JavaRandom;
use super::site::{Heightmap, Site};
use super::{Piece, PieceData, Start, StructureDef};
use std::sync::Arc;

pub const BEHOLDER_LAIR: StructureDef = StructureDef {
    name: "beholder_lair",
    blocks: BLOCKS,
    locate,
    load,
};

const HOARD: &str = "dndclasses:chests/beholder_lair";

/// The cavern floor is somewhere in this range of y.
const MIN_FLOOR: i32 = -38;
const FLOOR_RANGE: i32 = 20;

/// Java `BeholderLairStructure.getStructurePosition`.
fn locate(site: &mut dyn Site) -> Option<Start> {
    let [x, z] = site.center();
    let floor = MIN_FLOOR + site.next_int_bound(FLOOR_RANGE);
    if floor - 4 <= site.min_y() {
        return None;
    }
    // The cavern's biome has to be allowed.
    // TODO(horizon-api): the Java also refused the deep dark (ancient cities) by biome key; a GenerationContext's
    // biomes are opaque, so the structure's biome tag has to leave the deep dark out.
    if !site.biome_ok(x, floor + 6, z) {
        return None;
    }
    // The stair comes up on dry land.
    let shaft_x = x + SHAFT_OFFSET;
    let surface = site.height(shaft_x, z, Heightmap::WorldSurfaceWg) - 1;
    let seabed = site.height(shaft_x, z, Heightmap::OceanFloorWg) - 1;
    if surface != seabed || surface < site.sea_level() || surface - floor < 20 {
        return None;
    }
    let center = [x, floor, z];
    let seed = site.next_long();
    Some(Start {
        pos: center,
        pieces: vec![
            Arc::new(CavernPiece { center, seed }),
            Arc::new(ShaftPiece {
                bottom: [shaft_x, floor, z],
                top: surface,
                seed,
            }),
        ],
    })
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    match kind {
        "cavern" => Ok(Arc::new(CavernPiece {
            center: f.get_pos("Center")?,
            seed: f.get_long("Seed")?,
        })),
        "shaft" => Ok(Arc::new(ShaftPiece {
            bottom: f.get_pos("Bottom")?,
            top: f.get_int("Top")?,
            seed: f.get_long("Seed")?,
        })),
        other => Err(format!("unknown beholder lair piece {other}")),
    }
}

const BLOCKS: &[&str] = &[
    "dndclasses:greater_arcane_seal",
    "minecraft:air",
    "minecraft:deepslate",
    "minecraft:obsidian",
    "minecraft:verdant_froglight",
    "minecraft:moss_block",
    "minecraft:red_terracotta",
    "minecraft:calcite",
    "minecraft:polished_blackstone",
    "minecraft:polished_deepslate",
    "minecraft:deepslate_tiles",
    "minecraft:cracked_deepslate_tiles",
    "minecraft:tuff",
    "minecraft:shroomlight",
    "minecraft:crying_obsidian",
    "minecraft:amethyst_block",
    "minecraft:cobbled_deepslate",
    "minecraft:smooth_basalt",
    "minecraft:soul_lantern",
    "minecraft:deepslate_bricks",
    "minecraft:chest",
    "minecraft:lectern",
    "minecraft:pointed_dripstone",
    "minecraft:gold_block",
    "minecraft:raw_gold_block",
    "minecraft:bone_block",
    "minecraft:cobweb",
    "minecraft:skeleton_skull",
    "minecraft:mossy_cobblestone",
    "minecraft:cracked_stone_bricks",
    "minecraft:mossy_cobblestone_wall",
    "dndclasses:ray_glazed_stone",
    "dndclasses:ray_glazed_stone_stairs",
    "dndclasses:eye_stalk_growth",
    "dndclasses:petrified_remains",
];

/// `MathHelper.hashCode(x, y, z)`.
fn mc_hash(x: i32, y: i32, z: i32) -> i64 {
    let mut l = i64::from(x.wrapping_mul(3_129_871))
        ^ i64::from(z).wrapping_mul(116_129_781)
        ^ i64::from(y);
    l = l
        .wrapping_mul(l)
        .wrapping_mul(42_317_861)
        .wrapping_add(l.wrapping_mul(11));
    l >> 16
}

/// A cheap, repeatable hash of a block position, in [0, 1) (Java `BeholderLairStructures.noise`).
fn noise(seed: i64, x: i32, y: i32, z: i32) -> f32 {
    let mut h = mc_hash(x, y, z) ^ seed;
    h = h
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    h ^= ((h as u64) >> 29) as i64;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9_u64 as i64);
    (((h as u64) >> 40) & 0xFF_FFFF) as f32 / 0x100_0000 as f32
}

/// Horizontal radius of the dome at the floor, and its height above the floor.
pub const RADIUS: i32 = 16;
const HEIGHT: i32 = 12;
/// Thickness of the wall shell.
const SHELL: i32 = 2;
const STATUES: i32 = 5;
/// Petrified Remains blocks (kneeling statues), on top of the armour-stand ones.
const REMAINS: i32 = 6;
/// Chance an open cell against the wall or ceiling grows an Eye-Stalk Growth.
const EYE_STALK_CHANCE: f32 = 0.06;
const DRIPSTONES: i32 = 24;
/// The Beholder hovers this far above the floor.
const HOVER: i32 = 5;
/// The side vault's inside runs from this far east of the centre...
const VAULT_X1: i32 = 16;
/// ...to this far, beside the shaft.
const VAULT_X2: i32 = 18;
/// How far east of the cavern centre the shaft stands.
pub const SHAFT_OFFSET: i32 = RADIUS + 4;

fn set(c: &mut dyn Canvas, p: Pos, s: BlockSpec) {
    c.set(p, s);
}

fn hanging_soul_lantern() -> BlockSpec {
    BlockSpec::new("minecraft:soul_lantern").flag("hanging", true)
}

/// The Beholder's cavern (Java `BeholderCavernPiece`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CavernPiece {
    /// The middle of the floor (the eye's pupil).
    pub center: Pos,
    pub seed: i64,
}

impl Piece for CavernPiece {
    fn kind(&self) -> &'static str {
        "cavern"
    }

    fn bbox(&self) -> BBox {
        let [x, y, z] = self.center;
        let r = RADIUS + SHELL + 1;
        BBox::new(
            [x - r, y - 3, z - r],
            [x + r, y + HEIGHT + SHELL + 1, z + r],
        )
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center).long("Seed", self.seed);
    }

    fn build(&self, c: &mut dyn Canvas) {
        self.generate(c);
    }
}

impl CavernPiece {
    /// How far (dx, dy, dz) from the floor centre is through the dome: below 1 is inside.
    fn shape(&self, dx: i32, dy: i32, dz: i32) -> f64 {
        let horizontal = f64::from(dx * dx + dz * dz) / f64::from(RADIUS * RADIUS);
        let vertical = if dy > 0 {
            f64::from(dy * dy) / f64::from(HEIGHT * HEIGHT)
        } else {
            0.0
        };
        let rough = (f64::from(noise(self.seed, dx >> 1, dy >> 1, dz >> 1)) - 0.5) * 0.14;
        (horizontal + vertical).sqrt() - rough
    }

    fn generate(&self, c: &mut dyn Canvas) {
        let [cx, y0, cz] = self.center;
        let inner_wall = 1.0 + 1.0 / f64::from(RADIUS);
        let outer_wall = 1.0 + f64::from(SHELL) / f64::from(RADIUS);
        let bbox = self.bbox();
        let chunk = c.chunk_box();
        for x in bbox.min[0].max(chunk.min[0])..=bbox.max[0].min(chunk.max[0]) {
            for z in bbox.min[2].max(chunk.min[2])..=bbox.max[2].min(chunk.max[2]) {
                for y in bbox.min[1]..=bbox.max[1] {
                    let (dx, dy, dz) = (x - cx, y - y0, z - cz);
                    let pos = [x, y, z];
                    let s = self.shape(dx, dy, dz);
                    let n = noise(self.seed, x, y, z);
                    if dy > 0 && s < 1.0 {
                        c.set(pos, self.eye_stalk_at(dx, dy, dz));
                    } else if dy == 0 && s < 1.0 {
                        c.set(pos, floor(dx, dz, n));
                    } else if dy >= 0 && s < inner_wall {
                        c.set(pos, wall(dy, n));
                    } else if s < outer_wall {
                        // The rest of the shell, and under the floor: only fill gaps (caves, water, lava).
                        if c.probe(pos).is_some_and(|p| p.soft()) {
                            c.set(pos, BlockSpec::new("minecraft:deepslate"));
                        }
                    }
                }
            }
        }

        self.tunnel(c, cx, y0, cz);
        self.side_vault(c, cx, y0, cz);

        // Everything below draws from the seed in the same order in every chunk.
        let mut random = JavaRandom::new(self.seed);
        for _ in 0..DRIPSTONES {
            let angle = random.next_double() * std::f64::consts::PI * 2.0;
            let r = random.next_double().sqrt() * f64::from(RADIUS - 3);
            let length = 1 + random.next_int_bound(3);
            self.dripstone(
                c,
                cx + (angle.cos() * r).round() as i32,
                cz + (angle.sin() * r).round() as i32,
                length,
            );
        }

        let hx = cx - RADIUS + 4;
        self.remains(c, cx, y0, cz, hx);

        // Adventurers turned to stone, all facing the middle, shields up against the gaze.
        let turn = random.next_double() * std::f64::consts::PI * 2.0;
        for i in 0..STATUES {
            let angle = turn
                + std::f64::consts::PI * 2.0 * f64::from(i) / f64::from(STATUES)
                + (random.next_double() - 0.5) * 0.6;
            let r = 7.5 + random.next_double() * 4.0;
            let sx = cx + (angle.cos() * r).round() as i32;
            let sz = cz + (angle.sin() * r).round() as i32;
            let weapon = random.next_int_bound(4);
            let helmet = random.next_boolean();
            let lean = (random.next_float() - 0.5) * 30.0;
            let at = [sx, y0 + 1, sz];
            if c.contains(at) && (sx - hx).abs() + (sz - cz).abs() > 5 {
                statues::adventurer(c, at, f64::from(cx), f64::from(cz), weapon, helmet, lean);
            }
        }

        // The hoard, against the west wall (the tunnel is east).
        let loot_seed = random.next_long();
        for dx in -2..=2 {
            for dz in -3..=3 {
                let r = random.next_float();
                if dx * dx + dz * dz > 8 || r > 0.55 || (dx == 0 && dz == 0) {
                    continue;
                }
                let heap = if r < 0.08 {
                    "minecraft:gold_block"
                } else if r < 0.2 {
                    "minecraft:raw_gold_block"
                } else if r < 0.3 {
                    "minecraft:bone_block"
                } else if r < 0.38 {
                    "minecraft:amethyst_block"
                } else if r < 0.45 {
                    "minecraft:cobweb"
                } else {
                    "minecraft:skeleton_skull"
                };
                set(c, [hx + dx, y0 + 1, cz + dz], BlockSpec::new(heap));
            }
        }
        place::container(
            c,
            [hx, y0 + 1, cz],
            BlockSpec::new("minecraft:chest").facing(Dir::East),
            HOARD,
            loot_seed,
        );

        // And the eye tyrant itself.
        let home = [cx, y0 + HOVER, cz];
        if c.contains(home) {
            let yaw = random.next_float() * 360.0;
            let mut nbt = place::mob_nbt("dndclasses:beholder", home, yaw, true);
            // TODO(merge): entities — BeholderEntity.setHome reads this attachment.
            place::attach(
                &mut nbt,
                "home",
                Nbt::compound().with("pos", Nbt::pos(home)),
            );
            c.entity(nbt);
        }
    }

    /// Air, or now and then an Eye-Stalk Growth where the cell backs onto the wall or ceiling.
    fn eye_stalk_at(&self, dx: i32, dy: i32, dz: i32) -> BlockSpec {
        if dx >= RADIUS - 6 && (-7..=3).contains(&dz) {
            return AIR;
        }
        if noise(self.seed ^ 0xE7_E5A1, dx, dy, dz) >= EYE_STALK_CHANCE {
            return AIR;
        }
        for support in [Dir::Up, Dir::North, Dir::South, Dir::East, Dir::West] {
            let [ox, oy, oz] = support.offset();
            if self.shape(dx + ox, dy + oy, dz + oz) >= 1.0 {
                return BlockSpec::new("dndclasses:eye_stalk_growth").facing(support.opposite());
            }
        }
        AIR
    }

    /// Petrified Remains kneeling by the walls, facing the middle. Its random is its own.
    fn remains(&self, c: &mut dyn Canvas, cx: i32, y0: i32, cz: i32, hx: i32) {
        let mut random = JavaRandom::new(self.seed ^ 0x9E_7121);
        for _ in 0..REMAINS {
            let angle = random.next_double() * std::f64::consts::PI * 2.0;
            let r = 12.0 + random.next_double() * 1.5;
            let x = cx + (angle.cos() * r).round() as i32;
            let z = cz + (angle.sin() * r).round() as i32;
            let at = [x, y0 + 1, z];
            if !c.contains(at)
                || (x - hx).abs() + (z - cz).abs() <= 5
                || (x - cx >= RADIUS - 6 && (z - cz).abs() <= 3)
                || !c.probe(at).is_some_and(|p| p.air)
            {
                continue;
            }
            c.set(at, statues::remains_facing(at, cx, cz));
        }
    }

    /// A three-wide ray-glazed tunnel east from the cavern wall to the stair.
    fn tunnel(&self, c: &mut dyn Canvas, cx: i32, y0: i32, cz: i32) {
        let from = cx + RADIUS - 4;
        let to = cx + SHAFT_OFFSET - 2;
        for x in from..=to {
            for dz in -2..=2 {
                for dy in 0..=4 {
                    let pos = [x, y0 + dy, cz + dz];
                    let inside = dz.abs() <= 1 && (1..=3).contains(&dy);
                    if inside {
                        set(c, pos, AIR);
                    } else if dy == 0 && dz.abs() <= 1 {
                        set(c, pos, BlockSpec::new("minecraft:deepslate_tiles"));
                    } else if self.shape(x - cx, dy, dz) >= 1.0 {
                        set(c, pos, RAY_GLAZED_STONE.base());
                    }
                }
            }
        }
        for dz in [-1, 1] {
            set(c, [to, y0 + 3, cz + dz], hanging_soul_lantern());
        }
    }

    /// The side vault off the tunnel's north wall, behind a Greater Arcane Seal. Its random is its own.
    fn side_vault(&self, c: &mut dyn Canvas, cx: i32, y0: i32, cz: i32) {
        let mut random = JavaRandom::new(self.seed ^ 0x5E_A1ED);
        let loot_seed = random.next_long();
        for x in cx + VAULT_X1 - 1..=cx + VAULT_X2 + 1 {
            for z in cz - 6..=cz - 2 {
                for y in y0..=y0 + 4 {
                    let inside = x >= cx + VAULT_X1
                        && x <= cx + VAULT_X2
                        && (cz - 5..=cz - 3).contains(&z)
                        && y > y0
                        && y < y0 + 4;
                    let state = if inside {
                        AIR
                    } else if y == y0 {
                        BlockSpec::new("minecraft:deepslate_tiles")
                    } else {
                        BlockSpec::new("minecraft:deepslate_bricks")
                    };
                    set(c, [x, y, z], state);
                }
            }
        }
        place::container(
            c,
            [cx + VAULT_X1 + 1, y0 + 1, cz - 5],
            BlockSpec::new("minecraft:chest").facing(Dir::South),
            HOARD,
            loot_seed,
        );
        set(
            c,
            [cx + VAULT_X2, y0 + 1, cz - 5],
            BlockSpec::new("minecraft:lectern"),
        );
        set(c, [cx + VAULT_X1, y0 + 3, cz - 4], hanging_soul_lantern());
        let from = [cx + VAULT_X1, y0 + 1, cz - 2];
        obstacle_box(
            c,
            from,
            [from[0] + 1, from[1] + 1, from[2]],
            "greater_arcane_seal",
            Tier::VeryHard,
            false,
        );
    }

    /// Hangs a dripstone of `length` from the dome's ceiling over (x, z).
    fn dripstone(&self, c: &mut dyn Canvas, x: i32, z: i32, length: i32) {
        let [cx, y0, cz] = self.center;
        let Some(top) = (3..=HEIGHT + 1)
            .rev()
            .find(|&dy| self.shape(x - cx, dy, z - cz) < 1.0)
        else {
            return;
        };
        let mut i = 0;
        while i < length && top - i > 3 {
            let thickness = if i == length - 1 {
                "tip"
            } else if i == 0 && length > 2 {
                "base"
            } else {
                "frustum"
            };
            set(
                c,
                [x, y0 + top - i, z],
                BlockSpec::new("minecraft:pointed_dripstone")
                    .with("vertical_direction", "down")
                    .with("thickness", thickness),
            );
            i += 1;
        }
    }
}

/// The floor: a great eye of calcite and blackstone round a glowing iris, in cracked deepslate tiles.
fn floor(dx: i32, dz: i32, n: f32) -> BlockSpec {
    let d = f64::from(dx * dx + dz * dz).sqrt();
    let (fx, fz) = (f64::from(dx), f64::from(dz));
    let name = if d < 1.6 {
        "minecraft:obsidian"
    } else if d < 4.2 {
        if n < 0.85 {
            "minecraft:verdant_froglight"
        } else {
            "minecraft:moss_block"
        }
    } else if (fx / 10.0) * (fx / 10.0) + (fz / 5.5) * (fz / 5.5) < 1.0 {
        if n < 0.07 {
            "minecraft:red_terracotta"
        } else {
            "minecraft:calcite"
        }
    } else if (fx / 11.0) * (fx / 11.0) + (fz / 6.5) * (fz / 6.5) < 1.0 {
        "minecraft:polished_blackstone"
    } else if n < 0.35 {
        "minecraft:polished_deepslate"
    } else if n < 0.65 {
        "minecraft:deepslate_tiles"
    } else if n < 0.85 {
        "minecraft:cracked_deepslate_tiles"
    } else {
        "minecraft:tuff"
    };
    BlockSpec::new(name)
}

/// The inside of the dome: stone melted glassy by disintegration rays.
fn wall(dy: i32, n: f32) -> BlockSpec {
    if dy > HEIGHT / 2 && n < 0.02 {
        return BlockSpec::new("minecraft:shroomlight");
    }
    if n < 0.05 {
        return BlockSpec::new("minecraft:crying_obsidian");
    }
    if n < 0.08 {
        return BlockSpec::new("minecraft:amethyst_block");
    }
    if n < 0.62 {
        return RAY_GLAZED_STONE.base();
    }
    BlockSpec::new(if n < 0.74 {
        "minecraft:deepslate"
    } else if n < 0.84 {
        "minecraft:tuff"
    } else if n < 0.92 {
        "minecraft:cobbled_deepslate"
    } else {
        "minecraft:smooth_basalt"
    })
}

/// The eight cells round the shaft's pillar, in climbing order.
const RING: [[i32; 2]; 8] = [
    [-1, -1],
    [0, -1],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
];

/// The way down (Java `BeholderShaftPiece`): a 5x5 shaft walled in Ray-glazed Stone round a central pillar, with
/// a spiral stair from the tunnel at its foot to a crumbling ring of wall on the surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaftPiece {
    /// Centre of the shaft at the cavern floor's height.
    pub bottom: Pos,
    /// y of the ground at the top.
    pub top: i32,
    pub seed: i64,
}

impl Piece for ShaftPiece {
    fn kind(&self) -> &'static str {
        "shaft"
    }

    fn bbox(&self) -> BBox {
        let [x, y, z] = self.bottom;
        BBox::new([x - 2, y, z - 2], [x + 2, self.top + 3, z + 2])
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Bottom", self.bottom)
            .int("Top", self.top)
            .long("Seed", self.seed);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let [sx, y0, sz] = self.bottom;
        for y in y0..=self.top + 3 {
            for dx in -2..=2 {
                for dz in -2..=2 {
                    let pos = [sx + dx, y, sz + dz];
                    if !c.contains(pos) {
                        continue;
                    }
                    let n = noise(self.seed, pos[0], y, pos[2]);
                    if let Some(state) = self.block_at(dx, y, dz, n) {
                        c.set(pos, state);
                    }
                }
            }
        }
    }
}

impl ShaftPiece {
    /// What goes at (dx, y, dz) from the shaft's axis, or `None` to leave the world as it is.
    fn block_at(&self, dx: i32, y: i32, dz: i32, n: f32) -> Option<BlockSpec> {
        let y0 = self.bottom[1];
        let ring = dx.abs().max(dz.abs());
        if y == y0 {
            return Some(RAY_GLAZED_STONE.base());
        }
        if ring == 2 {
            // The doorway from the tunnel, on the west side.
            if dx == -2 && dz.abs() <= 1 && y <= y0 + 3 {
                return Some(AIR);
            }
            if y <= self.top {
                let surface = y > self.top - 3;
                return Some(if surface {
                    BlockSpec::new(if n < 0.5 {
                        "minecraft:mossy_cobblestone"
                    } else {
                        "minecraft:cracked_stone_bricks"
                    })
                } else if n < 0.08 {
                    BlockSpec::new("minecraft:smooth_basalt")
                } else {
                    RAY_GLAZED_STONE.base()
                });
            }
            // A broken parapet round the top, gaps to climb out through.
            if y == self.top + 1 && (dx + dz) % 2 == 0 && n < 0.7 {
                return Some(BlockSpec::new("minecraft:mossy_cobblestone_wall"));
            }
            return Some(AIR);
        }
        if ring == 0 {
            if y <= self.top {
                return Some(BlockSpec::new("minecraft:polished_deepslate"));
            }
            return Some(if y == self.top + 1 {
                BlockSpec::new("minecraft:soul_lantern")
            } else {
                AIR
            });
        }
        // The stair: step s sits in ring cell s % 8, one block above the last.
        let step = y - (y0 + 1);
        let cell = RING
            .iter()
            .position(|r| r[0] == dx && r[1] == dz)
            .map_or(-1, |i| i as i32);
        if y <= self.top && step % RING.len() as i32 == cell {
            let from = RING[((cell + RING.len() as i32 - 1) % RING.len() as i32) as usize];
            let to = RING[cell as usize];
            let facing = match (to[0] - from[0], to[1] - from[1]) {
                (1, 0) => Dir::East,
                (-1, 0) => Dir::West,
                (0, 1) => Dir::South,
                _ => Dir::North,
            };
            return Some(RAY_GLAZED_STONE.stairs(facing, false));
        }
        if y > y0 + 3 && (y - y0 - 3) % 16 == 0 && cell == 3 && y < self.top - 2 {
            // Now and then a lantern hung under the stair above.
            return Some(hanging_soul_lantern());
        }
        Some(AIR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::Recorder;
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;

    fn lair() -> Start {
        let mut site = FlatSite::new([2, 5], 11, 80);
        for cx in 0..40 {
            site.chunk = [cx, 5];
            if let Some(start) = locate(&mut site) {
                return start;
            }
        }
        panic!("no beholder lair site");
    }

    #[test]
    fn builds_a_whole_lair() {
        let start = lair();
        let rec = testing::build_all(&start);
        testing::assert_declared(&BEHOLDER_LAIR, &rec);
        testing::assert_round_trip(&BEHOLDER_LAIR, &start);
        let beholders = rec
            .entities
            .iter()
            .filter(|e| e.get("id") == Some(&Nbt::str("dndclasses:beholder")))
            .count();
        assert_eq!(beholders, 1);
        let hoards = rec
            .block_entities
            .values()
            .filter(|n| n.get("LootTable") == Some(&Nbt::str(HOARD)))
            .count();
        assert_eq!(hoards, 2);
    }

    #[test]
    fn same_lair_in_every_chunk() {
        let start = lair();
        let whole = testing::build_all(&start);
        let mut merged = std::collections::HashMap::new();
        let mut entities = 0;
        let mut bbox = start.pieces[0].bbox();
        bbox.encapsulate(&start.pieces[1].bbox());
        for cx in bbox.min[0].div_euclid(16)..=bbox.max[0].div_euclid(16) {
            for cz in bbox.min[2].div_euclid(16)..=bbox.max[2].div_euclid(16) {
                let area = BBox::new(
                    [cx * 16, whole.area.min[1], cz * 16],
                    [cx * 16 + 15, whole.area.max[1], cz * 16 + 15],
                );
                let mut rec = Recorder::new(area, start.pos[1]);
                for p in &start.pieces {
                    p.build(&mut rec);
                }
                entities += rec.entities.len();
                merged.extend(rec.blocks);
            }
        }
        assert_eq!(merged, whole.blocks);
        assert_eq!(entities, whole.entities.len());
    }

    #[test]
    fn hash_code_matches_java() {
        // MathHelper.hashCode(1, 2, 3) worked out by hand from the Java expression.
        let l: i64 = i64::from(3_129_871_i32) ^ (3 * 116_129_781) ^ 2;
        let expected = (l
            .wrapping_mul(l)
            .wrapping_mul(42_317_861)
            .wrapping_add(l * 11))
            >> 16;
        assert_eq!(mc_hash(1, 2, 3), expected);
    }
}
