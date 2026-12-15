//! Theme props (Java `CryptDressing`, `WarrenDressing`, `RuinDressing`). Rooms call these after building with
//! spots they know are clear; props go only into air, and every draw comes from the builder's separate
//! `dressing` random, so dressing never moves a room's chests, traps or puzzle.

use crate::world::layout::block::{BlockSpec, pillar, slab};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::families::{
    CRACKED_RUNIC_DEEPSLATE_BRICKS, OSSUARY_BRICKS, SCRAP_LASHED_PLANKS,
};

use super::piece::DungeonBuilder;
use super::theme::{GRAVE_MOSS, HORIZONTAL};

pub const SARCOPHAGUS: &str = "dndclasses:sarcophagus";
pub const GRAVE_CANDLE_CLUSTER: &str = "dndclasses:grave_candle_cluster";
pub const GRAVE_MOSS_CARPET: &str = "dndclasses:grave_moss_carpet";
pub const FUNERARY_RELIEF: &str = "dndclasses:funerary_relief";
pub const BURIAL_NICHE_WALL: &str = "dndclasses:burial_niche_wall";
pub const LICH_SIGIL_FLOOR: &str = "dndclasses:lich_sigil_floor";
pub const PATCHWORK_HIDE: &str = "dndclasses:patchwork_hide";
pub const PATCHWORK_HIDE_CARPET: &str = "dndclasses:patchwork_hide_carpet";
pub const GOBLIN_JUNK_PILE: &str = "dndclasses:goblin_junk_pile";
pub const WAR_ORDER_BOARD: &str = "dndclasses:war_order_board";
pub const COLLAPSED_RUBBLE: &str = "dndclasses:collapsed_rubble";

/// The share of dressing sarcophagi that hold an ambush.
const OCCUPIED_CHANCE: f32 = 0.35;

// ================================================================ Crypt

/// The four floor corners just inside the walls (ring 2).
pub fn corners(width: i32, depth: i32) -> [[i32; 2]; 4] {
    [
        [2, 2],
        [width - 3, 2],
        [2, depth - 3],
        [width - 3, depth - 3],
    ]
}

/// Cobwebs in the room's four top corners, each with `chance`.
pub fn corner_cobwebs(b: &mut DungeonBuilder, width: i32, depth: i32, top: i32, chance: f32) {
    for c in corners(width, depth) {
        if b.dressing.next_float() < chance {
            b.set_if_air(c[0], top, c[1], BlockSpec::new("minecraft:cobweb"));
        }
    }
}

/// 1-4 lit candles.
pub fn candles(b: &mut DungeonBuilder, x: i32, y: i32, z: i32) {
    let count = 1 + b.dressing.next_int_bound(4);
    b.set_if_air(
        x,
        y,
        z,
        BlockSpec::new("minecraft:candle")
            .int("candles", count)
            .flag("lit", true),
    );
}

/// A skeleton skull on the floor at a random angle.
pub fn skull(b: &mut DungeonBuilder, x: i32, y: i32, z: i32) {
    let r = b.dressing.next_int_bound(16);
    b.set_if_air(
        x,
        y,
        z,
        BlockSpec::new("minecraft:skeleton_skull").int("rotation", r),
    );
}

/// A heap of bones: a bone block on its side, sometimes a second on top, and a skull.
pub fn bone_pile(b: &mut DungeonBuilder, x: i32, z: i32) {
    let axis = if b.dressing.next_boolean() {
        Axis::X
    } else {
        Axis::Z
    };
    if !b.set_if_air(x, 1, z, pillar("minecraft:bone_block", axis)) {
        return;
    }
    if b.dressing.next_float() < 0.35 {
        b.set_if_air(x, 2, z, pillar("minecraft:bone_block", Axis::Y));
        if b.dressing.next_boolean() {
            skull(b, x, 3, z);
        }
    } else if b.dressing.next_float() < 0.6 {
        skull(b, x, 2, z);
    }
}

fn sarcophagus_half(to_head: Dir, part: &'static str, occupied: bool) -> BlockSpec {
    BlockSpec::new(SARCOPHAGUS)
        .facing(to_head)
        .with("part", part)
        .flag("occupied", occupied)
}

