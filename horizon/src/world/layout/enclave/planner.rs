//! Lays out an elven enclave (Java `ElvenEnclavePlanner` + `EnclaveTerrain`): the Heart Tree (with the
//! Speaker's Hall) in the middle, 3-5 talans on a ring round it with their platforms all at [`DECK`] above the
//! Heart Tree's foot, rope bridges level between them, then the Moonwell, the archery glade and 1-2 gardens on
//! dry, gentle forest floor clear of the trunks.

use super::bridge::Bridge;
use super::ground::{ArcheryGlade, Garden, Moonwell};
use super::grounds::Grounds;
use super::heart::{self, HeartTree, SpeakersHall};
use super::talan::{self, Talan};
use crate::world::layout::canvas::BBox;
use crate::world::layout::site::Columns;
use crate::world::layout::{Piece, Start};
use std::f64::consts::PI;
use std::sync::Arc;

/// Height of the bridge deck above the Heart Tree's foot: every talan platform is at this height.
pub const DECK: i32 = 16;
const MIN_PLATFORM: i32 = 10;
const MAX_PLATFORM: i32 = 22;
const TALAN_MIN_REACH: i32 = 19;
/// Talan-to-talan bridges no longer than this (centre to centre).
const MAX_LINK: f64 = 30.0;
const GAP: i32 = 2;

/// Rings of site samples: radius 8, 16 and 24.
const RING_STEP: i32 = 8;
const RINGS: i32 = 3;
/// How far a sample may rise or fall from the middle.
pub const MAX_RISE: i32 = 6;
/// How many of the 24 samples may be wet, too steep or out of the forest.
const MAX_BAD: i32 = 4;

/// Dry, fairly level (within [`MAX_RISE`]) and forested out to radius 24.
pub fn is_good_site(t: &mut Columns, x: i32, z: i32) -> bool {
    if t.water(x, z) || !t.biome_allowed(x, z) {
        return false;
    }
    let y = t.ground(x, z);
    let mut bad = 0;
    for ring in 1..=RINGS {
        let radius = ring * RING_STEP;
        for i in 0..8 {
            let angle = (f64::from(i) + f64::from(ring) * 0.5) * PI / 4.0;
            let sx = x + (angle.cos() * f64::from(radius)).round() as i32;
            let sz = z + (angle.sin() * f64::from(radius)).round() as i32;
            if t.water(sx, sz)
                || (t.ground(sx, sz) - y).abs() > MAX_RISE
                || !t.biome_allowed(sx, sz)
            {
                bad += 1;
                if bad > MAX_BAD {
                    return false;
                }
            }
        }
    }
    true
}

/// The median ground height over a square of half-size `r` round x/z, or `None` if wet or steeper than
/// `max_slope`.
fn site_height(t: &mut Columns, x: i32, z: i32, r: i32, max_slope: i32) -> Option<i32> {
    let mut heights = Vec::with_capacity(9);
    for dx in [-r, 0, r] {
        for dz in [-r, 0, r] {
            if t.water(x + dx, z + dz) {
                return None;
            }
            heights.push(t.ground(x + dx, z + dz));
        }
    }
    heights.sort_unstable();
    if heights[8] - heights[0] > max_slope {
        None
    } else {
        Some(heights[4])
    }
}

#[derive(Clone, Copy)]
struct TalanSpot {
    x: i32,
    z: i32,
    y: i32,
}

