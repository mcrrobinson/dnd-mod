//! The Duergar Holds (Java `world/underdark/duergar`; docs/structures/duergar-holds.md): the Grey Clans' walled
//! forge-towns on a lava lake in the Underdark's Grey Reaches.
//!
//! The site is a cavern floor found with [`Rules::SETTLEMENT`], kept [`CLEARANCE`] chunks from the Drow Outposts
//! and the rift landings. Keeping apart is one-sided: the holds check the outposts and the landings, and nothing may
//! check the holds back, or the checks would recurse.
//!
//! The layout (Java `DuergarHoldPlanner`), about 58 blocks square round the site's centre, in the hold's own
//! coordinates (a across, b towards the gate, turned to a random front; the whole plan mirrored left to right half
//! the time): the grounds with the lava lake at the back, the curtain wall and gatehouse, the Forge Hall, the
//! Taskmaster's tower, the mine, the Trade Hall and 1-2 barracks, all facing the road.

#![allow(clippy::too_many_arguments)]

pub mod barracks;
pub mod forge;
pub mod grounds;
pub mod masonry;
pub mod mine;
pub mod tower;
pub mod trade;
pub mod wall;

use std::sync::Arc;

use crate::world::layout::builder::{Builder, Frame};
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::dir::{Axis, Dir, Rotation};
use crate::world::layout::random::JavaRandom;
use crate::world::layout::site::Site;
use crate::world::layout::{Piece, PieceData, Start, StructureDef, place};
use crate::world::underdark::drow::common::{self, HORIZONTAL_NESW, Oriented};
use crate::world::underdark::drow::outpost;
use crate::world::underdark::site::{Floors, Found, Rules};

pub const DUERGAR_HOLD: StructureDef = StructureDef {
    name: "duergar_hold",
    blocks: BLOCKS,
    locate,
    load,
};

/// Chunks kept clear of the Drow Outposts and the rift landings.
pub const CLEARANCE: i32 = 10;

pub const BRAZIER: &str = "dndclasses:duergar_brazier";
pub const CHAIN_CAGE: &str = "dndclasses:chain_cage";

pub const SOLDIER: &str = "dndclasses:duergar_soldier";
pub const ARBALESTER: &str = "dndclasses:duergar_arbalester";
pub const FACTOR: &str = "dndclasses:duergar_factor";
pub const TASKMASTER: &str = "dndclasses:duergar_taskmaster";
pub const RUST_MONSTER: &str = "dndclasses:rust_monster";
pub const GNOME_TINKER: &str = "dndclasses:gnome_tinker";

pub const FORGE_LOOT: &str = "dndclasses:chests/duergar_forge";
pub const MINE_LOOT: &str = "dndclasses:chests/duergar_mine";
pub const STRONGBOX_LOOT: &str = "dndclasses:chests/duergar_strongbox";
pub const BARRACKS_LOOT: &str = "dndclasses:chests/duergar_barracks";
pub const TRADE_LOOT: &str = "dndclasses:chests/duergar_trade";

/// The levelled square's half-size.
pub const HALF: i32 = 29;
/// The inside of the wall: |a| up to this, b from `BACK` to `FRONT`.
pub const INNER: i32 = 24;
pub const BACK: i32 = -14;
pub const FRONT: i32 = 24;
/// The wall's rows: the front at b 25-26, the sides at |a| 25-26, the back at b -16 to -15.
pub const WALL_FRONT: i32 = 25;
pub const WALL_SIDE: i32 = 25;
pub const WALL_BACK: i32 = -16;
/// The lava basin (inside the shore).
pub const LAKE_A1: i32 = -10;
pub const LAKE_A2: i32 = 9;
pub const LAKE_B1: i32 = -27;
pub const LAKE_B2: i32 = -16;

/// A building's spot in the hold: its centre and the way its door faces, unmirrored.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub a: i32,
    pub b: i32,
    pub face: Dir,
    pub depth: i32,
}

