//! The Brimstone Sanctum's pieces (Java `BrimstonePiece` and its subclasses): local `a` runs across, `b` from
//! the back towards the gate, y = 0 is the platform's top; states are written as if the gate faced south.

use super::{MAX_BUMP, MAX_DROP, PLATFORM, WALL};
use crate::world::layout::block::{AIR, BlockSpec, pillar, slab, soul_lantern, stairs};
use crate::world::layout::builder::{Builder, Frame};
use crate::world::layout::canvas::{BBox, Canvas, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::enclave::base::home_attachment;
use crate::world::layout::families::{
    BRIMSTONE, BRIMSTONE_BRICKS, CUT_HELLBRASS, HELLBRASS, POLISHED_BRIMSTONE,
};
use crate::world::layout::place::{self, Layer};
use crate::world::layout::random::JavaRandom;
use crate::world::layout::{Piece, PieceData};

/// The DC 15 offering chest behind the Pact Hall's altar.
// TODO(merge): campaign — the Java locked this chest (DC 15); locks belong to the lock/obstacle systems.
pub const ALTAR_LOOT: &str = "dndclasses:chests/brimstone_sanctum_altar";
pub const DEN_LOOT: &str = "dndclasses:chests/brimstone_sanctum_den";
pub const MARKET_LOOT: &str = "dndclasses:chests/brimstone_sanctum_market";
pub const REFUGE_LOOT: &str = "dndclasses:chests/brimstone_sanctum_refuge";

const SIDES: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];

/// What every sanctum piece saves: the sanctum's centre and gate, the piece's seed and the sanctum's key (its
/// start chunk, `ChunkPos.toLong`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sanctum {
    pub center: Pos,
    pub gate: Dir,
    pub seed: i64,
    pub key: i64,
}

impl Sanctum {
    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center)
            .int("Gate", self.gate.horizontal())
            .long("Seed", self.seed)
            .long("Sanctum", self.key);
    }

    fn frame(&self) -> Frame {
        Frame::oriented(self.center, self.gate)
    }

    fn bbox(&self, a1: i32, y1: i32, b1: i32, a2: i32, y2: i32, b2: i32) -> BBox {
        self.frame().bbox([a1, y1, b1], [a2, y2, b2])
    }

    /// The world position of local a/y/b.
    pub fn at(&self, a: i32, y: i32, b: i32) -> Pos {
        self.frame().pos(a, y, b)
    }

    fn builder<'a>(&self, c: &'a mut dyn Canvas) -> Builder<'a> {
        Builder::new(c, self.seed, self.frame())
    }
}

/// The sanctum's stonework: brimstone bricks, with the odd cracked or plain polished blackstone brick and
/// gilded blackstone.
fn masonry(b: &mut Builder) -> BlockSpec {
    let r = b.next_float();
    BlockSpec::new(if r < 0.06 {
        "minecraft:cracked_polished_blackstone_bricks"
    } else if r < 0.09 {
        "minecraft:gilded_blackstone"
    } else if r < 0.2 {
        "minecraft:polished_blackstone_bricks"
    } else {
        BRIMSTONE_BRICKS.base
    })
}

