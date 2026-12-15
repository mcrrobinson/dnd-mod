//! A Duergar Hold's barracks (Java `DuergarBarracksPiece`), its door towards local +b: a 9 x 7 block with a turret
//! at one end (`turret`: -1 or 1, local a), bunks, a chest and two soldiers. With two barracks, the first opens its
//! turret onto the bridge (`bridge` 1) and the second builds the bridge across to it (`bridge` 2).

use super::masonry::{self, Mass};
use super::{BARRACKS_LOOT, Building, SOLDIER, duergar};
use crate::world::layout::block::{BlockSpec, soul_lantern};
use crate::world::layout::canvas::{BBox, Canvas};
use crate::world::layout::dir::Dir;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::drow::common::BARREL_UP;
use crate::world::underdark::piece::UnderdarkBuilder;

pub const HALF_A: i32 = 4;
pub const HALF_B: i32 = 3;
pub const ROOF: i32 = 4;
/// Blocks from the centre to just outside the door.
pub const DOOR: i32 = HALF_B + 2;
/// The bridge deck's y.
pub const DECK: i32 = ROOF;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarracksPiece {
    pub base: Building,
    pub turret: i32,
    pub bridge: i32,
}

impl BarracksPiece {
    pub fn load(f: &PieceData) -> Result<Self, String> {
        Ok(Self {
            base: Building::load(f)?,
            turret: if f.get_int("Turret")? < 0 { -1 } else { 1 },
            bridge: f.get_int("Bridge")?,
        })
    }
}

impl Piece for BarracksPiece {
    fn kind(&self) -> &'static str {
        "barracks"
    }

    fn bbox(&self) -> BBox {
        self.base
            .bbox(-HALF_A - 3, -2, -HALF_B - 2, HALF_A + 3, 12, HALF_B + 2)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
        out.int("Turret", self.turret).int("Bridge", self.bridge);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let style = self.base.style();
        let t = self.turret;
        let turret_top = 8 + b.next_int(2);
        let mut mass = Mass::new(-HALF_A, HALF_A, -HALF_B, HALF_B)
            .add(-HALF_A, HALF_A, -HALF_B, HALF_B, 0, ROOF)
            .add((t * 2).min(t * 4), (t * 2).max(t * 4), 1, 3, 0, turret_top)
            .cut(-HALF_A, -HALF_B)
            .cut(HALF_A, -HALF_B)
            .cut(-t * HALF_A, HALF_B);
        masonry::build(&mut b, &mut mass, style, 4, &|_, _| false);

        let bars = BlockSpec::new("minecraft:iron_bars");
        masonry::portal(&mut b, 0, 0, 2, HALF_B);
        masonry::window(&mut b, -2, 1, HALF_B, Dir::South, 2, false);
        masonry::window(&mut b, 2, 1, HALF_B, Dir::South, 2, false);
        b.set(-2, 3, -HALF_B, bars);
        b.set(2, 3, -HALF_B, bars);
        masonry::buttress(&mut b, -2, -HALF_B - 1, Dir::North, 3);
        masonry::buttress(&mut b, 2, -HALF_B - 1, Dir::North, 3);
        // The turret: arrow slits, a ladder up the inside.
        for y in ROOF + 2..=ROOF + 3 {
            b.set(t * 3, y, HALF_B, bars);
            b.set(t * 2, y, 2, bars);
        }
        let ladder = BlockSpec::new("minecraft:ladder").facing(Dir::North);
        for y in 0..=ROOF + 2 {
            b.set(t * 3, y, 2, ladder);
        }
        b.set(t * 3, turret_top, 2, soul_lantern(true));
        if self.bridge > 0 {
            // A door out of the turret onto the bridge.
            b.clear(t * 4, ROOF + 1, 2);
            b.clear(t * 4, ROOF + 2, 2);
        } else {
            b.set(t * 4, ROOF + 2, 2, bars);
        }
        if self.bridge > 1 {
            // The bridge across the alley to the other barracks' turret.
            for i in 1..=2 {
                let a = t * (HALF_A + i);
                b.set(a, DECK, 2, masonry::greysteel_slab(true));
                b.set(a, DECK - 1, 1, masonry::base_stairs(Dir::South, true));
                b.set(a, DECK - 1, 3, masonry::base_stairs(Dir::North, true));
                b.set(a, DECK, 1, masonry::base());
                b.set(a, DECK, 3, masonry::base());
                b.set(a, DECK + 1, 1, masonry::brick_wall());
                b.set(a, DECK + 1, 3, masonry::brick_wall());
                b.clear(a, DECK + 1, 2);
                b.clear(a, DECK + 2, 2);
            }
            b.hanging_lantern(t * (HALF_A + 1), DECK - 1, 2, 1, "minecraft:soul_lantern");
        }

        // Bunks.
        let shelf = masonry::greysteel_slab(true);
        let bed = BlockSpec::new("minecraft:black_bed").facing(Dir::North);
        for a in [-3, -1, 1, 3] {
            b.set(a, 0, -1, bed.with("part", "foot"));
            b.set(a, 0, -2, bed.with("part", "head"));
            for c in -2..=-1 {
                b.set(a, 1, c, shelf);
                b.set(a, 2, c, BlockSpec::new("minecraft:gray_carpet"));
            }
        }
        b.chest(0, 0, -2, Dir::South, BARRACKS_LOOT);
        b.set(-t * 3, 0, 2, BARREL_UP);
        b.set(-t * 3, 1, 2, BARREL_UP);
        b.set(-t * 2, 0, 2, masonry::brazier());
        b.hanging_lantern(0, ROOF, 0, 1, "minecraft:soul_lantern");
        duergar(&mut b, -1, 0, 0, SOLDIER, 8);
        duergar(&mut b, 1, 0, 1, SOLDIER, 8);
    }
}
