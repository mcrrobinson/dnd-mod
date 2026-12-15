//! Goblin camps (Java `world/gen/camp`): tents round a campfire inside a crude palisade, pitched on dry, fairly
//! level ground in forests and plains. One piece builds the whole camp round its centre.
//!
//! From the middle out: a campfire in a stone fire pit ringed by log seats, three hide or canvas tents with
//! sloping roofs, ridge poles, guy ropes and door flaps (one on each side but the gate's; the chief's, opposite
//! the gate and the biggest, has a porch, a plank floor, the War Order Board and the loot chest), junk piles and
//! trophy poles in the corners, and a gappy palisade of logs, war-marked posts and rope-and-bone fence with a
//! skull-topped gate. Two wolves are chained to a Guardian Beast post in front of the chief's tent.

use super::block::{AIR, BlockSpec, lantern, pillar};
use super::canvas::{BBox, Canvas, Nbt, Pos, add, up};
use super::dir::Axis;
use super::dir::Dir;
use super::families::{STRETCHED_HIDE, TENT_CANVAS};
use super::obstacles::{self, Tier};
use super::place::{self, Layer};
use super::random::JavaRandom;
use super::site::{Columns, Site};
use super::spread;
use super::{Piece, PieceData, Start, StructureDef};
use crate::world::layout::desolation;
use std::sync::Arc;

pub const GOBLIN_CAMP: StructureDef = StructureDef {
    name: "goblin_camp",
    blocks: BLOCKS,
    locate,
    load,
};

const CHIEF_CHEST: &str = "dndclasses:chests/goblin_camp";
const SUPPLIES: &str = "dndclasses:chests/goblin_camp_supplies";

/// Rings of samples round the middle, and how far each may stray from the middle's height.
const RINGS: [i32; 3] = [6, 10, 14];
const MAX_RISE: [i32; 3] = [2, 3, 5];
/// How many samples may be wet, too steep or in the wrong biome.
const MAX_BAD: i32 = 3;
/// Chunks between a camp and a hobbit village's start (villages reach about 6 chunks out).
const VILLAGE_CLEARANCE: i32 = 8;
/// Chunks between a camp and an elven enclave's start (Java `ElvenEnclaveStructure.CAMP_CLEARANCE`).
const ENCLAVE_CLEARANCE: i32 = 8;

/// Radius of the palisade.
const RADIUS: i32 = 11;
/// How far out the ground is levelled and cleared.
const CLEAR: i32 = 14;
/// How high above the floor the clearing is cut, trees and all.
const HEADROOM: i32 = 16;
/// How far down the floor gets built up over dips.
const MAX_FOUNDATION: i32 = 8;
/// Tents run from this far out from the fire...
const TENT_FRONT: i32 = 4;
/// ...to their back wall, this far out.
const TENT_BACK: i32 = 8;
/// The old box tents' half-width: they drew a patch roll per block of a 5 x 7 tent.
const TENT_HALF_WIDTH: i32 = 3;
/// Chance of a Goblin Warlord leading the camp.
const WARLORD_CHANCE: f32 = 0.3;
/// Wolves chained to the Guardian Beast post in front of the chief's tent.
const GUARD_WOLVES: usize = 2;

/// The old tent hides, still drawn by index so camps match the Java mod's across chunk borders: an even draw
/// gives a Stretched Hide tent, an odd one Tent Canvas, and a Patchwork Hide patch draw (1 to 3) patches.
const HIDES: usize = 5;
fn hide_is_patchwork(i: usize) -> bool {
    (1..=3).contains(&i)
}

const PATCHWORK_HIDE: &str = "dndclasses:patchwork_hide";
const GLYPH_LOG: &str = "dndclasses:glyph_daubed_spruce_log";
const ROPE_FENCE: &str = "dndclasses:rope_and_bone_fence";
const TENT_STAKE: &str = "dndclasses:tent_stake";
const JUNK_PILE: &str = "dndclasses:goblin_junk_pile";
const WAR_ORDER_BOARD: &str = "dndclasses:war_order_board";
const BROWN_BEDROLL: &str = "dndclasses:brown_bedroll";
const SCRAP_PLANKS: &str = "dndclasses:scrap_lashed_planks";

