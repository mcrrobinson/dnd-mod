//! The kobold warren's rooms (Java `WarrenPiece` and subclasses), each laid out round a centre with the warren's
//! front (out of the hill) towards local +b: the mouth and tunnel round the mouth, the rooms round the den's
//! middle; y = 0 the floor. Rooms are dug into the rock: `seal` first turns liquids and loose sand or gravel
//! round them into rock, then `carve` hollows them out. `tier` is the trap tier: 1, or 2 in a great warren.

use super::traps::{self, Covering, Trap, TrapKind};
use super::{TUNNEL_START, den_offset};
use crate::world::layout::block::{AIR, BlockSpec, int_str};
use crate::world::layout::builder::{Builder, Frame};
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos};
use crate::world::layout::desolation::NoEntities;
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::place::{self, Layer};
use crate::world::layout::{Piece, PieceData};

pub const HOARD: &str = "dndclasses:chests/kobold_hoard";
pub const WORKSHOP: &str = "dndclasses:chests/kobold_workshop";
pub const LARDER: &str = "dndclasses:chests/kobold_larder";
/// The front: out of the hill.
const OUT: Dir = Dir::South;
/// Into the hill.
const IN: Dir = Dir::North;

/// The guard hall's middle, in the den's frame.
pub const GUARD_A: i32 = 12;
pub const GUARD_B: i32 = 9;

