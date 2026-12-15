//! The Green Dragon (Java `InnPiece`): a thatched inn with half-timbered walls, a round green door in a stone
//! arch, a fire on a sooty hearth, a bar backed by ale casks, tables laid for supper, the innkeeper and a
//! bounty board, and a sleeping loft with four beds for guests who rent a room.

use super::hobbit::*;
use crate::world::layout::block::{BlockSpec, pillar, slab};
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::Nbt;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{HEARTH_STONE, TIMBERED_WATTLE_AND_DAUB, WATTLE_AND_DAUB};
use crate::world::layout::place::{self, Layer};
use crate::world::layout::site::Site;

/// The inn's name, written on the Room Keys its innkeeper sells.
pub const NAME: &str = "Green Dragon";
const WIDTH: i32 = 15;
const DEPTH: i32 = 11;
const HEIGHT: i32 = 13;

const TABLE: &str = "dndclasses:spruce_tavern_table";
const BENCH: &str = "dndclasses:oak_tavern_bench";
const ALE_CASK: &str = "dndclasses:ale_cask";
const BOUNTY_BOARD: &str = "dndclasses:bounty_board";
const WANTED_POSTER: &str = "dndclasses:wanted_poster";
const INNKEEPER: &str = "dndclasses:innkeeper";

pub fn create(site: &mut dyn Site, x: i32, y: i32, z: i32, facing: Dir) -> HobbitPiece {
    let bbox = centered_box(x, y, z, facing, WIDTH, HEIGHT, DEPTH);
    HobbitPiece::new(Kind::Inn, bbox, facing, site.next_long())
}

fn fieldstone(b: &mut Builder) -> BlockSpec {
    id(if b.chance(0.4) {
        "minecraft:mossy_cobblestone"
    } else {
        "minecraft:cobblestone"
    })
}

fn bench(axis: Axis) -> BlockSpec {
    BlockSpec::new(BENCH).axis(axis)
}

pub fn build(p: &HobbitPiece, b: &mut Builder) {
    lawn(b, 0, 0, WIDTH - 1, DEPTH - 1, HEIGHT - 1);
    b.fill(1, 0, 1, 13, 0, 9, id("minecraft:spruce_planks"));

    // Walls: a fieldstone footing, wattle and daub under a timbered top course, and timber corner posts.
    for x in 1..=13 {
        for z in 1..=9 {
            if x == 1 || x == 13 || z == 1 || z == 9 {
                let stone = fieldstone(b);
                b.set(x, 1, z, stone);
                b.fill(x, 2, z, x, 3, z, WATTLE_AND_DAUB.base());
                b.set(x, 4, z, TIMBERED_WATTLE_AND_DAUB.base());
            }
        }
    }
    for [x, z] in [[1, 1], [13, 1], [1, 9], [13, 9]] {
        b.fill(x, 1, z, x, 4, z, pillar("minecraft:spruce_log", Axis::Y));
    }
    b.air(2, 1, 2, 12, 4, 8);

    roof(p, b);

    // Fireplace in the west wall on a sooty hearth, chimney up the outside.
    b.fill(1, 1, 4, 1, 4, 6, HEARTH_STONE.base());
    b.set(1, 1, 5, id("minecraft:campfire").facing(Dir::East));
    b.set(1, 2, 5, air());
    b.fill(0, 1, 4, 0, 2, 6, HEARTH_STONE.base());
    b.fill(0, 3, 5, 0, 11, 5, id("minecraft:bricks"));
    b.set(0, 12, 5, id("minecraft:campfire"));
    b.fill(2, 3, 4, 2, 3, 6, slab("minecraft:spruce_slab", true));
    candles(b, 2, 4, 4);
    pot(b, 2, 4, 5);
    candles(b, 2, 4, 6);

    // Round door and windows.
    round_door(
        b,
        7,
        1,
        1,
        "minecraft:warped_door",
        "minecraft:warped_planks",
    );
    round_window(b, 3, 3, 1, true);
    round_window(b, 11, 3, 1, true);
    round_window(b, 4, 3, 9, true);
    round_window(b, 10, 3, 9, true);
    round_window(b, 13, 3, 5, false);

    furnish(p, b);
    loft(b);
    frontage(b);
}

/// A thatched gable roof: thatch stairs stepping up from front and back to a slab ridge along x.
fn roof(p: &HobbitPiece, b: &mut Builder) {
    for k in 0..=5 {
        let y = 5 + k;
        let front = k;
        let rear = 10 - k;
        for x in 0..WIDTH {
            if k == 5 {
                b.set(x, y, front, p.thatch(x, y, front).slab(false));
            } else {
                b.set(x, y, front, p.thatch(x, y, front).stairs(IN, false));
                b.set(x, y, rear, p.thatch(x, y, rear).stairs(OUT, false));
            }
        }
        for z in front + 1..rear {
            if k == 0 {
                b.fill(1, y, z, 13, y, z, id("minecraft:oak_planks"));
                b.set(0, y, z, p.thatch(0, y, z).base());
                b.set(WIDTH - 1, y, z, p.thatch(WIDTH - 1, y, z).base());
            } else {
                b.set(1, y, z, TIMBERED_WATTLE_AND_DAUB.base());
                b.set(13, y, z, TIMBERED_WATTLE_AND_DAUB.base());
            }
        }
    }
}