fn id(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

/// How many blocks of air, lava or other replaceable blocks lie under local a/y/b before solid ground, or -1 if
/// there's no ground within `max` or the column isn't in this chunk.
fn in_chunk_gap(b: &mut Builder, a: i32, y: i32, bb: i32, max: i32) -> i32 {
    let mut pos = b.pos(a, y - 1, bb);
    if !b.canvas.contains(pos) {
        return -1;
    }
    let bottom = b.canvas.min_y();
    let mut i = 0;
    while i < max && pos[1] > bottom {
        match b.canvas.probe(pos) {
            Some(p) if p.soft() => {}
            _ => return i,
        }
        pos[1] -= 1;
        i += 1;
    }
    -1
}

/// A hanging chandelier: a chain from `top` down to a ring of four soul lanterns round a centre one.
fn chandelier(b: &mut Builder, a: i32, top: i32, bb: i32, chain: i32) {
    for y in (top - chain + 1..=top).rev() {
        b.set(a, y, bb, id("minecraft:iron_chain"));
    }
    let y = top - chain;
    b.set(a, y, bb, id("minecraft:polished_blackstone_bricks"));
    b.set(a, y - 1, bb, soul_lantern(true));
    for d in SIDES {
        b.set(
            a + d.dx(),
            y,
            bb + d.dz(),
            slab("minecraft:polished_blackstone_slab", true),
        );
        b.set(a + d.dx(), y - 1, bb + d.dz(), soul_lantern(true));
    }
}

/// A Tiefling of `id` living here, keeping within `range` of `home` (this spot unless given).
fn tiefling(b: &mut Builder, a: i32, y: i32, bb: i32, entity: &str, range: i32, home: Option<Pos>) {
    let home = home.unwrap_or_else(|| b.pos(a, y, bb));
    b.npc(a, y, bb, entity, |nbt| {
        home_attachment(nbt, home, Some(range))
    });
}

/// The platform, wall, gate and the Exiles who keep it (Java `PlatformPiece`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform(pub Sanctum);

/// Height cut clear above the platform.
const CLEAR: i32 = 15;
const WALL_HEIGHT: i32 = 5;
const PILLAR_SPACING: i32 = 6;
/// Gaps under the platform this deep or less are filled solid.
const FILL_GAP: i32 = 3;
const DEPTH: i32 = MAX_DROP + MAX_BUMP + 2;
/// Exiles keep within this distance of the middle.
pub const EXILE_ROAM: i32 = 15;
const EXILE_SPOTS: [[i32; 2]; 8] = [
    [-3, 2],
    [3, 2],
    [-4, 12],
    [4, 12],
    [0, 9],
    [6, -1],
    [-3, -1],
    [5, 8],
];

impl Platform {
    pub const KIND: &'static str = "brimstone_sanctum_platform";

    /// The road from the gate to the Pact Hall door.
    fn on_road(a: i32, b: i32) -> bool {
        a.abs() <= 1 && b >= -2
    }

    fn in_gate(a: i32, b: i32) -> bool {
        a.abs() <= 1 && b > 0
    }

    /// The platform's top block `d` blocks from the middle.
    fn floor(d: f64, roll: f32, road: bool) -> BlockSpec {
        if road {
            return if roll < 0.85 {
                POLISHED_BRIMSTONE.base()
            } else {
                BRIMSTONE_BRICKS.base()
            };
        }
        if d > f64::from(WALL) + 0.5 {
            return if roll < 0.3 {
                BRIMSTONE.base()
            } else {
                pillar("minecraft:polished_basalt", Axis::Y)
            };
        }
        id(if roll < 0.45 {
            BRIMSTONE.base
        } else if roll < 0.6 {
            "minecraft:blackstone"
        } else if roll < 0.7 {
            "minecraft:polished_blackstone"
        } else if roll < 0.83 {
            "minecraft:smooth_basalt"
        } else if roll < 0.91 {
            POLISHED_BRIMSTONE.base
        } else if roll < 0.97 {
            "minecraft:cracked_polished_blackstone_bricks"
        } else {
            "minecraft:gilded_blackstone"
        })
    }
}

impl Piece for Platform {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        self.0
            .bbox(-PLATFORM, -DEPTH, -PLATFORM, PLATFORM, CLEAR, PLATFORM)
    }
    fn save(&self, out: &mut PieceData) {
        self.0.save(out);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.0.builder(c);
        let r = PLATFORM;
        let basalt = pillar("minecraft:basalt", Axis::Y);
        for x in -r..=r {
            for z in -r..=r {
                let roll = b.next_float();
                let d = f64::from(x * x + z * z).sqrt();
                if d > f64::from(r) + 0.5 {
                    continue;
                }
                b.air(x, 1, z, x, CLEAR, z);
                b.set(x, 0, z, Self::floor(d, roll, Self::on_road(x, z)));
                b.set(x, -1, z, basalt);
                let grid = x.rem_euclid(PILLAR_SPACING) == 0 && z.rem_euclid(PILLAR_SPACING) == 0;
                let gap = in_chunk_gap(&mut b, x, -1, z, DEPTH);
                if (0..=FILL_GAP).contains(&gap) || grid {
                    b.prop_up(
                        x,
                        -1,
                        z,
                        if grid {
                            basalt
                        } else {
                            id("minecraft:blackstone")
                        },
                        DEPTH,
                        false,
                    );
                }
                if d > f64::from(WALL) - 0.5 && d <= f64::from(WALL) + 0.5 && !Self::in_gate(x, z) {
                    for y in 1..WALL_HEIGHT {
                        let m = masonry(&mut b);
                        b.set(x, y, z, m);
                    }
                    b.set(x, WALL_HEIGHT, z, BRIMSTONE_BRICKS.wall());
                }
            }
        }

        // Posts with soul lanterns round the wall, every 45 degrees but the gate's.
        for k in 0..8 {
            if k == 2 {
                continue;
            }
            let angle = f64::from(k) * std::f64::consts::PI / 4.0;
            let x = (angle.cos() * f64::from(WALL)).round() as i32;
            let z = (angle.sin() * f64::from(WALL)).round() as i32;
            b.fill(
                x,
                1,
                z,
                x,
                WALL_HEIGHT,
                z,
                id("minecraft:chiseled_polished_blackstone"),
            );
            b.set(x, WALL_HEIGHT + 1, z, soul_lantern(false));
        }

        // The gate: posts either side, an iron-bar portcullis raised under the lintel.
        let g = WALL;
        for side in [-1, 1] {
            b.fill(
                side * 2,
                1,
                g,
                side * 2,
                WALL_HEIGHT + 1,
                g,
                id("minecraft:chiseled_polished_blackstone"),
            );
            b.set(side * 2, WALL_HEIGHT + 2, g, soul_lantern(false));
        }
        b.fill(-1, 4, g, 1, 4, g, id("minecraft:iron_bars"));
        b.fill(
            -1,
            WALL_HEIGHT,
            g,
            1,
            WALL_HEIGHT,
            g,
            BRIMSTONE_BRICKS.base(),
        );
        b.set(0, WALL_HEIGHT + 1, g, id("minecraft:gilded_blackstone"));
        b.set(-1, 3, g, id("minecraft:iron_bars"));
        b.set(1, 3, g, id("minecraft:iron_bars"));

        // Soul-fire braziers either side of the road.
        for side in [-1, 1] {
            let x = side * 3;
            b.set(x, 1, 8, POLISHED_BRIMSTONE.base());
            b.set(x, 2, 8, id("minecraft:soul_campfire").facing(Dir::South));
        }

        // Sulphur vents round the platform's edge, outside the wall, every 30 degrees but at the gate.
        for k in 0..12 {
            if k == 3 {
                continue;
            }
            let angle = f64::from(k) * std::f64::consts::PI / 6.0;
            let (x, z) = (
                (angle.cos() * f64::from(r)).round() as i32,
                (angle.sin() * f64::from(r)).round() as i32,
            );
            b.set(x, 0, z, id("dndclasses:sulphur_vent"));
        }

        // The Exiles.
        let mut spots = EXILE_SPOTS.to_vec();
        JavaRandom::new(b.next_long()).shuffle(&mut spots);
        let exiles = 4 + b.next_int(3);
        let middle = self.0.at(0, 1, 0);
        for spot in spots.iter().take(exiles as usize) {
            tiefling(
                &mut b,
                spot[0],
                1,
                spot[1],
                "dndclasses:tiefling_exile",
                EXILE_ROAM,
                Some(middle),
            );
        }
    }
}

