//! One chunk's slice of a piece being built (Java `ModPiece.Builder`), in the piece's local coordinates.
//! A [`Frame`] maps local positions, directions and block states to the world the way the Java piece bases do:
//! [`Frame::World`] (offset only), [`Frame::Oriented`] (`OrientedPiece`: written facing south, turned round a
//! centre) and [`Frame::Facing`] (`FacingPiece`: vanilla `StructurePiece` orientation inside its box).
//! Everything outside the chunk is skipped, but every random is drawn either way.

use super::block::{AIR, BlockSpec, joins_neighbours};
use super::canvas::{BBox, Canvas, Nbt, Pos, Probe, add};
use super::dir::{Dir, Mirror, Rotation};
use super::place::{self, Layer};
use super::random::JavaRandom;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// Local x/y/z are offsets from `origin`; states are unchanged.
    World { origin: Pos },
    /// Local (a, y, b) written as if the front faced south, turned round `center` to face the real front.
    Oriented { center: Pos, rotation: Rotation },
    /// [`Frame::Oriented`] mirrored across the front-back axis first (Java `DuergarPiece`): local a flips to -a,
    /// and states and directions are mirrored east-west before they're turned.
    Mirrored { center: Pos, rotation: Rotation },
    /// Vanilla `StructurePiece` orientation: x across the front, z from the front edge, y up from the box's
    /// floor; states written facing north.
    Facing { bbox: BBox, facing: Dir },
}

impl Frame {
    pub fn oriented(center: Pos, front: Dir) -> Self {
        Frame::Oriented {
            center,
            rotation: Rotation::from_south(front),
        }
    }

    /// `StructurePiece.setOrientation`: the mirror and rotation a facing piece applies to states.
    pub fn facing_transform(facing: Dir) -> (Mirror, Rotation) {
        match facing {
            Dir::South => (Mirror::LeftRight, Rotation::None),
            Dir::West => (Mirror::LeftRight, Rotation::Cw90),
            Dir::East => (Mirror::None, Rotation::Cw90),
            _ => (Mirror::None, Rotation::None),
        }
    }

    /// The world position of local x/y/z.
    pub fn pos(&self, x: i32, y: i32, z: i32) -> Pos {
        match *self {
            Frame::World { origin } => add(origin, [x, y, z]),
            Frame::Oriented { center, rotation } => add(center, rotation.rotate_pos([x, y, z])),
            Frame::Mirrored { center, rotation } => add(center, rotation.rotate_pos([-x, y, z])),
            Frame::Facing { bbox, facing } => {
                let wx = match facing {
                    Dir::North | Dir::South => bbox.min[0] + x,
                    Dir::West => bbox.max[0] - z,
                    _ => bbox.min[0] + z,
                };
                let wz = match facing {
                    Dir::North => bbox.max[2] - z,
                    Dir::South => bbox.min[2] + z,
                    _ => bbox.min[2] + x,
                };
                [wx, bbox.min[1] + y, wz]
            }
        }
    }

    /// Turns a local direction into the real one.
    pub fn dir(&self, local: Dir) -> Dir {
        match *self {
            Frame::World { .. } => local,
            Frame::Oriented { rotation, .. } => rotation.rotate(local),
            Frame::Mirrored { rotation, .. } => rotation.rotate(Mirror::FrontBack.apply(local)),
            Frame::Facing { facing, .. } => {
                if matches!(local, Dir::Up | Dir::Down) {
                    return local;
                }
                let (mirror, rotation) = Self::facing_transform(facing);
                rotation.rotate(mirror.apply(local))
            }
        }
    }

    /// Turns a state written in local terms into the world's.
    pub fn state(&self, b: BlockSpec) -> BlockSpec {
        match *self {
            Frame::World { .. } => b,
            Frame::Oriented { rotation, .. } => b.rotated(rotation),
            Frame::Mirrored { rotation, .. } => b.mirrored(Mirror::FrontBack).rotated(rotation),
            Frame::Facing { facing, .. } => {
                let (mirror, rotation) = Self::facing_transform(facing);
                b.mirrored(mirror).rotated(rotation)
            }
        }
    }

    /// The world box spanning two local corners.
    pub fn bbox(&self, a: [i32; 3], b: [i32; 3]) -> BBox {
        BBox::corners(self.pos(a[0], a[1], a[2]), self.pos(b[0], b[1], b[2]))
    }
}