fn furnish(p: &HobbitPiece, b: &mut Builder) {
    b.fill(5, 1, 2, 9, 1, 4, id("minecraft:green_carpet"));

    // Bar counter with drinks and nibbles; behind it ale casks, larder shelves and herbs.
    for x in 3..=9 {
        b.set(x, 1, 6, slab("minecraft:spruce_slab", true));
        if b.chance(0.45) {
            frame_item(b, x, 2, 6, Dir::Up, "minecraft:honey_bottle");
        } else {
            table_food(b, x, 2, 6);
        }
        b.set(x, 1, 8, id(ALE_CASK).facing(OUT));
        if x % 2 == 0 {
            b.set(x, 2, 8, id(ALE_CASK).facing(OUT));
        } else {
            larder(b, x, 2, 8, OUT, PANTRY);
        }
        herbs(b, x, 4, 8, x % 2 == 0);
    }
    larder(b, 10, 1, 8, OUT, ALE);
    b.set(11, 1, 8, id("minecraft:cake"));

    // Tavern tables by the front windows and along the east wall, with benches either side.
    for x in [3, 4, 10, 11] {
        b.set(x, 1, 3, id(TABLE));
        table_food(b, x, 2, 3);
        b.set(x, 1, 4, bench(Axis::X));
        b.set(x, 1, 2, bench(Axis::X));
    }
    for z in 5..=6 {
        b.set(11, 1, z, id(TABLE));
        table_food(b, 11, 2, z);
        b.set(12, 1, z, bench(Axis::Z));
    }
    b.set(10, 1, 5, bench(Axis::Z));

    lantern_hung(b, 4, 4, 4);
    lantern_hung(b, 10, 4, 4);
    lantern_hung(b, 7, 4, 6);
    lantern_hung(b, 3, 4, 7);
    lantern_hung(b, 11, 4, 7);

    // Room Keys from this innkeeper open the beds anywhere in the inn (the loft).
    let inn_box = p.bbox;
    hobbit_with(b, 6, 1, 7, INNKEEPER, |nbt| {
        // TODO(merge): entities/campaign — InnkeeperEntity.setInn reads this attachment.
        place::attach(
            nbt,
            "inn",
            Nbt::compound()
                .with("min", Nbt::pos(inn_box.min))
                .with("max", Nbt::pos(inn_box.max))
                .with("name", Nbt::str(NAME)),
        );
    });
    hobbit(b, 3, 1, 5);
    hobbit(b, 9, 1, 4);

    // The bounty board: two boards side by side on the east wall, past the end of the bar.
    b.set(12, 2, 7, id(BOUNTY_BOARD).facing(Dir::West));
    b.set(12, 2, 8, id(BOUNTY_BOARD).facing(Dir::West));
    // Wanted Posters: one over the bounty board, one on the front wall by the door.
    b.set(
        12,
        3,
        7,
        id(WANTED_POSTER).facing(Dir::West).int("sketch", 0),
    );
    b.set(
        5,
        3,
        2,
        id(WANTED_POSTER).facing(Dir::North).int("sketch", 2),
    );
}

/// The guest loft on the ceiling boards (y 5), under the thatch. Uses no random draws.
fn loft(b: &mut Builder) {
    for y in 1..=6 {
        b.set(12, y, 3, id("minecraft:ladder").facing(Dir::West));
    }
    b.bed(3, 6, 3, Dir::West, "green");
    b.bed(10, 6, 3, Dir::East, "green");
    b.bed(3, 6, 7, Dir::West, "green");
    b.bed(10, 6, 7, Dir::East, "green");
    b.fill(3, 6, 5, 11, 6, 5, id("minecraft:green_carpet"));
    lantern_hung(b, 7, 9, 5);
    // Nightstands with a candle, between the beds.
    for z in [3, 7] {
        b.set(6, 6, z, id("minecraft:barrel").facing(Dir::Up));
        b.set(
            6,
            7,
            z,
            id("minecraft:candle").int("candles", 2).flag("lit", true),
        );
    }
}

fn frontage(b: &mut Builder) {
    for x in 1..=13_i32 {
        if (x - 7).abs() > 2 && b.chance(0.75) {
            flower(b, x, 1, 0);
        }
    }
    ground_id(b, 7, 0, "minecraft:dirt_path");

    // The inn's banner beside the door: the Green Dragon, green on yellow.
    b.banner(
        5,
        4,
        0,
        OUT,
        "yellow",
        &[Layer(place::racial("green_dragon"), "green")],
    );
    b.set(4, 1, 0, id("minecraft:oak_sign").int("rotation", 0));
    b.set(4, 2, 0, air());
    let sign = b.pos(4, 1, 0);
    if b.canvas.contains(sign) {
        let lines = ["~ The ~", "Green Dragon", "Inn", "Ales & Suppers"];
        let messages = lines.iter().map(|l| Nbt::str(l)).collect();
        b.canvas.block_entity(
            sign,
            Nbt::compound().with("id", Nbt::str("minecraft:sign")).with(
                "front_text",
                Nbt::compound().with("messages", Nbt::List(messages)),
            ),
        );
    }
}
