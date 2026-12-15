//! A Troll Bridge (Java `TrollBridgeStructure` / `TrollBridgePiece`): a Zurkhwood bridge across a channel of the
//! Darklake, laid along local b (the front, +b, is one end), with a bone-strewn nook under one end where the
//! troll lives beside its toll chest.
//!
//! The site check reads the noise columns round the chunk's centre on a 5 x 5 grid [`STEP`] blocks apart, nearest
//! first. A point is open water when its column holds water at the lake's surface (the sea level less one) with
//! air above it and at least [`MIN_DEPTH`] deep. From there it walks east-west and north-south: each way it must
//! reach a bank within [`MAX_REACH`] blocks (solid at the surface, its top within [`MAX_BANK`] blocks, [`BANK_AIR`]
//! of air over it). The channel must be [`MIN_SPAN`] to [`MAX_SPAN`] wide with [`HEADROOM`] blocks of air over the
//! water in its middle. The first point and way that fit win; the bridge is centred on the channel.

use super::{TOLL_LOOT, frame, save_oriented};
use crate::world::layout::block::{BlockSpec, pillar};
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::ZURKHWOOD_PLANKS;
use crate::world::layout::random::JavaRandom;
use crate::world::layout::site::{Cell, Site};
use crate::world::layout::{Piece, PieceData, Start};
use crate::world::underdark::piece::{UnderdarkBuilder, noise, rock};
use crate::world::underdark::rift::cell as rift_cell;
use std::collections::HashMap;
use std::sync::Arc;

pub const STEP: i32 = 4;
pub const MIN_DEPTH: i32 = 2;
pub const MAX_REACH: i32 = 16;
pub const MAX_BANK: i32 = 6;
pub const BANK_AIR: i32 = 4;
pub const MIN_SPAN: i32 = 5;
pub const MAX_SPAN: i32 = 18;
pub const HEADROOM: i32 = 7;
/// Blocks of deck carried onto each bank past the water.
pub const ONTO_BANK: i32 = 2;

pub const POST_EVERY: i32 = 4;
pub const NOOK_WIDTH: i32 = 5;
pub const NOOK_DEPTH: i32 = 4;
pub const TROLL_RANGE: i32 = 10;
/// Air over the deck that's cleared.
const CLEAR: i32 = 3;

pub(super) const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:cobbled_deepslate",
    "minecraft:deepslate",
    "minecraft:dripstone_block",
    "minecraft:tuff",
    "minecraft:gravel",
    "minecraft:coarse_dirt",
    "minecraft:mud",
    "minecraft:bone_block",
    "minecraft:cobweb",
    "minecraft:skeleton_skull",
    "minecraft:soul_lantern",
    "minecraft:chest",
    "dndclasses:zurkhwood_planks",
    "dndclasses:zurkhwood_stairs",
    "dndclasses:zurkhwood_fence",
    "dndclasses:zurkhwood_stem",
];

/// The deck block's world y for a lake surface at `surface` and the higher bank `bank` above it.
pub fn deck_y(surface: i32, bank: i32) -> i32 {
    surface + 4.max(bank + 1)
}

/// Cached noise columns for one site check.
struct Columns<'a> {
    site: &'a mut dyn Site,
    min_y: i32,
    cache: HashMap<(i32, i32), Vec<Cell>>,
}

