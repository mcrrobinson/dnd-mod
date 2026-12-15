//! The Underdark's giant fungi and wall shelves (Java `world/underdark/feature`): the feature types
//! `dndclasses:giant_zurkhwood`, `dndclasses:nightlight_tower` and `dndclasses:shelf_fungus`, as pure code over
//! [`FungusWorld`]. The configured and placed features naming them are data (assets package).

use crate::world::layout::block::{BlockSpec, int_str};
use crate::world::layout::canvas::{Pos, add};
use crate::world::layout::dir::{Axis, Dir};

pub const ZURKHWOOD_STEM: &str = "dndclasses:zurkhwood_stem";
pub const ZURKHWOOD_CAP: &str = "dndclasses:zurkhwood_cap";
pub const ZURKHWOOD_GILLS: &str = "dndclasses:zurkhwood_gills";
pub const NIGHTLIGHT_CAP: &str = "dndclasses:nightlight_cap";
pub const SPORE_DRIP: &str = "dndclasses:spore_drip";
pub const RIPPLEBARK: &str = "dndclasses:ripplebark";
pub const FUNGAL_LOAM: &str = "dndclasses:fungal_loam";
pub const FAERZRESS_STONE: &str = "dndclasses:faerzress_stone";
pub const BLUECAP: &str = "dndclasses:bluecap";

/// Every block id the features place.
pub const BLOCKS: &[&str] = &[
    ZURKHWOOD_STEM,
    ZURKHWOOD_CAP,
    ZURKHWOOD_GILLS,
    NIGHTLIGHT_CAP,
    SPORE_DRIP,
    RIPPLEBARK,
];

/// Ripplebark's highest age (Java `RipplebarkBlock.MAX_AGE`).
const RIPPLEBARK_MAX_AGE: i32 = 2;

/// `Direction.Type.HORIZONTAL` order, for `HORIZONTAL.random(random)`.
const HORIZONTAL: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];

/// What a fungus feature reads and writes, and the placed feature's random.
pub trait FungusWorld {
    /// The block id at `pos`, `None` where it can't be read.
    fn name(&mut self, pos: Pos) -> Option<String>;
    /// Whether `pos` holds a liquid.
    fn fluid(&mut self, pos: Pos) -> bool;
    /// Whether the block at `pos` has a full solid face towards `face`.
    fn solid_face(&mut self, pos: Pos, face: Dir) -> bool;
    /// Writes `state`; `notify_all` is Java's `NOTIFY_ALL` (else `NOTIFY_LISTENERS`).
    fn set(&mut self, pos: Pos, state: BlockSpec, notify_all: bool);
    fn out_of_height(&mut self, y: i32) -> bool;
    /// Whether `pos` is in or next to a chunk an Underdark settlement covers (Java `UnderdarkSite.inSettlement`).
    fn in_settlement(&mut self, pos: Pos) -> bool;
    fn next_int(&mut self, bound: i32) -> i32;
    fn next_float(&mut self) -> f32;
}

/// `minecraft:dirt` (26.3).
const DIRT_TAG: &[&str] = &[
    "minecraft:dirt",
    "minecraft:grass_block",
    "minecraft:podzol",
    "minecraft:coarse_dirt",
    "minecraft:mycelium",
    "minecraft:rooted_dirt",
    "minecraft:moss_block",
    "minecraft:pale_moss_block",
    "minecraft:mud",
    "minecraft:muddy_mangrove_roots",
];

/// Ground a giant fungus can stand on.
pub fn is_soil(name: &str) -> bool {
    matches!(
        name,
        FUNGAL_LOAM
            | FAERZRESS_STONE
            | "minecraft:mycelium"
            | "minecraft:gravel"
            | "minecraft:clay"
            | "minecraft:moss_block"
            | "minecraft:deepslate"
            | "minecraft:tuff"
            | "minecraft:stone"
    ) || DIRT_TAG.contains(&name)
}

