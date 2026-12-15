//! A Duergar Hold's ground (Java `DuergarGroundsPiece`), in the hold's own coordinates (gate towards +b): the
//! levelled cavern floor, the paved yard with its road and paths, the lava lake at the back with its magma shore,
//! braziers along the road, the yard guards, and the cave's springs stopped over and round the hold. Its box is the
//! whole hold, so the structure's `spawn_overrides` cover all of it.

use super::masonry;
use super::{BACK, FRONT, HALF, INNER, LAKE_A1, LAKE_A2, LAKE_B1, LAKE_B2, SOLDIER, duergar};
use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::families::BASALT_FORGE_BRICKS;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::drow::common::Oriented;
use crate::world::underdark::piece::UnderdarkBuilder;

/// Blocks filled under the floor where the cave dips.
pub const FILL: i32 = 4;
/// Air cleared above the floor...
pub const CLEAR: i32 = 10;
/// ...falling to this at the rim.
pub const RIM_CLEAR: i32 = 4;
const CLEAR_FALLS_FROM: i32 = 26;
/// The lava's surface, a block under the floor.
pub const LAVA_TOP: i32 = -2;
/// Springs are stopped up to this high over the floor...
pub const SPRINGS: i32 = 40;
/// ...and this far out round the square.
pub const SPRING_RIM: i32 = 4;
/// Where the braziers stand along the road (b), at a = +-3.
pub const BRAZIERS: [i32; 5] = [20, 12, 4, -4, -12];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroundsPiece {
    pub base: Oriented,
    /// Entrances the paths lead to (hold-local a, b).
    pub entrances: Vec<[i32; 2]>,
}

/// Air above the floor at square distance `d` from the centre.
pub fn clear_at(d: i32) -> i32 {
    if d <= CLEAR_FALLS_FROM {
        CLEAR
    } else {
        RIM_CLEAR.max(CLEAR - (d - CLEAR_FALLS_FROM) * 2)
    }
}

/// Whether hold-local a/b is in the lava (inside the shore).
pub fn in_lake(a: i32, b: i32) -> bool {
    (LAKE_A1..=LAKE_A2).contains(&a) && (LAKE_B1..=LAKE_B2).contains(&b)
}

/// Whether hold-local a/b is on the lake's magma shore.
pub fn on_shore(a: i32, b: i32) -> bool {
    !in_lake(a, b)
        && (LAKE_A1 - 1..=LAKE_A2 + 1).contains(&a)
        && (LAKE_B1 - 1..=LAKE_B2 + 1).contains(&b)
}

impl GroundsPiece {
    pub fn load(f: &PieceData) -> Result<Self, String> {
        let flat = f.get_ints("Entrances").unwrap_or_default();
        Ok(Self {
            base: Oriented::load(f)?,
            entrances: flat.as_chunks::<2>().0.to_vec(),
        })
    }

    /// A lava block's world position: hold-local a/b at the lava's surface.
    pub fn lava(&self, a: i32, b: i32) -> Pos {
        self.base.at(a, LAVA_TOP, b)
    }
}

fn road(a: i32, c: i32) -> BlockSpec {
    if (a + c).rem_euclid(3) == 0 {
        BlockSpec::new("minecraft:polished_deepslate")
    } else {
        BlockSpec::new("minecraft:smooth_basalt")
    }
}

/// A Duergar Brazier on a basalt-brick post.
fn brazier(b: &mut Builder<'_>, a: i32, c: i32) {
    b.set(a, 0, c, masonry::bricks());
    b.set(a, 1, c, masonry::brazier());
}

/// Stops the springs in the cave's walls and roof over the hold: lava above the cleared air turns to basalt, water
/// to cobbled deepslate.
fn springs(b: &mut Builder<'_>) {
    let basalt = BlockSpec::new("minecraft:basalt");
    let stone = BlockSpec::new("minecraft:cobbled_deepslate");
    for a in -HALF - SPRING_RIM..=HALF + SPRING_RIM {
        for c in -HALF - SPRING_RIM..=HALF + SPRING_RIM {
            let d = a.abs().max(c.abs());
            let from = if d <= HALF { clear_at(d) + 1 } else { 0 };
            for y in from..=SPRINGS {
                if let Some(p) = b.get(a, y, c)
                    && p.fluid
                {
                    // TODO(horizon-api): a probe can't read a waterlogged block's fluid type; only liquid blocks
                    // named lava count as lava here.
                    b.set(
                        a,
                        y,
                        c,
                        if p.name.contains("lava") {
                            basalt
                        } else {
                            stone
                        },
                    );
                }
            }
        }
    }
}

