//! The sanctum, the temple's hearth (Java `SanctumPiece`): a hall on a podium under a double-eaved roof of
//! Ember Dragonscale Tiles striped Frost and Storm over their altars, a lacquered colonnade, lattice windows, a
//! clerestory, and the three breath altars along the back wall with the reliquary behind the Ember one.

use super::{
    ANCESTOR_RELIEF, Ancestry, BACK, COURT_WIDTH, ELDER, EMBER_BRAZIER, FRONT, RELIQUARY,
    SANCTUM_DEPTH, TEMPLAR, candle, dragonborn, foundation, hip_roof, horn, masonry, relief,
};
use crate::world::layout::block::{BlockSpec, Family, soul_lantern, stairs};
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::Pos;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{
    EMBER_DRAGONSCALE_TILES, FROST_DRAGONSCALE_TILES, STORM_DRAGONSCALE_TILES,
    TEMPLE_LACQUER_PLANKS,
};
use crate::world::layout::place::{self, Layer};

const WIDTH: i32 = COURT_WIDTH;
const DEPTH: i32 = SANCTUM_DEPTH;
pub const HEIGHT: i32 = 21;
const MID: i32 = WIDTH / 2;
/// The podium's top: the floor everything inside stands on.
pub const FLOOR: i32 = 1;
/// The altars stand this far in (local z), and this far either side of the middle.
pub const ALTAR_Z: i32 = 9;
const ALTAR_SPREAD: i32 = 5;
/// The rings round the footprint: the colonnade, the hall's walls, the clerestory.
const COLONNADE: i32 = 1;
const WALL: i32 = 2;
const CLERESTORY: i32 = 3;
const LOWER_EAVE: i32 = 8;
const UPPER_EAVE: i32 = 13;
const PILLARS_X: [i32; 6] = [1, 4, 7, 13, 16, 19];
const PILLARS_Z: [i32; 5] = [1, 4, 7, 10, 13];