const BLOCKS: &[&str] = &[
    "dndclasses:guardian_beast",
    "minecraft:air",
    "minecraft:dirt",
    "minecraft:grass_block",
    "minecraft:dirt_path",
    "minecraft:coarse_dirt",
    "minecraft:podzol",
    "minecraft:gravel",
    "minecraft:spruce_log",
    "minecraft:stripped_spruce_log",
    "minecraft:oak_log",
    "minecraft:torch",
    "minecraft:skeleton_skull",
    "minecraft:zombie_head",
    "minecraft:mossy_cobblestone",
    "minecraft:cobblestone",
    "minecraft:campfire",
    "minecraft:spruce_fence",
    "minecraft:red_carpet",
    "minecraft:chest",
    "minecraft:gold_block",
    "minecraft:lantern",
    "minecraft:barrel",
    "minecraft:carved_pumpkin",
    "minecraft:bone_block",
    "minecraft:cobweb",
    "minecraft:crafting_table",
    "minecraft:water_cauldron",
    "minecraft:cauldron",
    "minecraft:black_wall_banner",
    "minecraft:black_banner",
    PATCHWORK_HIDE,
    GLYPH_LOG,
    ROPE_FENCE,
    TENT_STAKE,
    JUNK_PILE,
    WAR_ORDER_BOARD,
    BROWN_BEDROLL,
    SCRAP_PLANKS,
    "dndclasses:stretched_hide",
    "dndclasses:stretched_hide_stairs",
    "dndclasses:stretched_hide_slab",
    "dndclasses:stretched_hide_trapdoor",
    "dndclasses:tent_canvas",
    "dndclasses:tent_canvas_stairs",
    "dndclasses:tent_canvas_slab",
    "dndclasses:tent_canvas_trapdoor",
];

/// The site check (Java `GoblinCampStructure.getStructurePosition`).
fn locate(site: &mut dyn Site) -> Option<Start> {
    let [cx, cz] = site.chunk();
    let seed = site.seed();
    if spread::HOBBIT_VILLAGES.near(seed, cx, cz, VILLAGE_CLEARANCE)
        || spread::ELVEN_ENCLAVES.near(seed, cx, cz, ENCLAVE_CLEARANCE)
    {
        return None;
    }
    let [x, z] = site.center();
    let desolate = site.flag("desolate");
    let mut columns = Columns::new(site);
    if columns.water(x, z) || !columns.biome_allowed(x, z) {
        return None;
    }
    let y = columns.ground(x, z);
    let mut bad = 0;
    for (ring, (&radius, &rise)) in RINGS.iter().zip(MAX_RISE.iter()).enumerate() {
        for i in 0..8 {
            let angle = (f64::from(i) + ring as f64 * 0.5) * std::f64::consts::PI / 4.0;
            let sx = x + (angle.cos() * f64::from(radius)).round() as i32;
            let sz = z + (angle.sin() * f64::from(radius)).round() as i32;
            if columns.water(sx, sz)
                || (columns.ground(sx, sz) - y).abs() > rise
                || !columns.biome_allowed(sx, sz)
            {
                bad += 1;
            }
        }
    }
    if bad > MAX_BAD {
        return None;
    }
    let center = [x, y, z];
    let piece_seed = columns.site().next_long();
    Some(Start {
        pos: center,
        pieces: vec![Arc::new(CampPiece {
            center,
            seed: piece_seed,
            desolate,
        })],
    })
}

fn load(kind: &str, f: &PieceData) -> Result<Arc<dyn Piece>, String> {
    match kind {
        "camp" => Ok(Arc::new(CampPiece {
            center: f.get_pos("Center")?,
            seed: f.get_long("Seed")?,
            desolate: f.get_bool("Desolate"),
        })),
        other => Err(format!("unknown goblin camp piece {other}")),
    }
}

/// The whole camp (Java `GoblinCampPiece`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampPiece {
    /// The camp's middle, at ground level; the fire is one block up.
    pub center: Pos,
    pub seed: i64,
    /// A desolate camp: built the same, with no goblins or wolves.
    pub desolate: bool,
}

/// How a tent's roof is built across one column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Roof {
    /// A full block of cloth: a side wall.
    Wall,
    /// Stairs, high side towards the ridge: the steep upper roof.
    Stairs,
    /// A top slab: where the cloth sags.
    TopSlab,
    /// A bottom slab: the eave, pulled out over the side wall.
    BottomSlab,
}

/// A tent's cross-section: the ridge pole `ridge` blocks up, the roof pieces of each column out from it.
struct TentShape {
    half_width: i32,
    ridge: i32,
    columns: &'static [&'static [(i32, Roof)]],
}