/// The Pact Hall at the back of the sanctum, the Tiefling hearth (Java `PactHallPiece`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PactHall(pub Sanctum);

const HALL_A: i32 = 5;
const HALL_FRONT: i32 = -3;
const HALL_BACK: i32 = -14;
const EAVES: i32 = 7;
const ALTAR_B: i32 = HALL_BACK + 2;
/// The Pactbroker's spot, beside the lectern.
const BROKER_A: i32 = 2;
const BROKER_B: i32 = ALTAR_B + 3;

impl PactHall {
    pub const KIND: &'static str = "brimstone_sanctum_pact_hall";

    fn roof_y(a: i32) -> i32 {
        EAVES + (HALL_A - a.abs())
    }

    /// The offering chest behind the altar, in the world.
    pub fn offering(&self) -> Pos {
        self.0.at(0, 1, HALL_BACK + 1)
    }

    /// Where the Pactbroker stands, in the world.
    pub fn broker(&self) -> Pos {
        self.0.at(BROKER_A, 1, BROKER_B)
    }
}

impl Piece for PactHall {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        self.0.bbox(
            -HALL_A,
            0,
            HALL_BACK,
            HALL_A,
            EAVES + HALL_A + 1,
            HALL_FRONT + 1,
        )
    }
    fn save(&self, out: &mut PieceData) {
        self.0.save(out);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.0.builder(c);
        let a_max = HALL_A;
        for x in -a_max..=a_max {
            for z in HALL_BACK..=HALL_FRONT {
                let aisle = x.abs() <= 1;
                b.set(
                    x,
                    0,
                    z,
                    if aisle {
                        POLISHED_BRIMSTONE.base()
                    } else {
                        id("minecraft:crimson_planks")
                    },
                );
                let top = Self::roof_y(x);
                let side = x.abs() == a_max;
                let end = z == HALL_BACK || z == HALL_FRONT;
                let pier = side && (z - HALL_BACK) % 3 == 0 || end && side;
                for y in 1..top {
                    if pier && y < EAVES {
                        let fam = if y == 1 {
                            POLISHED_BRIMSTONE
                        } else {
                            BRIMSTONE_BRICKS
                        };
                        b.set(x, y, z, fam.base());
                    } else if side && y < EAVES {
                        let window_bay = (z - HALL_BACK) % 6 > 3;
                        let window = (y == 3 || y == 4) && window_bay;
                        // The bays without windows carry the Covenant's laws, facing into the nave.
                        let script = (2..=4).contains(&y) && !window_bay && !end;
                        let state = if window {
                            id("minecraft:red_stained_glass_pane")
                        } else if script {
                            id("dndclasses:infernal_script_panel").facing(if x < 0 {
                                Dir::East
                            } else {
                                Dir::West
                            })
                        } else {
                            id("minecraft:crimson_planks")
                        };
                        b.set(x, y, z, state);
                    } else if end {
                        let state = if y >= EAVES || x.abs() == a_max - 1 {
                            masonry(&mut b)
                        } else {
                            id("minecraft:crimson_planks")
                        };
                        b.set(x, y, z, state);
                    } else {
                        b.set(x, y, z, AIR);
                    }
                }
                // The gabled roof: crimson stairs climbing to a brimstone ridge.
                if x == 0 {
                    b.set(x, top, z, BRIMSTONE_BRICKS.base());
                    b.set(x, top + 1, z, BRIMSTONE_BRICKS.slab(false));
                } else {
                    b.set(
                        x,
                        top,
                        z,
                        stairs(
                            "minecraft:crimson_stairs",
                            if x < 0 { Dir::East } else { Dir::West },
                            false,
                        ),
                    );
                }
            }
        }
        // The door onto the square, with soul lanterns either side.
        b.air(-1, 1, HALL_FRONT, 1, 4, HALL_FRONT);
        b.set(-2, 4, HALL_FRONT + 1, soul_lantern(false));
        b.set(2, 4, HALL_FRONT + 1, soul_lantern(false));
        b.fill(
            -2,
            1,
            HALL_FRONT + 1,
            -2,
            3,
            HALL_FRONT + 1,
            BRIMSTONE_BRICKS.wall(),
        );
        b.fill(
            2,
            1,
            HALL_FRONT + 1,
            2,
            3,
            HALL_FRONT + 1,
            BRIMSTONE_BRICKS.wall(),
        );

        // Pews either side of the aisle, facing the altar.
        let mut z = BROKER_B + 1;
        while z <= HALL_FRONT - 2 {
            for x in 2..a_max {
                b.set(
                    x,
                    1,
                    z,
                    stairs("minecraft:crimson_stairs", Dir::South, false),
                );
                b.set(
                    -x,
                    1,
                    z,
                    stairs("minecraft:crimson_stairs", Dir::South, false),
                );
            }
            z += 2;
        }

        // The altar: crying obsidian round a sigil tile on a polished brimstone step, red candles either side,
        // gilded corners; sigil tiles on the floor before it, where the Contract Lectern stands.
        b.fill(
            -2,
            0,
            ALTAR_B - 1,
            2,
            0,
            ALTAR_B + 1,
            POLISHED_BRIMSTONE.base(),
        );
        b.set(-2, 0, ALTAR_B + 1, id("minecraft:gilded_blackstone"));
        b.set(2, 0, ALTAR_B + 1, id("minecraft:gilded_blackstone"));
        b.fill(
            -1,
            0,
            ALTAR_B + 1,
            1,
            0,
            ALTAR_B + 3,
            id("dndclasses:pact_sigil_tile"),
        );
        b.fill(
            -1,
            1,
            ALTAR_B,
            1,
            1,
            ALTAR_B,
            id("minecraft:crying_obsidian"),
        );
        b.set(0, 1, ALTAR_B, id("dndclasses:pact_sigil_tile"));
        for x in [-1, 1] {
            let candles = 1 + b.next_int(4);
            b.set(
                x,
                2,
                ALTAR_B,
                id("minecraft:red_candle")
                    .int("candles", candles)
                    .flag("lit", true),
            );
        }
        b.set(
            0,
            1,
            ALTAR_B + 2,
            id("dndclasses:contract_lectern").facing(Dir::South),
        );
        // The offering chest behind it, between two crying obsidian pillars.
        b.container(
            0,
            1,
            HALL_BACK + 1,
            id("minecraft:chest").facing(Dir::South),
            ALTAR_LOOT,
        );
        b.fill(
            -2,
            1,
            HALL_BACK + 1,
            -2,
            3,
            HALL_BACK + 1,
            id("minecraft:crying_obsidian"),
        );
        b.fill(
            2,
            1,
            HALL_BACK + 1,
            2,
            3,
            HALL_BACK + 1,
            id("minecraft:crying_obsidian"),
        );

        // The pact's banners either side of the altar: the horned pentagram, red on black.
        for x in [-3, 3] {
            b.banner(
                x,
                5,
                HALL_BACK + 1,
                Dir::South,
                "black",
                &[Layer(place::racial("infernal_pact"), "red")],
            );
        }

        // Soul-fire chandeliers from the ridge, a censer on a chain either side of each.
        for z in [ALTAR_B + 3, HALL_FRONT - 3] {
            chandelier(&mut b, 0, Self::roof_y(0) - 1, z, 3);
            for x in [-3, 3] {
                let top = Self::roof_y(x) - 1;
                b.fill(x, top - 1, z, x, top, z, id("minecraft:iron_chain"));
                b.set(
                    x,
                    top - 2,
                    z,
                    id("dndclasses:chain_hung_censer").flag("hanging", true),
                );
            }
        }
        // Soulfire sconces on the inner face of the side piers (not the corners).
        let mut z = HALL_BACK + 3;
        while z < HALL_FRONT {
            b.set(
                -a_max + 1,
                4,
                z,
                id("dndclasses:soulfire_sconce").facing(Dir::East),
            );
            b.set(
                a_max - 1,
                4,
                z,
                id("dndclasses:soulfire_sconce").facing(Dir::West),
            );
            z += 3;
        }

        tiefling(
            &mut b,
            BROKER_A,
            1,
            BROKER_B,
            "dndclasses:tiefling_pactbroker",
            4,
            None,
        );
    }
}

