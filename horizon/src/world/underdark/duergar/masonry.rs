//! The Duergar Holds' building kit (Java `DuergarMasonry`): heavy, battered, chamfered masonry under stepped roofs.
//!
//! - A [`Mass`] is a building's footprint as cells with a wall height each, made of boxes with chamfered corners.
//! - [`build`] raises it: a blackstone plinth round the foot, Basalt Forge Brick walls on a blackstone base course
//!   with polished basalt at the corners, a trim course, a Greysteel band at the eaves, and a hipped, stepped roof of
//!   the hold's [`Style`] overhanging on corbels.
//! - Then the details: [`portal`], [`window`], [`buttress`], [`chimney`].
//!
//! Everything is placed from the footprint and the piece's own random, so every chunk builds the same piece.

use crate::world::layout::block::{AIR, BlockSpec, pillar as pillar_of, slab, stairs};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{BASALT_FORGE_BRICKS, GREYSTEEL_PLATE};
use crate::world::underdark::piece::UnderdarkBuilder;

pub const NONE: i32 = i32::MIN / 4;

/// The hold's look, shared by its buildings: the roof material (3), the ridge cresting (2) and the trim course (2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub roof: i32,
    pub crest: i32,
    pub course: i32,
}

impl Style {
    pub const COUNT: i32 = 12;

    pub fn of(bits: i32) -> Style {
        let b = bits.rem_euclid(Self::COUNT);
        Style {
            roof: b % 3,
            crest: (b / 3) % 2,
            course: (b / 6) % 2,
        }
    }

    pub fn roof_block(&self) -> BlockSpec {
        match self.roof {
            0 => BlockSpec::new("minecraft:deepslate_tiles"),
            1 => BlockSpec::new("minecraft:polished_blackstone"),
            _ => GREYSTEEL_PLATE.base(),
        }
    }

    fn roof_stairs_id(&self) -> &'static str {
        match self.roof {
            0 => "minecraft:deepslate_tile_stairs",
            1 => "minecraft:polished_blackstone_stairs",
            _ => GREYSTEEL_PLATE.stairs,
        }
    }

    pub fn roof_stairs(&self, facing: Dir, upside_down: bool) -> BlockSpec {
        stairs(self.roof_stairs_id(), facing, upside_down)
    }

    /// What runs along a roof's ridge: a crest of forge-brick or blackstone wall.
    pub fn ridge(&self) -> BlockSpec {
        if self.crest == 0 {
            BASALT_FORGE_BRICKS.wall()
        } else {
            BlockSpec::new("minecraft:polished_blackstone_wall")
        }
    }

    /// The course of stone round the walls at [`TRIM`] high.
    pub fn trim(&self) -> BlockSpec {
        if self.course == 0 {
            BlockSpec::new("minecraft:polished_deepslate")
        } else {
            BlockSpec::new("minecraft:chiseled_polished_blackstone")
        }
    }
}

/// The trim course's height (on walls at least `TRIM + 2` high).
pub const TRIM: i32 = 3;

pub fn bricks() -> BlockSpec {
    BASALT_FORGE_BRICKS.base()
}

pub fn greysteel() -> BlockSpec {
    GREYSTEEL_PLATE.base()
}

pub fn brazier() -> BlockSpec {
    BlockSpec::new(super::BRAZIER)
}

pub fn base() -> BlockSpec {
    BlockSpec::new("minecraft:polished_blackstone_bricks")
}

pub fn base_stairs(facing: Dir, upside_down: bool) -> BlockSpec {
    stairs(
        "minecraft:polished_blackstone_brick_stairs",
        facing,
        upside_down,
    )
}

pub fn base_slab(top: bool) -> BlockSpec {
    slab("minecraft:polished_blackstone_brick_slab", top)
}

pub fn pillar() -> BlockSpec {
    pillar_of("minecraft:polished_basalt", Axis::Y)
}

pub fn greysteel_slab(top: bool) -> BlockSpec {
    GREYSTEEL_PLATE.slab(top)
}

pub fn brick_wall() -> BlockSpec {
    BASALT_FORGE_BRICKS.wall()
}

/// A Greysteel shutter standing open against the wall behind it (`out` is away from the wall).
pub fn shutter(out: Dir) -> BlockSpec {
    GREYSTEEL_PLATE.trapdoor(out, false).flag("open", true)
}

pub fn dir(da: i32, dc: i32) -> Dir {
    if da > 0 {
        Dir::East
    } else if da < 0 {
        Dir::West
    } else if dc > 0 {
        Dir::South
    } else {
        Dir::North
    }
}

const N4: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];
const N8: [[i32; 2]; 8] = [
    [1, 0],
    [-1, 0],
    [0, 1],
    [0, -1],
    [1, 1],
    [1, -1],
    [-1, 1],
    [-1, -1],
];