impl Columns<'_> {
    fn at(&mut self, x: i32, z: i32, y: i32) -> Cell {
        if !self.cache.contains_key(&(x, z)) {
            let column = self.site.column(x, z);
            self.cache.insert((x, z), column);
        }
        rift_cell(&self.cache[&(x, z)], self.min_y, y)
    }

    /// Whether column x, z is a liquid at the surface with air above, at least `depth` deep.
    fn water(&mut self, x: i32, z: i32, surface: i32, depth: i32) -> bool {
        if self.at(x, z, surface + 1) != Cell::Air {
            return false;
        }
        (surface - depth + 1..=surface).all(|y| self.at(x, z, y).is_fluid())
    }

    /// How far above the surface a bank's top lies, or -1 if column x, z isn't a bank.
    fn bank_top(&mut self, x: i32, z: i32, surface: i32) -> i32 {
        if self.at(x, z, surface) != Cell::Solid {
            return -1;
        }
        let mut top = surface;
        while top < surface + MAX_BANK + 1 && self.at(x, z, top + 1) == Cell::Solid {
            top += 1;
        }
        if top > surface + MAX_BANK {
            return -1;
        }
        if self.air(x, z, top + 1) >= BANK_AIR {
            top - surface
        } else {
            -1
        }
    }

    /// Air blocks from y upwards in column x, z (up to 16).
    fn air(&mut self, x: i32, z: i32, y: i32) -> i32 {
        let mut n = 0;
        while n < 16 && self.at(x, z, y + n) == Cell::Air {
            n += 1;
        }
        n
    }
}

/// A channel found: its middle, the way across, the water and bank figures (towards -across first).
struct Crossing {
    middle: Pos,
    across: Dir,
    near_water: i32,
    far_water: i32,
    near_bank: i32,
    far_bank: i32,
}

fn crossing(cols: &mut Columns<'_>, x: i32, z: i32, surface: i32, across: Dir) -> Option<Crossing> {
    let (dx, dz) = (across.dx(), across.dz());
    let mut reach = [0; 2];
    let mut bank = [0; 2];
    for side in 0..2 {
        let sign = if side == 0 { -1 } else { 1 };
        let mut d = 1;
        while d <= MAX_REACH && cols.water(x + sign * d * dx, z + sign * d * dz, surface, 1) {
            d += 1;
        }
        if d > MAX_REACH {
            return None;
        }
        let top = cols.bank_top(x + sign * d * dx, z + sign * d * dz, surface);
        if top < 0 {
            return None;
        }
        reach[side] = d;
        bank[side] = top;
    }
    let span = reach[0] + reach[1] - 1;
    if !(MIN_SPAN..=MAX_SPAN).contains(&span) {
        return None;
    }
    // Centre the bridge on the channel: shift by half the difference.
    let shift = (reach[1] - reach[0]) / 2;
    let (mx, mz) = (x + shift * dx, z + shift * dz);
    if !cols.water(mx, mz, surface, 1) || cols.air(mx, mz, surface + 1) < HEADROOM {
        return None;
    }
    let deck = deck_y(surface, bank[0].max(bank[1]));
    Some(Crossing {
        middle: [mx, deck + 1, mz],
        across,
        near_water: reach[0] + shift,
        far_water: reach[1] - shift,
        near_bank: bank[0],
        far_bank: bank[1],
    })
}