impl Spot {
    /// Just outside its door.
    pub fn entrance(&self, m: i32) -> [i32; 2] {
        [
            (self.a + self.face.dx() * self.depth) * m,
            self.b + self.face.dz() * self.depth,
        ]
    }
}

pub const FORGE: Spot = Spot {
    a: -15,
    b: -8,
    face: Dir::South,
    depth: forge::DOOR,
};
pub const TOWER: Spot = Spot {
    a: 15,
    b: -10,
    face: Dir::South,
    depth: tower::DOOR,
};
pub const MINE: Spot = Spot {
    a: 14,
    b: 0,
    face: Dir::West,
    depth: mine::DOOR,
};
pub const TRADE: Spot = Spot {
    a: 14,
    b: 13,
    face: Dir::West,
    depth: trade::DOOR,
};
pub const BARRACKS: [Spot; 2] = [
    Spot {
        a: -15,
        b: 7,
        face: Dir::East,
        depth: barracks::DOOR,
    },
    Spot {
        a: -15,
        b: 18,
        face: Dir::East,
        depth: barracks::DOOR,
    },
];

/// The hold's own site check, without drawing randoms.
fn site(s: &mut dyn Site) -> Option<Found> {
    if !common::underdark_generator(s) {
        return None; // not the Underdark's generator
    }
    let found = Floors::new(s).find(Rules::SETTLEMENT)?;
    if common::near_generating(s, &common::DROW_OUTPOSTS, CLEARANCE, outpost::generates)
        || common::near_rift_landing(s, CLEARANCE)
    {
        return None;
    }
    Some(found)
}

/// Whether a hold generates at this site's chunk (for the lairs' `StructureProximity.nearGenerating`).
pub fn generates(s: &mut dyn Site) -> bool {
    site(s).is_some()
}

/// The site check (Java `DuergarHoldStructure.getStructurePosition`).
fn locate(s: &mut dyn Site) -> Option<Start> {
    let found = site(s)?;
    let [x, y, z] = found.center;
    if !s.biome_ok(x, y, z) {
        return None;
    }
    let seed = s.next_long();
    Some(Start {
        pos: found.center,
        pieces: plan(&mut JavaRandom::new(seed), found.center),
    })
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    Ok(match kind {
        "grounds" => Arc::new(grounds::GroundsPiece::load(f)?),
        "wall" => Arc::new(wall::WallPiece {
            base: Oriented::load(f)?,
        }),
        "forge" => Arc::new(forge::ForgePiece {
            base: Building::load(f)?,
        }),
        "trade" => Arc::new(trade::TradePiece {
            base: Building::load(f)?,
        }),
        "mine" => Arc::new(mine::MinePiece {
            base: Building::load(f)?,
        }),
        "tower" => Arc::new(tower::TowerPiece {
            base: Building::load(f)?,
        }),
        "barracks" => Arc::new(barracks::BarracksPiece::load(f)?),
        other => return Err(format!("unknown duergar hold piece {other}")),
    })
}