/// A footprint: cells of a box of local a/b, each with the y of its walls' top course ([`NONE`] if empty).
#[derive(Clone, Debug)]
pub struct Mass {
    pub a1: i32,
    pub a2: i32,
    pub c1: i32,
    pub c2: i32,
    top: Vec<i32>,
    depth: Option<Vec<i32>>,
}

impl Mass {
    pub fn new(a1: i32, a2: i32, c1: i32, c2: i32) -> Mass {
        let n = ((a2 - a1 + 1) * (c2 - c1 + 1)) as usize;
        Mass {
            a1,
            a2,
            c1,
            c2,
            top: vec![NONE; n],
            depth: None,
        }
    }

    fn index(&self, a: i32, c: i32) -> Option<usize> {
        if a < self.a1 || a > self.a2 || c < self.c1 || c > self.c2 {
            None
        } else {
            Some(((a - self.a1) * (self.c2 - self.c1 + 1) + c - self.c1) as usize)
        }
    }

    /// Adds a box with walls `top` high, its corners chamfered: a cell is left out when its distances from the
    /// nearest side in a and in b add up to less than `cut`. Where boxes overlap the taller wins.
    pub fn add(mut self, a1: i32, a2: i32, c1: i32, c2: i32, cut: i32, top: i32) -> Mass {
        for a in a1..=a2 {
            for c in c1..=c2 {
                let da = (a - a1).min(a2 - a);
                let dc = (c - c1).min(c2 - c);
                if da + dc >= cut
                    && let Some(i) = self.index(a, c)
                {
                    self.top[i] = self.top[i].max(top);
                }
            }
        }
        self.depth = None;
        self
    }

    /// Takes a cell out.
    pub fn cut(mut self, a: i32, c: i32) -> Mass {
        if let Some(i) = self.index(a, c) {
            self.top[i] = NONE;
        }
        self.depth = None;
        self
    }

    pub fn top(&self, a: i32, c: i32) -> i32 {
        self.index(a, c).map_or(NONE, |i| self.top[i])
    }

    pub fn contains(&self, a: i32, c: i32) -> bool {
        self.top(a, c) != NONE
    }

    /// Whether a/y/b is a wall: inside the footprint, at most its top, with an open or lower cell beside it.
    pub fn wall(&self, a: i32, y: i32, c: i32) -> bool {
        let top = self.top(a, c);
        if top == NONE || y > top {
            return false;
        }
        N4.iter().any(|n| self.top(a + n[0], c + n[1]) < y)
    }

    /// Whether a/y/b is a square corner of the walls (not a step of a chamfer).
    pub fn corner(&self, a: i32, y: i32, c: i32) -> bool {
        let dx = if self.top(a + 1, c) < y {
            1
        } else if self.top(a - 1, c) < y {
            -1
        } else {
            0
        };
        let dz = if self.top(a, c + 1) < y {
            1
        } else if self.top(a, c - 1) < y {
            -1
        } else {
            0
        };
        if dx == 0 || dz == 0 {
            return false;
        }
        self.top(a - dx, c + dz) < y && self.top(a + dx, c - dz) < y
    }

    /// How far in the cell is from the edge of its own height (8 directions, 1 on the edge).
    pub fn depth(&mut self, a: i32, c: i32) -> i32 {
        if self.depth.is_none() {
            self.depths();
        }
        match self.index(a, c) {
            Some(i) => self.depth.as_ref().map_or(0, |d| d[i]),
            None => 0,
        }
    }

    fn depths(&mut self) {
        let big = 1000;
        let mut d: Vec<i32> = self
            .top
            .iter()
            .map(|&t| if t == NONE { 0 } else { big })
            .collect();
        let mut changed = true;
        while changed {
            changed = false;
            for a in self.a1..=self.a2 {
                for c in self.c1..=self.c2 {
                    let i = self.index(a, c).expect("inside");
                    let top = self.top[i];
                    if top == NONE {
                        continue;
                    }
                    let mut best = d[i];
                    for n in N8 {
                        let nt = self.top(a + n[0], c + n[1]);
                        if nt < top {
                            best = best.min(1);
                        } else if nt == top {
                            let j = self.index(a + n[0], c + n[1]).expect("inside");
                            best = best.min(d[j] + 1);
                        }
                    }
                    if best < d[i] {
                        d[i] = best;
                        changed = true;
                    }
                }
            }
        }
        self.depth = Some(d);
    }
}