impl TentShape {
    /// The lowest roof piece of column `p` (0 is the ridge pole): everything below it is inside.
    fn lowest(&self, p: i32) -> i32 {
        if p == 0 {
            return self.ridge;
        }
        self.columns[(p - 1) as usize]
            .iter()
            .map(|(y, _)| *y)
            .min()
            .unwrap_or(i32::MAX)
    }
}

/// The common tent, 7 wide: a steep ridge sagging out to a 1-high wall.
const A_FRAME: TentShape = TentShape {
    half_width: 3,
    ridge: 3,
    columns: &[
        &[(3, Roof::Stairs)],
        &[(2, Roof::TopSlab)],
        &[(1, Roof::Wall), (2, Roof::BottomSlab)],
    ],
};
/// A wall tent, 7 wide: 2-high walls under a steep roof.
const WALL_TENT: TentShape = TentShape {
    half_width: 3,
    ridge: 4,
    columns: &[
        &[(4, Roof::Stairs)],
        &[(3, Roof::Stairs)],
        &[(1, Roof::Wall), (2, Roof::Wall)],
    ],
};
/// The chief's tent, 9 wide: a tall ridge, then stairs, a sag and the eave.
const CHIEF_TENT: TentShape = TentShape {
    half_width: 4,
    ridge: 4,
    columns: &[
        &[(4, Roof::Stairs)],
        &[(3, Roof::Stairs)],
        &[(2, Roof::TopSlab)],
        &[(1, Roof::Wall), (2, Roof::BottomSlab)],
    ],
};

impl Piece for CampPiece {
    fn kind(&self) -> &'static str {
        "camp"
    }

    fn bbox(&self) -> BBox {
        let [x, y, z] = self.center;
        BBox::new(
            [x - CLEAR, y, z - CLEAR],
            [x + CLEAR, y + HEADROOM, z + CLEAR],
        )
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center).long("Seed", self.seed);
        if self.desolate {
            out.int("Desolate", 1);
        }
    }

    fn build(&self, c: &mut dyn Canvas) {
        if self.desolate {
            self.generate(&mut desolation::NoEntities(c));
        } else {
            self.generate(c);
        }
    }
}

impl CampPiece {
    fn at(&self, dx: i32, dy: i32, dz: i32) -> Pos {
        add(self.center, [dx, dy, dz])
    }

    /// `out` blocks from the fire towards `side`, `across` to its left, `up` above the floor.
    fn at_side(&self, side: Dir, out: i32, across: i32, up: i32) -> Pos {
        let left = side.ccw();
        add(
            self.center,
            [
                side.dx() * out + left.dx() * across,
                up,
                side.dz() * out + left.dz() * across,
            ],
        )
    }