/// Small plants a fungus grows through (the Java tested `Material.PLANT`/`REPLACEABLE_PLANT`).
// TODO(horizon-api): no block-material or tag read here; this list stands in for the two plant materials.
fn is_small_plant(name: &str) -> bool {
    const PLANTS: &[&str] = &[
        "minecraft:short_grass",
        "minecraft:tall_grass",
        "minecraft:fern",
        "minecraft:large_fern",
        "minecraft:dead_bush",
        "minecraft:brown_mushroom",
        "minecraft:red_mushroom",
        "minecraft:crimson_fungus",
        "minecraft:warped_fungus",
        "minecraft:crimson_roots",
        "minecraft:warped_roots",
        "minecraft:nether_sprouts",
        "minecraft:hanging_roots",
        "minecraft:moss_carpet",
        "minecraft:small_dripleaf",
        "minecraft:big_dripleaf",
        "minecraft:big_dripleaf_stem",
        "minecraft:spore_blossom",
        "minecraft:vine",
        "minecraft:cave_vines",
        "minecraft:cave_vines_plant",
        "minecraft:glow_lichen",
        "dndclasses:faerie_lichen",
        "dndclasses:zurkhwood_spores",
        "dndclasses:nightlight_spores",
        BLUECAP,
        "dndclasses:trillimac",
        "dndclasses:barrelstalk",
    ];
    PLANTS.contains(&name) || name.ends_with("_sapling") || name.ends_with("_tulip")
}

/// Whether a fungus may grow into `pos`: air or a small plant, never water or solid rock.
pub fn can_replace(w: &mut dyn FungusWorld, pos: Pos) -> bool {
    let Some(name) = w.name(pos) else {
        return false;
    };
    if matches!(
        name.as_str(),
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    ) {
        return true;
    }
    if w.fluid(pos) {
        return false;
    }
    is_small_plant(&name)
}

/// How many replaceable blocks there are straight up from `origin` (origin included), up to `max`.
pub fn room(w: &mut dyn FungusWorld, origin: Pos, max: i32) -> i32 {
    for i in 0..max {
        let pos = [origin[0], origin[1] + i, origin[2]];
        if w.out_of_height(pos[1]) || !can_replace(w, pos) {
            return i;
        }
    }
    max
}

fn place(w: &mut dyn FungusWorld, pos: Pos, state: BlockSpec) -> bool {
    if !can_replace(w, pos) {
        return false;
    }
    w.set(pos, state, true);
    true
}

/// Shows each placed cap block's skin only where it faces something that isn't part of the fungus.
fn dress_caps(w: &mut dyn FungusWorld, cap: &'static str, caps: &[Pos]) {
    for &pos in caps {
        let mut state = BlockSpec::new(cap);
        for d in [
            Dir::Down,
            Dir::Up,
            Dir::North,
            Dir::South,
            Dir::West,
            Dir::East,
        ] {
            let neighbour = w.name(add(pos, d.offset())).unwrap_or_default();
            let hidden =
                neighbour == cap || neighbour == ZURKHWOOD_STEM || neighbour == ZURKHWOOD_GILLS;
            state = state.flag(d.name(), !hidden);
        }
        w.set(pos, state, false);
    }
}

fn offset(pos: Pos, d: Dir, n: i32) -> Pos {
    [pos[0] + d.dx() * n, pos[1], pos[2] + d.dz() * n]
}

pub mod zurkhwood {
    //! A giant zurkhwood: a 1x1 stem 9-14 tall (60%) or 2x2 15-24 tall (40%), leaning one block every 6, under a
    //! flat cap of radius 4-7 with a one-block downturned rim and gills underneath, and 0-3 shelf caps.
    use super::*;

    pub const LEAN_EVERY: i32 = 6;
    pub const CLEARANCE: i32 = 3;
    pub const MIN_HEIGHT: i32 = 5;