/// The Alchemist's den (Java `DenPiece`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Den(pub Sanctum);

impl Den {
    pub const KIND: &'static str = "brimstone_sanctum_den";
    const WEST: i32 = -13;
    const EAST: i32 = -7;
    const BACK: i32 = -9;
    const FRONT: i32 = -2;
    const HEIGHT: i32 = 5;
}

impl Piece for Den {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        self.0.bbox(
            Self::WEST,
            0,
            Self::BACK,
            Self::EAST + 1,
            Self::HEIGHT + 1,
            Self::FRONT + 1,
        )
    }
    fn save(&self, out: &mut PieceData) {
        self.0.save(out);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let (west, east, back, front, height) = (
            Self::WEST,
            Self::EAST,
            Self::BACK,
            Self::FRONT,
            Self::HEIGHT,
        );
        let mut b = self.0.builder(c);
        for x in west..=east {
            for z in back..=front {
                let edge = x == west || x == east || z == back || z == front;
                let corner = (x == west || x == east) && (z == back || z == front);
                b.set(
                    x,
                    0,
                    z,
                    if edge {
                        BRIMSTONE_BRICKS.base()
                    } else {
                        id("minecraft:nether_bricks")
                    },
                );
                for y in 1..height {
                    if corner {
                        b.set(x, y, z, id("minecraft:chiseled_polished_blackstone"));
                    } else if edge {
                        let window =
                            y == 2 && (x == west || z == back) && (x + z).rem_euclid(3) == 0;
                        let state = if window {
                            id("minecraft:iron_bars")
                        } else {
                            masonry(&mut b)
                        };
                        b.set(x, y, z, state);
                    } else {
                        b.set(x, y, z, AIR);
                    }
                }
                let roof = if edge {
                    slab("minecraft:nether_brick_slab", false)
                } else {
                    id("minecraft:nether_bricks")
                };
                b.set(x, height, z, roof);
            }
        }
        // The door, facing the square.
        b.air(east, 1, -5, east, 2, -5);
        b.fill(east + 1, 1, -4, east + 1, 2, -4, BRIMSTONE_BRICKS.wall());
        b.set(east + 1, 3, -4, soul_lantern(false));

        // Brewing stands and cauldrons along the back wall; barrels on the west wall.
        b.set(west + 1, 1, back + 1, id("minecraft:brewing_stand"));
        b.set(west + 3, 1, back + 1, id("minecraft:brewing_stand"));
        let level = 1 + b.next_int(3);
        b.set(
            west + 2,
            1,
            back + 1,
            id("minecraft:water_cauldron").int("level", level),
        );
        b.set(west + 4, 1, back + 1, id("minecraft:cauldron"));
        b.set(
            west + 1,
            1,
            back + 3,
            id("minecraft:barrel").facing(Dir::Up),
        );
        b.set(
            west + 1,
            2,
            back + 3,
            id("minecraft:barrel").facing(Dir::Up),
        );
        b.set(west + 1, 1, back + 4, id("minecraft:magma_block"));
        b.set(west + 1, 2, back + 4, id("minecraft:brewing_stand"));
        b.container(
            east - 1,
            1,
            back + 1,
            id("minecraft:chest").facing(Dir::West),
            DEN_LOOT,
        );
        b.set(east - 1, 1, front - 1, id("minecraft:crafting_table"));
        b.set(west + 3, 0, back + 3, id("dndclasses:sulphur_vent"));
        b.set(east - 2, 0, front - 2, id("dndclasses:sulphur_vent"));
        b.set(
            (west + east) / 2,
            height - 1,
            (back + front) / 2,
            soul_lantern(true),
        );

        // The nether wart planter outside the south wall.
        for x in west + 1..east {
            b.set(x, 0, front + 1, id("minecraft:soul_sand"));
            let age = b.next_int(4);
            b.set(x, 1, front + 1, id("minecraft:nether_wart").int("age", age));
        }
    }
}