    fn generate(&self, c: &mut dyn Canvas) {
        let mut random = JavaRandom::new(self.seed);
        let gate = Dir::from_horizontal(random.next_int_bound(4));
        let chief = gate.opposite();

        // Level, clear and floor the ground, and put the palisade up round it.
        for dx in -CLEAR..=CLEAR {
            for dz in -CLEAR..=CLEAR {
                let r = random.next_float();
                let r2 = random.next_float();
                let extra = random.next_int_bound(2);
                let d = f64::from(dx * dx + dz * dz).sqrt();
                if d > f64::from(CLEAR) + 0.5 {
                    continue;
                }
                let pos = self.at(dx, 0, dz);
                for y in 1..=HEADROOM {
                    c.set(up(pos, y), AIR);
                }
                foundation(c, up(pos, -1));
                let road = on_gate_road(gate, dx, dz);
                c.set(pos, floor(d, r, road));
                if d > f64::from(RADIUS) - 0.5 && d <= f64::from(RADIUS) + 0.5 && !road && r2 >= 0.1
                {
                    palisade(c, pos, r, r2, 2 + extra);
                }
            }
        }

        // Gate posts, taller than the rest and each topped with a skull.
        for side in [-1, 1] {
            let post = self.at_side(gate, RADIUS, 2 * side, 0);
            for y in 1..=3 {
                let log = if y == 2 {
                    GLYPH_LOG
                } else {
                    "minecraft:spruce_log"
                };
                c.set(up(post, y), pillar(log, Axis::Y));
            }
            let s = skull(&mut random);
            c.set(up(post, 4), s);
        }

        // Fire pit and log seats.
        for dx in -1..=1 {
            for dz in -1..=1 {
                let r = random.next_float();
                let stone = if r < 0.4 {
                    "minecraft:mossy_cobblestone"
                } else {
                    "minecraft:cobblestone"
                };
                c.set(self.at(dx, 0, dz), BlockSpec::new(stone));
            }
        }
        c.set(self.at(0, 1, 0), BlockSpec::new("minecraft:campfire"));
        for sx in [-1, 1] {
            for sz in [-1, 1] {
                let seat = random.next_float() < 0.75;
                let axis = if random.next_boolean() {
                    Axis::X
                } else {
                    Axis::Z
                };
                if seat {
                    c.set(
                        self.at(2 * sx, 1, 2 * sz),
                        pillar("minecraft:stripped_spruce_log", axis),
                    );
                }
            }
        }

        // Tents on three sides; the chief's, facing the gate, holds the plunder.
        for i in 0..4 {
            let side = Dir::from_horizontal(i);
            let hide = random.next_int_bound(HIDES as i32) as usize;
            let patch = random.next_int_bound(HIDES as i32) as usize;
            if side != gate {
                self.tent(c, &mut random, side, hide, patch, side == chief);
            }
        }

        // Something in each corner: trophy poles, woodpiles, bones, a crude workshop.
        for sx in [-1, 1] {
            for sz in [-1, 1] {
                self.corner(c, &mut random, sx, sz);
            }
        }

        // And the goblins themselves.
        let mut spots: Vec<[i32; 2]> = Vec::new();
        for sx in [-1, 1] {
            for sz in [-1, 1] {
                spots.push([3 * sx, 3 * sz]);
            }
        }
        // Direction.Type.HORIZONTAL order.
        for side in [Dir::North, Dir::East, Dir::South, Dir::West] {
            if side != chief {
                spots.push([2 * side.dx(), 2 * side.dz()]);
            }
            if side != gate && side != chief {
                // Lounging in their tents.
                spots.push([6 * side.dx(), 6 * side.dz()]);
            }
        }
        JavaRandom::new(random.next_long()).shuffle(&mut spots);
        let warriors = 3 + random.next_int_bound(3);
        let warlord = random.next_float() < WARLORD_CHANCE;
        let fire = up(self.center, 1);
        for spot in spots.iter().take(warriors as usize) {
            let yaw = random.next_float() * 360.0;
            let at = self.at(spot[0], 1, spot[1]);
            let mut nbt = place::mob_nbt("dndclasses:goblin_warrior", at, yaw, true);
            // TODO(merge): entities — GoblinWarriorEntity.setCampCenter reads this attachment.
            place::attach(
                &mut nbt,
                "camp_center",
                Nbt::compound().with("pos", Nbt::pos(fire)),
            );
            place::spawn(c, at, nbt);
        }
        if warlord {
            // In front of its own tent, looking out over the camp to the gate.
            let at = self.at_side(chief, 2, 0, 1);
            let mut nbt = place::mob_nbt("dndclasses:goblin_warlord", at, gate.yaw(), true);
            // TODO(merge): entities — GoblinWarlordEntity.setGuardPos reads this attachment.
            place::attach(
                &mut nbt,
                "guard_pos",
                Nbt::compound().with("pos", Nbt::pos(fire)),
            );
            place::spawn(c, at, nbt);
        }

        // The chief's guard wolves, chained to a post beside the tent's ridge pole. Draws no randoms.
        obstacles::guardian_post(
            c,
            self.at_side(chief, TENT_FRONT - 1, 2, 1),
            "minecraft:wolf",
            &[
                self.at_side(chief, TENT_FRONT - 2, 2, 1),
                self.at_side(chief, TENT_FRONT - 1, 3, 1),
                self.at_side(chief, TENT_FRONT - 2, 1, 1),
            ],
            GUARD_WOLVES,
            Tier::Easy,
            true,
        );

        // Banners, drawing no randoms either: the goblin skull on the gate posts, hung facing out, and the
        // Warlord's standard on the end of the chief's ridge pole when one leads the camp.
        let skull_layer = Layer(place::racial("goblin_skull"), "lime");
        for side in [-1, 1] {
            let banner = self.at_side(gate, RADIUS + 1, 2 * side, 3);
            place::wall_banner(c, banner, gate, "black", &[skull_layer]);
        }
        if warlord {
            let standard = self.at_side(chief, TENT_FRONT - 2, 0, CHIEF_TENT.ridge + 1);
            c.set(
                standard,
                BlockSpec::new("minecraft:black_banner").int("rotation", gate.rotation16()),
            );
            place::patterns(
                c,
                standard,
                &[Layer(place::pattern("bo"), "red"), skull_layer],
            );
        }
    }