/// Raises `m`: foundation and floor, walls and the air inside them, the plinth and the eaves round it, and the
/// roof, at most `layers` steps high before it flattens. `open` names ring cells left without a plinth.
pub fn build(
    b: &mut Builder<'_>,
    m: &mut Mass,
    s: Style,
    layers: i32,
    open: &dyn Fn(i32, i32) -> bool,
) {
    let floor_a = BlockSpec::new("minecraft:polished_deepslate");
    let floor_b = BlockSpec::new("minecraft:deepslate_tiles");
    for a in m.a1 - 1..=m.a2 + 1 {
        for c in m.c1 - 1..=m.c2 + 1 {
            let top = m.top(a, c);
            if top != NONE {
                b.set(a, -2, c, base());
                let floor = if m.wall(a, 0, c) {
                    base()
                } else if (a + c).rem_euclid(2) == 0 {
                    floor_a
                } else {
                    floor_b
                };
                b.set(a, -1, c, floor);
                for y in 0..=top {
                    if m.wall(a, y, c) {
                        b.set(a, y, c, wall_block(m, s, a, y, c));
                    } else {
                        b.clear(a, y, c);
                    }
                }
                roof(b, m, s, layers, a, c, top);
            } else {
                ring(b, m, s, open, a, c);
            }
        }
    }
}

pub fn wall_block(m: &Mass, s: Style, a: i32, y: i32, c: i32) -> BlockSpec {
    let top = m.top(a, c);
    if y <= 0 {
        base()
    } else if y == top {
        greysteel()
    } else if m.corner(a, y, c) {
        pillar()
    } else if y == TRIM && top >= TRIM + 2 {
        s.trim()
    } else {
        bricks()
    }
}

fn roof(b: &mut Builder<'_>, m: &mut Mass, s: Style, layers: i32, a: i32, c: i32, top: i32) {
    let d = m.depth(a, c);
    let h = d.min(layers);
    for y in top + 1..top + h {
        b.set(a, y, c, s.roof_block());
    }
    let y = top + h;
    if d < layers {
        let mut up = None;
        for n in N4 {
            if m.top(a + n[0], c + n[1]) == top && m.depth(a + n[0], c + n[1]) > d {
                up = Some(dir(n[0], n[1]));
                break;
            }
        }
        if up.is_none() {
            // On a hip the slope rises diagonally: a stair turned to one side.
            for n in N8 {
                if n[0] != 0
                    && n[1] != 0
                    && m.top(a + n[0], c + n[1]) == top
                    && m.depth(a + n[0], c + n[1]) > d
                {
                    up = Some(dir(n[0], 0));
                    break;
                }
            }
        }
        if up.is_none() {
            // Against a taller part: lean on its wall rather than cresting.
            for n in N4 {
                if m.top(a + n[0], c + n[1]) > top {
                    up = Some(dir(n[0], n[1]));
                    break;
                }
            }
        }
        match up {
            Some(up) => b.set(a, y, c, s.roof_stairs(up, false)),
            None => {
                b.set(a, y, c, s.roof_block());
                if (a + c).rem_euclid(2) == 0 {
                    b.set(a, y + 1, c, s.ridge());
                }
            }
        }
    } else {
        b.set(a, y, c, s.roof_block());
        if d == layers {
            b.set(a, y + 1, c, brick_wall());
        }
    }
}

fn ring(b: &mut Builder<'_>, m: &Mass, s: Style, open: &dyn Fn(i32, i32) -> bool, a: i32, c: i32) {
    let mut best = NONE;
    let mut toward = Dir::North;
    for n in N4 {
        let t = m.top(a + n[0], c + n[1]);
        if t > best {
            best = t;
            toward = dir(n[0], n[1]);
        }
    }
    if best == NONE {
        for n in N8 {
            let t = m.top(a + n[0], c + n[1]);
            if t > best {
                best = t;
                toward = dir(n[0], 0);
            }
        }
    }
    if best == NONE {
        return;
    }
    if !open(a, c) {
        b.set(a, -1, c, base());
        b.set(a, 0, c, base_stairs(toward, false));
    }
    b.set(a, best - 1, c, s.roof_stairs(toward, true));
    b.set(a, best, c, s.roof_stairs(toward, false));
}

/// Air at a/y/b, with any liquid beside or above it turned to cobbled deepslate.
pub fn open_air(b: &mut Builder<'_>, a: i32, y: i32, c: i32) {
    b.clear(a, y, c);
    let seal = BlockSpec::new("minecraft:cobbled_deepslate");
    b.seal(a + 1, y, c, seal);
    b.seal(a - 1, y, c, seal);
    b.seal(a, y, c + 1, seal);
    b.seal(a, y, c - 1, seal);
    b.seal(a, y + 1, c, seal);
}

/// A merlon of `state` where `merlon`, else a gap ([`open_air`]).
pub fn merlon(b: &mut Builder<'_>, a: i32, y: i32, c: i32, merlon: bool, state: BlockSpec) {
    if merlon {
        b.set(a, y, c, state);
    } else {
        open_air(b, a, y, c);
    }
}