pub fn plan(t: &mut Columns, cx: i32, cy: i32, cz: i32) -> Start {
    let deck = cy + DECK;
    let heart = HeartTree {
        origin: [cx, cy, cz],
        seed: t.site().next_long(),
    };
    let hall = SpeakersHall {
        origin: [cx, cy, cz],
        seed: t.site().next_long(),
    };

    // Ground the trunks take up, which the ground pieces keep off.
    let f = heart::FOOTPRINT;
    let mut taken = vec![BBox::new([cx - f, cy, cz - f], [cx + f, cy, cz + f])];

    let mut talans: Vec<TalanSpot> = Vec::new();
    let count = 3 + t.site().next_int_bound(3);
    let base = t.site().next_double() * PI * 2.0;
    for i in 0..count {
        let angle = base + f64::from(i) * PI * 2.0 / f64::from(count);
        if let Some(s) = place_talan(t, &talans, cx, cz, deck, angle) {
            talans.push(s);
            let r = talan::FOOTPRINT;
            taken.push(BBox::new([s.x - r, s.y, s.z - r], [s.x + r, s.y, s.z + r]));
        }
    }

    let mut trees: Vec<Arc<dyn Piece>> = vec![Arc::new(heart)];
    let mut bridges: Vec<Arc<dyn Piece>> = Vec::new();
    for s in &talans {
        trees.push(Arc::new(Talan {
            origin: [s.x, s.y, s.z],
            platform: deck - s.y,
            seed: t.site().next_long(),
        }));
        bridges.push(Arc::new(bridge(
            cx,
            cz,
            s.x,
            s.z,
            cx,
            cz,
            &talans,
            deck,
            t.site().next_long(),
        )));
    }
    // Neighbouring talans (in angle order round the Heart Tree).
    if talans.len() > 2 {
        for i in 0..talans.len() {
            let a = talans[i];
            let b = talans[(i + 1) % talans.len()];
            let length = f64::from(a.x - b.x).hypot(f64::from(a.z - b.z));
            if length <= MAX_LINK
                && distance_to_segment(cx, cz, a.x, a.z, b.x, b.z) > f64::from(heart::REACH)
            {
                bridges.push(Arc::new(bridge(
                    a.x,
                    a.z,
                    b.x,
                    b.z,
                    cx,
                    cz,
                    &talans,
                    deck,
                    t.site().next_long(),
                )));
            }
        }
    }

    // The forest floor: the Moonwell close by the Heart Tree, then the glade and the gardens further out.
    let mut ground: Vec<Arc<dyn Piece>> = Vec::new();
    let well = place_ground(t, &taken, cx, cy, cz, Moonwell::REACH, 14, 3, 2).map(|(p, seed)| {
        let b = Moonwell::bounds(p);
        (Arc::new(Moonwell { origin: p, seed }) as Arc<dyn Piece>, b)
    });
    add_if_placed(&mut ground, &mut taken, well);
    let glade =
        place_ground(t, &taken, cx, cy, cz, ArcheryGlade::REACH, 15, 14, 3).map(|(p, seed)| {
            let b = ArcheryGlade::bounds(p);
            (
                Arc::new(ArcheryGlade { origin: p, seed }) as Arc<dyn Piece>,
                b,
            )
        });
    add_if_placed(&mut ground, &mut taken, glade);
    let gardens = 1 + t.site().next_int_bound(2);
    for _ in 0..gardens {
        let garden =
            place_ground(t, &taken, cx, cy, cz, Garden::REACH, 13, 16, 3).map(|(p, seed)| {
                let b = Garden::bounds(p);
                (Arc::new(Garden { origin: p, seed }) as Arc<dyn Piece>, b)
            });
        add_if_placed(&mut ground, &mut taken, garden);
    }

    // The grounds first (they turn lava into water), then the trees, the hall and bridges over them, and the
    // ground pieces last so they're laid over any stray roots.
    let mut area = trees[0].bbox();
    for p in trees.iter().chain(ground.iter()) {
        area.encapsulate(&p.bbox());
    }
    let mut pieces: Vec<Arc<dyn Piece>> = vec![Arc::new(Grounds::new(
        area.min[0] - 4,
        area.min[2] - 4,
        area.max[0] + 4,
        area.max[2] + 4,
        cy,
    ))];
    pieces.extend(trees);
    pieces.push(Arc::new(hall));
    pieces.extend(bridges);
    pieces.extend(ground);
    Start {
        pos: [cx, cy, cz],
        pieces,
    }
}

fn add_if_placed(
    ground: &mut Vec<Arc<dyn Piece>>,
    taken: &mut Vec<BBox>,
    piece: Option<(Arc<dyn Piece>, BBox)>,
) {
    if let Some((piece, bbox)) = piece {
        ground.push(piece);
        taken.push(bbox);
    }
}

fn place_talan(
    t: &mut Columns,
    talans: &[TalanSpot],
    cx: i32,
    cz: i32,
    deck: i32,
    angle: f64,
) -> Option<TalanSpot> {
    for attempt in 0..12 {
        let a = angle + (t.site().next_double() - 0.5) * 0.6;
        let reach = TALAN_MIN_REACH + t.site().next_int_bound(6) + attempt;
        let x = cx + (a.cos() * f64::from(reach)).round() as i32;
        let z = cz + (a.sin() * f64::from(reach)).round() as i32;
        let near = talans.iter().any(|s| {
            f64::from(s.x - x).hypot(f64::from(s.z - z)) < f64::from(2 * talan::REACH + 2)
        });
        if near {
            continue;
        }
        let Some(y) = site_height(t, x, z, 2, 3) else {
            continue;
        };
        if deck - y < MIN_PLATFORM || deck - y > MAX_PLATFORM || !t.biome_allowed(x, z) {
            continue;
        }
        return Some(TalanSpot { x, z, y });
    }
    None
}