    /// A tent with its back wall `TENT_BACK` out on `side` and its door flaps open towards the fire.
    fn tent(
        &self,
        c: &mut dyn Canvas,
        random: &mut JavaRandom,
        side: Dir,
        hide: usize,
        patch: usize,
        chief: bool,
    ) {
        // The randoms the old box tents drew, in the same order, so the rest of a camp still matches.
        let mut patch_rolls =
            [0.0_f32; ((TENT_BACK - TENT_FRONT + 1) * (2 * TENT_HALF_WIDTH + 1)) as usize];
        for roll in &mut patch_rolls {
            *roll = random.next_float();
        }
        let loot_seed = random.next_long();
        let barrel = random.next_float() < 0.6;
        let mut own = JavaRandom::new(self.seed ^ (0x7E47_i64 * i64::from(side.horizontal() + 1)));

        let cloth = if chief || hide.is_multiple_of(2) {
            STRETCHED_HIDE
        } else {
            TENT_CANVAS
        };
        let patch_chance = if hide_is_patchwork(patch) { 0.14 } else { 0.0 };
        let shape = if chief {
            &CHIEF_TENT
        } else if own.next_boolean() {
            &A_FRAME
        } else {
            &WALL_TENT
        };
        let front = if chief {
            TENT_FRONT
        } else {
            TENT_FRONT + own.next_int_bound(2)
        };
        let back = TENT_BACK;
        let w = shape.half_width;
        let left = side.ccw();
        let inward = side.opposite();
        // The chief's porch: the roof carried one block further out over the door.
        let roof_front = if chief { front - 1 } else { front };
        let wall_or_patch = |roll: f32| {
            if roll < patch_chance {
                BlockSpec::new(PATCHWORK_HIDE)
            } else {
                cloth.base()
            }
        };

        for r in roof_front..=back {
            let porch = r < front;
            let gable = r == front || r == back;
            // Ridge pole and its cap of cloth.
            c.set(
                self.at_side(side, r, 0, shape.ridge),
                pillar("minecraft:spruce_log", side.axis()),
            );
            c.set(self.at_side(side, r, 0, shape.ridge + 1), cloth.slab(false));
            for p in -w..=w {
                let a = p.abs();
                let roll = patch_rolls[(r * 7 + p).rem_euclid(patch_rolls.len() as i32) as usize];
                if a > 0 {
                    for &(y, roof) in shape.columns[(a - 1) as usize] {
                        if porch && roof == Roof::Wall {
                            continue;
                        }
                        let state = match roof {
                            Roof::Wall => wall_or_patch(roll),
                            // High side towards the ridge.
                            Roof::Stairs => {
                                cloth.stairs(if p > 0 { left.opposite() } else { left }, false)
                            }
                            Roof::TopSlab => {
                                if gable {
                                    cloth.base()
                                } else {
                                    cloth.slab(true)
                                }
                            }
                            Roof::BottomSlab => cloth.slab(false),
                        };
                        c.set(self.at_side(side, r, p, y), state);
                    }
                }
                // The end walls, below the roof; the front one has a doorway 3 wide and 2 high.
                for y in 1..shape.lowest(a) {
                    let doorway = r == front && a <= 1 && y <= 2;
                    let fill = if gable && !doorway {
                        wall_or_patch(roll)
                    } else {
                        AIR
                    };
                    c.set(self.at_side(side, r, p, y), fill);
                }
                if !porch && r < back && a < w {
                    // The chief has a floor of planks; everyone else sleeps on the dirt.
                    let floor = if chief {
                        SCRAP_PLANKS
                    } else {
                        "minecraft:coarse_dirt"
                    };
                    c.set(self.at_side(side, r, p, 0), BlockSpec::new(floor));
                }
            }
        }
        // The ridge pole pokes out of the back, and is held up at the front by an upright pole.
        c.set(
            self.at_side(side, back + 1, 0, shape.ridge),
            pillar("minecraft:spruce_log", side.axis()),
        );
        let pole_at = if chief { roof_front } else { front - 1 };
        let pole_top = if chief { shape.ridge - 1 } else { shape.ridge };
        for y in 1..=pole_top {
            c.set(
                self.at_side(side, pole_at, 0, y),
                place::connected(
                    BlockSpec::new("minecraft:spruce_fence"),
                    side,
                    y == shape.ridge,
                ),
            );
        }
        if chief {
            c.set(
                self.at_side(side, roof_front - 1, 0, shape.ridge),
                pillar("minecraft:spruce_log", side.axis()),
            );
            // Poles under the porch's eaves.
            c.set(
                self.at_side(side, roof_front, w, 1),
                BlockSpec::new("minecraft:spruce_fence"),
            );
            c.set(
                self.at_side(side, roof_front, -w, 1),
                BlockSpec::new("minecraft:spruce_fence"),
            );
        }
        // Door flaps, tied back against the sides of the doorway.
        for y in 1..=2 {
            c.set(
                self.at_side(side, front, 1, y),
                cloth.trapdoor(left.opposite(), false).flag("open", true),
            );
            c.set(
                self.at_side(side, front, -1, y),
                cloth.trapdoor(left, false).flag("open", true),
            );
        }
        // Guy ropes: stakes either side at the front and back corners, and behind the back wall.
        for s in [-1, 1] {
            let to_tent = if s > 0 { left.opposite() } else { left };
            stake(c, self.at_side(side, front, s * (w + 1), 1), to_tent);
            stake(c, self.at_side(side, back, s * (w + 1), 1), to_tent);
            stake(c, self.at_side(side, back + 1, s, 1), inward);
        }

        // A grubby bedroll at the back, its head to the back wall.
        let bedroll = BlockSpec::new(BROWN_BEDROLL).facing(side);
        c.set(
            self.at_side(side, TENT_BACK - 1, -2, 1),
            bedroll.with("part", "head"),
        );
        c.set(
            self.at_side(side, TENT_BACK - 2, -2, 1),
            bedroll.with("part", "foot"),
        );
        if chief {
            for r in TENT_FRONT + 1..=TENT_BACK - 2 {
                for p in -1..=1 {
                    c.set(
                        self.at_side(side, r, p, 1),
                        BlockSpec::new("minecraft:red_carpet"),
                    );
                }
            }
            let chest = self.at_side(side, TENT_BACK - 1, 0, 1);
            place::container(
                c,
                chest,
                BlockSpec::new("minecraft:chest").facing(inward),
                CHIEF_CHEST,
                loot_seed,
            );
            c.set(
                self.at_side(side, TENT_BACK - 1, 2, 1),
                BlockSpec::new("minecraft:gold_block"),
            );
            // The Warlord's war orders, hung on the back wall over the chest.
            c.set(
                self.at_side(side, TENT_BACK - 1, 0, 2),
                BlockSpec::new(WAR_ORDER_BOARD).facing(inward),
            );
            // A lantern hung from the ridge pole.
            c.set(
                self.at_side(side, TENT_FRONT + 1, 0, shape.ridge - 1),
                lantern(true),
            );
        } else if barrel {
            let at = self.at_side(side, TENT_BACK - 1, 2, 1);
            place::container(
                c,
                at,
                BlockSpec::new("minecraft:barrel").facing(Dir::Up),
                SUPPLIES,
                loot_seed,
            );
        }
    }

