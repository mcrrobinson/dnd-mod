//! Where everything in an Ancient dragon's lair goes (Java `AncientLairLayout`), shared by its two pieces so they
//! agree. Positions are in the lair's own frame: `along` runs from the crater's centre out through the mouth
//! (negative towards the perch), `side` to the right. The stairwell has its own frame round the perch: `a` towards
//! the back, `b` to the right, `h` up from the crater floor ([`Layout::stair`]).

use crate::world::layout::PieceData;
use crate::world::layout::canvas::Pos;
use crate::world::layout::dir::Dir;
use crate::world::layout::lair;

/// The cone's foot.
pub const BASE_RADIUS: i32 = 44;
/// The crest of the rim.
pub const RIM_RADIUS: i32 = 30;
/// The flat crater floor, open to the sky.
pub const FLOOR_RADIUS: i32 = 26;
/// How far the rim rises above the ground round the cone, at least.
pub const RISE: i32 = 24;
/// How far the crater floor sits below the rim.
pub const CRATER_DEPTH: i32 = 6;
/// The perch's middle is this far from the crater's centre, away from the mouth.
pub const PERCH_OUT: i32 = 15;
/// The perch's plateau is this many blocks above the crater floor.
pub const PERCH_HEIGHT: i32 = 14;
/// The plateau is 9x9: this far each way from its middle.
pub const PERCH_HALF: i32 = 4;
/// The plinth at the pillar's foot (and the stairwell under it) is 13x13.
pub const PLINTH_HALF: i32 = 6;
/// How tall the plinth stands above the crater floor.
pub const PLINTH_HEIGHT: i32 = 4;
/// The mouth is a gash 7 wide.
pub const MOUTH_HALF: i32 = 3;
/// The mouth's stair runs out this far at most.
pub const MOUTH_REACH: i32 = 58;
/// The hall's middle is this far towards the mouth from the crater's centre...
pub const HALL_OUT: i32 = 9;
/// ...and its floor this far below the crater floor.
pub const HALL_DEPTH: i32 = 20;
pub const HALL_RADIUS: i32 = 18;
pub const HALL_HEIGHT: i32 = 14;

/// The chromatic colours with lairs (Java `ChromaticColor`; only the Red's lair exists).
pub const COLORS: &[&str] = &["red"];

/// The colour named `id`, or red.
pub fn color_of(id: &str) -> &'static str {
    let id = id.to_lowercase();
    COLORS.iter().copied().find(|c| *c == id).unwrap_or("red")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub color: &'static str,
    /// The crater's centre, at the crater floor's height (the floor block).
    pub center: Pos,
    /// The average ground height round the cone's foot.
    pub base: i32,
    /// Which way the mouth faces: the downhill side.
    pub front: Dir,
    pub seed: i64,
}

impl Layout {
    pub fn floor_y(&self) -> i32 {
        self.center[1]
    }

    pub fn rim_y(&self) -> i32 {
        self.floor_y() + CRATER_DEPTH
    }

    /// The hoard hall's floor block.
    pub fn hall_y(&self) -> i32 {
        self.floor_y() - HALL_DEPTH
    }

    pub fn back(&self) -> Dir {
        self.front.opposite()
    }

    pub fn right(&self) -> Dir {
        self.front.cw()
    }

    /// The world position `along` the mouth's axis and `side` to the right of the crater's centre.
    pub fn at(&self, along: i32, side: i32, y: i32) -> Pos {
        let right = self.right();
        [
            self.center[0] + self.front.dx() * along + right.dx() * side,
            y,
            self.center[2] + self.front.dz() * along + right.dz() * side,
        ]
    }

    /// How far x, z is along the mouth's axis from the crater's centre.
    pub fn along(&self, x: i32, z: i32) -> i32 {
        (x - self.center[0]) * self.front.dx() + (z - self.center[2]) * self.front.dz()
    }

    /// How far x, z is to the right of the mouth's axis.
    pub fn side(&self, x: i32, z: i32) -> i32 {
        let right = self.right();
        (x - self.center[0]) * right.dx() + (z - self.center[2]) * right.dz()
    }

    /// In the stairwell's frame: `a` back from the perch's middle, `b` to the right, `h` up from the crater floor.
    pub fn stair(&self, a: i32, b: i32, h: i32) -> Pos {
        self.at(-PERCH_OUT - a, b, self.floor_y() + h)
    }

    /// Where the dragon stands, on the perch's plateau.
    pub fn perch_top(&self) -> Pos {
        self.at(-PERCH_OUT, 0, self.floor_y() + PERCH_HEIGHT + 1)
    }

    /// The lair's centre for the dragon: just above the middle of the crater floor.
    pub fn lair_centre(&self) -> Pos {
        [self.center[0], self.center[1] + 1, self.center[2]]
    }

    /// The middle of the hoard hall's floor (the floor block).
    pub fn hall_center(&self) -> Pos {
        self.at(HALL_OUT, 0, self.hall_y())
    }

    pub fn save(&self, out: &mut PieceData) {
        out.str("Color", self.color)
            .pos("Center", self.center)
            .int("Base", self.base)
            .str("Front", self.front.name())
            .long("Seed", self.seed);
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        let front = match f.get_str("Front").unwrap_or("north") {
            "south" => Dir::South,
            "east" => Dir::East,
            "west" => Dir::West,
            _ => Dir::North,
        };
        Ok(Self {
            color: color_of(f.get_str("Color").unwrap_or("red")),
            center: f.get_pos("Center")?,
            base: f.get_int("Base")?,
            front,
            seed: f.get_long("Seed")?,
        })
    }

    /// A number in [0, 1) from the lair's seed, a position and `salt`: the same in every chunk.
    pub fn hash(&self, x: i32, y: i32, z: i32, salt: i32) -> f32 {
        lair::hash(self.seed, x, y, z, salt)
    }

    /// Smooth value noise in [0, 1) over x and z, with features about `scale` blocks across.
    pub fn smooth(&self, x: i32, z: i32, scale: i32, salt: i32) -> f32 {
        let gx = x.div_euclid(scale);
        let gz = z.div_euclid(scale);
        let mut fx = (x - gx * scale) as f32 / scale as f32;
        let mut fz = (z - gz * scale) as f32 / scale as f32;
        fx = fx * fx * (3.0 - 2.0 * fx);
        fz = fz * fz * (3.0 - 2.0 * fz);
        let a = self.hash(gx, 0, gz, salt);
        let b = self.hash(gx + 1, 0, gz, salt);
        let c = self.hash(gx, 0, gz + 1, salt);
        let d = self.hash(gx + 1, 0, gz + 1, salt);
        lerp(fz, lerp(fx, a, b), lerp(fx, c, d))
    }
}

/// `MathHelper.lerp(delta, start, end)`.
fn lerp(delta: f32, start: f32, end: f32) -> f32 {
    start + delta * (end - start)
}