/// `DuergarHoldPlanner.plan`.
pub fn plan(random: &mut JavaRandom, center: Pos) -> Vec<Arc<dyn Piece>> {
    let front = HORIZONTAL_NESW[random.next_int_bound(4) as usize];
    let m = if random.next_boolean() { 1 } else { -1 };
    let mirror = m < 0;
    let barracks_count = 1 + random.next_int_bound(2);
    let style = random.next_int_bound(masonry::Style::COUNT);

    let mut spots = vec![FORGE, TOWER, MINE, TRADE];
    spots.extend(BARRACKS.iter().take(barracks_count as usize).copied());
    let entrances: Vec<[i32; 2]> = spots.iter().map(|s| s.entrance(m)).collect();
    let building = |spot: Spot, seed: i64| Building {
        base: Oriented::new(pos(center, front, spot, m), face(front, spot, m), seed),
        mirror,
        style,
    };
    let mut pieces: Vec<Arc<dyn Piece>> = vec![Arc::new(grounds::GroundsPiece {
        base: Oriented::new(center, front, random.next_long()),
        entrances,
    })];
    pieces.push(Arc::new(forge::ForgePiece {
        base: building(FORGE, random.next_long()),
    }));
    pieces.push(Arc::new(tower::TowerPiece {
        base: building(TOWER, random.next_long()),
    }));
    pieces.push(Arc::new(mine::MinePiece {
        base: building(MINE, random.next_long()),
    }));
    pieces.push(Arc::new(trade::TradePiece {
        base: building(TRADE, random.next_long()),
    }));
    // Two barracks put their turrets at the ends facing each other and the second builds the bridge between them;
    // a lone one's turret is either end.
    let lone = if random.next_boolean() { 1 } else { -1 };
    for i in 0..barracks_count {
        let turret = if barracks_count == 1 {
            lone
        } else if i == 0 {
            -1
        } else {
            1
        };
        let bridge = if barracks_count == 1 {
            0
        } else if i == 0 {
            1
        } else {
            2
        };
        pieces.push(Arc::new(barracks::BarracksPiece {
            base: building(BARRACKS[i as usize], random.next_long()),
            turret,
            bridge,
        }));
    }
    pieces.push(Arc::new(wall::WallPiece {
        base: Oriented::new(center, front, random.next_long()),
    }));
    pieces
}

/// A spot's centre in the world.
pub fn pos(center: Pos, front: Dir, spot: Spot, m: i32) -> Pos {
    Frame::oriented(center, front).pos(spot.a * m, 0, spot.b)
}

/// The way a spot's door faces in the world.
pub fn face(front: Dir, spot: Spot, m: i32) -> Dir {
    let mut local = spot.face;
    if m < 0 && local.axis() == Axis::X {
        local = local.opposite();
    }
    common::rotation(front).rotate(local)
}

/// A Java `DuergarPiece`: an Underdark piece that can be built mirrored (local a turned to -a, states mirrored with
/// it), carrying the hold's [`masonry::Style`]. Saved as `Mirror` and `Style` beside the `UnderdarkPiece` fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Building {
    pub base: Oriented,
    pub mirror: bool,
    pub style: i32,
}

impl Building {
    pub fn load(f: &PieceData) -> Result<Self, String> {
        Ok(Self {
            base: Oriented::load(f)?,
            mirror: f.get_bool("Mirror"),
            style: f.get_int("Style")?,
        })
    }

    pub fn save(&self, out: &mut PieceData) {
        self.base.save(out);
        out.int("Mirror", i32::from(self.mirror))
            .int("Style", self.style);
    }

    pub fn frame(&self) -> Frame {
        let rotation: Rotation = common::rotation(self.base.front);
        if self.mirror {
            Frame::Mirrored {
                center: self.base.center,
                rotation,
            }
        } else {
            Frame::Oriented {
                center: self.base.center,
                rotation,
            }
        }
    }

    /// The world position of local (a, y, b).
    pub fn at(&self, a: i32, y: i32, b: i32) -> Pos {
        self.frame().pos(a, y, b)
    }

    pub fn bbox(&self, a1: i32, y1: i32, b1: i32, a2: i32, y2: i32, b2: i32) -> BBox {
        self.frame().bbox([a1, y1, b1], [a2, y2, b2])
    }

    pub fn builder<'a>(&self, c: &'a mut dyn Canvas) -> Builder<'a> {
        Builder::new(c, self.base.seed, self.frame())
    }

    pub fn style(&self) -> masonry::Style {
        masonry::Style::of(self.style)
    }
}

/// `DuergarHolds.duergar`: a duergar of `id` living at local a/y/c, persistent, kept within `range` of it.
pub fn duergar(b: &mut Builder<'_>, a: i32, y: i32, c: i32, id: &str, range: i32) {
    let home = b.pos(a, y, c);
    b.npc(a, y, c, id, |nbt: &mut Nbt| {
        nbt.put("PersistenceRequired", Nbt::Byte(1));
        // `SettlementNpcEntity.setHome(home, range)`: read by `entities::settlement::folk`.
        place::home(nbt, home, range);
    });
}