    /// The corner between the tents at (`sx`, `sz`) = (+-1, +-1).
    fn corner(&self, c: &mut dyn Canvas, random: &mut JavaRandom, sx: i32, sz: i32) {
        let kind = random.next_int_bound(4);
        let r = random.next_float();
        let loot_seed = random.next_long();
        let skull = skull(random);
        let junk = BlockSpec::new(JUNK_PILE);
        if kind != 2 {
            // A heap of junk at the corner's edge (the bone heap has its own).
            c.set(self.at(7 * sx, 1, 5 * sz), junk);
        }
        match kind {
            0 => {
                // Trophy poles hung with skulls.
                for y in 1..=2 {
                    c.set(
                        self.at(7 * sx, y, 6 * sz),
                        BlockSpec::new("minecraft:spruce_fence"),
                    );
                    c.set(
                        self.at(6 * sx, y, 7 * sz),
                        BlockSpec::new("minecraft:spruce_fence"),
                    );
                }
                c.set(self.at(7 * sx, 3, 6 * sz), skull);
                let other = if r < 0.5 {
                    skull
                } else {
                    BlockSpec::new("minecraft:carved_pumpkin")
                };
                c.set(self.at(6 * sx, 3, 7 * sz), other);
            }
            1 => {
                // A woodpile.
                for a in 6..=7 {
                    c.set(
                        self.at(a * sx, 1, 6 * sz),
                        pillar("minecraft:spruce_log", Axis::Z),
                    );
                    c.set(
                        self.at(a * sx, 1, 7 * sz),
                        pillar("minecraft:oak_log", Axis::Z),
                    );
                }
                c.set(
                    self.at(6 * sx, 2, 6 * sz),
                    pillar("minecraft:spruce_log", Axis::Z),
                );
                c.set(
                    self.at(7 * sx, 2, 7 * sz),
                    BlockSpec::new("minecraft:torch"),
                );
            }
            2 => {
                // A hoard of junk and bones round a skull.
                c.set(
                    self.at(7 * sx, 1, 7 * sz),
                    BlockSpec::new("minecraft:bone_block"),
                );
                c.set(self.at(6 * sx, 1, 7 * sz), junk);
                c.set(self.at(7 * sx, 2, 7 * sz), junk);
                c.set(self.at(7 * sx, 1, 6 * sz), skull);
                c.set(
                    self.at(6 * sx, 1, 6 * sz),
                    BlockSpec::new("minecraft:cobweb"),
                );
            }
            _ => {
                // A crude workshop: a crafting table, a cauldron and a barrel of supplies.
                c.set(
                    self.at(7 * sx, 1, 6 * sz),
                    BlockSpec::new("minecraft:crafting_table"),
                );
                let cauldron = if r < 0.5 {
                    "minecraft:water_cauldron"
                } else {
                    "minecraft:cauldron"
                };
                c.set(self.at(6 * sx, 1, 7 * sz), BlockSpec::new(cauldron));
                let barrel = self.at(7 * sx, 1, 7 * sz);
                place::container(
                    c,
                    barrel,
                    BlockSpec::new("minecraft:barrel").facing(Dir::Up),
                    SUPPLIES,
                    loot_seed,
                );
            }
        }
    }
}

