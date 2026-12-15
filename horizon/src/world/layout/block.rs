//! Block states as the layout code writes them: a canonical block id and up to six properties, all static
//! strings, so a state is a small `Copy` value the Horizon side resolves (and caches) once per chunk.
//! The shared shapes of the Java `PieceBlocks` live here too.

use super::dir::{Axis, Dir, Mirror, Rotation};

const MAX_PROPS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockSpec {
    pub name: &'static str,
    props: [(&'static str, &'static str); MAX_PROPS],
    len: u8,
}

impl std::fmt::Debug for BlockSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)?;
        if self.len > 0 {
            f.write_str("[")?;
            for (i, (k, v)) in self.props().iter().enumerate() {
                if i > 0 {
                    f.write_str(",")?;
                }
                write!(f, "{k}={v}")?;
            }
            f.write_str("]")?;
        }
        Ok(())
    }
}

/// Static strings for the small ints block properties take (rotation 0-15, levels, ages, ...).
pub const INTS: [&str; 16] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
];

pub fn int_str(i: i32) -> &'static str {
    INTS[i.clamp(0, 15) as usize]
}

pub fn bool_str(b: bool) -> &'static str {
    if b { "true" } else { "false" }
}

impl BlockSpec {
    /// The default state of `name` (a full id, `minecraft:stone` or `dndclasses:patchwork_hide`).
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            props: [("", ""); MAX_PROPS],
            len: 0,
        }
    }

    /// This state with property `key` set to `value` (replacing an earlier value).
    pub const fn with(mut self, key: &'static str, value: &'static str) -> Self {
        let mut i = 0;
        while i < self.len as usize {
            if const_eq(self.props[i].0, key) {
                self.props[i].1 = value;
                return self;
            }
            i += 1;
        }
        assert!((self.len as usize) < MAX_PROPS, "too many block properties");
        self.props[self.len as usize] = (key, value);
        self.len += 1;
        self
    }

    pub fn props(&self) -> &[(&'static str, &'static str)] {
        &self.props[..self.len as usize]
    }

    pub fn prop(&self, key: &str) -> Option<&'static str> {
        self.props()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
    }

    pub fn is(&self, name: &str) -> bool {
        self.name == name
    }

    pub fn facing(self, d: Dir) -> Self {
        self.with("facing", d.name())
    }

    pub fn axis(self, a: Axis) -> Self {
        self.with("axis", a.name())
    }

    pub fn flag(self, key: &'static str, on: bool) -> Self {
        self.with(key, bool_str(on))
    }

    pub fn int(self, key: &'static str, value: i32) -> Self {
        self.with(key, int_str(value))
    }

    /// `BlockState.mirror`: flips every directional property this state has.
    pub fn mirrored(self, mirror: Mirror) -> Self {
        if mirror == Mirror::None || self.len == 0 {
            return self;
        }
        let mut out = BlockSpec::new(self.name);
        let is_door = self.name.ends_with("_door");
        for &(k, v) in self.props() {
            match k {
                "facing" => {
                    out = out.with(k, dir_named(v).map(|d| mirror.apply(d).name()).unwrap_or(v))
                }
                "rotation" => {
                    let r: i32 = v.parse().unwrap_or(0);
                    out = out.with(k, int_str(mirror.apply16(r)));
                }
                "north" | "south" | "east" | "west" => {
                    let side = mirror.apply(dir_named(k).expect("side name"));
                    out = out.with(side.name(), v);
                }
                "hinge" if is_door => out = out.with(k, if v == "left" { "right" } else { "left" }),
                "shape" => out = out.with(k, flip_shape(v)),
                _ => out = out.with(k, v),
            }
        }
        out
    }

    /// `BlockState.rotate`: turns every directional property this state has.
    pub fn rotated(self, rotation: Rotation) -> Self {
        if rotation == Rotation::None || self.len == 0 {
            return self;
        }
        let mut out = BlockSpec::new(self.name);
        // Connection flags (fences, panes, walls) move round with the turn.
        let mut sides: [(Dir, Option<&'static str>); 4] = [
            (Dir::North, None),
            (Dir::East, None),
            (Dir::South, None),
            (Dir::West, None),
        ];
        for &(k, v) in self.props() {
            match k {
                "facing" => {
                    let turned = dir_named(v).map(|d| rotation.rotate(d).name()).unwrap_or(v);
                    out = out.with(k, turned);
                }
                "axis" if v != "y" && rotation != Rotation::Cw180 => {
                    out = out.with(k, if v == "x" { "z" } else { "x" });
                }
                "rotation" => {
                    let r: i32 = v.parse().unwrap_or(0);
                    out = out.with(k, int_str(rotation.rotate16(r)));
                }
                // Straight rails turn their shape a quarter at a time.
                "shape" if self.name.ends_with("rail") && rotation != Rotation::Cw180 => {
                    let turned = match v {
                        "east_west" => "north_south",
                        "north_south" => "east_west",
                        other => other,
                    };
                    out = out.with(k, turned);
                }
                "north" | "east" | "south" | "west" => {
                    let side = dir_named(k).expect("side name");
                    let slot = sides.iter_mut().find(|(d, _)| *d == rotation.rotate(side));
                    if let Some(slot) = slot {
                        slot.1 = Some(v);
                    }
                }
                _ => out = out.with(k, v),
            }
        }
        for (d, v) in sides {
            if let Some(v) = v {
                out = out.with(d.name(), v);
            }
        }
        out
    }
}

