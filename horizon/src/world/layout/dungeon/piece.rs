//! Base of every dungeon piece (Java `DungeonPiece`). Pieces are built in local coordinates with no rotation:
//! x and z count from the box's north-west corner and y = 0 is the dungeon's floor level, so y = -1 is the
//! waterproof layer under the floor. Directions are real world directions.

use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::builder::{Builder, Frame};
use crate::world::layout::canvas::{BBox, Canvas, Nbt, Pos, Probe};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::random::JavaRandom;
use crate::world::layout::{Piece, PieceData};

use super::campaign::{self, Tier, TrapKind};
use super::theme::{Door, Info, RoomRole, Theme};
use super::{entrance, rooms};

/// How far down a floor gets propped up over caves.
const MAX_FOUNDATION: i32 = 16;
/// Doorways between rooms and corridors: 3 wide, 3 high.
pub const DOOR_WIDTH: i32 = 3;
pub const DOOR_HEIGHT: i32 = 3;
/// Chance that a locked chest at Challenge II or higher has a poison needle.
pub const NEEDLE_CHANCE: f32 = 0.35;

/// The kind of piece (Java's piece classes; saved by their piece type names).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Entrance,
    Stair,
    Corridor,
    Antechamber,
    Encounter,
    TrapCorridor,
    Gate,
    Puzzle,
    Champion,
    Boss,
    Vault,
    Secret,
    Reliquary,
}

impl Kind {
    pub const ALL: [Kind; 13] = [
        Kind::Entrance,
        Kind::Stair,
        Kind::Corridor,
        Kind::Antechamber,
        Kind::Encounter,
        Kind::TrapCorridor,
        Kind::Gate,
        Kind::Puzzle,
        Kind::Champion,
        Kind::Boss,
        Kind::Vault,
        Kind::Secret,
        Kind::Reliquary,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Entrance => "dungeon_entrance",
            Kind::Stair => "dungeon_stair",
            Kind::Corridor => "dungeon_corridor",
            Kind::Antechamber => "dungeon_antechamber",
            Kind::Encounter => "dungeon_encounter_room",
            Kind::TrapCorridor => "dungeon_trap_corridor",
            Kind::Gate => "dungeon_gate_room",
            Kind::Puzzle => "dungeon_puzzle_room",
            Kind::Champion => "dungeon_champion_room",
            Kind::Boss => "dungeon_boss_room",
            Kind::Vault => "dungeon_vault",
            Kind::Secret => "dungeon_secret_room",
            Kind::Reliquary => "dungeon_reliquary",
        }
    }
}

/// One dungeon piece: a room, a corridor, the stair or the surface entrance.
#[derive(Clone, Debug, PartialEq)]
pub struct DungeonPiece {
    pub kind: Kind,
    pub info: Info,
    pub bbox: BBox,
    pub seed: i64,
    /// The room's place on the route, or -1 for pieces that aren't rooms.
    pub room_id: i32,
    pub role: Option<RoomRole>,
    /// Inner (air) height of a room; 0 for pieces that aren't rooms.
    pub height: i32,
    pub doors: Vec<Door>,
    /// The ground at the top of the stair (stair and entrance pieces).
    pub top: i32,
    /// A corridor's direction.
    pub axis: Axis,
}

impl DungeonPiece {
    pub fn width(&self) -> i32 {
        self.bbox.max[0] - self.bbox.min[0] + 1
    }

    pub fn depth(&self) -> i32 {
        self.bbox.max[2] - self.bbox.min[2] + 1
    }

    pub fn theme(&self) -> Theme {
        self.info.theme
    }

    pub fn loot(&self, room: &str) -> String {
        self.info.loot(room)
    }

    /// `roomBox`: outer size `width` x `depth` centred on (cx, cz), `height` of air inside.
    pub fn room_box(cx: i32, cz: i32, width: i32, depth: i32, floor_y: i32, height: i32) -> BBox {
        let min_x = cx - (width - 1) / 2;
        let min_z = cz - (depth - 1) / 2;
        BBox::new(
            [min_x, floor_y - 1, min_z],
            [min_x + width - 1, floor_y + height + 2, min_z + depth - 1],
        )
    }