    pub fn place_at(w: &mut dyn FungusWorld, origin: Pos) -> bool {
        if w.in_settlement(origin) {
            return false;
        }
        if !w.name(add(origin, [0, -1, 0])).is_some_and(|n| is_soil(&n)) {
            return false;
        }
        let thick = w.next_float() < 0.4 && fits_2x2(w, origin);
        let mut height = if thick {
            15 + w.next_int(10)
        } else {
            9 + w.next_int(6)
        };
        let mut radius = 4 + w.next_int(4);
        // The cap sits on the stem's top, with CLEARANCE free blocks above it.
        let room = room(w, origin, height + 1 + CLEARANCE);
        height = height.min(room - 1 - CLEARANCE);
        if height < MIN_HEIGHT {
            return false;
        }
        if height < 12 {
            radius = radius.min(3 + height / 3);
        }
        let lean = HORIZONTAL[w.next_int(4) as usize];
        let stem = BlockSpec::new(ZURKHWOOD_STEM).axis(Axis::Y);
        let size = if thick { 2 } else { 1 };
        let mut top = origin;
        for i in 0..height {
            top = offset(origin, lean, i / LEAN_EVERY);
            top[1] += i;
            for dx in 0..size {
                for dz in 0..size {
                    place(w, add(top, [dx, 0, dz]), stem);
                }
            }
        }
        let mut caps = Vec::new();
        let cap = BlockSpec::new(ZURKHWOOD_CAP);
        let gills = BlockSpec::new(ZURKHWOOD_GILLS);
        let centre = f64::from(size - 1) / 2.0;
        let cap_centre = add(top, [0, 1, 0]);
        for dx in -radius - 1..=radius + 1 {
            for dz in -radius - 1..=radius + 1 {
                let dist = (f64::from(dx) - centre).hypot(f64::from(dz) - centre);
                if dist > f64::from(radius) + 0.4 {
                    continue;
                }
                let cap_pos = add(cap_centre, [dx, 0, dz]);
                if place(w, cap_pos, cap) {
                    caps.push(cap_pos);
                }
                let below = add(cap_pos, [0, -1, 0]);
                if dist > f64::from(radius) - 0.6 {
                    if place(w, below, cap) {
                        caps.push(below);
                    }
                } else {
                    place(w, below, gills);
                }
            }
        }
        let shelves = w.next_int(4);
        for _ in 0..shelves {
            let y = height * 35 / 100 + w.next_int((height * 40 / 100).max(1));
            let mut at = offset(origin, lean, y / LEAN_EVERY);
            at[1] += y;
            let side = HORIZONTAL[w.next_int(4) as usize];
            let shelf_radius = 1 + w.next_int(2);
            let positive = matches!(side, Dir::East | Dir::South);
            let shelf_centre = offset(
                at,
                side,
                if positive {
                    size + shelf_radius - 1
                } else {
                    shelf_radius
                },
            );
            for dx in -shelf_radius..=shelf_radius {
                for dz in -shelf_radius..=shelf_radius {
                    if dx * dx + dz * dz <= shelf_radius * shelf_radius + 1 {
                        let p = add(shelf_centre, [dx, 0, dz]);
                        if place(w, p, cap) {
                            caps.push(p);
                        }
                    }
                }
            }
        }
        dress_caps(w, ZURKHWOOD_CAP, &caps);
        true
    }

    /// Whether the other three columns of a 2x2 stem have soil under them and room to start.
    fn fits_2x2(w: &mut dyn FungusWorld, origin: Pos) -> bool {
        [[1, 0, 0], [0, 0, 1], [1, 0, 1]].into_iter().all(|d| {
            let pos = add(origin, d);
            can_replace(w, pos) && w.name(add(pos, [0, -1, 0])).is_some_and(|n| is_soil(&n))
        })
    }
}

pub mod nightlight {
    //! A nightlight tower: a 1x1 zurkhwood stem with rings of glowing cap every 4-5 blocks (radius 2 on the
    //! lower half, 1 above), a domed cap of radius 2 on top, and 0-2 spore drips under the caps.
    use super::*;

    const CLEARANCE: i32 = 3;
    const MIN_HEIGHT: i32 = 4;

