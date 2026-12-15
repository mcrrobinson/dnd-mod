//! A Duergar Hold's Forge Hall (Java `DuergarForgePiece`), its door towards local +b: a 13 x 9 chamfered hall under
//! a stepped roof, the great stack in the back wall with the great furnace in its foot, two flues, a porch, half the
//! time a smelting wing; inside, lava channels under iron bars, blast furnaces, anvils, the forge chest and braziers.
//! Two soldiers work here. The Grey Clans' law (`DuergarLaw`) guards the chest and the hall's workstations.

use super::masonry::{self, Mass};
use super::{Building, FORGE_LOOT, SOLDIER, duergar};
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::piece::UnderdarkBuilder;

/// The hall's half-sizes: a from -6 to 6, b from -4 to 4 (the porch out to 6, its portal at 7).
pub const HALF_A: i32 = 6;
pub const HALF_B: i32 = 4;
/// The walls' top course.
pub const ROOF: i32 = 7;
/// Blocks from the centre to just outside the door.
pub const DOOR: i32 = 8;
/// The forge chest (local).
pub const CHEST_A: i32 = 4;
pub const CHEST_B: i32 = -3;
const BACK_CHANNEL: i32 = -2;
const FRONT_CHANNEL: i32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgePiece {
    pub base: Building,
}

impl ForgePiece {
    /// The forge chest, in the world.
    pub fn chest(&self) -> Pos {
        self.base.at(CHEST_A, 0, CHEST_B)
    }
}

/// Whether local a/b is in a lava channel.
pub fn channel(a: i32, c: i32) -> bool {
    a.abs() <= 4 && (c == BACK_CHANNEL || (c == FRONT_CHANNEL && a.abs() >= 2))
}

impl Piece for ForgePiece {
    fn kind(&self) -> &'static str {
        "forge"
    }

    fn bbox(&self) -> BBox {
        self.base.bbox(-8, -3, -7, 11, 19, DOOR)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        let style = self.base.style();
        let wing = b.next_bool();
        let stack = 14 + b.next_int(4);
        let flue = 11 + b.next_int(2);

        let mut mass = Mass::new(-6, 9, -4, 6)
            .add(-HALF_A, HALF_A, -HALF_B, HALF_B, 2, ROOF)
            .add(-2, 2, HALF_B + 1, HALF_B + 2, 0, 5);
        if wing {
            mass = mass.add(7, 9, -3, 2, 0, 4).cut(9, -3).cut(9, 2);
        }
        masonry::build(&mut b, &mut mass, style, 3, &|_, _| false);

        // The floor: lava channels under iron bars.
        let bricks = masonry::bricks();
        let bars = BlockSpec::new("minecraft:iron_bars");
        for a in -HALF_A + 1..=HALF_A - 1 {
            for c in -HALF_B + 1..=HALF_B - 1 {
                if channel(a, c) {
                    b.set(a, -3, c, bricks);
                    b.set(a, -2, c, BlockSpec::new("minecraft:lava"));
                    b.set(a, -1, c, bars);
                }
            }
        }

        // The great stack in the back wall, the great furnace in its foot; thin flues from the side walls.
        masonry::chimney(&mut b, -1, 1, -HALF_B - 2, -HALF_B, 0, stack);
        let lit = BlockSpec::new("minecraft:blast_furnace")
            .facing(Dir::South)
            .flag("lit", true);
        b.set(0, 0, -HALF_B, lit);
        b.set(0, 1, -HALF_B, BlockSpec::new("minecraft:magma_block"));
        b.set(0, 2, -HALF_B, masonry::base_stairs(Dir::North, true));
        masonry::chimney(&mut b, -HALF_A, -HALF_A, 0, 0, ROOF + 1, flue);
        masonry::chimney(&mut b, HALF_A, HALF_A, 0, 0, ROOF + 1, flue - 1);

        // The porch's portal; buttresses and windows.
        masonry::portal(&mut b, 0, 1, 3, HALF_B + 2);
        masonry::buttress(&mut b, -HALF_A - 1, -2, Dir::West, 5);
        masonry::buttress(&mut b, -HALF_A - 1, 2, Dir::West, 5);
        masonry::window(&mut b, -HALF_A, 3, 0, Dir::West, 2, true);
        masonry::buttress(&mut b, -3, -HALF_B - 1, Dir::North, 5);
        masonry::buttress(&mut b, 3, -HALF_B - 1, Dir::North, 5);
        masonry::buttress(&mut b, -4, HALF_B + 1, Dir::South, 4);
        masonry::buttress(&mut b, 4, HALF_B + 1, Dir::South, 4);
        masonry::window(&mut b, -3, 3, HALF_B, Dir::South, 2, false);
        masonry::window(&mut b, 3, 3, HALF_B, Dir::South, 2, false);
        if wing {
            masonry::window(&mut b, 9, 1, -1, Dir::East, 2, false);
            masonry::window(&mut b, 9, 1, 0, Dir::East, 2, false);
            let west = BlockSpec::new("minecraft:blast_furnace")
                .facing(Dir::West)
                .flag("lit", true);
            b.set(8, 0, -2, west);
            b.set(8, 0, 1, west);
            b.set(8, 0, -1, BlockSpec::new("minecraft:raw_iron_block"));
            b.hanging_lantern(7, 4, 0, 1, "minecraft:soul_lantern");
        } else {
            masonry::buttress(&mut b, HALF_A + 1, -2, Dir::East, 5);
            masonry::buttress(&mut b, HALF_A + 1, 2, Dir::East, 5);
            masonry::window(&mut b, HALF_A, 3, 0, Dir::East, 2, true);
        }
        // High slits in the side walls, under the eaves.
        for c in [-2, 2] {
            b.set(-HALF_A, 6, c, bars);
            if !wing {
                b.set(HALF_A, 6, c, bars);
            }
        }

        // Along the back: grindstone, blast furnaces, smithing table, the chest.
        b.set(-4, 0, -3, BlockSpec::new("minecraft:grindstone"));
        b.set(-3, 0, -3, lit);
        b.set(-3, 1, -3, masonry::pillar());
        b.set(3, 0, -3, lit);
        b.set(3, 1, -3, masonry::pillar());
        b.set(2, 0, -3, BlockSpec::new("minecraft:smithing_table"));
        b.chest(CHEST_A, 0, CHEST_B, Dir::South, FORGE_LOOT);
        // Three anvils, a lava cauldron.
        let anvil = BlockSpec::new("minecraft:anvil").facing(Dir::East);
        b.set(-4, 0, 0, anvil);
        b.set(
            0,
            0,
            -1,
            BlockSpec::new("minecraft:chipped_anvil").facing(Dir::East),
        );
        b.set(4, 0, 0, anvil);
        b.set(-5, 0, 0, BlockSpec::new("minecraft:lava_cauldron"));
        // Braziers, and lanterns hanging from the roof.
        for a in [-5, 5] {
            for c in [-2, 2] {
                b.set(a, 0, c, masonry::brazier());
            }
        }
        for a in [-3, 0, 3] {
            b.hanging_lantern(a, ROOF, 2, 2, "minecraft:soul_lantern");
        }
        // Braziers flanking the portal outside.
        b.set(-3, 0, HALF_B + 3, masonry::brazier());
        b.set(3, 0, HALF_B + 3, masonry::brazier());
        duergar(&mut b, -2, 0, 2, SOLDIER, 6);
        duergar(&mut b, 2, 0, -1, SOLDIER, 6);
    }
}