/// One stall of the Brass Market (Java `MarketPiece`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Market {
    pub s: Sanctum,
    pub stall_a: i32,
    pub stall_b: i32,
}

const AWNINGS: [&str; 3] = [
    "minecraft:orange_wool",
    "minecraft:yellow_wool",
    "minecraft:red_wool",
];

impl Market {
    pub const KIND: &'static str = "brimstone_sanctum_market";
}

impl Piece for Market {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        let (a, z) = (self.stall_a, self.stall_b);
        self.s.bbox(a - 1, 0, z - 1, a + 1, 4, z + 1)
    }
    fn save(&self, out: &mut PieceData) {
        self.s.save(out);
        out.int("StallA", self.stall_a).int("StallB", self.stall_b);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let mut b = self.s.builder(c);
        let (a, z) = (self.stall_a, self.stall_b);
        let awning = b.pick(&AWNINGS);
        b.fill(
            a - 1,
            0,
            z - 1,
            a + 1,
            0,
            z + 1,
            id("minecraft:polished_blackstone"),
        );
        for dx in [-1, 1] {
            for dz in [-1, 1] {
                b.fill(
                    a + dx,
                    1,
                    z + dz,
                    a + dx,
                    2,
                    z + dz,
                    id("minecraft:crimson_fence"),
                );
                b.set(a + dx, 0, z + dz, CUT_HELLBRASS.base());
            }
        }
        b.fill(a - 1, 3, z - 1, a + 1, 3, z + 1, id(awning));
        b.set(a, 4, z, HELLBRASS.base());
        // The counter, facing the square (west), and the wares behind it.
        b.set(a - 1, 1, z, CUT_HELLBRASS.slab(true));
        b.container(
            a + 1,
            1,
            z,
            id("minecraft:barrel").facing(Dir::Up),
            MARKET_LOOT,
        );
        b.set(a + 1, 2, z, id("minecraft:barrel").facing(Dir::Up));
        b.set(a, 1, z, AIR);
        b.set(a, 2, z, soul_lantern(true));
    }
}