    /// `min_height`/`max_height`: 10-22 in the forests, 6-9 for one a Bluecap grows into.
    pub fn place_at(
        w: &mut dyn FungusWorld,
        origin: Pos,
        min_height: i32,
        max_height: i32,
    ) -> bool {
        if w.in_settlement(origin) {
            return false;
        }
        if !w.name(add(origin, [0, -1, 0])).is_some_and(|n| is_soil(&n)) {
            return false;
        }
        let mut height = min_height + w.next_int((max_height - min_height + 1).max(1));
        // The dome is two blocks over the stem's top.
        let room = room(w, origin, height + 2 + CLEARANCE);
        height = height.min(room - 2 - CLEARANCE);
        if height < MIN_HEIGHT {
            return false;
        }
        let stem = BlockSpec::new(ZURKHWOOD_STEM).axis(Axis::Y);
        let cap = BlockSpec::new(NIGHTLIGHT_CAP);
        for i in 0..height {
            place(w, add(origin, [0, i, 0]), stem);
        }
        let mut caps = Vec::new();
        // Rings up the stem.
        let mut y = 3 + w.next_int(2);
        while y <= height - 3 {
            let radius: i32 = if y < height / 2 { 2 } else { 1 };
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if (dx == 0 && dz == 0) || (dx.abs() == 2 && dz.abs() == 2) {
                        continue;
                    }
                    let pos = add(origin, [dx, y, dz]);
                    if place(w, pos, cap) {
                        caps.push(pos);
                    }
                }
            }
            y += 4 + w.next_int(2);
        }
        // The dome: a rim round the stem's top, a radius-2 layer over it and a radius-1 crown.
        let top = add(origin, [0, height, 0]);
        for dx in -2..=2_i32 {
            for dz in -2..=2_i32 {
                let corner = dx.abs() == 2 && dz.abs() == 2;
                let edge = dx.abs().max(dz.abs()) == 2;
                if corner {
                    continue;
                }
                if edge && place(w, add(top, [dx, -1, dz]), cap) {
                    caps.push(add(top, [dx, -1, dz]));
                }
                if place(w, add(top, [dx, 0, dz]), cap) {
                    caps.push(add(top, [dx, 0, dz]));
                }
                if dx.abs() + dz.abs() <= 1 && place(w, add(top, [dx, 1, dz]), cap) {
                    caps.push(add(top, [dx, 1, dz]));
                }
            }
        }
        dress_caps(w, NIGHTLIGHT_CAP, &caps);
        // Spore drips under a couple of caps.
        let mut drips = w.next_int(3);
        let mut tries = 0;
        while tries < 12 && drips > 0 && !caps.is_empty() {
            let under = add(caps[w.next_int(caps.len() as i32) as usize], [0, -1, 0]);
            let air = w
                .name(under)
                .is_some_and(|n| n.ends_with(":air") || n == "minecraft:air");
            if air && place(w, under, BlockSpec::new(SPORE_DRIP)) {
                drips -= 1;
            }
            tries += 1;
        }
        true
    }
}

pub mod shelf {
    //! A cluster of 2-6 Ripplebark shelves (random ages) on a cave wall near the origin: open air beside a solid
    //! wall within 4 blocks across and 3 up or down.
    use super::*;

    pub fn place_at(w: &mut dyn FungusWorld, origin: Pos) -> bool {
        if w.in_settlement(origin) {
            return false;
        }
        let wanted = 2 + w.next_int(5);
        let mut placed = 0;
        let mut tries = 0;
        while tries < 48 && placed < wanted {
            tries += 1;
            let pos = [
                origin[0] + w.next_int(9) - 4,
                origin[1] + w.next_int(7) - 3,
                origin[2] + w.next_int(9) - 4,
            ];
            if !w.name(pos).is_some_and(|n| n.ends_with(":air")) {
                continue;
            }
            let wall = HORIZONTAL[w.next_int(4) as usize];
            if !can_hang(w, pos, wall) {
                continue;
            }
            let age = w.next_int(RIPPLEBARK_MAX_AGE + 1);
            w.set(
                pos,
                BlockSpec::new(RIPPLEBARK)
                    .facing(wall)
                    .with("age", int_str(age)),
                false,
            );
            placed += 1;
        }
        placed > 0
    }