/// A sarcophagus two blocks long from local (x, z) (its head) running `along` to its foot.
pub fn sarcophagus(b: &mut DungeonBuilder, x: i32, z: i32, along: Dir, candles_at_foot: bool) {
    let occupied = b.dressing.next_float() < OCCUPIED_CHANCE;
    let to_head = along.opposite();
    b.set_if_air(x, 1, z, sarcophagus_half(to_head, "head", occupied));
    b.set_if_air(
        x + along.dx(),
        1,
        z + along.dz(),
        sarcophagus_half(to_head, "foot", occupied),
    );
    if b.dressing.next_float() < 0.5 {
        let step = if candles_at_foot { 2 } else { -1 };
        let cx = x + along.dx() * step;
        let cz = z + along.dz() * step;
        if b.dressing.next_float() < 0.4 {
            candle_cluster(b, cx, 1, cz);
        } else {
            candles(b, cx, 1, cz);
        }
    }
}

pub fn candle_cluster(b: &mut DungeonBuilder, x: i32, y: i32, z: i32) {
    b.set_if_air(x, y, z, BlockSpec::new(GRAVE_CANDLE_CLUSTER));
}

/// Up to `count` patches of Grave Moss carpet on the floor.
pub fn moss_patches(b: &mut DungeonBuilder, width: i32, depth: i32, count: i32) {
    for _ in 0..count {
        let cx = 2 + b.dressing.next_int_bound(width - 4);
        let cz = 2 + b.dressing.next_int_bound(depth - 4);
        let size = 2 + b.dressing.next_int_bound(4);
        for _ in 0..size {
            let x = 2.max((width - 3).min(cx + b.dressing.next_int_bound(3) - 1));
            let z = 2.max((depth - 3).min(cz + b.dressing.next_int_bound(3) - 1));
            b.set_if_air(x, 1, z, BlockSpec::new(GRAVE_MOSS_CARPET));
        }
    }
}

/// Funerary Reliefs set into the inner wall at height `y`, `offsets` either side of each wall's middle.
pub fn wall_reliefs(
    b: &mut DungeonBuilder,
    width: i32,
    depth: i32,
    y: i32,
    offsets: &[i32],
    chance: f32,
) {
    for wall in HORIZONTAL {
        for &offset in offsets {
            if b.dressing.next_float() >= chance {
                continue;
            }
            let (x, z) = match wall {
                Dir::North => (width / 2 + offset, 1),
                Dir::South => (width / 2 + offset, depth - 2),
                Dir::West => (1, depth / 2 + offset),
                _ => (width - 2, depth / 2 + offset),
            };
            set_if_plain_wall(
                b,
                x,
                y,
                z,
                BlockSpec::new(FUNERARY_RELIEF).facing(wall.opposite()),
            );
        }
    }
}

/// The blocks the Crypt's wall draws from.
pub fn is_plain_wall(name: &str) -> bool {
    matches!(
        name,
        "minecraft:stone_bricks"
            | "minecraft:mossy_stone_bricks"
            | "minecraft:cracked_stone_bricks"
    ) || name == OSSUARY_BRICKS.base
        || name == GRAVE_MOSS
}

pub fn set_if_plain_wall(b: &mut DungeonBuilder, x: i32, y: i32, z: i32, s: BlockSpec) -> bool {
    match b.get(x, y, z) {
        Some(p) if is_plain_wall(&p.name) => {
            b.set(x, y, z, s);
            true
        }
        _ => false,
    }
}

/// Burial Niche Walls along a corridor's side walls, every third block, facing in.
pub fn corridor_niches(b: &mut DungeonBuilder, axis: Axis, length: i32, chance: f32) {
    let mut i = ((length - 1) % 3) / 2;
    while i < length {
        for side in [1, 5] {
            if b.dressing.next_float() >= chance {
                continue;
            }
            let front = if axis == Axis::X {
                if side == 1 { Dir::South } else { Dir::North }
            } else if side == 1 {
                Dir::East
            } else {
                Dir::West
            };
            let (x, z) = if axis == Axis::X {
                (i, side)
            } else {
                (side, i)
            };
            set_if_plain_wall(b, x, 2, z, BlockSpec::new(BURIAL_NICHE_WALL).facing(front));
        }
        i += 3;
    }
}