/// A recessed doorway in the wall row `c`, opening towards +b: `half` either side of `a0`, `height` high, its top
/// corners arched, a Greysteel lintel over it, and in front a frame of basalt posts under a blackstone hood.
pub fn portal(b: &mut Builder<'_>, a0: i32, half: i32, height: i32, c: i32) {
    let polished = BlockSpec::new("minecraft:polished_deepslate");
    for a in a0 - half..=a0 + half {
        for y in 0..height {
            b.clear(a, y, c);
            b.clear(a, y, c + 1);
        }
        b.set(a, -1, c, polished);
        b.set(a, -1, c + 1, polished);
        b.set(a, height, c, greysteel());
    }
    if half >= 1 && height >= 3 {
        b.set(a0 - half, height - 1, c, base_stairs(Dir::West, true));
        b.set(a0 + half, height - 1, c, base_stairs(Dir::East, true));
    }
    for a in a0 - half - 1..=a0 + half + 1 {
        let post = (a - a0).abs() == half + 1;
        if post {
            for y in -1..height {
                b.set(a, y, c + 1, if y < 0 { base() } else { pillar() });
            }
        }
        b.set(
            a,
            height,
            c + 1,
            if post {
                base()
            } else {
                base_stairs(Dir::North, true)
            },
        );
        b.set(
            a,
            height + 1,
            c + 1,
            if post {
                greysteel_slab(false)
            } else {
                base_stairs(Dir::North, false)
            },
        );
    }
}

/// A window `height` high of iron bars at a/y/b in a wall, `out` towards the outside: a stair hood over it, a slab
/// sill under it, and Greysteel shutters standing open either side if `shutters`.
pub fn window(b: &mut Builder<'_>, a: i32, y: i32, c: i32, out: Dir, height: i32, shutters: bool) {
    for i in 0..height {
        b.set(a, y + i, c, BlockSpec::new("minecraft:iron_bars"));
    }
    let oa = a + out.dx();
    let oc = c + out.dz();
    b.set(oa, y + height, oc, base_stairs(out.opposite(), true));
    b.set(oa, y - 1, oc, base_slab(true));
    if shutters {
        let side = out.cw();
        for s in [-1, 1] {
            for i in 0..height {
                b.set(oa + side.dx() * s, y + i, oc + side.dz() * s, shutter(out));
            }
        }
    }
}

/// A stepped buttress against a wall at a/b (just outside it), `out` away from the wall.
pub fn buttress(b: &mut Builder<'_>, a: i32, c: i32, out: Dir, height: i32) {
    let inward = out.opposite();
    for y in -1..height {
        b.set(a, y, c, base());
    }
    b.set(a, height, c, base_stairs(inward, false));
    let fa = a + out.dx();
    let fc = c + out.dz();
    b.set(fa, -1, fc, base());
    b.set(fa, 0, fc, base());
    b.set(fa, 1, fc, base_stairs(inward, false));
}

/// A chimney stack from y1 to y2 over a1..a2 / c1..c2, crowned with lit campfires on magma.
pub fn chimney(b: &mut Builder<'_>, a1: i32, a2: i32, c1: i32, c2: i32, y1: i32, y2: i32) {
    let single = a1 == a2 && c1 == c2;
    for a in a1..=a2 {
        for c in c1..=c2 {
            let edge = (a1 != a2 && (a == a1 || a == a2)) || (c1 != c2 && (c == c1 || c == c2));
            let corner = (a == a1 || a == a2) && (c == c1 || c == c2);
            for y in y1..=y2 {
                let mut state = if y == y2 - 2 {
                    base()
                } else if corner && !single {
                    pillar()
                } else {
                    bricks()
                };
                if !edge && y >= y2 - 1 {
                    state = BlockSpec::new("minecraft:magma_block");
                }
                b.set(a, y, c, state);
            }
            if single || !edge {
                b.set(
                    a,
                    y2 + 1,
                    c,
                    BlockSpec::new("minecraft:campfire").flag("lit", true),
                );
            } else {
                b.set(a, y2 + 1, c, if corner { brick_wall() } else { AIR });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_bits_cover_every_combination() {
        let s = Style::of(11);
        assert_eq!((s.roof, s.crest, s.course), (2, 1, 1));
        assert_eq!(Style::of(-1), Style::of(11));
    }

    #[test]
    fn chamfered_box_and_depths() {
        let mut m = Mass::new(-3, 3, -3, 3).add(-3, 3, -3, 3, 1, 4);
        assert!(!m.contains(-3, -3));
        assert!(m.contains(-2, -3));
        assert!(m.wall(-2, 2, -3));
        assert!(!m.wall(0, 2, 0));
        assert_eq!(m.depth(0, -3), 1);
        // The cut corners count as edge diagonally, so the middle is three in.
        assert_eq!(m.depth(0, 0), 3);
    }
}