/// A ground piece of half-size `half` at a random spot between `min_reach` and `min_reach + spread` from the
/// middle, on dry ground no steeper than `max_slope`, clear of everything taken: its origin and seed.
fn place_ground(
    t: &mut Columns,
    taken: &[BBox],
    cx: i32,
    cy: i32,
    cz: i32,
    half: i32,
    min_reach: i32,
    spread: i32,
    max_slope: i32,
) -> Option<([i32; 3], i64)> {
    for attempt in 0..20 {
        let angle = t.site().next_double() * PI * 2.0;
        let reach = min_reach + t.site().next_int_bound(spread) + attempt / 2;
        let x = cx + (angle.cos() * f64::from(reach)).round() as i32;
        let z = cz + (angle.sin() * f64::from(reach)).round() as i32;
        let bbox = BBox::new([x - half, cy, z - half], [x + half, cy, z + half]);
        if taken.iter().any(|o| overlaps(&bbox, o, GAP)) {
            continue;
        }
        let Some(y) = site_height(t, x, z, half, max_slope) else {
            continue;
        };
        if (y - cy).abs() > MAX_RISE {
            continue;
        }
        return Some(([x, y, z], t.site().next_long()));
    }
    None
}

fn overlaps(a: &BBox, b: &BBox, gap: i32) -> bool {
    a.max[0] + gap >= b.min[0]
        && a.min[0] - gap <= b.max[0]
        && a.max[2] + gap >= b.min[2]
        && a.min[2] - gap <= b.max[2]
}

fn distance_to_segment(px: i32, pz: i32, ax: i32, az: i32, bx: i32, bz: i32) -> f64 {
    let (px, pz, ax, az, bx, bz) = (
        f64::from(px),
        f64::from(pz),
        f64::from(ax),
        f64::from(az),
        f64::from(bx),
        f64::from(bz),
    );
    let (dx, dz) = (bx - ax, bz - az);
    let t = (((px - ax) * dx + (pz - az) * dz) / (dx * dx + dz * dz)).clamp(0.0, 1.0);
    (px - (ax + t * dx)).hypot(pz - (az + t * dz))
}

/// Whether world x/z is on a platform: the Heart Tree's deck or a talan's.
fn on_platform(x: i32, z: i32, cx: i32, cz: i32, talans: &[TalanSpot]) -> bool {
    let c = (x - cx).abs().max((z - cz).abs());
    if c <= heart::DECK_OUT + 1 && (heart::is_deck(x - cx, z - cz) || c < heart::DECK_IN) {
        return true;
    }
    talans
        .iter()
        .any(|s| (x - s.x).abs().max((z - s.z).abs()) <= talan::EDGE)
}

/// A bridge along the line from one platform's middle to the other's: the cells off both platforms are the
/// walkway, and the platform cells next to them are where it lands.
fn bridge(
    x0: i32,
    z0: i32,
    x1: i32,
    z1: i32,
    cx: i32,
    cz: i32,
    talans: &[TalanSpot],
    deck: i32,
    seed: i64,
) -> Bridge {
    let line = line4(x0, z0, x1, z1);
    let mut cells = Vec::new();
    let mut landings = Vec::new();
    let off = |c: [i32; 2]| !on_platform(c[0], c[1], cx, cz, talans);
    for (i, c) in line.iter().enumerate() {
        if off(*c) {
            cells.extend_from_slice(c);
        } else {
            let next = i + 1 < line.len() && off(line[i + 1]);
            let prev = i > 0 && off(line[i - 1]);
            if next || prev {
                landings.extend_from_slice(c);
            }
        }
    }
    Bridge {
        cells,
        landings,
        deck,
        seed,
    }
}

/// A line from (x0, z0) to (x1, z1) whose cells always share a side.
fn line4(x0: i32, z0: i32, x1: i32, z1: i32) -> Vec<[i32; 2]> {
    let (dx, dz) = ((x1 - x0).abs(), (z1 - z0).abs());
    let sx = if x0 < x1 { 1 } else { -1 };
    let sz = if z0 < z1 { 1 } else { -1 };
    let (mut x, mut z) = (x0, z0);
    let mut out = vec![[x, z]];
    let (mut ix, mut iz) = (0, 0);
    while ix < dx || iz < dz {
        let step_x = (0.5 + f64::from(ix)) / f64::from(dx.max(1))
            < (0.5 + f64::from(iz)) / f64::from(dz.max(1))
            && ix < dx
            || iz >= dz;
        if step_x {
            x += sx;
            ix += 1;
        } else {
            z += sz;
            iz += 1;
        }
        out.push([x, z]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line4_steps_by_sides() {
        let line = line4(0, 0, 5, -3);
        assert_eq!(line.first(), Some(&[0, 0]));
        assert_eq!(line.last(), Some(&[5, -3]));
        for w in line.windows(2) {
            assert_eq!((w[0][0] - w[1][0]).abs() + (w[0][1] - w[1][1]).abs(), 1);
        }
    }
}