/// Lich Sigil Floor in a ring round local (cx, cz) on the floor.
pub fn sigil_ring(b: &mut DungeonBuilder, cx: i32, cz: i32, inner: f64, outer: f64) {
    let r = outer.ceil() as i32;
    for dx in -r..=r {
        for dz in -r..=r {
            let dist = f64::from(dx * dx + dz * dz).sqrt();
            if dist >= inner && dist <= outer {
                b.set(cx + dx, 0, cz + dz, BlockSpec::new(LICH_SIGIL_FLOOR));
            }
        }
    }
}

fn wall_fixed(wall: Dir, width: i32, depth: i32) -> i32 {
    match wall {
        Dir::North | Dir::West => 2,
        Dir::South => depth - 3,
        _ => width - 3,
    }
}

/// Two sarcophagi along each wall, either side of the middle, each with `chance`.
pub fn wall_sarcophagi(b: &mut DungeonBuilder, width: i32, depth: i32, from: i32, chance: f32) {
    for wall in HORIZONTAL {
        let along_x = wall.axis() == Axis::Z;
        let length = if along_x { width } else { depth };
        let fixed = wall_fixed(wall, width, depth);
        for start in [from, length - 2 - from] {
            if b.dressing.next_float() >= chance {
                continue;
            }
            let along = if along_x { Dir::East } else { Dir::South };
            let (x, z) = if along_x {
                (start, fixed)
            } else {
                (fixed, start)
            };
            sarcophagus(b, x, z, along, start != from);
        }
    }
}

// ================================================================ Goblin Warren

/// The hides of the goblin camp's tents: mostly Patchwork Hide.
const HIDES: [&str; 5] = [
    "minecraft:brown_wool",
    PATCHWORK_HIDE,
    PATCHWORK_HIDE,
    PATCHWORK_HIDE,
    "minecraft:black_wool",
];

fn hide(b: &mut DungeonBuilder) -> BlockSpec {
    BlockSpec::new(b.dressing.pick(&HIDES))
}

/// A straw bedroll: a hay bale, sometimes with a patchwork rug beside it towards `side`.
pub fn bedroll(b: &mut DungeonBuilder, x: i32, z: i32, side: Dir) {
    if b.set_if_air(x, 1, z, BlockSpec::new("minecraft:hay_block")) && b.dressing.next_float() < 0.5
    {
        b.set_if_air(
            x + side.dx(),
            1,
            z + side.dz(),
            BlockSpec::new(PATCHWORK_HIDE_CARPET),
        );
    }
}

/// A Goblin Junk Pile, sometimes with a skull or a bone block beside it.
pub fn junk_pile(b: &mut DungeonBuilder, x: i32, z: i32, side: Dir) {
    if !b.set_if_air(x, 1, z, BlockSpec::new(GOBLIN_JUNK_PILE)) {
        return;
    }
    let r = b.dressing.next_float();
    if r < 0.3 {
        skull(b, x + side.dx(), 1, z + side.dz());
    } else if r < 0.5 {
        b.set_if_air(
            x + side.dx(),
            1,
            z + side.dz(),
            BlockSpec::new("minecraft:bone_block"),
        );
    }
}

/// A platform of Scrap-lashed Planks, replacing what's there.
pub fn platform(b: &mut DungeonBuilder, x0: i32, z0: i32, x1: i32, z1: i32, y: i32) {
    b.fill(x0, y, z0, x1, y, z1, SCRAP_LASHED_PLANKS.base());
}

/// The War Order Board in the room's north-east inner corner, facing into the room.
pub fn war_orders(b: &mut DungeonBuilder, width: i32) {
    b.set_if_air(
        width - 3,
        2,
        2,
        BlockSpec::new(WAR_ORDER_BOARD).facing(Dir::South),
    );
}