    /// Java `RipplebarkBlock.canHang`: the wall block has a solid face towards the shelf, and isn't magma.
    pub fn can_hang(w: &mut dyn FungusWorld, pos: Pos, wall: Dir) -> bool {
        let support = add(pos, wall.offset());
        w.name(support)
            .is_some_and(|n| n != "minecraft:magma_block")
            && w.solid_face(support, wall.opposite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::random::JavaRandom;
    use std::collections::HashMap;

    /// Fungal loam at y <= 0, air above up to `ceiling`, deepslate from there.
    struct Cave {
        blocks: HashMap<Pos, BlockSpec>,
        ceiling: i32,
        random: JavaRandom,
    }

    impl FungusWorld for Cave {
        fn name(&mut self, pos: Pos) -> Option<String> {
            Some(match self.blocks.get(&pos) {
                Some(b) => b.name.to_string(),
                None if pos[1] <= 0 => FUNGAL_LOAM.to_string(),
                None if pos[1] >= self.ceiling => "minecraft:deepslate".to_string(),
                None => "minecraft:air".to_string(),
            })
        }
        fn fluid(&mut self, _pos: Pos) -> bool {
            false
        }
        fn solid_face(&mut self, pos: Pos, _face: Dir) -> bool {
            self.name(pos).is_some_and(|n| !n.ends_with(":air"))
        }
        fn set(&mut self, pos: Pos, state: BlockSpec, _notify_all: bool) {
            self.blocks.insert(pos, state);
        }
        fn out_of_height(&mut self, y: i32) -> bool {
            !(-256..=-65 + 256).contains(&y)
        }
        fn in_settlement(&mut self, _pos: Pos) -> bool {
            false
        }
        fn next_int(&mut self, bound: i32) -> i32 {
            self.random.next_int_bound(bound)
        }
        fn next_float(&mut self) -> f32 {
            self.random.next_float()
        }
    }

    fn cave(ceiling: i32, seed: i64) -> Cave {
        Cave {
            blocks: HashMap::new(),
            ceiling,
            random: JavaRandom::new(seed),
        }
    }

    #[test]
    fn zurkhwood_grows_under_a_high_ceiling_and_not_a_low_one() {
        let mut w = cave(60, 1);
        assert!(zurkhwood::place_at(&mut w, [0, 1, 0]));
        assert!(w.blocks.values().any(|b| b.name == ZURKHWOOD_CAP));
        assert!(w.blocks.values().any(|b| b.name == ZURKHWOOD_GILLS));
        // Keeps 3 clear under the ceiling.
        assert!(w.blocks.keys().all(|p| p[1] < 60 - 3 + 1));
        let mut low = cave(8, 1);
        assert!(!zurkhwood::place_at(&mut low, [0, 1, 0]));
        assert!(low.blocks.is_empty());
    }

    #[test]
    fn nightlight_tower_has_a_dome_and_dressed_caps() {
        let mut w = cave(60, 5);
        assert!(nightlight::place_at(&mut w, [0, 1, 0], 10, 22));
        let caps: Vec<_> = w
            .blocks
            .values()
            .filter(|b| b.name == NIGHTLIGHT_CAP)
            .collect();
        assert!(!caps.is_empty());
        // A cap with a cap above it hides its top face.
        assert!(caps.iter().any(|b| b.prop("up") == Some("false")));
    }

    #[test]
    fn shelves_hang_on_walls() {
        let mut w = cave(4, 9);
        // A wall at x = 2.
        for y in 1..4 {
            for z in -5..=5 {
                w.blocks
                    .insert([2, y, z], BlockSpec::new("minecraft:deepslate"));
            }
        }
        let placed = shelf::place_at(&mut w, [0, 2, 0]);
        if placed {
            assert!(w.blocks.values().any(|b| b.name == RIPPLEBARK));
        }
    }
}
