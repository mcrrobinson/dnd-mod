//! An outpost's grounds (Java `DrowGroundsPiece`): the cavern floor levelled and cleared in a circle round the
//! shrine, paths of tiles from the shrine to every door with lantern posts beside them, webs and bluecaps between
//! the buildings, and the cave spiders the drow keep as pets.

use super::common::{Oriented, round};
use super::outpost::GROUNDS_RADIUS;
use super::{BLUECAP, CAVE_SPIDER, FAERIE_LANTERN, FUNGAL_LOAM};
use crate::world::layout::block::BlockSpec;
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{DROWSTONE_BRICKS, POLISHED_FAERZRESS};
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::UnderdarkBuilder;

/// How far down dips in the floor are filled.
pub const FILL: i32 = 4;
/// How high the air is cleared over the floor in the middle...
pub const CLEAR: i32 = 7;
/// ...falling to this at the rim.
pub const RIM_CLEAR: i32 = 3;
const CLEAR_FALLS_FROM: i32 = 20;
/// Paths start this far out from the shrine.
const PATH_FROM: i32 = 6;
const R: i32 = GROUNDS_RADIUS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroundsPiece {
    pub base: Oriented,
    /// Where the paths lead, as offsets from the centre.
    pub entrances: Vec<[i32; 2]>,
}

impl GroundsPiece {
    pub fn new(center: Pos, seed: i64, entrances: &[Pos]) -> Self {
        Self {
            base: Oriented::new(center, Dir::South, seed),
            entrances: entrances
                .iter()
                .map(|p| [p[0] - center[0], p[2] - center[2]])
                .collect(),
        }
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        Ok(Self {
            base: Oriented::load(f)?,
            entrances: load_pairs(f.get_str("Entrances")?)?,
        })
    }
}

/// Saved pairs of offsets: "a,b;a,b".
pub fn save_pairs(pairs: &[[i32; 2]]) -> String {
    pairs
        .iter()
        .map(|[a, b]| format!("{a},{b}"))
        .collect::<Vec<_>>()
        .join(";")
}

pub fn load_pairs(s: &str) -> Result<Vec<[i32; 2]>, String> {
    s.split(';')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (a, b) = p
                .split_once(',')
                .ok_or_else(|| format!("bad entrance {p}"))?;
            Ok([
                a.parse().map_err(|_| format!("bad entrance {p}"))?,
                b.parse().map_err(|_| format!("bad entrance {p}"))?,
            ])
        })
        .collect()
}

/// How high the air is cleared `r` blocks out.
pub fn clear_at(r: f64) -> i32 {
    if r <= f64::from(CLEAR_FALLS_FROM) {
        return CLEAR;
    }
    RIM_CLEAR.max(
        CLEAR
            - ((r - f64::from(CLEAR_FALLS_FROM)) * f64::from(CLEAR - RIM_CLEAR)
                / f64::from(R - CLEAR_FALLS_FROM))
            .ceil() as i32,
    )
}

impl Piece for GroundsPiece {
    fn kind(&self) -> &'static str {
        "grounds"
    }

    fn bbox(&self) -> BBox {
        self.base
            .bbox(-R - 1, -FILL - 1, -R - 1, R + 1, CLEAR + 1, R + 1)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
        out.str("Entrances", &save_pairs(&self.entrances));
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let fill = BlockSpec::new("minecraft:deepslate");
        let tops = [
            BlockSpec::new("minecraft:deepslate_tiles"),
            BlockSpec::new("minecraft:cobbled_deepslate"),
            BlockSpec::new(FUNGAL_LOAM),
        ];
        for a in -R - 1..=R + 1 {
            for c in -R - 1..=R + 1 {
                let r = f64::from(a * a + c * c).sqrt();
                let top = tops[b.next_int(tops.len() as i32) as usize];
                if r <= f64::from(R) + 0.5 {
                    b.ground(a, c, FILL, clear_at(r), fill, top);
                } else if r <= f64::from(R) + 1.5 {
                    // The rim: no liquid may stand next to the cleared ground.
                    for y in -FILL..=RIM_CLEAR + 1 {
                        b.seal(a, y, c, fill);
                    }
                }
            }
        }
        for &[ea, eb] in &self.entrances {
            path(&mut b, ea, eb);
        }
        // Webs and bluecaps here and there between the buildings (they build over these).
        for _ in 0..40 {
            let a = b.next_int(2 * R - 3) - R + 2;
            let c = b.next_int(2 * R - 3) - R + 2;
            let web = b.next_float() < 0.4;
            let d2 = a * a + c * c;
            if d2 > PATH_FROM * PATH_FROM
                && d2 < (R - 2) * (R - 2)
                && b.get(a, 0, c).is_some_and(|p| p.air)
            {
                b.set(
                    a,
                    0,
                    c,
                    BlockSpec::new(if web { "minecraft:cobweb" } else { BLUECAP }),
                );
            }
        }
        // Cave spiders, the drow's pets, prowling the grounds.
        let spiders = 4 + b.next_int(5);
        for _ in 0..spiders {
            let angle = b.random.next_double() * std::f64::consts::PI * 2.0;
            let r = f64::from(7 + b.next_int(8));
            let a = round(angle.cos() * r);
            let c = round(angle.sin() * r);
            b.resident(a, 0, c, CAVE_SPIDER, 10, &mut |_| {});
        }
    }
}

fn path(b: &mut Builder<'_>, ea: i32, eb: i32) {
    let length = f64::from(ea * ea + eb * eb).sqrt();
    if length < f64::from(PATH_FROM + 1) {
        return;
    }
    let ux = f64::from(ea) / length;
    let uz = f64::from(eb) / length;
    let mut posts = 0;
    let mut t = f64::from(PATH_FROM);
    while t <= length {
        let a = round(ux * t);
        let c = round(uz * t);
        for [sa, sc] in [[0, 0], [1, 0], [0, 1]] {
            let polished = (a + c + sa + sc).rem_euclid(3) == 0;
            b.set(
                a + sa,
                -1,
                c + sc,
                if polished {
                    POLISHED_FAERZRESS.base()
                } else {
                    BlockSpec::new("minecraft:deepslate_tiles")
                },
            );
            b.clear(a + sa, 0, c + sc);
        }
        let along = t as i32;
        if along >= PATH_FROM + 3 && along % 7 == 3 && along != posts && length - t > 3.0 {
            posts = along;
            // Beside the path, on its left.
            let pa = a + round(-uz * 2.5);
            let pc = c + round(ux * 2.5);
            b.set(pa, 0, pc, DROWSTONE_BRICKS.wall());
            b.set(pa, 1, pc, DROWSTONE_BRICKS.wall());
            b.standing_lantern(pa, 2, pc, FAERIE_LANTERN);
        }
        t += 0.5;
    }
}