/// A skull on a spruce stake two fences high.
pub fn totem(b: &mut DungeonBuilder, x: i32, z: i32) {
    if !b.set_if_air(x, 1, z, BlockSpec::new("minecraft:spruce_fence")) {
        return;
    }
    b.set_if_air(x, 2, z, BlockSpec::new("minecraft:spruce_fence"));
    let name = if b.dressing.next_float() < 0.2 {
        "minecraft:zombie_head"
    } else {
        "minecraft:skeleton_skull"
    };
    let r = b.dressing.next_int_bound(16);
    b.set_if_air(x, 3, z, BlockSpec::new(name).int("rotation", r));
}

/// A crate of stores (an empty barrel), now and then two stacked, or a composter of slops.
pub fn stores(b: &mut DungeonBuilder, x: i32, z: i32) {
    let r = b.dressing.next_float();
    if r < 0.25 {
        let level = 1 + b.dressing.next_int_bound(7);
        b.set_if_air(
            x,
            1,
            z,
            BlockSpec::new("minecraft:composter").int("level", level),
        );
        return;
    }
    if b.set_if_air(x, 1, z, BlockSpec::new("minecraft:barrel")) && r > 0.7 {
        b.set_if_air(x, 2, z, BlockSpec::new("minecraft:barrel"));
    }
}

/// One corner prop: a bedroll, stores, a junk pile or a totem.
pub fn corner_prop(b: &mut DungeonBuilder, x: i32, z: i32, side: Dir) {
    match b.dressing.next_int_bound(4) {
        0 => bedroll(b, x, z, side),
        1 => stores(b, x, z),
        2 => junk_pile(b, x, z, side),
        _ => totem(b, x, z),
    }
}

/// A chain hanging from the ceiling down to the floor.
pub fn chain(b: &mut DungeonBuilder, x: i32, z: i32, top: i32) {
    let mut y = top;
    while y >= 1 {
        if !b.set_if_air(x, y, z, BlockSpec::new("minecraft:iron_chain")) {
            return;
        }
        y -= 1;
    }
}

fn is_warren_floor(name: &str) -> bool {
    matches!(
        name,
        "minecraft:coarse_dirt"
            | "minecraft:packed_mud"
            | "minecraft:rooted_dirt"
            | "minecraft:cobblestone"
            | "minecraft:dirt"
    )
}

/// A 2x2 refuse pit: plain warren floor dug into stinking mud, only with air over it.
pub fn refuse_pit(b: &mut DungeonBuilder, x: i32, z: i32) {
    for dx in 0..2 {
        for dz in 0..2 {
            let floor = b.get(x + dx, 0, z + dz);
            let above = b.get(x + dx, 1, z + dz);
            if let (Some(floor), Some(above)) = (floor, above)
                && above.air
                && is_warren_floor(&floor.name)
            {
                let s = if b.dressing.next_float() < 0.8 {
                    "minecraft:mud"
                } else {
                    "minecraft:soul_soil"
                };
                b.set(x + dx, 0, z + dz, BlockSpec::new(s));
            }
        }
    }
}

/// A fire pit: a lit campfire on a cobblestone hearth.
pub fn fire_pit(b: &mut DungeonBuilder, x: i32, z: i32) {
    if b.set_if_air(
        x,
        1,
        z,
        BlockSpec::new("minecraft:campfire").flag("lit", true),
    ) {
        b.set(x, 0, z, BlockSpec::new("minecraft:cobblestone"));
    }
}

/// A hide lean-to against a wall: two cells along it and two deep.
pub fn lean_to(b: &mut DungeonBuilder, x: i32, z: i32, along: Dir, inward: Dir) {
    let roof = hide(b);
    for i in 0..2 {
        let bx = x + along.dx() * i;
        let bz = z + along.dz() * i;
        let fx = bx + inward.dx();
        let fz = bz + inward.dz();
        let patch = if b.dressing.next_float() < 0.15 {
            hide(b)
        } else {
            roof
        };
        let bed = if i == 0 {
            "minecraft:hay_block"
        } else {
            PATCHWORK_HIDE_CARPET
        };
        b.set_if_air(bx, 1, bz, BlockSpec::new(bed));
        b.set_if_air(bx, 3, bz, patch);
        if i == 0 {
            b.set_if_air(fx, 1, fz, BlockSpec::new("minecraft:spruce_fence"));
        }
        b.set_if_air(fx, 2, fz, patch);
    }
}

