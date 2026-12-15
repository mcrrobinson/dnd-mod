//! A Duergar Hold's mine (Java `DuergarMinePiece`), its door towards local +b: the mine head with its winding house,
//! a stair down to a gallery with a rail line, chest carts and ore heaps, a slave pen of two locked cells holding
//! gnome captives, and a Rust Monster that has got in after the ore.

use super::masonry::{self, Mass};
use super::{Building, CHAIN_CAGE, GNOME_TINKER, MINE_LOOT, RUST_MONSTER, SOLDIER, duergar};
use crate::world::layout::block::{BlockSpec, pillar};
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::BASALT_FORGE_BRICKS;
use crate::world::layout::{Piece, PieceData};
use crate::world::underdark::drow::common::BARREL_UP;
use crate::world::underdark::piece::{CHAIN, UnderdarkBuilder};

/// The mine head's half-size.
pub const HEAD: i32 = 3;
pub const HEAD_ROOF: i32 = 4;
/// Blocks from the centre to just outside the door.
pub const DOOR: i32 = HEAD + 2;
pub const GALLERY_FLOOR: i32 = -8;
pub const GALLERY_BACK: i32 = -14;
pub const GALLERY_FRONT: i32 = -6;
pub const STEPS: i32 = 7;
/// The pen's cage doors (b).
pub const GATES: [i32; 2] = [-12, -9];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MinePiece {
    pub base: Building,
}

impl MinePiece {
    pub fn gate(&self, i: usize) -> Pos {
        self.base.at(4, GALLERY_FLOOR + 1, GATES[i])
    }

    pub fn rust_monster(&self) -> Pos {
        self.base.at(2, GALLERY_FLOOR + 1, -13)
    }

    fn head(&self, b: &mut Builder<'_>) {
        let style = self.base.style();
        let winding = 7 + b.next_int(3);
        let mut mass = Mass::new(-HEAD, HEAD, -HEAD, HEAD)
            .add(-HEAD, HEAD, -HEAD, HEAD, 1, HEAD_ROOF)
            .add(-1, 1, -2, 0, 0, winding);
        masonry::build(b, &mut mass, style, 2, &|_, _| false);
        masonry::portal(b, 0, 1, 3, HEAD);
        // A railing round the stairwell, the winch chain down the winding house.
        for c in -2..=1 {
            b.set(-2, 0, c, masonry::brick_wall());
            b.set(2, 0, c, masonry::brick_wall());
        }
        for y in 1..winding {
            b.set(0, y, -1, BlockSpec::new(CHAIN));
        }
        b.set(0, winding, -1, masonry::greysteel());
        let bars = BlockSpec::new("minecraft:iron_bars");
        let mut y = HEAD_ROOF + 2;
        while y <= HEAD_ROOF + 3 && y < winding {
            b.set(0, y, 0, bars);
            b.set(-1, y, -1, bars);
            b.set(1, y, -1, bars);
            y += 1;
        }
        masonry::window(b, -HEAD, 1, 0, Dir::West, 2, true);
        masonry::window(b, HEAD, 1, 0, Dir::East, 2, true);
        masonry::buttress(b, -1, -HEAD - 1, Dir::North, 4);
        masonry::buttress(b, 1, -HEAD - 1, Dir::North, 4);
        b.hanging_lantern(-1, HEAD_ROOF, 1, 1, "minecraft:soul_lantern");
        b.hanging_lantern(1, HEAD_ROOF, 1, 1, "minecraft:soul_lantern");
        // Barrels inside the door, braziers outside it.
        b.set(-2, 0, 2, BARREL_UP);
        b.set(2, 0, 2, BARREL_UP);
        b.set(-3, 0, HEAD + 2, masonry::brazier());
        b.set(3, 0, HEAD + 2, masonry::brazier());
    }

    fn stair(&self, b: &mut Builder<'_>) {
        let step = BASALT_FORGE_BRICKS.stairs(Dir::South, false);
        for i in 0..STEPS {
            let c = 1 - i;
            let y = -1 - i;
            let under_head = c > -HEAD;
            for a in -1..=1 {
                b.set(a, y, c, step);
                let top = if under_head { -1 } else { y + 3 };
                for air in y + 1..=top {
                    b.clear(a, air, c);
                }
            }
        }
    }