pub fn den_extra(guard: bool, great: bool) -> i32 {
    i32::from(guard) | (i32::from(great) << 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Mouth,
    Tunnel,
    Den,
    Shrine,
    Nursery,
    Workshop,
    Larder,
    Chief,
}

impl Room {
    const ALL: [Room; 8] = [
        Room::Mouth,
        Room::Tunnel,
        Room::Den,
        Room::Shrine,
        Room::Nursery,
        Room::Workshop,
        Room::Larder,
        Room::Chief,
    ];

    pub fn kind(self) -> &'static str {
        match self {
            Room::Mouth => "kobold_warren_mouth",
            Room::Tunnel => "kobold_warren_tunnel",
            Room::Den => "kobold_warren_den",
            Room::Shrine => "kobold_warren_shrine",
            Room::Nursery => "kobold_warren_nursery",
            Room::Workshop => "kobold_warren_workshop",
            Room::Larder => "kobold_warren_larder",
            Room::Chief => "kobold_warren_chief",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WarrenPiece {
    pub room: Room,
    pub center: Pos,
    pub front: Dir,
    pub seed: i64,
    pub tier: i32,
    /// Mouth: great (0/1). Tunnel: its length. Den: guard (bit 0) and great (bit 1).
    pub extra: i32,
    pub desolate: bool,
}

impl WarrenPiece {
    pub fn load(kind: &str, f: &PieceData) -> Result<Self, String> {
        let room = Room::ALL
            .into_iter()
            .find(|r| r.kind() == kind)
            .ok_or_else(|| format!("unknown kobold warren piece {kind}"))?;
        let extra = match room {
            Room::Mouth => i32::from(f.get_bool("Great")),
            Room::Tunnel => f.get_int("Length")?,
            Room::Den => den_extra(f.get_bool("Guard"), f.get_bool("Great")),
            _ => 0,
        };
        Ok(Self {
            room,
            center: f.get_pos("Center")?,
            front: Dir::from_horizontal(f.get_int("Front")?),
            seed: f.get_long("Seed")?,
            tier: f.get_int("Tier")?.max(1),
            extra,
            desolate: f.get_bool("Desolate"),
        })
    }

    fn frame(&self) -> Frame {
        Frame::oriented(self.center, self.front)
    }

    fn at(&self, a: i32, y: i32, b: i32) -> Pos {
        self.frame().pos(a, y, b)
    }

    fn great(&self) -> bool {
        match self.room {
            Room::Mouth => self.extra & 1 != 0,
            Room::Den => self.extra & 2 != 0,
            _ => false,
        }
    }

    fn guard(&self) -> bool {
        self.room == Room::Den && self.extra & 1 != 0
    }
}

impl Piece for WarrenPiece {
    fn kind(&self) -> &'static str {
        self.room.kind()
    }

    fn bbox(&self) -> BBox {
        let f = self.frame();
        match self.room {
            Room::Mouth => f.bbox([-4, -2, -6], [4, 7, 4]),
            Room::Tunnel => {
                let length = self.extra;
                f.bbox(
                    [-3, -(length - 1) / 3 - 2, -(TUNNEL_START + length)],
                    [3, 5, -TUNNEL_START + 1],
                )
            }
            Room::Den => {
                let g = self.guard();
                f.bbox(
                    [if g { -9 } else { -8 }, -2, if g { -7 } else { -6 }],
                    [8, 5 + 2, 6],
                )
            }
            Room::Shrine => f.bbox([-20, -2, -4], [-6, 8, 4]),
            Room::Nursery => f.bbox([6, -2, -4], [17, 6, 4]),
            Room::Workshop => f.bbox([-13, -2, -11], [-2, 6, -2]),
            Room::Larder => f.bbox([2, -2, -11], [11, 5, -2]),
            Room::Chief => f.bbox([-6, -6, -21], [6, 7, -4]),
        }
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Center", self.center)
            .int("Front", self.front.horizontal())
            .long("Seed", self.seed)
            .int("Tier", self.tier);
        match self.room {
            Room::Mouth => {
                out.int("Great", i32::from(self.great()));
            }
            Room::Tunnel => {
                out.int("Length", self.extra);
            }
            Room::Den => {
                out.int("Guard", i32::from(self.guard()))
                    .int("Great", i32::from(self.great()));
            }
            _ => {}
        }
        if self.desolate {
            out.int("Desolate", 1);
        }
    }

    fn build(&self, c: &mut dyn Canvas) {
        if self.desolate {
            self.generate(&mut NoEntities(c));
        } else {
            self.generate(c);
        }
    }
}

fn b(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

const STONE: BlockSpec = BlockSpec::new("minecraft:stone");

/// The Java `WarrenPiece.Builder` helpers.
struct W<'a, 'b> {
    bd: &'b mut Builder<'a>,
    tier: i32,
}

impl W<'_, '_> {
    /// Turns liquids and loose sand or gravel in the box into rock, so the rooms dug inside stay dry and stable.
    fn seal(&mut self, a1: i32, y1: i32, b1: i32, a2: i32, y2: i32, b2: i32) {
        for y in y1.min(y2)..=y1.max(y2) {
            for a in a1.min(a2)..=a1.max(a2) {
                for c in b1.min(b2)..=b1.max(b2) {
                    let Some(probe) = self.bd.get(a, y, c) else {
                        continue;
                    };
                    if probe.fluid {
                        self.bd.set(a, y, c, STONE);
                    } else if falls(&probe.name) {
                        let rock = match probe.name.as_str() {
                            "minecraft:red_sand" => "minecraft:red_sandstone",
                            "minecraft:sand" => "minecraft:sandstone",
                            _ => "minecraft:stone",
                        };
                        self.bd.set(a, y, c, b(rock));
                    }
                }
            }
        }
    }

    fn carve(&mut self, a1: i32, y1: i32, b1: i32, a2: i32, y2: i32, b2: i32) {
        self.bd.air(a1, y1, b1, a2, y2, b2);
    }

    /// A rough kobold floor: packed dirt, coarse dirt and the odd stone.
    fn dirt_floor(&mut self) -> BlockSpec {
        let r = self.bd.next_float();
        b(if r < 0.45 {
            "minecraft:coarse_dirt"
        } else if r < 0.7 {
            "minecraft:packed_mud"
        } else if r < 0.85 {
            "minecraft:rooted_dirt"
        } else {
            "minecraft:cobblestone"
        })
    }

    /// Lays a floor at y and props it up over any hole below.
    fn floor(&mut self, a: i32, y: i32, c: i32, floor: BlockSpec) {
        self.bd.set(a, y, c, floor);
        self.bd.prop_up(a, y, c, STONE, 6, false);
    }

    fn dirt(&mut self, a: i32, y: i32, c: i32) {
        let f = self.dirt_floor();
        self.floor(a, y, c, f);
    }

    /// A torch on the wall behind it (`facing` points out of the wall, local).
    fn wall_torch(&mut self, a: i32, y: i32, c: i32, facing: Dir) {
        self.bd
            .set(a, y, c, b("minecraft:wall_torch").facing(facing));
    }

    /// A kobold living here: persistent, keeping within `range` blocks of where it was placed.
    fn kobold(&mut self, a: i32, y: i32, c: i32, id: &str, range: i32) {
        let home = self.bd.pos(a, y, c);
        self.bd.npc(a, y, c, id, |nbt| {
            nbt.put("PersistenceRequired", Nbt::Byte(1));
            place::home(nbt, home, range);
        });
    }

    /// A rank-and-file kobold: 60% a Kobold, 40% a Slinger.
    fn kobold_or_slinger(&mut self, a: i32, y: i32, c: i32, range: i32) {
        let slinger = self.bd.chance(0.4);
        let id = if slinger {
            "dndclasses:kobold_slinger"
        } else {
            "dndclasses:kobold"
        };
        self.kobold(a, y, c, id, range);
    }

    /// A kobold snare set at generation: it spares kobolds and never falls apart.
    fn snare(&mut self, a: i32, y: i32, c: i32) {
        self.bd.set(
            a,
            y,
            c,
            b("dndclasses:kobold_snare").flag("waterlogged", false),
        );
        let pos = self.bd.pos(a, y, c);
        if self.bd.canvas.contains(pos) {
            // TODO(port): the Kobold Snare block entity (Java `KoboldSnareBlockEntity.setKoboldOwner(new UUID(0, 0), 0)`);
            // its Java NBT keys are written for it.
            self.bd.canvas.block_entity(
                pos,
                Nbt::compound()
                    .with("id", Nbt::str("dndclasses:kobold_snare"))
                    .with("Owner", Nbt::IntArray(vec![0, 0, 0, 0]))
                    .with("PlayerSnare", Nbt::Byte(0))
                    .with("ExpiresAt", Nbt::Long(0)),
            );
        }
    }

    /// Records a kobold trap in its trigger block (positions are world ones).
    #[allow(clippy::too_many_arguments)]
    fn trap(
        &mut self,
        trigger: Pos,
        kind: TrapKind,
        linked: &[Pos],
        crumbles: &[Pos],
        rubble: &[Pos],
        ladder: Option<Pos>,
        ladder_facing: Dir,
        covering: Covering,
        buried: bool,
    ) {
        let trap = Trap {
            kind,
            tier: self.tier,
            linked,
            crumbles,
            rubble,
            ladder,
            ladder_facing,
            covering,
            buried,
            faction: Some("dndclasses:kobolds"),
            drow_poison: false,
        };
        traps::setup(self.bd.canvas, trigger, &trap);
    }

    /// Rock wherever the slope left air, water or plants.
    fn solid(&mut self, a: i32, y: i32, c: i32, fill: BlockSpec) {
        if self.bd.get(a, y, c).is_some_and(|p| p.soft()) {
            self.bd.set(a, y, c, fill);
        }
    }

    fn skull(&mut self, a: i32, y: i32, c: i32, rotation: i32) {
        self.bd.set(
            a,
            y,
            c,
            b("minecraft:skeleton_skull").with("rotation", int_str(rotation)),
        );
    }

    fn coins(&mut self, a: i32, y: i32, c: i32, layers: i32) {
        self.bd.set(
            a,
            y,
            c,
            b("dndclasses:treasury_coin_pile").with("layers", int_str(layers)),
        );
    }

    fn dragon_banner(&mut self, a: i32, y: i32, c: i32, facing: Dir) {
        self.bd.banner(
            a,
            y,
            c,
            facing,
            "red",
            &[Layer(place::racial("green_dragon"), "black")],
        );
    }
}

/// Blocks that fall (Java `instanceof FallingBlock`).
fn falls(name: &str) -> bool {
    matches!(
        name,
        "minecraft:sand"
            | "minecraft:red_sand"
            | "minecraft:gravel"
            | "minecraft:suspicious_sand"
            | "minecraft:suspicious_gravel"
            | "minecraft:anvil"
            | "minecraft:chipped_anvil"
            | "minecraft:damaged_anvil"
            | "minecraft:dragon_egg"
    ) || name.ends_with("_concrete_powder")
}

impl WarrenPiece {
    fn generate(&self, c: &mut dyn Canvas) {
        let mut bd = Builder::new(c, self.seed, self.frame());
        let mut w = W {
            bd: &mut bd,
            tier: self.tier,
        };
        match self.room {
            Room::Mouth => self.mouth(&mut w),
            Room::Tunnel => self.tunnel(&mut w),
            Room::Den => self.den(&mut w),
            Room::Shrine => self.shrine(&mut w),
            Room::Nursery => self.nursery(&mut w),
            Room::Workshop => self.workshop(&mut w),
            Room::Larder => self.larder(&mut w),
            Room::Chief => self.chief(&mut w),
        }
    }

    /// The cave mouth (Java `WarrenMouthPiece`): 5 wide and 4 high, a rough lip, bone piles, two dragon banners
    /// and a hidden spike strip 3 blocks in.
    fn mouth(&self, w: &mut W) {
        const SPIKE_B: i32 = -3;
        w.seal(-4, -1, -6, 4, 6, 3);
        // The cut: clear the slope in front of and over the mouth.
        for bb in 1..=3 {
            w.carve(-3, 1, bb, 3, 6, bb);
        }
        for bb in -6..=3 {
            for a in -2..=2 {
                let floor = if bb == SPIKE_B {
                    b("minecraft:coarse_dirt")
                } else {
                    w.dirt_floor()
                };
                w.floor(a, 0, bb, floor);
            }
            if bb <= 0 {
                // Walls and roof where the slope doesn't give them: rough stone, the odd coarse dirt.
                for y in 1..=5 {
                    mouth_solid(w, -3, y, bb);
                    mouth_solid(w, 3, y, bb);
                }
                for a in -2..=2 {
                    mouth_solid(w, a, 5, bb);
                }
                w.carve(-2, 1, bb, 2, 3, bb);
                w.carve(-1, 4, bb, 1, 4, bb);
                mouth_solid(w, -2, 4, bb);
                mouth_solid(w, 2, 4, bb);
            }
        }
        // The lip: rough stone and coarse dirt round the opening.
        for y in 1..=4 {
            let l = if w.bd.chance(0.5) {
                "minecraft:cobblestone"
            } else {
                "minecraft:mossy_cobblestone"
            };
            w.bd.set(-3, y, 1, b(l));
            let r = if w.bd.chance(0.5) {
                "minecraft:cobblestone"
            } else {
                "minecraft:coarse_dirt"
            };
            w.bd.set(3, y, 1, b(r));
        }
        for a in -2..=2 {
            let s = if w.bd.chance(0.6) {
                "minecraft:cobblestone"
            } else {
                "minecraft:coarse_dirt"
            };
            w.bd.set(a, 5, 1, b(s));
        }
        // Bone piles either side of the way in.
        let bone = b("minecraft:bone_block");
        w.bd.set(-2, 1, 0, bone);
        w.bd.set(2, 1, -1, bone);
        if w.bd.chance(0.6) {
            let r = w.bd.next_int(16);
            w.skull(-2, 2, 0, r);
        }
        let s = if w.bd.chance(0.5) { bone } else { AIR };
        w.bd.set(2, 1, 1, s);
        // Crude red-dragon banners just inside.
        w.dragon_banner(-2, 3, -1, Dir::East);
        w.dragon_banner(2, 3, -1, Dir::West);

        // The spike strip: the middle tile and one beside it.
        let side = if w.bd.chance(0.5) { -1 } else { 1 };
        let spike = b("dndclasses:spike_trap").with("floor", "coarse_dirt");
        w.bd.set(0, 0, SPIKE_B, spike);
        w.bd.set(side, 0, SPIKE_B, spike);
        w.bd.set(0, -1, SPIKE_B, STONE);
        let tiles = [self.at(0, 0, SPIKE_B), self.at(side, 0, SPIKE_B)];
        w.trap(
            self.at(0, -1, SPIKE_B),
            TrapKind::Spikes,
            &tiles,
            &[],
            &[],
            None,
            Dir::North,
            Covering::Stone,
            true,
        );

        w.kobold(1, 1, -5, "dndclasses:kobold_slinger", 8);
        if self.great() {
            w.kobold(-1, 1, -5, "dndclasses:kobold", 8);
        }
    }

    /// The tunnel (Java `WarrenTunnelPiece`): 3 wide and 3 high, dropping one block every 3, torches every 6,
    /// and halfway down a rockfall: a tripline under a 3 x 3 of loose ceiling.
    fn tunnel(&self, w: &mut W) {
        let length = self.extra;
        let floor_y = |k: i32| -(k / 3);
        let local_b = |k: i32| -TUNNEL_START - k;
        let kr = 3 * ((length / 3) / 2).max(1) + 1;
        for k in 0..length {
            let y = floor_y(k);
            let bb = local_b(k);
            w.seal(-2, y - 1, bb, 2, y + 5, bb);
            for a in -2i32..=2 {
                for dy in 0..=4 {
                    let inside = a.abs() <= 1 && (1..=3).contains(&dy);
                    if !inside {
                        w.solid(a, y + dy, bb, STONE);
                    }
                }
            }
            for a in -1..=1 {
                w.dirt(a, y, bb);
            }
            w.carve(-1, y + 1, bb, 1, y + 3, bb);
            let rockfall = (k - kr).abs() <= 1;
            if k % 6 == 3 && !rockfall {
                let west = (k / 6) % 2 == 0;
                w.wall_torch(
                    if west { -1 } else { 1 },
                    y + 2,
                    bb,
                    if west { Dir::East } else { Dir::West },
                );
            }
        }

        // The rockfall: loose ceiling over the three rows, a tripline across the middle one.
        let mut linked = Vec::new();
        let mut rubble = Vec::new();
        let y = floor_y(kr);
        let line = b("dndclasses:kobold_tripline").axis(Axis::X);
        for a in -1..=1 {
            w.bd.set(a, y + 1, local_b(kr), line);
            linked.push(self.at(a, y + 1, local_b(kr)));
            for k in kr - 1..=kr + 1 {
                w.bd.set(a, y + 4, local_b(k), b("dndclasses:loose_ceiling"));
                linked.push(self.at(a, y + 4, local_b(k)));
                rubble.push(self.at(a, y + 1, local_b(k)));
            }
        }
        let trigger = self.at(0, floor_y(kr) - 1, local_b(kr));
        w.trap(
            trigger,
            TrapKind::Rockfall,
            &linked,
            &[],
            &rubble,
            None,
            Dir::North,
            Covering::Stone,
            true,
        );
    }

    /// The den (Java `WarrenDenPiece`): an oval hall 13 x 9 with a domed roof 5 high, a campfire, straw bedding,
    /// bones, 3-5 kobolds and two snares. The guard hall of a great warren opens off its front east side.
    fn den(&self, w: &mut W) {
        const HALF_A: i32 = 6;
        const HALF_B: i32 = 4;
        const HEIGHT: i32 = 5;
        let guard = self.guard();
        w.seal(-8, -1, -6, 8, HEIGHT + 1, 6);
        for a in -HALF_A..=HALF_A {
            for bb in -HALF_B..=HALF_B {
                let x = f64::from(a) / (f64::from(HALF_A) + 0.5);
                let z = f64::from(bb) / (f64::from(HALF_B) + 0.5);
                if x * x + z * z > 1.0 {
                    continue;
                }
                let h = 2 + (3.0 * (1.0 - x * x - z * z).max(0.0).sqrt()).round() as i32;
                w.dirt(a, 0, bb);
                w.carve(a, 1, bb, a, HEIGHT.min(h), bb);
            }
        }
        if guard {
            // The passage back to the den.
            for a in -8..=-3 {
                for bb in -6..=-4 {
                    w.dirt(a, 0, bb);
                }
            }
            w.carve(-8, 1, -6, -3, 3, -4);
        }

        // The hearth.
        w.bd.set(0, 0, 0, b("minecraft:cobblestone"));
        w.bd.set(0, 1, 0, b("minecraft:campfire").flag("lit", true));
        for d in [Dir::North, Dir::East, Dir::South, Dir::West] {
            w.bd.set(d.dx(), 0, -d.dz(), b("minecraft:cobblestone"));
        }
        // Straw bedding round the walls.
        for [a, bb] in [
            [-5, -1],
            [-5, 1],
            [-4, 2],
            [5, -1],
            [5, 1],
            [4, -2],
            [-3, -3],
            [3, 3],
        ] {
            if w.bd.chance(0.75) {
                w.bd.set(a, 0, bb, b("minecraft:hay_block"));
                let top = if w.bd.chance(0.5) {
                    b("minecraft:brown_carpet")
                } else {
                    AIR
                };
                w.bd.set(a, 1, bb, top);
            }
        }
        // Gnawed bones.
        let bone = if w.bd.chance(0.5) {
            b("minecraft:bone_block")
        } else {
            AIR
        };
        w.bd.set(-2, 1, 3, bone);
        if w.bd.chance(0.5) {
            let r = w.bd.next_int(16);
            w.skull(2, 1, -3, r);
        }

        let count = 3 + w.bd.next_int(3) + i32::from(guard);
        for i in 0..count {
            let angle = f64::from(i) * 2.0 * std::f64::consts::PI / f64::from(count);
            let a = crate::world::layout::random::java_round(angle.cos() * 3.0);
            let bb = crate::world::layout::random::java_round(angle.sin() * 2.0);
            w.kobold_or_slinger(a, 1, bb, 10);
        }
        if guard {
            w.kobold(0, 1, -3, "dndclasses:kobold_trapmaker", 12);
        } else {
            // Two snares hidden in the straw by the walls.
            let side = if w.bd.chance(0.5) { 1 } else { -1 };
            w.snare(-3 * side, 1, 2);
            w.snare(3 * side, 1, -1);
        }
    }

    /// The shrine (Java `WarrenShrinePiece`): a hall west of the den with a squat red-dragon idol, coins heaped at
    /// its feet, a tribute bowl and candles, and a dart trap in the corridor.
    fn shrine(&self, w: &mut W) {
        const PLATE_A: i32 = -9;
        w.seal(-20, -1, -4, -6, 7, 4);
        // The corridor from the den, floored in old stone.
        for a in -10..=-7 {
            for bb in -1..=1 {
                let s = if w.bd.chance(0.5) {
                    "minecraft:cobblestone"
                } else {
                    "minecraft:stone"
                };
                w.floor(a, 0, bb, b(s));
            }
        }
        w.carve(-10, 1, -1, -7, 3, 1);
        // The hall.
        for a in -19..=-11 {
            for bb in -3..=3 {
                let f = if w.bd.chance(0.3) {
                    b("minecraft:cobblestone")
                } else {
                    w.dirt_floor()
                };
                w.floor(a, 0, bb, f);
            }
        }
        w.carve(-19, 1, -3, -11, 6, 3);
        // A red carpet up to the idol.
        for a in -16..=-11 {
            w.bd.set(a, 1, 0, b("minecraft:red_carpet"));
        }

        // The idol: a squat red dragon against the west wall.
        let terracotta = b("minecraft:red_terracotta");
        let fence = b("minecraft:nether_brick_fence");
        w.bd.fill(-19, 1, -1, -19, 3, 1, terracotta);
        w.bd.fill(-18, 1, -1, -18, 1, 1, b("minecraft:red_nether_bricks"));
        w.bd.set(-19, 3, -2, terracotta);
        w.bd.set(-19, 3, 2, terracotta);
        w.bd.set(-19, 4, -2, terracotta);
        w.bd.set(-19, 4, 2, terracotta);
        w.bd.set(-19, 4, 0, terracotta);
        w.bd.set(-18, 4, 0, b("minecraft:magma_block"));
        w.bd.set(-19, 5, 0, terracotta);
        w.bd.set(-19, 5, -1, fence);
        w.bd.set(-19, 5, 1, fence);
        w.bd.set(-19, 6, -1, fence);
        w.bd.set(-19, 6, 1, fence);
        // Coins heaped at its feet.
        for bb in -2..=2 {
            let layers = 1 + w.bd.next_int(3);
            w.coins(-17, 1, bb, layers);
        }
        // The tribute bowl and two candles.
        w.bd.set(-15, 1, 0, b("dndclasses:dragon_tribute_bowl"));
        w.bd.set(
            -15,
            1,
            -2,
            b("minecraft:red_candle")
                .int("candles", 3)
                .flag("lit", true),
        );
        w.bd.set(
            -15,
            1,
            2,
            b("minecraft:red_candle")
                .int("candles", 2)
                .flag("lit", true),
        );

        // The dart trap in the corridor: a plate in the floor, a launcher in the south wall facing across.
        w.bd.set(
            PLATE_A,
            1,
            2,
            b("dndclasses:dart_launcher").facing(Dir::North),
        );
        let launcher = [self.at(PLATE_A, 1, 2)];
        w.trap(
            self.at(PLATE_A, 0, 0),
            TrapKind::Dart,
            &launcher,
            &[],
            &[],
            None,
            Dir::North,
            Covering::Stone,
            false,
        );

        w.kobold(-13, 1, 2, "dndclasses:kobold", 6);
    }

    /// The nursery (Java `WarrenNurseryPiece`): a hay-floored room east of the den with 3-6 Kobold Egg Clutches.
    fn nursery(&self, w: &mut W) {
        const SPOTS: [[i32; 2]; 8] = [
            [12, -2],
            [14, -2],
            [15, 0],
            [14, 2],
            [12, 2],
            [13, 0],
            [16, -2],
            [16, 2],
        ];
        w.seal(6, -1, -4, 17, 5, 4);
        for a in 7..=9 {
            for bb in -1..=1 {
                w.dirt(a, 0, bb);
            }
        }
        w.carve(7, 1, -1, 9, 3, 1);
        for a in 10..=16 {
            for bb in -3..=3 {
                w.floor(a, 0, bb, b("minecraft:hay_block"));
            }
        }
        w.carve(10, 1, -3, 16, 4, 3);
        let clutches = 3 + w.bd.next_int(4);
        for spot in SPOTS.iter().take(clutches as usize) {
            w.bd.set(spot[0], 1, spot[1], b("dndclasses:kobold_egg_clutch"));
        }
        w.kobold(11, 1, 0, "dndclasses:kobold", 5);
    }

    /// The trapmakers' workshop (Java `WarrenWorkshopPiece`), back west of the den.
    fn workshop(&self, w: &mut W) {
        w.seal(-13, -1, -11, -2, 5, -2);
        for a in -5..=-3 {
            for bb in -8..=-3 {
                w.dirt(a, 0, bb);
            }
        }
        w.carve(-5, 1, -8, -3, 3, -3);
        for a in -12..=-6 {
            for bb in -10..=-6 {
                w.dirt(a, 0, bb);
            }
        }
        w.carve(-12, 1, -10, -6, 4, -6);
        w.bd.set(-12, 1, -10, b("minecraft:crafting_table"));
        w.bd.set(-11, 1, -10, b("minecraft:fletching_table"));
        w.bd.chest(-12, 1, -8, Dir::East, WORKSHOP);
        w.bd.barrel(-12, 1, -6, Dir::Up, WORKSHOP);
        let hook = b("minecraft:tripwire_hook")
            .facing(Dir::South)
            .flag("attached", false);
        w.bd.set(-10, 2, -10, hook);
        w.bd.set(-8, 2, -10, hook);
        w.bd.set(-6, 4, -10, b("minecraft:cobweb"));
        w.bd.set(-12, 4, -6, b("minecraft:cobweb"));
        w.bd.set(-7, 1, -10, b("minecraft:lantern"));
        w.kobold(-9, 1, -8, "dndclasses:kobold_trapmaker", 20);
        if w.bd.chance(0.5) {
            w.kobold(-8, 1, -7, "dndclasses:kobold_trapmaker", 20);
        }
    }

    /// The larder (Java `WarrenLarderPiece`), back east of the den.
    fn larder(&self, w: &mut W) {
        w.seal(2, -1, -11, 11, 4, -2);
        for a in 3..=5 {
            for bb in -8..=-3 {
                w.dirt(a, 0, bb);
            }
        }
        w.carve(3, 1, -8, 5, 3, -3);
        for a in 6..=10 {
            for bb in -10..=-6 {
                w.dirt(a, 0, bb);
            }
        }
        w.carve(6, 1, -10, 10, 3, -6);
        w.bd.barrel(10, 1, -10, Dir::Up, LARDER);
        w.bd.barrel(10, 1, -9, Dir::Up, LARDER);
        w.bd.barrel(9, 1, -10, Dir::Up, LARDER);
        w.bd.set(10, 2, -10, b("minecraft:barrel"));
        w.bd.set(6, 1, -10, b("minecraft:composter"));
        w.bd.set(10, 1, -6, b("minecraft:brown_mushroom"));
        w.bd.set(7, 1, -6, b("minecraft:brown_mushroom"));
        if w.bd.chance(0.5) {
            w.kobold(8, 1, -8, "dndclasses:kobold", 6);
        }
    }

    /// The chief's room (Java `WarrenChiefPiece`): straight back behind a covered pit, the hoard chest on heaps of
    /// coins, dragon banners, and the Dragonshield with two guards.
    fn chief(&self, w: &mut W) {
        const PIT_NEAR: i32 = -8;
        const CHEST_B: i32 = -20;
        w.seal(-6, -6, -21, 6, 6, -4);
        for a in -1..=1 {
            for bb in -11..=-5 {
                w.dirt(a, 0, bb);
            }
        }
        w.carve(-1, 1, -11, 1, 3, -5);
        for a in -5..=5 {
            for bb in -20..=-12 {
                w.dirt(a, 0, bb);
            }
        }
        w.carve(-5, 1, -20, 5, 5, -12);

        // The hoard.
        w.bd.chest(0, 1, CHEST_B, Dir::South, HOARD);
        w.bd.set(-1, 1, CHEST_B, b("minecraft:gold_block"));
        for a in -4..=4 {
            for bb in -20..=-18 {
                let layers = 1 + w.bd.next_int(4);
                let pile = w.bd.chance(0.6);
                if pile && !(a == 0 && bb == CHEST_B) && !(a == -1 && bb == CHEST_B) {
                    w.coins(a, 1, bb, layers);
                }
            }
        }
        w.dragon_banner(-3, 4, -20, Dir::South);
        w.dragon_banner(3, 4, -20, Dir::South);
        w.bd.set(-5, 1, -12, b("minecraft:bone_block"));
        w.skull(5, 1, -12, 8);
        w.wall_torch(-5, 3, -16, Dir::East);
        w.wall_torch(5, 3, -16, Dir::West);

        // The covered pit in the corridor.
        let ladder = self.at(0, 0, PIT_NEAR - 1);
        let (forward, side, out) = (w.bd.dir(IN), w.bd.dir(Dir::East), w.bd.dir(OUT));
        let crumbles = traps::pit(
            w.bd.canvas,
            self.at(0, 0, PIT_NEAR),
            forward,
            side,
            ladder,
            out,
        );
        let trigger = self.at(0, -1, PIT_NEAR + 1);
        w.trap(
            trigger,
            TrapKind::Pit,
            &[],
            &crumbles,
            &[],
            Some(ladder),
            out,
            Covering::Straw,
            true,
        );

        w.kobold(0, 1, -16, "dndclasses:kobold_dragonshield", 6);
        w.kobold(-3, 1, -14, "dndclasses:kobold", 8);
        w.kobold(3, 1, -14, "dndclasses:kobold_slinger", 8);
    }
}

/// The mouth's walls: rock wherever the slope left air, water or plants (one random draw either way).
fn mouth_solid(w: &mut W, a: i32, y: i32, c: i32) {
    let dirt = w.bd.chance(0.2);
    w.solid(
        a,
        y,
        c,
        b(if dirt {
            "minecraft:coarse_dirt"
        } else {
            "minecraft:stone"
        }),
    );
}

#[allow(dead_code)]
fn den_middle(length: i32) -> [i32; 3] {
    den_offset(length)
}