    /// The bricked-up blocks of each hidden doorway, in world coordinates (for a Dwarf's Stonecunning).
    pub fn hidden_doorways(&self) -> Vec<Vec<Pos>> {
        let (w, d) = (self.width(), self.depth());
        let mut out = Vec::new();
        for door in self.doors.iter().filter(|d| d.hidden) {
            let centre = door_centre(&self.bbox, door);
            let mut blocks = Vec::new();
            for t in -DOOR_WIDTH / 2..=DOOR_WIDTH / 2 {
                let (x, z) = match door.side {
                    Dir::North => (centre + t, 1),
                    Dir::South => (centre + t, d - 2),
                    Dir::West => (1, centre + t),
                    _ => (w - 2, centre + t),
                };
                for y in 1..=DOOR_HEIGHT {
                    blocks.push([
                        self.bbox.min[0] + x,
                        self.info.floor_y + y,
                        self.bbox.min[2] + z,
                    ]);
                }
            }
            out.push(blocks);
        }
        out
    }

    pub fn load(kind: &str, f: &PieceData) -> Result<DungeonPiece, String> {
        let kind = Kind::ALL
            .into_iter()
            .find(|k| k.id() == kind)
            .ok_or_else(|| format!("unknown dungeon piece {kind}"))?;
        let doors = parse_doors(f.get_str("Doors")?)?;
        Ok(DungeonPiece {
            kind,
            info: Info {
                start_key: f.get_long("StartKey")?,
                theme: Theme::by_id(f.get_str("Theme")?),
                tier: f.get_int("Tier")?,
                floor_y: f.get_int("FloorY")?,
            },
            bbox: BBox::new(f.get_pos("Min")?, f.get_pos("Max")?),
            seed: f.get_long("Seed")?,
            room_id: f.get_int("RoomId").unwrap_or(-1),
            role: f.get_str("Role").ok().and_then(RoomRole::by_name),
            height: f.get_int("Height")?,
            doors,
            top: f.get_int("Top").unwrap_or(0),
            axis: if f.get_str("Axis").ok() == Some("z") {
                Axis::Z
            } else {
                Axis::X
            },
        })
    }
}

/// The doorway's centre along its wall, local.
pub fn door_centre(bbox: &BBox, door: &Door) -> i32 {
    if door.side.axis() == Axis::Z {
        door.along - bbox.min[0]
    } else {
        door.along - bbox.min[2]
    }
}

fn dir_by_name(name: &str) -> Option<Dir> {
    [Dir::North, Dir::South, Dir::West, Dir::East]
        .into_iter()
        .find(|d| d.name() == name)
}

fn doors_text(doors: &[Door]) -> String {
    doors
        .iter()
        .map(|d| format!("{},{},{}", d.side.name(), d.along, u8::from(d.hidden)))
        .collect::<Vec<_>>()
        .join(";")
}

fn parse_doors(text: &str) -> Result<Vec<Door>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    text.split(';')
        .map(|part| {
            let mut it = part.split(',');
            let side = it.next().and_then(dir_by_name).ok_or("bad door side")?;
            let along = it
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or("bad door position")?;
            let hidden = it.next() == Some("1");
            Ok(Door {
                side,
                along,
                hidden,
            })
        })
        .collect()
}