/// A 3x3 cage of iron bars under a roof of Scrap-lashed Slabs, with a skull or bones in it.
pub fn cage(b: &mut DungeonBuilder, x: i32, z: i32) {
    let bars = BlockSpec::new("minecraft:iron_bars");
    let roof = slab(SCRAP_LASHED_PLANKS.slab, false);
    for dx in 0..3 {
        for dz in 0..3 {
            let middle = dx == 1 && dz == 1;
            if !middle {
                b.set_if_air(x + dx, 1, z + dz, bars);
                b.set_if_air(x + dx, 2, z + dz, bars);
            }
            b.set_if_air(x + dx, 3, z + dz, roof);
        }
    }
    if b.dressing.next_boolean() {
        skull(b, x + 1, 1, z + 1);
    } else {
        b.set_if_air(x + 1, 1, z + 1, BlockSpec::new("minecraft:bone_block"));
    }
}

/// Along each wall, either side of its middle: a lean-to or (with `cages`) sometimes a cage.
pub fn warren_wall_props(
    b: &mut DungeonBuilder,
    width: i32,
    depth: i32,
    from: i32,
    chance: f32,
    cages: bool,
) {
    for wall in HORIZONTAL {
        let along_x = wall.axis() == Axis::Z;
        let length = if along_x { width } else { depth };
        let fixed = wall_fixed(wall, width, depth);
        let inward = wall.opposite();
        let along = if along_x { Dir::East } else { Dir::South };
        for start in [from, length - 2 - from] {
            if b.dressing.next_float() >= chance {
                continue;
            }
            let (x, z) = if along_x {
                (start, fixed)
            } else {
                (fixed, start)
            };
            if cages && b.dressing.next_float() < 0.5 {
                let cx = if along_x {
                    start
                } else if wall == Dir::West {
                    fixed
                } else {
                    fixed - 2
                };
                let cz = if along_x {
                    if wall == Dir::North { fixed } else { fixed - 2 }
                } else {
                    start
                };
                cage(b, cx, cz);
            } else {
                lean_to(b, x, z, along, inward);
            }
        }
    }
}

// ================================================================ Dwarven Ruin

fn rubble_block(b: &mut DungeonBuilder) -> BlockSpec {
    let r = b.dressing.next_float();
    BlockSpec::new(if r < 0.5 {
        "minecraft:cobbled_deepslate"
    } else if r < 0.75 {
        "minecraft:cracked_deepslate_bricks"
    } else if r < 0.9 {
        "minecraft:tuff"
    } else {
        "minecraft:gravel"
    })
}

fn rubble_slab(b: &mut DungeonBuilder) -> BlockSpec {
    let name = if b.dressing.next_boolean() {
        "minecraft:cobbled_deepslate_slab"
    } else {
        CRACKED_RUNIC_DEEPSLATE_BRICKS.slab
    };
    slab(name, false)
}

/// `layers` of Collapsed Rubble.
pub fn rubble_layers(layers: i32) -> BlockSpec {
    BlockSpec::new(COLLAPSED_RUBBLE).int("layers", layers)
}

/// A drift of Collapsed Rubble round (x, z), thinning out.
pub fn rubble_drift(b: &mut DungeonBuilder, x: i32, z: i32, max: i32) {
    for side in HORIZONTAL {
        if b.dressing.next_float() < 0.6 {
            let layers = 1 + b.dressing.next_int_bound(max);
            b.set_if_air(x + side.dx(), 1, z + side.dz(), rubble_layers(layers));
        }
    }
}

/// A heap of fallen stone at (x, z) in a drift of rubble.
pub fn rubble(b: &mut DungeonBuilder, x: i32, z: i32) {
    let block = rubble_block(b);
    if !b.set_if_air(x, 1, z, block) {
        return;
    }
    let r = b.dressing.next_float();
    if r < 0.35 {
        let s = rubble_slab(b);
        b.set_if_air(x, 2, z, s);
    } else if r < 0.7 {
        let side = Dir::from_horizontal(b.dressing.next_int_bound(4));
        let s = rubble_slab(b);
        b.set_if_air(x + side.dx(), 1, z + side.dz(), s);
    }
    rubble_drift(b, x, z, 4);
}