/// The lava lake: a basin of lava two deep with air over it to the floor, floored with basalt; the shore round it is
/// basalt to y = -5 topped with magma; a basalt-brick railing along the yard side.
fn lake(b: &mut Builder<'_>) {
    let basalt = BlockSpec::new("minecraft:basalt");
    let lava = BlockSpec::new("minecraft:lava");
    let magma = BlockSpec::new("minecraft:magma_block");
    for a in LAKE_A1 - 1..=LAKE_A2 + 1 {
        for c in LAKE_B1 - 1..=LAKE_B2 + 1 {
            if in_lake(a, c) {
                b.set(a, -5, c, basalt);
                b.set(a, -4, c, basalt);
                b.set(a, -3, c, lava);
                b.set(a, -2, c, lava);
                b.clear(a, -1, c);
            } else {
                for y in -5..=-2 {
                    b.set(a, y, c, basalt);
                }
                b.set(a, -1, c, magma);
            }
        }
    }
    for a in LAKE_A1 - 1..=LAKE_A2 + 1 {
        b.set(a, 0, LAKE_B2 + 1, BASALT_FORGE_BRICKS.wall());
    }
}

impl Piece for GroundsPiece {
    fn kind(&self) -> &'static str {
        "grounds"
    }

    fn bbox(&self) -> BBox {
        self.base.bbox(
            -HALF - SPRING_RIM,
            -6,
            -HALF - SPRING_RIM,
            HALF + SPRING_RIM,
            SPRINGS,
            HALF + SPRING_RIM,
        )
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
        let flat: Vec<i32> = self
            .entrances
            .iter()
            .flat_map(|e| e.iter().copied())
            .collect();
        out.ints("Entrances", &flat);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let fill = BlockSpec::new("minecraft:tuff");
        let tops = [
            BlockSpec::new("minecraft:tuff"),
            BlockSpec::new("minecraft:smooth_basalt"),
            BlockSpec::new("minecraft:cobbled_deepslate"),
        ];
        let yard = [
            BlockSpec::new("minecraft:cobbled_deepslate"),
            BlockSpec::new("minecraft:cobbled_deepslate"),
            BlockSpec::new("minecraft:deepslate_tiles"),
            BlockSpec::new("minecraft:tuff"),
        ];
        for a in -HALF - 1..=HALF + 1 {
            for c in -HALF - 1..=HALF + 1 {
                let d = a.abs().max(c.abs());
                let top = tops[b.next_int(tops.len() as i32) as usize];
                let paving = yard[b.next_int(yard.len() as i32) as usize];
                if d <= HALF {
                    b.ground(a, c, FILL, clear_at(d), fill, top);
                    if a.abs() <= INNER && (BACK..=FRONT).contains(&c) {
                        b.set(a, -1, c, paving);
                    }
                } else {
                    // The rim: no liquid may stand next to the cleared ground.
                    for y in -FILL..=RIM_CLEAR + 1 {
                        b.seal(a, y, c, fill);
                    }
                }
            }
        }
        springs(&mut b);
        lake(&mut b);
        // The road from the gate to the lake, and the paths off it.
        for c in BACK..=FRONT {
            for a in -1..=1 {
                b.set(a, -1, c, road(a, c));
            }
        }
        for &[ea, ec] in &self.entrances {
            let step = if ea > 0 { 1 } else { -1 };
            let mut a = 2 * step;
            while a != ea + step {
                for c in ec - 1..=ec + 1 {
                    b.set(a, -1, c, road(a, c));
                    b.clear(a, 0, c);
                }
                a += step;
            }
        }
        // Braziers on posts along the road and at the lake's front corners.
        for c in BRAZIERS {
            brazier(&mut b, -3, c);
            brazier(&mut b, 3, c);
        }
        brazier(&mut b, LAKE_A1 - 1, LAKE_B2 + 2);
        brazier(&mut b, LAKE_A2 + 1, LAKE_B2 + 2);
        // The yard guards.
        duergar(&mut b, 4, 0, 18, SOLDIER, 14);
        if b.next_bool() {
            duergar(&mut b, -4, 0, -10, SOLDIER, 14);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearance_falls_at_the_rim() {
        assert_eq!(clear_at(0), CLEAR);
        assert_eq!(clear_at(26), CLEAR);
        assert_eq!(clear_at(28), 6);
        assert_eq!(clear_at(29), RIM_CLEAR);
        assert!(in_lake(0, -20));
        assert!(on_shore(LAKE_A1 - 1, -20));
    }
}