impl Piece for DungeonPiece {
    fn kind(&self) -> &'static str {
        self.kind.id()
    }

    fn bbox(&self) -> BBox {
        self.bbox
    }

    fn save(&self, out: &mut PieceData) {
        out.long("Seed", self.seed)
            .long("StartKey", self.info.start_key)
            .str("Theme", self.info.theme.id())
            .int("Tier", self.info.tier)
            .int("FloorY", self.info.floor_y)
            .pos("Min", self.bbox.min)
            .pos("Max", self.bbox.max)
            .int("Height", self.height)
            .str("Doors", &doors_text(&self.doors));
        if self.room_id >= 0 {
            out.int("RoomId", self.room_id);
        }
        if let Some(role) = self.role {
            out.str("Role", role.name());
        }
        if matches!(self.kind, Kind::Stair | Kind::Entrance) {
            out.int("Top", self.top);
        }
        if self.kind == Kind::Corridor {
            out.str("Axis", if self.axis == Axis::Z { "z" } else { "x" });
        }
    }

    fn build(&self, c: &mut dyn Canvas) {
        let mut b = DungeonBuilder::new(c, self);
        match self.kind {
            Kind::Entrance => entrance::build(self, &mut b),
            Kind::Stair => rooms::stair(self, &mut b),
            Kind::Corridor => rooms::corridor(self, &mut b),
            Kind::Antechamber => rooms::antechamber(self, &mut b),
            Kind::Encounter => rooms::encounter(self, &mut b),
            Kind::TrapCorridor => rooms::trap_corridor(self, &mut b),
            Kind::Gate => rooms::gate_room(self, &mut b),
            Kind::Puzzle => rooms::puzzle(self, &mut b),
            Kind::Champion => rooms::champion(self, &mut b),
            Kind::Boss => rooms::boss(self, &mut b),
            Kind::Vault => rooms::vault(self, &mut b),
            Kind::Secret => rooms::secret(self, &mut b),
            Kind::Reliquary => rooms::reliquary(self, &mut b),
        }
        b.place_ward();
    }
}

/// One chunk's slice of a dungeon piece (Java `DungeonPiece.Builder`).
pub struct DungeonBuilder<'a> {
    pub b: Builder<'a>,
    /// Draws for theme dressing, kept apart from the layout's random.
    pub dressing: JavaRandom,
    pub theme: Theme,
    bbox: BBox,
    doors: Vec<Door>,
    info: Info,
    room_id: i32,
    role: Option<RoomRole>,
    ward: Option<Pos>,
    spawn_points: Vec<Pos>,
    /// Extra room data handed to the ward (puzzle rooms, class-check gates).
    pub puzzle: Option<Nbt>,
    pub gate: Option<Nbt>,
}

impl<'a> DungeonBuilder<'a> {
    pub fn new(c: &'a mut dyn Canvas, p: &DungeonPiece) -> Self {
        let frame = Frame::World {
            origin: [p.bbox.min[0], p.info.floor_y, p.bbox.min[2]],
        };
        Self {
            b: Builder::new(c, p.seed, frame),
            dressing: JavaRandom::new(p.seed ^ 0x5E_B0C0_FFEE),
            theme: p.info.theme,
            bbox: p.bbox,
            doors: p.doors.clone(),
            info: p.info,
            room_id: p.room_id,
            role: p.role,
            ward: None,
            spawn_points: Vec::new(),
            puzzle: None,
            gate: None,
        }
    }

    pub fn random(&mut self) -> &mut JavaRandom {
        &mut self.b.random
    }

    pub fn pos(&self, x: i32, y: i32, z: i32) -> Pos {
        self.b.pos(x, y, z)
    }

    pub fn contains(&self, pos: Pos) -> bool {
        self.b.canvas.contains(pos)
    }

    pub fn canvas(&mut self) -> &mut dyn Canvas {
        self.b.canvas
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, s: BlockSpec) {
        self.b.set(x, y, z, s);
    }

    pub fn get(&mut self, x: i32, y: i32, z: i32) -> Option<Probe> {
        self.b.get(x, y, z)
    }

    pub fn fill(&mut self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32, s: BlockSpec) {
        self.b.fill(x1, y1, z1, x2, y2, z2, s);
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.b.chance(p)
    }

    pub fn wall(&mut self) -> BlockSpec {
        self.theme.wall(&mut self.b.random)
    }

    pub fn floor(&mut self) -> BlockSpec {
        self.theme.floor(&mut self.b.random)
    }

    pub fn ceiling(&mut self) -> BlockSpec {
        self.theme.ceiling(&mut self.b.random)
    }

    pub fn surface(&mut self) -> BlockSpec {
        self.theme.surface(&mut self.b.random)
    }

    /// Sets the block only where there's air now (in this chunk). Returns true if it placed it.
    pub fn set_if_air(&mut self, x: i32, y: i32, z: i32, s: BlockSpec) -> bool {
        match self.get(x, y, z) {
            Some(p) if p.air => {
                self.set(x, y, z, s);
                true
            }
            _ => false,
        }
    }