/// `FacingPiece.boxFrom`: a box of local size whose front edge is centred on `front` (local
/// (width / 2, 0, 0) lands there).
pub fn box_from(front: Pos, facing: Dir, width: i32, height: i32, depth: i32) -> BBox {
    let along_z = matches!(facing, Dir::North | Dir::South);
    let size_x = if along_z { width } else { depth };
    let size_z = if along_z { depth } else { width };
    let (lx, lz) = match facing {
        Dir::North => (width / 2, size_z - 1),
        Dir::South => (width / 2, 0),
        Dir::West => (size_x - 1, width / 2),
        _ => (0, width / 2),
    };
    let min_x = front[0] - lx;
    let min_z = front[2] - lz;
    BBox::new(
        [min_x, front[1], min_z],
        [
            min_x + size_x - 1,
            front[1] + height - 1,
            min_z + size_z - 1,
        ],
    )
}

pub struct Builder<'a> {
    pub canvas: &'a mut dyn Canvas,
    pub random: JavaRandom,
    pub frame: Frame,
}

impl<'a> Builder<'a> {
    /// A builder on the piece's own seed (Java `Random.create(seed)`).
    pub fn new(canvas: &'a mut dyn Canvas, seed: i64, frame: Frame) -> Self {
        Self {
            canvas,
            random: JavaRandom::new(seed),
            frame,
        }
    }

    pub fn pos(&self, x: i32, y: i32, z: i32) -> Pos {
        self.frame.pos(x, y, z)
    }

    pub fn dir(&self, local: Dir) -> Dir {
        self.frame.dir(local)
    }

    pub fn in_chunk(&self, x: i32, y: i32, z: i32) -> bool {
        self.canvas.contains(self.pos(x, y, z))
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.random.next_float() < p
    }