/// Stairs' corner shapes swap left and right in a mirror.
fn flip_shape(v: &'static str) -> &'static str {
    match v {
        "inner_left" => "inner_right",
        "inner_right" => "inner_left",
        "outer_left" => "outer_right",
        "outer_right" => "outer_left",
        other => other,
    }
}

fn dir_named(name: &str) -> Option<Dir> {
    Some(match name {
        "north" => Dir::North,
        "south" => Dir::South,
        "east" => Dir::East,
        "west" => Dir::West,
        "up" => Dir::Up,
        "down" => Dir::Down,
        _ => return None,
    })
}

const fn const_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub const AIR: BlockSpec = BlockSpec::new("minecraft:air");

/// A log or other pillar along `axis`.
pub fn pillar(name: &'static str, axis: Axis) -> BlockSpec {
    BlockSpec::new(name).axis(axis)
}

pub fn stairs(name: &'static str, facing: Dir, upside_down: bool) -> BlockSpec {
    BlockSpec::new(name)
        .facing(facing)
        .with("half", if upside_down { "top" } else { "bottom" })
}

pub fn slab(name: &'static str, top: bool) -> BlockSpec {
    BlockSpec::new(name).with("type", if top { "top" } else { "bottom" })
}

/// One half of a closed door facing `facing`.
pub fn door(name: &'static str, facing: Dir, upper: bool) -> BlockSpec {
    BlockSpec::new(name)
        .facing(facing)
        .with("half", if upper { "upper" } else { "lower" })
}

/// A closed trapdoor facing `facing`, in the top or bottom half of its block.
pub fn trapdoor(name: &'static str, facing: Dir, top: bool) -> BlockSpec {
    BlockSpec::new(name)
        .facing(facing)
        .with("half", if top { "top" } else { "bottom" })
}

/// Leaves that never decay.
pub fn leaves(name: &'static str) -> BlockSpec {
    BlockSpec::new(name).flag("persistent", true)
}

pub fn lantern(hanging: bool) -> BlockSpec {
    BlockSpec::new("minecraft:lantern").flag("hanging", hanging)
}

pub fn soul_lantern(hanging: bool) -> BlockSpec {
    BlockSpec::new("minecraft:soul_lantern").flag("hanging", hanging)
}

/// A family of building blocks (the Java `BlockFamily`): its base and shape ids ("" where it has none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Family {
    pub base: &'static str,
    pub stairs: &'static str,
    pub slab: &'static str,
    pub wall: &'static str,
    pub pillar: &'static str,
    pub fence: &'static str,
    pub fence_gate: &'static str,
    pub door: &'static str,
    pub trapdoor: &'static str,
    /// The base lies along an axis, like a log.
    pub axis_base: bool,
}

impl Family {
    pub fn base(&self) -> BlockSpec {
        BlockSpec::new(self.base)
    }
    pub fn stairs(&self, facing: Dir, upside_down: bool) -> BlockSpec {
        stairs(self.stairs, facing, upside_down)
    }
    pub fn slab(&self, top: bool) -> BlockSpec {
        slab(self.slab, top)
    }
    pub fn wall(&self) -> BlockSpec {
        BlockSpec::new(self.wall)
    }
    /// Its pillar shape along `axis`, or the base if that lies on an axis (Java `PieceBlocks.pillar(family)`).
    pub fn pillar(&self, axis: Axis) -> BlockSpec {
        pillar(
            if self.pillar.is_empty() {
                self.base
            } else {
                self.pillar
            },
            axis,
        )
    }
    pub fn fence(&self) -> BlockSpec {
        BlockSpec::new(self.fence)
    }
    pub fn door(&self, facing: Dir, upper: bool) -> BlockSpec {
        door(self.door, facing, upper)
    }
    pub fn trapdoor(&self, facing: Dir, top: bool) -> BlockSpec {
        trapdoor(self.trapdoor, facing, top)
    }
    /// Every id the family registers.
    pub fn ids(&self) -> impl Iterator<Item = &'static str> {
        [
            self.base,
            self.stairs,
            self.slab,
            self.wall,
            self.pillar,
            self.fence,
            self.fence_gate,
            self.door,
            self.trapdoor,
        ]
        .into_iter()
        .filter(|id| !id.is_empty())
    }
}

/// The mod's chest loot table `dndclasses:chests/<name>`.
pub fn loot(name: &str) -> String {
    format!("{}:chests/{name}", crate::core::MOD_ID)
}

/// Shapes that join up with their neighbours once a chunk is finished (Java `PieceBlocks.joinsNeighbours`).
pub fn joins_neighbours(b: &BlockSpec) -> bool {
    let n = b.name;
    n.ends_with("_fence")
        || n.ends_with("_pane")
        || n == "minecraft:glass_pane"
        || n.ends_with("_stairs")
        || n.ends_with("_wall")
        || n.ends_with("_bars")
        || n.ends_with("chain")
        || n.starts_with("dndclasses:tavern_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_replaces_and_rotates() {
        let b = BlockSpec::new("minecraft:oak_stairs")
            .facing(Dir::North)
            .facing(Dir::East);
        assert_eq!(b.prop("facing"), Some("east"));
        assert_eq!(b.props().len(), 1);
        assert_eq!(b.rotated(Rotation::Cw90).prop("facing"), Some("south"));
        let log = pillar("minecraft:oak_log", Axis::X);
        assert_eq!(log.rotated(Rotation::Ccw90).prop("axis"), Some("z"));
        let fence = BlockSpec::new("minecraft:oak_fence").flag("north", true);
        assert_eq!(fence.rotated(Rotation::Cw90).prop("east"), Some("true"));
    }
}