    /// Fills the whole box as a room with `height` blocks of air inside.
    pub fn shell(&mut self, height: i32) {
        let w = self.bbox.max[0] - self.bbox.min[0] + 1;
        let d = self.bbox.max[2] - self.bbox.min[2] + 1;
        let t = self.theme;
        for x in 0..w {
            for z in 0..d {
                let ring = x.min(z).min((w - 1 - x).min(d - 1 - z));
                self.foundation(x, z);
                for y in -1..=height + 2 {
                    let state = if y == -1 || y == height + 2 || ring == 0 {
                        t.shell()
                    } else if y == 0 {
                        if ring == 1 {
                            t.trim()
                        } else {
                            t.floor(&mut self.b.random)
                        }
                    } else if ring == 1 || y == height + 1 {
                        if y == 1 && ring == 1 {
                            t.trim()
                        } else if ring > 1 {
                            t.ceiling(&mut self.b.random)
                        } else {
                            t.wall(&mut self.b.random)
                        }
                    } else {
                        AIR
                    };
                    self.set(x, y, z, state);
                }
            }
        }
    }

    /// Props the bottom of the box up with the foundation block wherever there's air or liquid under it.
    pub fn foundation(&mut self, x: i32, z: i32) {
        let f = self.theme.foundation();
        self.b.prop_up(x, -1, z, f, MAX_FOUNDATION, false);
    }

    /// Cuts every door of this piece through both wall layers, framed in trim.
    pub fn doorways(&mut self) {
        for door in self.doors.clone() {
            self.doorway(door);
        }
    }

    pub fn doorway(&mut self, door: Door) {
        let w = self.bbox.max[0] - self.bbox.min[0] + 1;
        let d = self.bbox.max[2] - self.bbox.min[2] + 1;
        let centre = door_centre(&self.bbox, &door);
        let half = DOOR_WIDTH / 2;
        for depth_in in 0..2 {
            for t in -half - 1..=half + 1 {
                let (x, z) = match door.side {
                    Dir::North => (centre + t, depth_in),
                    Dir::South => (centre + t, d - 1 - depth_in),
                    Dir::West => (depth_in, centre + t),
                    _ => (w - 1 - depth_in, centre + t),
                };
                let opening = t.abs() <= half;
                for y in 1..=DOOR_HEIGHT + 1 {
                    if opening && y <= DOOR_HEIGHT {
                        let bricked = door.hidden && depth_in == 1;
                        let s = if bricked {
                            self.theme.secret_wall()
                        } else {
                            AIR
                        };
                        self.set(x, y, z, s);
                    } else if depth_in == 1 {
                        let s = self.theme.door_frame();
                        self.set(x, y, z, s);
                    }
                }
            }
        }
    }

    /// Local (x, z) of the 3 doorway columns of `door`, `depth_in` blocks into the wall.
    pub fn doorway_columns(&self, door: &Door, depth_in: i32) -> Vec<[i32; 2]> {
        let w = self.bbox.max[0] - self.bbox.min[0] + 1;
        let d = self.bbox.max[2] - self.bbox.min[2] + 1;
        let centre = door_centre(&self.bbox, door);
        (-DOOR_WIDTH / 2..=DOOR_WIDTH / 2)
            .map(|t| match door.side {
                Dir::North => [centre + t, depth_in],
                Dir::South => [centre + t, d - 1 - depth_in],
                Dir::West => [depth_in, centre + t],
                _ => [w - 1 - depth_in, centre + t],
            })
            .collect()
    }

    /// One block of a class-gated obstacle at local (x, y, z). Returns its world position either way.
    pub fn obstacle(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        block: &'static str,
        tier: Tier,
        critical: bool,
        group_seed: i64,
    ) -> Pos {
        let pos = self.pos(x, y, z);
        campaign::place_obstacle(self.b.canvas, pos, block, tier, critical, group_seed);
        pos
    }

    /// Where the room's ward goes (local); placed after the build.
    pub fn ward(&mut self, x: i32, y: i32, z: i32) {
        self.ward = Some(self.pos(x, y, z));
    }