    fn gallery(&self, b: &mut Builder<'_>) {
        let floors = [
            BlockSpec::new("minecraft:deepslate_tiles"),
            BlockSpec::new("minecraft:cobbled_deepslate"),
            BlockSpec::new("minecraft:gravel"),
        ];
        for a in -4..=4 {
            for c in GALLERY_BACK..=GALLERY_FRONT {
                let floor = floors[b.next_int(floors.len() as i32) as usize];
                b.set(a, GALLERY_FLOOR, c, floor);
                for y in GALLERY_FLOOR + 1..=GALLERY_FLOOR + 4 {
                    b.clear(a, y, c);
                }
            }
        }
        let y = GALLERY_FLOOR + 1;
        // Basalt props along the far wall.
        for c in [-7, -11, -14] {
            for dy in 0..4 {
                b.set(-4, y + dy, c, pillar("minecraft:polished_basalt", Axis::Y));
            }
        }
        // The rail line and its carts.
        for c in GALLERY_BACK..=GALLERY_FRONT {
            b.set(0, y, c, BlockSpec::new("minecraft:rail"));
        }
        cart(b, 0, y, -10, MINE_LOOT);
        cart(b, 0, y, -13, MINE_LOOT);
        // Heaps of ore at the face.
        let iron = BlockSpec::new("minecraft:raw_iron_block");
        let gold = BlockSpec::new("minecraft:raw_gold_block");
        b.set(-3, y, -14, iron);
        b.set(-2, y, -14, iron);
        b.set(-3, y + 1, -14, iron);
        b.set(-3, y, -13, gold);
        b.set(2, y, -14, gold);
        b.set(3, y, -14, iron);
        b.chest(-4, y, -9, Dir::East, MINE_LOOT);
        for c in [-8, -12] {
            b.hanging_lantern(-2, GALLERY_FLOOR + 4, c, 1, "minecraft:soul_lantern");
            b.hanging_lantern(2, GALLERY_FLOOR + 4, c, 1, "minecraft:soul_lantern");
        }
        duergar(b, 1, y, -8, SOLDIER, 6);
    }

    fn pen(&self, b: &mut Builder<'_>) {
        let y = GALLERY_FLOOR + 1;
        let gate = BlockSpec::new(CHAIN_CAGE)
            .facing(Dir::East)
            .flag("locked", true);
        let bars = BlockSpec::new("minecraft:iron_bars");
        for g in GATES {
            for a in 5..=6 {
                for c in g - 1..=g {
                    b.set(
                        a,
                        GALLERY_FLOOR,
                        c,
                        BlockSpec::new("minecraft:cobbled_deepslate"),
                    );
                    b.clear(a, y, c);
                    b.clear(a, y + 1, c);
                }
            }
            b.set(4, y, g, gate);
            b.set(4, y + 1, g, gate);
            b.set(4, y, g - 1, bars);
            b.set(4, y + 1, g - 1, bars);
            b.set(6, y + 1, g - 1, BlockSpec::new(CHAIN));
        }
        b.captive(5, y, GATES[0], GNOME_TINKER, Dir::West);
        if b.next_bool() {
            b.captive(5, y, GATES[1], GNOME_TINKER, Dir::West);
        }
    }
}

/// A chest minecart filled from `loot` on first opening.
fn cart(b: &mut Builder<'_>, a: i32, y: i32, c: i32, loot: &str) {
    let loot_seed = b.next_long();
    let pos = b.pos(a, y, c);
    if !b.canvas.contains(pos) {
        return;
    }
    b.canvas.entity(
        Nbt::compound()
            .with("id", Nbt::str("minecraft:chest_minecart"))
            .with(
                "Pos",
                Nbt::List(vec![
                    Nbt::Double(f64::from(pos[0]) + 0.5),
                    Nbt::Double(f64::from(pos[1]) + 0.0625),
                    Nbt::Double(f64::from(pos[2]) + 0.5),
                ]),
            )
            .with("LootTable", Nbt::str(loot))
            .with("LootTableSeed", Nbt::Long(loot_seed)),
    );
}

impl Piece for MinePiece {
    fn kind(&self) -> &'static str {
        "mine"
    }

    fn bbox(&self) -> BBox {
        self.base
            .bbox(-6, GALLERY_FLOOR - 1, GALLERY_BACK - 1, 8, 13, HEAD + 2)
    }

    fn save(&self, out: &mut PieceData) {
        self.base.save(out);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.base.builder(c);
        // Solid rock under the mine head and round the stair and the gallery.
        for a in -6..=8 {
            for c in GALLERY_BACK - 1..=HEAD - 1 {
                for y in GALLERY_FLOOR - 1..=-2 {
                    let r = b.next_float();
                    let rock = if r < 0.03 {
                        "minecraft:deepslate_iron_ore"
                    } else if r < 0.04 {
                        "minecraft:deepslate_gold_ore"
                    } else if r < 0.6 {
                        "minecraft:tuff"
                    } else {
                        "minecraft:deepslate"
                    };
                    b.set(a, y, c, BlockSpec::new(rock));
                }
            }
        }
        self.head(&mut b);
        self.stair(&mut b);
        self.gallery(&mut b);
        self.pen(&mut b);
        // A Rust Monster has got into the gallery, drawn by the ore. Last, so the draws above stay as they were.
        b.resident(2, GALLERY_FLOOR + 1, -13, RUST_MONSTER, 6, &mut |_| {});
    }
}
