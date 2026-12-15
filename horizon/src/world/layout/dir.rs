//! Directions, axes and rotations as Minecraft numbers them.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub fn name(self) -> &'static str {
        match self {
            Axis::X => "x",
            Axis::Y => "y",
            Axis::Z => "z",
        }
    }
}

impl Dir {
    /// In `Direction.fromHorizontal` order: south, west, north, east.
    pub const HORIZONTAL: [Dir; 4] = [Dir::South, Dir::West, Dir::North, Dir::East];

    /// `Direction.fromHorizontal(i)` (any int, taken mod 4 as Java's `Math.abs(i % 4)`).
    pub fn from_horizontal(i: i32) -> Dir {
        Self::HORIZONTAL[(i % 4).unsigned_abs() as usize]
    }

    /// `getHorizontal()`: south 0, west 1, north 2, east 3; -1 for up and down.
    pub fn horizontal(self) -> i32 {
        match self {
            Dir::South => 0,
            Dir::West => 1,
            Dir::North => 2,
            Dir::East => 3,
            _ => -1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Dir::Down => "down",
            Dir::Up => "up",
            Dir::North => "north",
            Dir::South => "south",
            Dir::West => "west",
            Dir::East => "east",
        }
    }

    pub fn offset(self) -> [i32; 3] {
        match self {
            Dir::Down => [0, -1, 0],
            Dir::Up => [0, 1, 0],
            Dir::North => [0, 0, -1],
            Dir::South => [0, 0, 1],
            Dir::West => [-1, 0, 0],
            Dir::East => [1, 0, 0],
        }
    }

    pub fn dx(self) -> i32 {
        self.offset()[0]
    }

    pub fn dz(self) -> i32 {
        self.offset()[2]
    }

    pub fn opposite(self) -> Dir {
        match self {
            Dir::Down => Dir::Up,
            Dir::Up => Dir::Down,
            Dir::North => Dir::South,
            Dir::South => Dir::North,
            Dir::West => Dir::East,
            Dir::East => Dir::West,
        }
    }

    /// `rotateYClockwise`.
    pub fn cw(self) -> Dir {
        match self {
            Dir::North => Dir::East,
            Dir::East => Dir::South,
            Dir::South => Dir::West,
            Dir::West => Dir::North,
            d => d,
        }
    }

    /// `rotateYCounterclockwise`.
    pub fn ccw(self) -> Dir {
        match self {
            Dir::North => Dir::West,
            Dir::West => Dir::South,
            Dir::South => Dir::East,
            Dir::East => Dir::North,
            d => d,
        }
    }

    pub fn axis(self) -> Axis {
        match self {
            Dir::Down | Dir::Up => Axis::Y,
            Dir::North | Dir::South => Axis::Z,
            Dir::West | Dir::East => Axis::X,
        }
    }

    /// `asRotation()`: the yaw looking this way (south 0, west 90, north 180, east 270).
    pub fn yaw(self) -> f32 {
        (self.horizontal().max(0) * 90) as f32
    }

    /// `RotationPropertyHelper.fromDirection`: the 16-step rotation of a standing sign or banner facing this way.
    pub fn rotation16(self) -> i32 {
        self.horizontal().max(0) * 4
    }
}

/// `BlockRotation`: quarter turns clockwise seen from above.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rotation {
    None,
    Cw90,
    Cw180,
    Ccw90,
}

impl Rotation {
    pub const ALL: [Rotation; 4] = [
        Rotation::None,
        Rotation::Cw90,
        Rotation::Cw180,
        Rotation::Ccw90,
    ];

    pub fn rotate(self, d: Dir) -> Dir {
        match self {
            Rotation::None => d,
            Rotation::Cw90 => d.cw(),
            Rotation::Cw180 => d.cw().cw(),
            Rotation::Ccw90 => d.ccw(),
        }
    }

    /// `BlockPos.rotate(rotation)` round the origin.
    pub fn rotate_pos(self, [x, y, z]: [i32; 3]) -> [i32; 3] {
        match self {
            Rotation::None => [x, y, z],
            Rotation::Cw90 => [-z, y, x],
            Rotation::Cw180 => [-x, y, -z],
            Rotation::Ccw90 => [z, y, -x],
        }
    }

    /// Turns a 16-step rotation (skulls, standing banners) the same way.
    pub fn rotate16(self, r: i32) -> i32 {
        let quarter = match self {
            Rotation::None => 0,
            Rotation::Cw90 => 4,
            Rotation::Cw180 => 8,
            Rotation::Ccw90 => 12,
        };
        (r + quarter).rem_euclid(16)
    }

    /// The rotation that turns south into `front` (`OrientedPiece.rotation`).
    pub fn from_south(front: Dir) -> Rotation {
        Self::ALL
            .into_iter()
            .find(|r| r.rotate(Dir::South) == front)
            .unwrap_or(Rotation::None)
    }
}

/// `BlockMirror`: `LeftRight` swaps north and south, `FrontBack` east and west.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mirror {
    None,
    LeftRight,
    FrontBack,
}

impl Mirror {
    pub fn apply(self, d: Dir) -> Dir {
        match (self, d) {
            (Mirror::LeftRight, Dir::North | Dir::South)
            | (Mirror::FrontBack, Dir::East | Dir::West) => d.opposite(),
            _ => d,
        }
    }

    /// `BlockMirror.mirror(rotation, 16)`.
    pub fn apply16(self, r: i32) -> i32 {
        match self {
            Mirror::None => r,
            Mirror::LeftRight => (8 - r).rem_euclid(16),
            Mirror::FrontBack => (16 - r).rem_euclid(16),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_order_and_turns() {
        assert_eq!(Dir::from_horizontal(0), Dir::South);
        assert_eq!(Dir::from_horizontal(3), Dir::East);
        assert_eq!(Dir::North.ccw(), Dir::West);
        assert_eq!(Rotation::from_south(Dir::West), Rotation::Cw90);
        // A position one block south turned to face west lands one block west.
        assert_eq!(Rotation::Cw90.rotate_pos([0, 0, 1]), [-1, 0, 0]);
        assert_eq!(Dir::South.rotation16(), 0);
        assert_eq!(Dir::North.rotation16(), 8);
    }
}