    pub fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        self.random.pick(options)
    }

    pub fn next_int(&mut self, bound: i32) -> i32 {
        self.random.next_int_bound(bound)
    }

    pub fn next_float(&mut self) -> f32 {
        self.random.next_float()
    }

    pub fn next_bool(&mut self) -> bool {
        self.random.next_boolean()
    }

    pub fn next_long(&mut self) -> i64 {
        self.random.next_long()
    }

    /// Writes a state given in local terms at local x/y/z.
    pub fn set(&mut self, x: i32, y: i32, z: i32, state: BlockSpec) {
        let pos = self.pos(x, y, z);
        let state = self.frame.state(state);
        let _ = joins_neighbours(&state); // TODO(horizon-api): mark for post-processing (see GAPS.md).
        self.canvas.set(pos, state);
    }

    /// Writes a state at a world position, unturned.
    pub fn set_world(&mut self, pos: Pos, state: BlockSpec) {
        self.canvas.set(pos, state);
    }

    pub fn fill(&mut self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32, state: BlockSpec) {
        for y in y1.min(y2)..=y1.max(y2) {
            for x in x1.min(x2)..=x1.max(x2) {
                for z in z1.min(z2)..=z1.max(z2) {
                    self.set(x, y, z, state);
                }
            }
        }
    }

    pub fn air(&mut self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32) {
        self.fill(x1, y1, z1, x2, y2, z2, AIR);
    }

    /// What's at local x/y/z, or `None` outside this chunk.
    pub fn get(&mut self, x: i32, y: i32, z: i32) -> Option<Probe> {
        let pos = self.pos(x, y, z);
        self.canvas.probe(pos)
    }

    /// Props local x/z up with `fill` from below y down to solid ground, through air, liquids and replaceable
    /// blocks (and leaves, if `through_leaves`), at most `max` blocks. Returns how many blocks it placed when
    /// it reached ground, -1 if it didn't, or 0 if the column isn't in this chunk.
    pub fn prop_up(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        fill: BlockSpec,
        max: i32,
        through_leaves: bool,
    ) -> i32 {
        let mut pos = self.pos(x, y - 1, z);
        if !self.canvas.contains(pos) {
            return 0;
        }
        let bottom = self.canvas.min_y();
        let mut i = 0;
        while i < max && pos[1] > bottom {
            match self.canvas.probe(pos) {
                Some(p) if p.soft() || (through_leaves && p.leaves) => {}
                _ => return i,
            }
            self.canvas.set(pos, fill);
            pos[1] -= 1;
            i += 1;
        }
        -1
    }

    /// A chest or barrel (state in local terms) filled from `table` when first opened.
    pub fn container(&mut self, x: i32, y: i32, z: i32, state: BlockSpec, table: &str) {
        let seed = self.random.next_long();
        let pos = self.pos(x, y, z);
        let state = self.frame.state(state);
        place::container(self.canvas, pos, state, table, seed);
    }

    pub fn chest(&mut self, x: i32, y: i32, z: i32, facing: Dir, table: &str) {
        self.container(
            x,
            y,
            z,
            BlockSpec::new("minecraft:chest").facing(facing),
            table,
        );
    }

    pub fn barrel(&mut self, x: i32, y: i32, z: i32, facing: Dir, table: &str) {
        self.container(
            x,
            y,
            z,
            BlockSpec::new("minecraft:barrel").facing(facing),
            table,
        );
    }

    /// A mimic sitting where a chest would be, holding that chest's loot.
    pub fn mimic(&mut self, x: i32, y: i32, z: i32, facing: Dir, table: &str) {
        self.set(x, y, z, AIR);
        let pos = self.pos(x, y, z);
        let yaw = self.dir(facing).yaw();
        let mut nbt = place::mob_nbt("dndclasses:mimic", pos, yaw, true);
        if let Nbt::Compound(entries) = &mut nbt {
            entries.retain(|(k, _)| k != "horizon:finalize");
        }
        // TODO(merge): entities — MimicEntity reads its loot table and rest yaw from this attachment.
        place::attach(
            &mut nbt,
            "mimic",
            Nbt::compound()
                .with("loot", Nbt::str(table))
                .with("rest_yaw", Nbt::Float(yaw)),
        );
        place::spawn(self.canvas, pos, nbt);
    }

    /// A wall banner (facing in local terms) with patterns, bottom layer first.
    pub fn banner(&mut self, x: i32, y: i32, z: i32, facing: Dir, color: &str, layers: &[Layer]) {
        self.set(
            x,
            y,
            z,
            BlockSpec::new(place::dyed(color, "wall_banner")).facing(facing),
        );
        if !layers.is_empty() {
            self.patterns(x, y, z, layers);
        }
    }

    pub fn patterns(&mut self, x: i32, y: i32, z: i32, layers: &[Layer]) {
        let pos = self.pos(x, y, z);
        place::patterns(self.canvas, pos, layers);
    }

    /// A bed with its foot at x/y/z and its head one block towards `facing` (local; Java `ModPiece.bed`).
    pub fn bed(&mut self, x: i32, y: i32, z: i32, facing: Dir, color: &str) {
        let b = BlockSpec::new(place::dyed(color, "bed")).facing(facing);
        self.set(x, y, z, b.with("part", "foot"));
        self.set(x + facing.dx(), y, z - facing.dz(), b.with("part", "head"));
    }

    /// A beehive dripping with honey, with a few bees living in it.
    pub fn beehive(&mut self, x: i32, y: i32, z: i32, facing: Dir, bees: i32) {
        self.set(
            x,
            y,
            z,
            BlockSpec::new("minecraft:beehive")
                .facing(facing)
                .int("honey_level", 5),
        );
        let ticks: Vec<i32> = (0..bees).map(|_| self.random.next_int_bound(599)).collect();
        let pos = self.pos(x, y, z);
        if self.canvas.contains(pos) {
            let list = ticks
                .iter()
                .map(|t| {
                    Nbt::compound()
                        .with(
                            "entity_data",
                            Nbt::compound().with("id", Nbt::str("minecraft:bee")),
                        )
                        .with("min_ticks_in_hive", Nbt::Int(0))
                        .with("ticks_in_hive", Nbt::Int(*t))
                })
                .collect();
            self.canvas.block_entity(
                pos,
                Nbt::compound()
                    .with("id", Nbt::str("minecraft:beehive"))
                    .with("bees", Nbt::List(list)),
            );
        }
    }

    /// An item frame on the face of the block behind it, holding `item` (an item id, or full item NBT).
    pub fn item_frame(&mut self, x: i32, y: i32, z: i32, facing: Dir, item: Nbt) {
        let pos = self.pos(x, y, z);
        if !self.canvas.contains(pos) {
            return;
        }
        let d = self.dir(facing);
        let facing_id = match d {
            Dir::Down => 0,
            Dir::Up => 1,
            Dir::North => 2,
            Dir::South => 3,
            Dir::West => 4,
            Dir::East => 5,
        };
        let nbt = Nbt::compound()
            .with("id", Nbt::str("minecraft:item_frame"))
            .with(
                "Pos",
                Nbt::List(vec![
                    Nbt::Double(f64::from(pos[0]) + 0.5),
                    Nbt::Double(f64::from(pos[1]) + 0.5),
                    Nbt::Double(f64::from(pos[2]) + 0.5),
                ]),
            )
            .with("block_pos", Nbt::pos(pos))
            .with("Facing", Nbt::Byte(facing_id))
            .with("Item", item);
        self.canvas.entity(nbt);
    }

    /// An armour stand wearing the given pieces (item ids: head, chest, legs, feet; "" for none).
    pub fn armor_stand(&mut self, x: i32, y: i32, z: i32, facing: Dir, armor: &[&str]) {
        let pos = self.pos(x, y, z);
        if !self.canvas.contains(pos) {
            return;
        }
        let slots = ["head", "chest", "legs", "feet"];
        let mut equipment = Nbt::compound();
        for (slot, item) in slots.iter().zip(armor) {
            if !item.is_empty() {
                equipment.put(slot, item_stack(item, 1));
            }
        }
        let nbt = Nbt::compound()
            .with("id", Nbt::str("minecraft:armor_stand"))
            .with(
                "Pos",
                Nbt::List(vec![
                    Nbt::Double(f64::from(pos[0]) + 0.5),
                    Nbt::Double(f64::from(pos[1])),
                    Nbt::Double(f64::from(pos[2]) + 0.5),
                ]),
            )
            .with(
                "Rotation",
                Nbt::List(vec![Nbt::Float(self.dir(facing).yaw()), Nbt::Float(0.0)]),
            )
            .with("equipment", equipment);
        self.canvas.entity(nbt);
    }

    /// A mob of `id` living at local x/y/z, facing a random way (drawn whether or not it's in this chunk).
    /// `setup` edits its saved NBT (attachments, tags) before it's queued.
    pub fn npc(&mut self, x: i32, y: i32, z: i32, id: &str, setup: impl FnOnce(&mut Nbt)) {
        let yaw = self.random.next_float() * 360.0;
        let pos = self.pos(x, y, z);
        if !self.canvas.contains(pos) {
            return;
        }
        let mut nbt = place::mob_nbt(id, pos, yaw, false);
        setup(&mut nbt);
        self.canvas.entity(nbt);
    }
}