/// A cracked anvil (chipped or damaged) facing `facing`.
pub fn anvil(b: &mut DungeonBuilder, x: i32, z: i32, facing: Dir) {
    let name = if b.dressing.next_boolean() {
        "minecraft:chipped_anvil"
    } else {
        "minecraft:damaged_anvil"
    };
    b.set_if_air(x, 1, z, BlockSpec::new(name).facing(facing));
}

/// One wall-side prop: a cracked anvil, a barrel or two, or a heap of rubble.
pub fn wall_prop(b: &mut DungeonBuilder, x: i32, z: i32, facing: Dir) {
    match b.dressing.next_int_bound(3) {
        0 => anvil(b, x, z, facing),
        1 => {
            if b.set_if_air(x, 1, z, BlockSpec::new("minecraft:barrel"))
                && b.dressing.next_float() < 0.3
            {
                b.set_if_air(x, 2, z, BlockSpec::new("minecraft:barrel"));
            }
        }
        _ => rubble(b, x, z),
    }
}

/// Breaks the pillar at (x, z) up to `top`: a stump, the capital, and rubble beside it.
pub fn broken_column(b: &mut DungeonBuilder, x: i32, z: i32, top: i32) {
    let pillar_id = b.theme.pillar();
    let from = 2 + b.dressing.next_int_bound(2);
    for y in from..top - 1 {
        if let Some(p) = b.get(x, y, z)
            && p.name == pillar_id
        {
            b.set(x, y, z, crate::world::layout::block::AIR);
        }
    }
    let side = Dir::from_horizontal(b.dressing.next_int_bound(4));
    b.set_if_air(
        x + side.dx(),
        1,
        z + side.dz(),
        pillar(pillar_id, side.axis()),
    );
    if b.dressing.next_boolean() {
        let other = side.cw();
        let s = rubble_slab(b);
        b.set_if_air(x + other.dx(), 1, z + other.dz(), s);
    }
    rubble_drift(b, x, z, 3);
}

/// A headless statue of a dwarf lord, now and then fallen.
pub fn statue(b: &mut DungeonBuilder, x: i32, z: i32) {
    if !b.set_if_air(
        x,
        1,
        z,
        BlockSpec::new("minecraft:polished_blackstone_bricks"),
    ) {
        return;
    }
    if b.dressing.next_float() < 0.25 {
        let side = Dir::from_horizontal(b.dressing.next_int_bound(4));
        let s = rubble_block(b);
        b.set_if_air(x + side.dx(), 1, z + side.dz(), s);
        return;
    }
    b.set_if_air(x, 2, z, BlockSpec::new("minecraft:polished_deepslate"));
    b.set_if_air(x, 3, z, BlockSpec::new("minecraft:chiseled_deepslate"));
    if b.dressing.next_float() < 0.3 {
        b.set_if_air(x, 4, z, BlockSpec::new("minecraft:polished_deepslate_wall"));
    }
}

/// Gilded blackstone, sometimes with a slab on it.
pub fn hoard_scraps(b: &mut DungeonBuilder, x: i32, z: i32) {
    b.set_if_air(x, 1, z, BlockSpec::new("minecraft:gilded_blackstone"));
    if b.dressing.next_float() < 0.4 {
        b.set_if_air(x, 2, z, slab("minecraft:polished_blackstone_slab", false));
    }
}

/// Along each wall, either side of its middle: a wall prop, each with `chance`.
pub fn ruin_wall_props(b: &mut DungeonBuilder, width: i32, depth: i32, from: i32, chance: f32) {
    for wall in HORIZONTAL {
        let along_x = wall.axis() == Axis::Z;
        let length = if along_x { width } else { depth };
        let fixed = wall_fixed(wall, width, depth);
        for start in [from, length - 1 - from] {
            if b.dressing.next_float() >= chance {
                continue;
            }
            let (x, z) = if along_x {
                (start, fixed)
            } else {
                (fixed, start)
            };
            wall_prop(b, x, z, wall.opposite());
        }
    }
}
