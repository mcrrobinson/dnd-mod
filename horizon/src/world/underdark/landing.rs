//! Somewhere to stand in the Underdark at a given x and z, or a pocket carved there (Java `UnderdarkLanding`).
//!
//! The search looks for a solid, dry floor with two blocks of air above it between y [`HIGHEST`] and
//! [`LOWEST`]. It prefers floors in an open cavern ([`HEADROOM`] blocks of air), then those nearest
//! [`PREFERRED`], trying the column, then rings out to [`SEARCH_RADIUS`]; a cramped floor is the fallback.
//! With no floor it carves a 5x5x3 pocket at [`CARVE_Y`] with a deepslate-tile floor, a lantern and a
//! three-block Rift Anchor, sealing any fluid round it.
//! The trip itself (`/underdark go|back`, the rifts) is in [`super::travel`].

use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::Pos;

pub const HIGHEST: i32 = -75;
pub const LOWEST: i32 = -250;
pub const PREFERRED: i32 = -90;
pub const SEARCH_RADIUS: i32 = 8;
pub const CARVE_Y: i32 = -150;
/// Blocks of air over the feet that make a floor a cavern worth landing in rather than a crawlway.
pub const HEADROOM: i32 = 6;

/// The Rift Anchor block (rifts package).
pub const RIFT_ANCHOR: &str = "dndclasses:rift_anchor";

/// What the search reads and the carving writes.
pub trait LandingWorld {
    fn is_air(&mut self, pos: Pos) -> bool;
    fn is_fluid(&mut self, pos: Pos) -> bool;
    /// A full solid block (Java `isSolidBlock`), its id.
    fn solid(&mut self, pos: Pos) -> Option<String>;
    /// The block's id, whatever it is.
    fn name(&mut self, pos: Pos) -> Option<String>;
    fn set(&mut self, pos: Pos, state: BlockSpec);
}

/// How far round a found floor [`ensure_anchor_near`] looks for a Rift Anchor (Java `ANCHOR_SEARCH`).
pub const ANCHOR_SEARCH: i32 = 12;

/// Puts a Rift Anchor (up to three blocks tall) beside `feet` unless one stands within [`ANCHOR_SEARCH`]
/// blocks across and 4 up or down, so whoever landed there can get back up (Java
/// `UnderdarkRifts.ensureAnchorNear`).
pub fn ensure_anchor_near(w: &mut dyn LandingWorld, feet: Pos) {
    for dx in -ANCHOR_SEARCH..=ANCHOR_SEARCH {
        for dy in -4..=4 {
            for dz in -ANCHOR_SEARCH..=ANCHOR_SEARCH {
                if w.name([feet[0] + dx, feet[1] + dy, feet[2] + dz])
                    .as_deref()
                    == Some(RIFT_ANCHOR)
                {
                    return;
                }
            }
        }
    }
    let mut base = None;
    'rings: for r in 1i32..=2 {
        for dx in -r..=r {
            for dz in -r..=r {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                let pos = [feet[0] + dx, feet[1], feet[2] + dz];
                if w.is_air(pos)
                    && w.is_air([pos[0], pos[1] + 1, pos[2]])
                    && w.solid([pos[0], pos[1] - 1, pos[2]]).is_some()
                {
                    base = Some(pos);
                    break 'rings;
                }
            }
        }
    }
    let base = base.unwrap_or([feet[0] + 1, feet[1], feet[2]]);
    let mut height = 1;
    while height < 3 && w.is_air([base[0], base[1] + height, base[2]]) {
        height += 1;
    }
    for i in 0..height {
        w.set(
            [base[0], base[1] + i, base[2]],
            BlockSpec::new(RIFT_ANCHOR).flag("top", i == height - 1),
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Found,
    Carved,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Found => "found",
            Kind::Carved => "carved",
        }
    }
}

/// Where to stand (the feet's block) and how it was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub feet: Pos,
    pub kind: Kind,
}

pub fn find_or_make(w: &mut dyn LandingWorld, x: i32, z: i32) -> Spot {
    let mut cramped: Option<Pos> = None;
    for r in 0..=SEARCH_RADIUS {
        let mut roomy: Option<Pos> = None;
        for dx in -r..=r {
            for dz in -r..=r {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                let (room, any) = floors(w, x + dx, z + dz);
                roomy = nearer(roomy, room);
                if r == 0 || cramped.is_none() {
                    cramped = nearer(cramped, any);
                }
            }
        }
        if let Some(feet) = roomy {
            return Spot {
                feet,
                kind: Kind::Found,
            };
        }
    }
    if let Some(feet) = cramped {
        return Spot {
            feet,
            kind: Kind::Found,
        };
    }
    Spot {
        feet: carve(w, x, z),
        kind: Kind::Carved,
    }
}

fn nearer(a: Option<Pos>, b: Option<Pos>) -> Option<Pos> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if (b[1] - PREFERRED).abs() < (a[1] - PREFERRED).abs() {
            b
        } else {
            a
        }),
        (a, None) => a,
        (None, b) => b,
    }
}

/// The feet positions over this column's standable floors nearest [`PREFERRED`]: one with [`HEADROOM`] air
/// above, and any.
pub fn floors(w: &mut dyn LandingWorld, x: i32, z: i32) -> (Option<Pos>, Option<Pos>) {
    let mut any = None;
    let mut d = 0;
    loop {
        let above = PREFERRED + d;
        let below = PREFERRED - d;
        if above > HIGHEST && below < LOWEST {
            break;
        }
        let ys: &[i32] = if d == 0 { &[above] } else { &[above, below] };
        for &y in ys {
            let pos = [x, y, z];
            if !(LOWEST..=HIGHEST).contains(&y) || !standable(w, pos) {
                continue;
            }
            if roomy(w, pos) {
                return (Some(pos), Some(any.unwrap_or(pos)));
            }
            any.get_or_insert(pos);
        }
        d += 1;
    }
    (None, any)
}