/// A Tent Stake with its guy rope running `to_tent`.
fn stake(c: &mut dyn Canvas, pos: Pos, to_tent: Dir) {
    c.set(
        pos,
        place::connected(BlockSpec::new(TENT_STAKE), to_tent, true),
    );
}

/// A crude palisade post: logs (some spruce ones daubed with a war mark), often with a rope-and-bone stake
/// or a torch on top, or a stretch of rope-and-bone fence.
fn palisade(c: &mut dyn Canvas, pos: Pos, r: f32, r2: f32, height: i32) {
    let fence = BlockSpec::new(ROPE_FENCE);
    if r2 < 0.25 {
        for y in 1..=2 {
            c.set(up(pos, y), fence);
        }
        return;
    }
    let log = if r2 < 0.4 {
        "minecraft:oak_log"
    } else if r2 < 0.55 {
        "minecraft:stripped_spruce_log"
    } else {
        "minecraft:spruce_log"
    };
    let daubed = r2 >= 0.8;
    for y in 1..=height {
        let block = if daubed && y == 2 { GLYPH_LOG } else { log };
        c.set(up(pos, y), pillar(block, Axis::Y));
    }
    if r < 0.06 {
        c.set(up(pos, height + 1), BlockSpec::new("minecraft:torch"));
    } else if r < 0.35 {
        c.set(up(pos, height + 1), fence);
    }
}

/// The trampled floor at distance `d` from the fire.
fn floor(d: f64, r: f32, road: bool) -> BlockSpec {
    let name = if d > f64::from(RADIUS) + 0.5 {
        if road && r < 0.7 {
            "minecraft:dirt_path"
        } else if r < 0.12 {
            "minecraft:coarse_dirt"
        } else {
            "minecraft:grass_block"
        }
    } else if road && r < 0.6 {
        "minecraft:dirt_path"
    } else if r < 0.35 {
        "minecraft:coarse_dirt"
    } else if r < 0.45 {
        "minecraft:dirt_path"
    } else if r < 0.53 {
        "minecraft:podzol"
    } else if r < 0.57 {
        "minecraft:gravel"
    } else {
        "minecraft:grass_block"
    };
    BlockSpec::new(name)
}