/// An item stack's saved NBT (26.3: `{id, count}`).
pub fn item_stack(id: &str, count: i32) -> Nbt {
    Nbt::compound()
        .with("id", Nbt::str(id))
        .with("count", Nbt::Int(count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facing_frame_matches_vanilla_offsets() {
        let bbox = BBox::new([0, 64, 0], [4, 70, 9]);
        let north = Frame::Facing {
            bbox,
            facing: Dir::North,
        };
        assert_eq!(north.pos(0, 0, 0), [0, 64, 9]);
        let east = Frame::Facing {
            bbox: BBox::new([0, 64, 0], [9, 70, 4]),
            facing: Dir::East,
        };
        assert_eq!(east.pos(1, 0, 2), [2, 64, 1]);
        // A state written facing north turns to the piece's facing.
        assert_eq!(east.dir(Dir::North), Dir::East);
        let south = Frame::Facing {
            bbox,
            facing: Dir::South,
        };
        assert_eq!(south.dir(Dir::North), Dir::South);
    }

    #[test]
    fn box_from_centres_the_front() {
        let b = box_from([10, 64, 10], Dir::South, 5, 4, 7);
        let f = Frame::Facing {
            bbox: b,
            facing: Dir::South,
        };
        assert_eq!(f.pos(2, 0, 0), [10, 64, 10]);
        let b = box_from([10, 64, 10], Dir::West, 5, 4, 7);
        let f = Frame::Facing {
            bbox: b,
            facing: Dir::West,
        };
        assert_eq!(f.pos(2, 0, 0), [10, 64, 10]);
    }

    #[test]
    fn oriented_frame_turns_round_centre() {
        let f = Frame::oriented([0, 0, 0], Dir::North);
        assert_eq!(f.pos(0, 0, 3), [0, 0, -3]);
        assert_eq!(f.dir(Dir::South), Dir::North);
    }
}