/// The Refuge, the dormitory with the respawn anchors (Java `RefugePiece`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refuge(pub Sanctum);

impl Refuge {
    pub const KIND: &'static str = "brimstone_sanctum_refuge";
    const WEST: i32 = -13;
    const EAST: i32 = -6;
    const BACK: i32 = 2;
    const FRONT: i32 = 10;
    const HEIGHT: i32 = 5;
    pub const ANCHORS: i32 = 4;

    fn anchor_b(i: i32) -> i32 {
        Self::BACK + 1 + 2 * i
    }

    /// The respawn anchors, in the world.
    pub fn anchors(&self) -> Vec<Pos> {
        (0..Self::ANCHORS)
            .map(|i| self.0.at(Self::WEST + 1, 1, Self::anchor_b(i)))
            .collect()
    }
}

impl Piece for Refuge {
    fn kind(&self) -> &'static str {
        Self::KIND
    }
    fn bbox(&self) -> BBox {
        self.0.bbox(
            Self::WEST,
            0,
            Self::BACK,
            Self::EAST + 1,
            Self::HEIGHT + 1,
            Self::FRONT,
        )
    }
    fn save(&self, out: &mut PieceData) {
        self.0.save(out);
    }
    fn build(&self, c: &mut dyn Canvas) {
        let (west, east, back, front, height) = (
            Self::WEST,
            Self::EAST,
            Self::BACK,
            Self::FRONT,
            Self::HEIGHT,
        );
        let mut b = self.0.builder(c);
        for x in west..=east {
            for z in back..=front {
                let edge = x == west || x == east || z == back || z == front;
                let post = (x == west || x == east)
                    && (z == back || z == front || (z - back) % 4 == 0)
                    || (z == back || z == front) && (x - west) % 4 == 0;
                b.set(
                    x,
                    0,
                    z,
                    if edge {
                        BRIMSTONE_BRICKS.base()
                    } else {
                        id("minecraft:crimson_planks")
                    },
                );
                for y in 1..height {
                    if post && edge {
                        b.set(x, y, z, BRIMSTONE_BRICKS.base());
                    } else if edge {
                        let window = y == 2 && z == front && x % 2 == 0;
                        b.set(
                            x,
                            y,
                            z,
                            id(if window {
                                "minecraft:red_stained_glass_pane"
                            } else {
                                "minecraft:crimson_planks"
                            }),
                        );
                    } else {
                        b.set(x, y, z, AIR);
                    }
                }
                let roof = if edge {
                    BRIMSTONE_BRICKS.slab(false)
                } else {
                    id("minecraft:crimson_planks")
                };
                b.set(x, height, z, roof);
            }
        }
        // The door, facing the square.
        b.air(east, 1, 6, east, 2, 6);
        b.fill(east + 1, 1, 7, east + 1, 2, 7, BRIMSTONE_BRICKS.wall());
        b.set(east + 1, 3, 7, soul_lantern(false));

        // The anchors along the back wall in a cut hellbrass frame, a red carpet before each.
        for i in 0..Self::ANCHORS {
            let z = Self::anchor_b(i);
            b.set(west + 1, 1, z, id("minecraft:respawn_anchor"));
            b.set(west + 1, 2, z, CUT_HELLBRASS.slab(false));
            b.set(west + 2, 1, z, id("minecraft:red_carpet"));
            if i > 0 {
                b.fill(west + 1, 1, z - 1, west + 1, 2, z - 1, CUT_HELLBRASS.base());
            }
        }
        // Soulfire sconces on the inside of the front wall.
        b.set(
            west + 2,
            3,
            front - 1,
            id("dndclasses:soulfire_sconce").facing(Dir::North),
        );
        b.set(
            east - 2,
            3,
            front - 1,
            id("dndclasses:soulfire_sconce").facing(Dir::North),
        );
        b.container(
            east - 1,
            1,
            back + 1,
            id("minecraft:chest").facing(Dir::West),
            REFUGE_LOOT,
        );
        b.set(
            east - 1,
            1,
            front - 1,
            id("minecraft:barrel").facing(Dir::Up),
        );
        b.set((west + east) / 2, height - 1, back + 2, soul_lantern(true));
        b.set((west + east) / 2, height - 1, front - 2, soul_lantern(true));
    }
}