fn roomy(w: &mut dyn LandingWorld, feet: Pos) -> bool {
    (2..HEADROOM).all(|dy| w.is_air([feet[0], feet[1] + dy, feet[2]]))
}

/// Whether a player can stand with their feet at `feet`: two blocks of air on a dry, solid floor.
pub fn standable(w: &mut dyn LandingWorld, feet: Pos) -> bool {
    let floor = [feet[0], feet[1] - 1, feet[2]];
    w.is_air(feet)
        && w.is_air([feet[0], feet[1] + 1, feet[2]])
        && !w.is_fluid(floor)
        && w.solid(floor)
            .is_some_and(|n| n != "minecraft:magma_block" && n != "minecraft:bedrock")
}

/// The yaw (of 16) that looks down the longest stretch of open air at eye level from `feet`.
pub fn open_yaw(w: &mut dyn LandingWorld, feet: Pos) -> f32 {
    let mut best_yaw = 0.0;
    let mut best_run = -1;
    for i in 0..16 {
        let yaw = i as f32 * 22.5;
        let dx = -f64::from(yaw).to_radians().sin();
        let dz = f64::from(yaw).to_radians().cos();
        let mut run = 0;
        while run < 48 {
            let step = f64::from(run + 1);
            let pos = [
                (f64::from(feet[0]) + 0.5 + dx * step).floor() as i32,
                feet[1] + 1,
                (f64::from(feet[2]) + 0.5 + dz * step).floor() as i32,
            ];
            if !w.is_air(pos) {
                break;
            }
            run += 1;
        }
        if run > best_run {
            best_run = run;
            best_yaw = yaw;
        }
    }
    best_yaw
}

fn carve(w: &mut dyn LandingWorld, x: i32, z: i32) -> Pos {
    // A shell first, so no water or lava from a neighbouring cave pours in.
    for dx in -3..=3 {
        for dz in -3..=3 {
            for dy in -2..=3 {
                let pos = [x + dx, CARVE_Y + dy, z + dz];
                if w.is_fluid(pos) || w.is_air(pos) {
                    w.set(pos, BlockSpec::new("minecraft:deepslate"));
                }
            }
        }
    }
    for dx in -2..=2 {
        for dz in -2..=2 {
            w.set(
                [x + dx, CARVE_Y - 1, z + dz],
                BlockSpec::new("minecraft:deepslate_tiles"),
            );
            for dy in 0..3 {
                w.set([x + dx, CARVE_Y + dy, z + dz], AIR);
            }
        }
    }
    w.set(
        [x + 2, CARVE_Y, z + 2],
        BlockSpec::new("minecraft:lantern").flag("hanging", false),
    );
    for dy in 0..3 {
        w.set(
            [x - 2, CARVE_Y + dy, z - 2],
            BlockSpec::new(RIFT_ANCHOR).flag("top", dy == 2),
        );
    }
    [x, CARVE_Y, z]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Rock {
        open: fn(Pos) -> bool,
        written: HashMap<Pos, BlockSpec>,
    }

    impl LandingWorld for Rock {
        fn is_air(&mut self, pos: Pos) -> bool {
            match self.written.get(&pos) {
                Some(b) => b.name == "minecraft:air",
                None => (self.open)(pos),
            }
        }
        fn is_fluid(&mut self, _pos: Pos) -> bool {
            false
        }
        fn solid(&mut self, pos: Pos) -> Option<String> {
            (!self.is_air(pos)).then(|| "minecraft:deepslate".to_string())
        }
        fn name(&mut self, pos: Pos) -> Option<String> {
            match self.written.get(&pos) {
                Some(b) => Some(b.name.to_string()),
                None => self
                    .solid(pos)
                    .or_else(|| Some("minecraft:air".to_string())),
            }
        }
        fn set(&mut self, pos: Pos, state: BlockSpec) {
            self.written.insert(pos, state);
        }
    }

    #[test]
    fn anchor_goes_beside_a_found_floor_once() {
        let mut w = Rock {
            open: |p| (-120..-100).contains(&p[1]),
            written: HashMap::new(),
        };
        ensure_anchor_near(&mut w, [0, -120, 0]);
        let anchors: Vec<_> = w
            .written
            .iter()
            .filter(|(_, b)| b.name == RIFT_ANCHOR)
            .map(|(p, _)| *p)
            .collect();
        assert_eq!(anchors.len(), 3);
        let before = w.written.len();
        ensure_anchor_near(&mut w, [2, -120, 2]);
        assert_eq!(w.written.len(), before, "an anchor within reach is enough");
    }

    #[test]
    fn lands_in_a_cavern_near_the_preferred_height() {
        let mut w = Rock {
            open: |p| (-120..-100).contains(&p[1]),
            written: HashMap::new(),
        };
        let spot = find_or_make(&mut w, 0, 0);
        assert_eq!(
            spot,
            Spot {
                feet: [0, -120, 0],
                kind: Kind::Found
            }
        );
    }

    #[test]
    fn carves_a_pocket_in_solid_rock() {
        let mut w = Rock {
            open: |_| false,
            written: HashMap::new(),
        };
        let spot = find_or_make(&mut w, 5, 5);
        assert_eq!(spot.kind, Kind::Carved);
        assert_eq!(spot.feet, [5, CARVE_Y, 5]);
        assert!(standable(&mut w, spot.feet));
    }
}