pub(super) fn locate(site: &mut dyn Site) -> Option<Start> {
    let surface = site.sea_level() - 1;
    let [x0, z0] = site.center();
    let min_y = site.min_y();
    let mut points = Vec::new();
    for i in -2..=2 {
        for j in -2..=2 {
            points.push([i * STEP, j * STEP]);
        }
    }
    points.sort_by_key(|p| p[0] * p[0] + p[1] * p[1]);
    let mut found = None;
    {
        let mut cols = Columns {
            site: &mut *site,
            min_y,
            cache: HashMap::new(),
        };
        'search: for [px, pz] in points {
            let (x, z) = (x0 + px, z0 + pz);
            if !cols.water(x, z, surface, MIN_DEPTH) {
                continue;
            }
            for across in [Dir::East, Dir::South] {
                if let Some(c) = crossing(&mut cols, x, z, surface, across) {
                    found = Some(c);
                    break 'search;
                }
            }
        }
    }
    let c = found?;
    let seed = site.next_long();
    let mut random = JavaRandom::new(seed);
    // The front is one way along the bridge, at random.
    let flip = random.next_boolean();
    let front = if flip { c.across.opposite() } else { c.across };
    let (near, far) = if flip {
        (c.far_water, c.near_water)
    } else {
        (c.near_water, c.far_water)
    };
    let (near_bank, far_bank) = if flip {
        (c.far_bank, c.near_bank)
    } else {
        (c.near_bank, c.far_bank)
    };
    let piece_seed = random.next_long();
    Some(Start {
        pos: c.middle,
        pieces: vec![Arc::new(BridgePiece::new(
            c.middle,
            front,
            piece_seed,
            near,
            far,
            near_bank,
            far_bank,
            surface - c.middle[1],
        ))],
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePiece {
    pub center: Pos,
    pub front: Dir,
    pub seed: i64,
    /// Distance from the centre to the first land towards -b.
    pub near: i32,
    /// Distance from the centre to the first land towards +b.
    pub far: i32,
    pub near_bank: i32,
    pub far_bank: i32,
    /// The water's top block, local y (negative).
    pub surface: i32,
    /// +1: the nook is at the +b end; -1: at the -b end.
    pub nook_side: i32,
}

impl BridgePiece {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        center: Pos,
        front: Dir,
        seed: i64,
        near: i32,
        far: i32,
        near_bank: i32,
        far_bank: i32,
        surface: i32,
    ) -> Self {
        Self {
            center,
            front,
            seed,
            near,
            far,
            near_bank,
            far_bank,
            surface,
            nook_side: if seed & 1 == 0 { 1 } else { -1 },
        }
    }

    fn nook_land(&self) -> i32 {
        if self.nook_side > 0 {
            self.far
        } else {
            self.near
        }
    }

    /// How far the deck runs towards `sign` (+1: +b).
    fn end(&self, sign: i32) -> i32 {
        let land = if sign > 0 { self.far } else { self.near };
        land + if sign == self.nook_side {
            NOOK_DEPTH + 1
        } else {
            ONTO_BANK
        }
    }

    /// Local b of a spot `d` blocks into the nook from its mouth.
    fn nook_b(&self, d: i32) -> i32 {
        self.nook_side * (self.nook_land() + d)
    }

    /// The deck's length, end to end.
    pub fn length(&self) -> i32 {
        self.end(1) + self.end(-1) + 1
    }

    /// The toll chest, in the world.
    pub fn chest(&self) -> Pos {
        frame(self.center, self.front).pos(0, self.surface + 1, self.nook_b(NOOK_DEPTH - 1))
    }

    /// Where the troll lives: the nook's mouth, in the world.
    pub fn nook(&self) -> Pos {
        frame(self.center, self.front).pos(0, self.surface + 1, self.nook_b(1))
    }

    fn in_nook(&self, c: i32) -> bool {
        let d = c * self.nook_side - self.nook_land();
        (-1..=NOOK_DEPTH).contains(&d)
    }

    /// Stairs from the deck's end `end` down to a bank `bank` blocks over the water.
    fn stairs(&self, b: &mut Builder<'_>, sign: i32, end: i32, bank: i32) {
        let bank_top = self.surface + bank;
        let stair = ZURKHWOOD_PLANKS.stairs(if sign > 0 { Dir::North } else { Dir::South }, false);
        let steps = -2 - bank_top;
        for i in 1..=steps {
            let c = end + sign * i;
            let y = -1 - i;
            for a in -1..=1 {
                b.set(a, y, c, stair);
                b.prop_up(
                    a,
                    y,
                    c,
                    BlockSpec::new("minecraft:cobbled_deepslate"),
                    8,
                    false,
                );
                for up in y + 1..=y + CLEAR {
                    b.clear(a, up, c);
                }
            }
        }
    }

    /// The troll's nook, its bones, the toll chest and the troll.
    fn build_nook(&self, b: &mut Builder<'_>) {
        let floor = self.surface;
        let half = NOOK_WIDTH / 2;
        for d in 0..=NOOK_DEPTH {
            let c = self.nook_b(d);
            for a in -half - 1..=half + 1 {
                let wall = a.abs() > half || d == NOOK_DEPTH;
                for y in floor - 1..=-1 {
                    if wall {
                        let r = rock(b);
                        b.set(a, y, c, r);
                    } else if y == floor - 1 {
                        b.solidify(a, y, c, BlockSpec::new("minecraft:cobbled_deepslate"));
                    } else if y == floor {
                        let n = noise(self.seed, a, y, c);
                        b.set(
                            a,
                            y,
                            c,
                            BlockSpec::new(if n < 0.4 {
                                "minecraft:gravel"
                            } else if n < 0.7 {
                                "minecraft:coarse_dirt"
                            } else if n < 0.85 {
                                "minecraft:mud"
                            } else {
                                "minecraft:bone_block"
                            }),
                        );
                    } else if y < -1 {
                        b.clear(a, y, c);
                    }
                }
            }
        }
        let y = floor + 1;
        let back = self.nook_b(NOOK_DEPTH - 1);
        // Heaps of bone in the back corners, skulls and webs about.
        for side in [-half, half] {
            b.set(side, y, back, BlockSpec::new("minecraft:bone_block"));
            b.set(side, y + 1, back, BlockSpec::new("minecraft:cobweb"));
            let r = b.next_int(16);
            b.set(
                side,
                y,
                self.nook_b(NOOK_DEPTH - 2),
                BlockSpec::new("minecraft:skeleton_skull").int("rotation", r),
            );
        }
        let r = b.next_int(16);
        b.set(
            -half,
            y,
            self.nook_b(1),
            BlockSpec::new("minecraft:skeleton_skull").int("rotation", r),
        );
        b.set(
            half,
            y + 2,
            self.nook_b(1),
            BlockSpec::new("minecraft:cobweb"),
        );
        b.set(
            half,
            y,
            self.nook_b(2),
            BlockSpec::new("minecraft:soul_lantern"),
        );
        b.chest(
            0,
            y,
            back,
            if self.nook_side > 0 {
                Dir::North
            } else {
                Dir::South
            },
            TOLL_LOOT,
        );
        let nook = self.nook_b(1);
        b.resident(0, y, nook, "dndclasses:troll", TROLL_RANGE, &mut |_| {});
    }
}

impl Piece for BridgePiece {
    fn kind(&self) -> &'static str {
        "troll_bridge"
    }

    fn bbox(&self) -> BBox {
        frame(self.center, self.front).bbox(
            [-4, self.surface - 24, -self.near - NOOK_DEPTH - 8],
            [4, CLEAR + 2, self.far + NOOK_DEPTH + 8],
        )
    }

    fn save(&self, out: &mut PieceData) {
        save_oriented(out, self.center, self.front, self.seed);
        out.int("Near", self.near)
            .int("Far", self.far)
            .int("NearBank", self.near_bank)
            .int("FarBank", self.far_bank)
            .int("Surface", self.surface)
            .int("Nook", self.nook_side);
    }

    fn build(&self, canvas: &mut dyn Canvas) {
        let mut b = Builder::new(canvas, self.seed, frame(self.center, self.front));
        let planks = ZURKHWOOD_PLANKS.base();
        let beam = pillar("dndclasses:zurkhwood_stem", Axis::Z);
        let pile = pillar("dndclasses:zurkhwood_stem", Axis::Y);
        let fence = ZURKHWOOD_PLANKS.fence();
        let fill = BlockSpec::new("minecraft:cobbled_deepslate");
        let minus = -self.end(-1);
        let plus = self.end(1);
        self.build_nook(&mut b);
        for c in minus..=plus {
            let over_water = c > -self.near && c < self.far;
            let over_nook = self.in_nook(c);
            for a in -2..=2 {
                for y in 0..=CLEAR {
                    b.clear(a, y, c);
                }
                b.set(a, -1, c, if a.abs() == 2 { beam } else { planks });
                if !over_water && !over_nook {
                    b.prop_up(a, -1, c, fill, 10, false);
                }
            }
            // Rails, posts every few blocks.
            let post = c == minus || c == plus || c.rem_euclid(POST_EVERY) == 0;
            for side in [-2, 2] {
                b.set(side, 0, c, fence);
                if post {
                    b.set(side, 1, c, fence);
                    if c == minus || c == plus {
                        b.set(
                            side,
                            2,
                            c,
                            BlockSpec::new("minecraft:skeleton_skull")
                                .int("rotation", if c == plus { 0 } else { 8 }),
                        );
                    } else if c.abs() <= POST_EVERY {
                        b.set(side, 2, c, BlockSpec::new("minecraft:soul_lantern"));
                    }
                }
                if over_water && c.rem_euclid(POST_EVERY) == 0 {
                    b.prop_up(side, -1, c, pile, 30, false);
                }
            }
        }
        self.stairs(&mut b, 1, plus, self.far_bank);
        self.stairs(&mut b, -1, minus, self.near_bank);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::Nbt;
    use crate::world::layout::testing;
    use crate::world::underdark::lair::TROLL_BRIDGE;

    /// A site with a lake channel 9 wide along x round the chunk centre, banks 2 above the water.
    struct Channel {
        inner: crate::world::layout::site::FlatSite,
    }

    impl Site for Channel {
        fn chunk(&self) -> [i32; 2] {
            self.inner.chunk()
        }
        fn seed(&self) -> i64 {
            self.inner.seed()
        }
        fn sea_level(&self) -> i32 {
            -222
        }
        fn min_y(&self) -> i32 {
            -256
        }
        fn max_y(&self) -> i32 {
            -65
        }
        fn height(&mut self, x: i32, z: i32, kind: crate::world::layout::site::Heightmap) -> i32 {
            self.inner.height(x, z, kind)
        }
        fn biome_ok(&mut self, _: i32, _: i32, _: i32) -> bool {
            true
        }
        fn solid_column(&mut self, _: i32, _: i32) -> Vec<bool> {
            Vec::new()
        }
        fn column(&mut self, x: i32, _z: i32) -> Vec<Cell> {
            let center = self.inner.center()[0];
            let channel = (x - center).abs() <= 4;
            (-256..=-65)
                .map(|y| {
                    if y < -230 {
                        Cell::Solid
                    } else if channel {
                        if y <= -223 { Cell::Water } else { Cell::Air }
                    } else if y <= -221 {
                        Cell::Solid
                    } else {
                        Cell::Air
                    }
                })
                .collect()
        }
        fn flag(&self, _: &str) -> bool {
            false
        }
        fn next_long(&mut self) -> i64 {
            self.inner.next_long()
        }
        fn next_int_bound(&mut self, bound: i32) -> i32 {
            self.inner.next_int_bound(bound)
        }
        fn next_float(&mut self) -> f32 {
            self.inner.next_float()
        }
        fn next_double(&mut self) -> f64 {
            self.inner.next_double()
        }
        fn next_boolean(&mut self) -> bool {
            self.inner.next_boolean()
        }
    }

    #[test]
    fn spans_a_channel() {
        let mut site = Channel {
            inner: crate::world::layout::site::FlatSite::new([1, 1], 8, -230),
        };
        let start = locate(&mut site).expect("bridge");
        let p = &start.pieces[0];
        let rec = testing::build_all(&start);
        testing::assert_declared(&TROLL_BRIDGE, &rec);
        testing::assert_round_trip(&TROLL_BRIDGE, &start);
        // Deck 4 over the water (surface -223): deck block -219, stand at -218.
        assert_eq!(start.pos[1], -218);
        assert!(
            rec.entities
                .iter()
                .any(|e| e.get("id") == Some(&Nbt::str("dndclasses:troll")))
        );
        assert!(p.bbox().contains(start.pos));
        super::super::tests::assert_chunks_match(&start);
    }
}