    /// A spot encounter monsters can appear at (feet position, local).
    pub fn spawn_point(&mut self, x: i32, y: i32, z: i32) {
        let p = self.pos(x, y, z);
        self.spawn_points.push(p);
    }

    pub fn place_ward(&mut self) {
        let Some(ward) = self.ward else { return };
        if !self.contains(ward) {
            return;
        }
        self.b.set_world(ward, BlockSpec::new("dndclasses:dungeon_ward"));
        let mut nbt = campaign::ward(
            self.info.start_key,
            self.room_id,
            self.role,
            self.bbox,
            &self.spawn_points,
            self.gate.as_ref(),
            self.puzzle.as_ref(),
        );
        // campaign: the dungeon's theme, tier and floor, so the ward can register its dungeon without the whole
        // plan (`dungeon::registry` builds the dungeon up from its wards' rooms).
        nbt.put("Theme", Nbt::str(self.info.theme.id()));
        nbt.put("Tier", Nbt::Int(self.info.tier));
        nbt.put("FloorY", Nbt::Int(self.info.floor_y));
        self.b.canvas.block_entity(ward, nbt);
    }

    /// A pillar of the theme's pillar block from the floor to the ceiling, capped with accent.
    pub fn column(&mut self, x: i32, z: i32, top: i32) {
        let t = self.theme;
        self.set(x, 1, z, t.trim());
        for y in 2..top {
            self.set(x, y, z, BlockSpec::new(t.pillar()));
        }
        self.set(x, top, z, t.accent());
    }

    pub fn light(&mut self, x: i32, y: i32, z: i32, hanging: bool) {
        let s = self.theme.light(hanging);
        self.set(x, y, z, s);
    }

    /// A chest filled from a loot table when first opened, or now and then a mimic holding that loot; from
    /// Challenge II some get a poison needle under them.
    pub fn chest(&mut self, x: i32, y: i32, z: i32, facing: Dir, table: &str) {
        let mimic_chance = if self.theme == Theme::DwarvenRuin {
            0.15
        } else {
            0.08
        };
        if self.chance(mimic_chance) {
            self.b.mimic(x, y, z, facing, table);
            return;
        }
        self.b.chest(x, y, z, facing, table);
        if self.info.tier >= 2 && self.chance(NEEDLE_CHANCE) {
            self.needle(x, y, z);
        }
    }

    /// A real chest, never a mimic and never needle-trapped.
    pub fn plain_chest(&mut self, x: i32, y: i32, z: i32, facing: Dir, table: &str) {
        self.b.chest(x, y, z, facing, table);
    }

    /// A poison needle under the chest at local (x, y, z) (Java `TrapCorridorPiece.needle`).
    pub fn needle(&mut self, x: i32, y: i32, z: i32) {
        let pos = self.pos(x, y - 1, z);
        let chest = self.pos(x, y, z);
        self.trap(pos, TrapKind::Needle, &[chest], &[], None, Dir::North);
    }

    pub fn trap(
        &mut self,
        pos: Pos,
        kind: TrapKind,
        linked: &[Pos],
        crumbles: &[Pos],
        ladder: Option<Pos>,
        facing: Dir,
    ) {
        campaign::trap_trigger(
            self.b.canvas,
            pos,
            kind,
            self.info.start_key,
            self.info.tier,
            linked,
            crumbles,
            ladder,
            facing,
        );
    }

    /// The vault's Hoard Coffer, tied to this dungeon.
    pub fn hoard_coffer(&mut self, x: i32, y: i32, z: i32, facing: Dir) {
        let facing = if facing.axis() == Axis::Y {
            Dir::North
        } else {
            facing
        };
        self.set(
            x,
            y,
            z,
            BlockSpec::new("dndclasses:hoard_coffer").facing(facing),
        );
        let pos = self.pos(x, y, z);
        if self.contains(pos) {
            let nbt = campaign::hoard_coffer(self.info.start_key);
            self.b.canvas.block_entity(pos, nbt);
        }
    }

    /// Shell, doorways and a ward under the middle of the floor: the start of every room.
    pub fn room(&mut self, p: &DungeonPiece) {
        self.shell(p.height);
        self.doorways();
        self.ward(p.width() / 2, -1, p.depth() / 2);
    }
}