/// Every block a hold places.
pub const BLOCKS: &[&str] = &[
    "minecraft:air",
    crate::world::underdark::piece::CHAIN,
    BRAZIER,
    CHAIN_CAGE,
    common::LOCKED_DOOR,
    "minecraft:anvil",
    "minecraft:basalt",
    "minecraft:black_bed",
    "minecraft:barrel",
    "minecraft:blast_furnace",
    "minecraft:campfire",
    "minecraft:chest",
    "minecraft:chipped_anvil",
    "minecraft:chiseled_polished_blackstone",
    "minecraft:cobbled_deepslate",
    "minecraft:deepslate",
    "minecraft:deepslate_gold_ore",
    "minecraft:deepslate_iron_ore",
    "minecraft:deepslate_tile_stairs",
    "minecraft:deepslate_tiles",
    "minecraft:gold_block",
    "minecraft:gravel",
    "minecraft:gray_carpet",
    "minecraft:grindstone",
    "minecraft:iron_bars",
    "minecraft:ladder",
    "minecraft:lava",
    "minecraft:lava_cauldron",
    "minecraft:lever",
    "minecraft:magma_block",
    "minecraft:polished_basalt",
    "minecraft:polished_blackstone",
    "minecraft:polished_blackstone_brick_slab",
    "minecraft:polished_blackstone_brick_stairs",
    "minecraft:polished_blackstone_bricks",
    "minecraft:polished_blackstone_stairs",
    "minecraft:polished_blackstone_wall",
    "minecraft:polished_deepslate",
    "minecraft:rail",
    "minecraft:raw_gold_block",
    "minecraft:raw_iron_block",
    "minecraft:red_bed",
    "minecraft:redstone_wire",
    "minecraft:smithing_table",
    "minecraft:smooth_basalt",
    "minecraft:soul_lantern",
    "minecraft:tuff",
    "dndclasses:basalt_forge_bricks",
    "dndclasses:basalt_forge_brick_stairs",
    "dndclasses:basalt_forge_brick_wall",
    "dndclasses:greysteel_plate",
    "dndclasses:greysteel_stairs",
    "dndclasses:greysteel_slab",
    "dndclasses:greysteel_trapdoor",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::testing;

    #[test]
    fn every_layout_builds_with_declared_blocks_and_reloads() {
        for seed in 0..24 {
            let center = [100, -150, -40];
            let start = Start {
                pos: center,
                pieces: plan(&mut JavaRandom::new(seed), center),
            };
            assert!(start.pieces.len() == 7 || start.pieces.len() == 8);
            let rec = testing::build_all(&start);
            testing::assert_declared(&DUERGAR_HOLD, &rec);
            testing::assert_round_trip(&DUERGAR_HOLD, &start);
        }
    }

    #[test]
    fn locates_only_in_the_underdark() {
        // A flat cavern floor with an outpost or landing nearby or not: the check runs without recursing.
        for seed in 0..4 {
            let mut site = crate::world::underdark::drow::outpost::tests::underdark_site(seed);
            if let Some(start) = locate(&mut site) {
                assert!(start.pieces.len() >= 7);
            }
        }
        let mut overworld = crate::world::layout::site::FlatSite::new([0, 0], 1, -150);
        assert!(locate(&mut overworld).is_none());
    }

    #[test]
    fn mirrored_spots_swap_sides() {
        assert_eq!(MINE.entrance(1), [14 - mine::DOOR, 0]);
        assert_eq!(MINE.entrance(-1), [-(14 - mine::DOOR), 0]);
        assert_eq!(face(Dir::South, MINE, -1), Dir::East);
        assert_eq!(face(Dir::South, MINE, 1), Dir::West);
    }
}