fn b_(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

/// The ancestry whose altar a block id is part of (fire, plinth or rod), or `None`. Temples generated before
/// the Dragonscale plinths have red nether brick, blue ice and cut copper (Java `altarOf`).
pub fn altar_of(name: &str) -> Option<Ancestry> {
    match name {
        "minecraft:campfire"
        | "minecraft:red_nether_bricks"
        | "dndclasses:ember_dragonscale_tiles" => Some(Ancestry::Ember),
        "minecraft:soul_campfire" | "minecraft:blue_ice" | "dndclasses:frost_dragonscale_tiles" => {
            Some(Ancestry::Frost)
        }
        "minecraft:lightning_rod"
        | "minecraft:waxed_cut_copper"
        | "dndclasses:storm_dragonscale_tiles" => Some(Ancestry::Storm),
        _ => None,
    }
}

pub fn altar_x(kind: Ancestry) -> i32 {
    match kind {
        Ancestry::Frost => MID - ALTAR_SPREAD,
        Ancestry::Storm => MID + ALTAR_SPREAD,
        Ancestry::Ember => MID,
    }
}

/// Local spots other systems ask for (Java `altarTop`, `inFrontOf`, `reliquary`): turn them to the world with
/// the piece's `world_pos`.
pub fn altar_top(kind: Ancestry) -> Pos {
    [altar_x(kind), FLOOR + 2, ALTAR_Z]
}
pub fn in_front_of(kind: Ancestry) -> Pos {
    [altar_x(kind), FLOOR + 1, ALTAR_Z - 2]
}
pub fn reliquary() -> Pos {
    [MID, FLOOR + 2, DEPTH - 4]
}

/// How many blocks in from the footprint's edge local x/z is.
fn ring(x: i32, z: i32) -> i32 {
    x.min(WIDTH - 1 - x).min(z.min(DEPTH - 1 - z))
}

fn pillar_at(x: i32, z: i32) -> bool {
    if ring(x, z) != COLONNADE {
        return false;
    }
    if z == COLONNADE || z == DEPTH - 1 - COLONNADE {
        return PILLARS_X.contains(&x);
    }
    PILLARS_Z.contains(&z)
}

/// The direction to the colonnade pillar next to local x/z along the colonnade, or `None`.
fn pillar_beside(x: i32, z: i32) -> Option<Dir> {
    if z == COLONNADE || z == DEPTH - 1 - COLONNADE {
        return if pillar_at(x - 1, z) {
            Some(Dir::West)
        } else if pillar_at(x + 1, z) {
            Some(Dir::East)
        } else {
            None
        };
    }
    if pillar_at(x, z - 1) {
        Some(FRONT)
    } else if pillar_at(x, z + 1) {
        Some(BACK)
    } else {
        None
    }
}

pub fn build(b: &mut Builder) {
    let lacquer = TEMPLE_LACQUER_PLANKS;
    // The podium: the whole footprint a block up, broad steps along the front.
    for x in 0..WIDTH {
        for z in 0..DEPTH {
            foundation(b, x, 0, z, b_("minecraft:cobbled_deepslate"));
            b.set(x, 0, z, b_("minecraft:polished_blackstone_bricks"));
            b.air(x, FLOOR + 1, z, x, HEIGHT - 1, z);
            let ring = ring(x, z);
            let floor = if z == 0 {
                stairs("minecraft:polished_blackstone_brick_stairs", BACK, false)
            } else if ring == 0 {
                b_("minecraft:polished_blackstone_bricks")
            } else if ring <= WALL {
                b_("minecraft:polished_deepslate")
            } else if (x - MID).abs() <= 1 && z < ALTAR_Z {
                b_("minecraft:polished_blackstone")
            } else if (x + z) % 4 == 0 {
                b_("minecraft:chiseled_deepslate")
            } else {
                b_("minecraft:deepslate_tiles")
            };
            b.set(x, FLOOR, z, floor);
        }
    }

    // The colonnade: lacquered pillars on carved bases, gilded capitals, and the architrave between them.
    for x in 0..WIDTH {
        for z in 0..DEPTH {
            if ring(x, z) != COLONNADE {
                continue;
            }
            if pillar_at(x, z) {
                b.set(
                    x,
                    FLOOR + 1,
                    z,
                    b_("minecraft:chiseled_polished_blackstone"),
                );
                b.fill(x, FLOOR + 2, z, x, FLOOR + 5, z, lacquer.base());
                b.set(x, FLOOR + 6, z, b_("minecraft:gold_block"));
            } else {
                b.set(x, FLOOR + 6, z, lacquer.base());
                // Brackets under the architrave beside each pillar.
                if let Some(to_pillar) = pillar_beside(x, z) {
                    b.set(x, FLOOR + 5, z, lacquer.stairs(to_pillar, true));
                }
            }
        }
    }

    walls(b, lacquer);
    clerestory(b, lacquer);

    // Inside: lacquered beams across under the clerestory, hung with soul lanterns.
    for z in [5, ALTAR_Z - 1] {
        b.fill(
            CLERESTORY,
            LOWER_EAVE + 1,
            z,
            WIDTH - 1 - CLERESTORY,
            LOWER_EAVE + 1,
            z,
            lacquer.base(),
        );
        for x in [MID - 4, MID + 4] {
            b.set(x, LOWER_EAVE, z, b_("minecraft:iron_chain"));
            b.set(x, LOWER_EAVE - 1, z, soul_lantern(true));
        }
    }

    // The three breath altars along the back, each under its colour's banner.
    altar(b, Ancestry::Frost);
    altar(b, Ancestry::Ember);
    altar(b, Ancestry::Storm);

    // The reliquary behind the Ember altar, on a gilded step.
    // Locked at DC 15 by d20's lockpicking, which reads the reliquary's loot table (`HARD_TABLES`).
    let rz = DEPTH - 4;
    b.set(MID, FLOOR + 1, rz, b_("minecraft:gilded_blackstone"));
    b.chest(MID, FLOOR + 2, rz, FRONT, RELIQUARY);
    let c = candle(b, "minecraft:yellow_candle");
    b.set(MID - 1, FLOOR + 1, rz, c);
    let c = candle(b, "minecraft:yellow_candle");
    b.set(MID + 1, FLOOR + 1, rz, c);

    // The roofs: Ember tiles with a Frost and a Storm stripe over their altars.
    let tiles = |x: i32| -> Family {
        if x == altar_x(Ancestry::Frost) {
            FROST_DRAGONSCALE_TILES
        } else if x == altar_x(Ancestry::Storm) {
            STORM_DRAGONSCALE_TILES
        } else {
            EMBER_DRAGONSCALE_TILES
        }
    };
    hip_roof(
        b,
        0,
        0,
        WIDTH - 1,
        DEPTH - 1,
        LOWER_EAVE,
        &[0, 0, 1],
        tiles,
        true,
    );
    hip_roof(
        b,
        WALL,
        WALL,
        WIDTH - 1 - WALL,
        DEPTH - 1 - WALL,
        UPPER_EAVE,
        &[0, 0, 1, 2, 3, 4],
        tiles,
        true,
    );
    // The ridge: a dark crest between horned, gilded finials, with an incense brazier in the middle.
    let ridge_z = DEPTH / 2;
    let ridge_y = UPPER_EAVE + 5;
    let end = WALL + 5;
    b.fill(
        end + 1,
        ridge_y,
        ridge_z,
        WIDTH - 2 - end,
        ridge_y,
        ridge_z,
        b_("minecraft:polished_blackstone_brick_wall"),
    );
    for x in [end, WIDTH - 1 - end] {
        b.set(x, ridge_y, ridge_z, b_("minecraft:gilded_blackstone"));
        b.set(x, ridge_y + 1, ridge_z, horn(Dir::Up));
    }
    b.set(MID, ridge_y, ridge_z, b_("minecraft:gilded_blackstone"));
    b.set(MID, ridge_y + 1, ridge_z, b_(EMBER_BRAZIER));

    // The Elder, and a Templar at the door.
    dragonborn(b, MID, FLOOR + 1, ALTAR_Z - 2, ELDER);
    dragonborn(b, MID + 2, FLOOR + 1, COLONNADE, TEMPLAR);
}

/// The hall's walls: lacquered posts framing masonry panels, lattice windows, a frieze, the door.
fn walls(b: &mut Builder, lacquer: Family) {
    for x in WALL..WIDTH - WALL {
        for z in WALL..DEPTH - WALL {
            if ring(x, z) != WALL {
                continue;
            }
            let front_back = z == WALL || z == DEPTH - 1 - WALL;
            let along = if front_back { x } else { z };
            let corner = (x == WALL || x == WIDTH - 1 - WALL) && front_back;
            let post = corner
                || if front_back {
                    PILLARS_X.contains(&x)
                } else {
                    PILLARS_Z.contains(&z)
                };
            for y in FLOOR + 1..=LOWER_EAVE {
                let state = if y == LOWER_EAVE {
                    b_("minecraft:chiseled_deepslate")
                } else if y == FLOOR + 6 || post {
                    lacquer.base()
                } else if y == FLOOR + 1 {
                    b_("minecraft:polished_blackstone_bricks")
                } else if (y == FLOOR + 3 || y == FLOOR + 4) && window(front_back, along, z) {
                    lacquer.fence()
                } else {
                    masonry(b)
                };
                b.set(x, y, z, state);
            }
        }
    }
    // Ancestor Reliefs on the side walls, looking in.
    for z in [4, 10] {
        b.set(WALL, FLOOR + 3, z, relief(Dir::East));
        b.set(WIDTH - 1 - WALL, FLOOR + 3, z, relief(Dir::West));
    }
    // The door: an arched opening framed in lacquer under a gilded lintel.
    b.air(MID - 1, FLOOR + 1, WALL, MID + 1, FLOOR + 3, WALL);
    b.set(MID, FLOOR + 4, WALL, crate::world::layout::block::AIR);
    b.set(
        MID - 1,
        FLOOR + 4,
        WALL,
        stairs(
            "minecraft:polished_blackstone_brick_stairs",
            Dir::East,
            true,
        ),
    );
    b.set(
        MID + 1,
        FLOOR + 4,
        WALL,
        stairs(
            "minecraft:polished_blackstone_brick_stairs",
            Dir::West,
            true,
        ),
    );
    b.fill(
        MID - 2,
        FLOOR + 1,
        WALL,
        MID - 2,
        FLOOR + 5,
        WALL,
        lacquer.base(),
    );
    b.fill(
        MID + 2,
        FLOOR + 1,
        WALL,
        MID + 2,
        FLOOR + 5,
        WALL,
        lacquer.base(),
    );
    b.fill(
        MID - 1,
        FLOOR + 5,
        WALL,
        MID + 1,
        FLOOR + 5,
        WALL,
        b_("minecraft:gold_block"),
    );
    b.set(
        MID,
        FLOOR + 7,
        WALL,
        BlockSpec::new(ANCESTOR_RELIEF).facing(FRONT),
    );
}

/// Whether a lattice window goes at this spot of the walls (`along` the wall).
fn window(front_back: bool, along: i32, z: i32) -> bool {
    if !front_back {
        return along == 5 || along == 6;
    }
    // The front wall only: the back stands against the mountain.
    z == WALL && (along == 5 || along == 6 || along == WIDTH - 6 || along == WIDTH - 7)
}

/// The clerestory over the hall: a beam ring on the walls' tops, lattice windows, a beam under the roof.
fn clerestory(b: &mut Builder, lacquer: Family) {
    for x in CLERESTORY..WIDTH - CLERESTORY {
        for z in CLERESTORY..DEPTH - CLERESTORY {
            if ring(x, z) != CLERESTORY {
                continue;
            }
            let front_back = z == CLERESTORY || z == DEPTH - 1 - CLERESTORY;
            let along = if front_back {
                x - CLERESTORY
            } else {
                z - CLERESTORY
            };
            let post = along % 4 == 0
                || if front_back {
                    x == WIDTH - 1 - CLERESTORY
                } else {
                    z == DEPTH - 1 - CLERESTORY
                };
            b.set(x, LOWER_EAVE + 1, z, lacquer.base());
            for y in LOWER_EAVE + 2..UPPER_EAVE - 1 {
                let state = if post {
                    lacquer.base()
                } else if y == LOWER_EAVE + 2 || y == LOWER_EAVE + 3 {
                    lacquer.fence()
                } else {
                    b_("minecraft:deepslate_tiles")
                };
                b.set(x, y, z, state);
            }
            b.set(x, UPPER_EAVE - 1, z, lacquer.base());
        }
    }
}

fn altar(b: &mut Builder, kind: Ancestry) {
    let x = altar_x(kind);
    let z = ALTAR_Z;
    let y = FLOOR + 1;
    let tiles = kind.dragonscale();
    let (top, color) = match kind {
        Ancestry::Frost => (b_("minecraft:soul_campfire").facing(FRONT), "light_blue"),
        Ancestry::Storm => (b_("minecraft:lightning_rod").facing(Dir::Up), "blue"),
        Ancestry::Ember => (b_("minecraft:campfire").facing(FRONT), "red"),
    };
    // A step of gilded blackstone round the plinth.
    for dx in -1..=1 {
        for dz in -1..=1 {
            b.set(x + dx, FLOOR, z + dz, b_("minecraft:gilded_blackstone"));
        }
    }
    b.set(x, y, z, tiles.base());
    b.set(x, y + 1, z, top);
    b.banner(
        x,
        y + 3,
        DEPTH - 1 - WALL - 1,
        FRONT,
        color,
        &[Layer(place::racial("three_breaths"), "yellow")],
    );
    b.set(x - 1, y, z, tiles.stairs(Dir::East, false));
    b.set(x + 1, y, z, tiles.stairs(Dir::West, false));
    // An incense brazier either side, in front.
    b.set(x - 2, y, z - 1, kind.brazier());
    b.set(x + 2, y, z - 1, kind.brazier());
    // The floor in front scorched by the breath: solid in the middle, ragged at the edges.
    let scorched = kind.scorched().base();
    for dx in -2..=2_i32 {
        for dz in 2..=4 {
            let core = dx.abs() <= 1 && dz <= 3;
            let ragged = b.chance(0.45);
            if core || ragged {
                b.set(x + dx, FLOOR, z - dz, scorched);
            }
        }
    }
}