/// The three-wide track running out of the gate.
fn on_gate_road(gate: Dir, dx: i32, dz: i32) -> bool {
    let along = dx * gate.dx() + dz * gate.dz();
    let across = (dx * gate.dz() - dz * gate.dx()).abs();
    along > TENT_BACK && across <= 1
}

fn skull(random: &mut JavaRandom) -> BlockSpec {
    let name = if random.next_float() < 0.15 {
        "minecraft:zombie_head"
    } else {
        "minecraft:skeleton_skull"
    };
    BlockSpec::new(name).int("rotation", random.next_int_bound(16))
}

/// Fills dirt down from `top` wherever there's air, plants or liquid, until it meets the ground.
fn foundation(c: &mut dyn Canvas, top: Pos) {
    if !c.contains(top) {
        return;
    }
    let mut pos = top;
    let bottom = c.min_y();
    for _ in 0..MAX_FOUNDATION {
        if pos[1] <= bottom {
            return;
        }
        match c.probe(pos) {
            Some(probe) if probe.soft() => {}
            _ => return,
        }
        c.set(pos, BlockSpec::new("minecraft:dirt"));
        pos = up(pos, -1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::site::FlatSite;
    use crate::world::layout::testing;

    fn camp(seed: i64) -> Start {
        let mut site = FlatSite::new([10, 10], seed, 70);
        // Search nearby chunks: some are ruled out by a hobbit village or enclave nearby.
        for cx in 0..40 {
            site.chunk = [cx, 3];
            if let Some(start) = locate(&mut site) {
                return start;
            }
        }
        panic!("no camp site found");
    }

    #[test]
    fn builds_a_whole_camp() {
        let start = camp(1);
        let rec = testing::build_all(&start);
        testing::assert_declared(&GOBLIN_CAMP, &rec);
        testing::assert_round_trip(&GOBLIN_CAMP, &start);
        let [x, y, z] = start.pos;
        assert_eq!(
            rec.blocks.get(&[x, y + 1, z]).map(|b| b.name),
            Some("minecraft:campfire")
        );
        // Three tents, one chief's chest with the camp's loot.
        let chests: Vec<_> = rec
            .block_entities
            .values()
            .filter(|n| n.get("LootTable") == Some(&Nbt::str(CHIEF_CHEST)))
            .collect();
        assert_eq!(chests.len(), 1);
        let warriors = rec
            .entities
            .iter()
            .filter(|e| e.get("id") == Some(&Nbt::str("dndclasses:goblin_warrior")))
            .count();
        assert!((3..=5).contains(&warriors));
        assert!(
            rec.names().contains(PATCHWORK_HIDE)
                || rec.names().contains("dndclasses:tent_canvas")
                || rec.names().contains("dndclasses:stretched_hide")
        );
    }

    #[test]
    fn same_seed_same_camp_in_every_chunk() {
        let start = camp(7);
        let whole = testing::build_all(&start);
        // Build it again chunk by chunk and compare.
        let bbox = start.pieces[0].bbox();
        let mut merged = std::collections::HashMap::new();
        let mut entities = 0;
        for cx in bbox.min[0].div_euclid(16)..=bbox.max[0].div_euclid(16) {
            for cz in bbox.min[2].div_euclid(16)..=bbox.max[2].div_euclid(16) {
                let area = BBox::new(
                    [cx * 16, whole.area.min[1], cz * 16],
                    [cx * 16 + 15, whole.area.max[1], cz * 16 + 15],
                );
                let mut rec = crate::world::layout::canvas::Recorder::new(area, start.pos[1]);
                start.pieces[0].build(&mut rec);
                entities += rec.entities.len();
                merged.extend(rec.blocks);
            }
        }
        assert_eq!(merged, whole.blocks);
        assert_eq!(entities, whole.entities.len());
    }

    #[test]
    fn desolate_camp_has_no_mobs() {
        let start = camp(3);
        let p = CampPiece {
            center: start.pos,
            seed: 3,
            desolate: true,
        };
        let mut rec = crate::world::layout::canvas::Recorder::new(p.bbox(), p.center[1]);
        p.build(&mut rec);
        assert!(rec.entities.is_empty());
        assert!(!rec.blocks.is_empty());
    }

    #[test]
    fn steep_ground_is_refused() {
        let mut site = FlatSite::new([0, 0], 1, 70);
        site.rise = |x, _| (x % 7) * 3;
        assert!((0..40).all(|cx| {
            site.chunk = [cx, 3];
            locate(&mut site).is_none()
        }));
    }
}
