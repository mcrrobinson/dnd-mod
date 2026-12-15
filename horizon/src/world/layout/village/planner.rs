//! Lays out a hobbit village (Java `HobbitVillagePlanner`): the green in the middle, then each building or plot
//! dropped at a random spot around it (facing the green, on dry, gentle enough ground, not touching anything
//! else), then a winding lane from each one's entrance to the ring path round the green.

use super::grounds::GroundsPiece;
use super::hobbit::{HobbitPiece, jround};
use super::path::PathPiece;
use super::{garden, green, inn, market, orchard, pond, smial};
use crate::world::layout::Piece;
use crate::world::layout::canvas::{BBox, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::site::{Columns, Site};
use std::sync::Arc;

const GREEN: i32 = green::RADIUS;
/// Minimum gap between plots.
const GAP: i32 = 3;
/// Lane cells per path piece.
const SEGMENT: i32 = 10;

type Factory = fn(&mut dyn Site, i32, i32, i32, Dir) -> HobbitPiece;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlotKind {
    Inn,
    Smial,
    Garden,
    Orchard,
    Market,
    Pond,
}

impl PlotKind {
    fn factory(self) -> Factory {
        match self {
            PlotKind::Inn => inn::create,
            PlotKind::Smial => smial::create,
            PlotKind::Garden => garden::create,
            PlotKind::Orchard => orchard::create,
            PlotKind::Market => market::create,
            PlotKind::Pond => pond::create,
        }
    }
    /// Rough half-size, to start looking far enough out from the green.
    fn radius(self) -> i32 {
        match self {
            PlotKind::Inn => 8,
            PlotKind::Smial => 15,
            PlotKind::Garden | PlotKind::Orchard => 7,
            PlotKind::Market => 5,
            PlotKind::Pond => 6,
        }
    }
    /// Most the ground may rise and fall across the plot.
    fn max_slope(self) -> i32 {
        match self {
            PlotKind::Inn | PlotKind::Garden | PlotKind::Orchard => 4,
            PlotKind::Smial => 7,
            PlotKind::Market | PlotKind::Pond => 3,
        }
    }
}

/// The village's pieces, in placing order: grounds, lanes, the green, then the plots.
pub fn plan(cols: &mut Columns, cx: i32, cy: i32, cz: i32, desolate: bool) -> Vec<Arc<dyn Piece>> {
    // Piece boxes start one above the ground (see HobbitPiece::frame).
    let mut green_piece = green::create(cols.site(), cx, cy + 1, cz);
    green_piece.desolate = desolate;
    let mut taken: Vec<BBox> = vec![green_piece.bbox];

    let mut plots: Vec<HobbitPiece> = Vec::new();
    for kind in wish_list(cols.site()) {
        if let Some(mut piece) = place(kind, cols, &taken, cx, cy, cz) {
            piece.desolate = desolate;
            taken.push(piece.bbox);
            plots.push(piece);
        }
    }

    // The grounds go first (they turn lava lakes into ponds), then the lanes, so the buildings are laid over
    // any stray bits of them.
    let mut area = taken[0];
    for b in &taken {
        area.encapsulate(b);
    }
    let mut pieces: Vec<Arc<dyn Piece>> = vec![Arc::new(GroundsPiece::new(
        area.min[0] - 6,
        area.min[2] - 6,
        area.max[0] + 6,
        area.max[2] + 6,
        cy,
    ))];
    for plot in &plots {
        lane(&mut pieces, cols, plot.entrance(), &taken, cx, cz);
    }
    pieces.push(Arc::new(green_piece));
    for plot in plots {
        pieces.push(Arc::new(plot));
    }
    pieces
}

fn wish_list(site: &mut dyn Site) -> Vec<PlotKind> {
    // Every village has its inn (the tavern with the innkeeper and the bounty board).
    let mut kinds = vec![PlotKind::Inn];
    let mut rest = Vec::new();
    let smials = 4 + site.next_int_bound(4);
    for _ in 0..smials {
        rest.push(PlotKind::Smial);
    }
    rest.push(PlotKind::Garden);
    if site.next_boolean() {
        rest.push(PlotKind::Garden);
    }
    if site.next_float() < 0.7 {
        rest.push(PlotKind::Orchard);
    }
    rest.push(PlotKind::Market);
    if site.next_boolean() {
        rest.push(PlotKind::Market);
    }
    if site.next_float() < 0.6 {
        rest.push(PlotKind::Pond);
    }
    for i in (1..rest.len()).rev() {
        let j = site.next_int_bound(i as i32 + 1) as usize;
        rest.swap(i, j);
    }
    kinds.extend(rest);
    kinds
}

fn place(
    kind: PlotKind,
    cols: &mut Columns,
    taken: &[BBox],
    cx: i32,
    cy: i32,
    cz: i32,
) -> Option<HobbitPiece> {
    for attempt in 0..24 {
        let angle = cols.site().next_double() * std::f64::consts::PI * 2.0;
        let reach = GREEN + kind.radius() + GAP + cols.site().next_int_bound(10) + attempt * 2;
        let x = cx + jround(angle.cos() * f64::from(reach));
        let z = cz + jround(angle.sin() * f64::from(reach));
        let toward_green = if (cx - x).abs() > (cz - z).abs() {
            if cx > x { Dir::East } else { Dir::West }
        } else if cz > z {
            Dir::South
        } else {
            Dir::North
        };
        // A piece facing north has its front on its south side, so face away from the green.
        let mut piece = (kind.factory())(cols.site(), x, cy, z, toward_green.opposite());
        let bbox = piece.bbox;
        if taken.iter().any(|other| overlaps(&bbox, other, GAP)) {
            continue;
        }
        let Some(y) = site_height(cols, &bbox, kind.max_slope()) else {
            continue;
        };
        if (y - cy).abs() > 10 {
            continue;
        }
        piece.translate_y(y + 1 - bbox.min[1]);
        return Some(piece);
    }
    None
}

fn overlaps(a: &BBox, b: &BBox, gap: i32) -> bool {
    a.max[0] + gap >= b.min[0]
        && a.min[0] - gap <= b.max[0]
        && a.max[2] + gap >= b.min[2]
        && a.min[2] - gap <= b.max[2]
}

/// `BlockBox.getCenter`.
fn center(b: &BBox) -> Pos {
    [
        b.min[0] + (b.max[0] - b.min[0] + 1) / 2,
        b.min[1] + (b.max[1] - b.min[1] + 1) / 2,
        b.min[2] + (b.max[2] - b.min[2] + 1) / 2,
    ]
}

/// The median ground height over a plot, or `None` if it's wet or too steep.
fn site_height(cols: &mut Columns, b: &BBox, max_slope: i32) -> Option<i32> {
    let c = center(b);
    let xs = [b.min[0], c[0], b.max[0]];
    let zs = [b.min[2], c[2], b.max[2]];
    let mut heights = Vec::with_capacity(9);
    for &x in &xs {
        for &z in &zs {
            if cols.water(x, z) {
                return None;
            }
            heights.push(cols.ground(x, z));
        }
    }
    heights.sort_unstable();
    if heights[8] - heights[0] > max_slope {
        None
    } else {
        Some(heights[4])
    }
}

/// A lane from a plot's entrance to the ring path, bent once along the way, with lamp posts.
fn lane(
    pieces: &mut Vec<Arc<dyn Piece>>,
    cols: &mut Columns,
    from: Pos,
    taken: &[BBox],
    cx: i32,
    cz: i32,
) {
    let dx = f64::from(from[0] - cx);
    let dz = f64::from(from[2] - cz);
    let length = (dx * dx + dz * dz).sqrt();
    if length < f64::from(GREEN) {
        return;
    }
    let tx = cx + jround(dx / length * f64::from(GREEN - 1));
    let tz = cz + jround(dz / length * f64::from(GREEN - 1));
    // Bend: push the midpoint sideways a little.
    let bend = cols.site().next_int_bound(7) - 3;
    let mx = (from[0] + tx) / 2 + jround(-dz / length * f64::from(bend));
    let mz = (from[2] + tz) / 2 + jround(dx / length * f64::from(bend));
    let mut line_cells = Vec::new();
    line(&mut line_cells, from[0], from[2], mx, mz);
    line(&mut line_cells, mx, mz, tx, tz);

    let along_x = dx.abs() > dz.abs();
    let mut cells = Vec::new();
    let mut lamps = Vec::new();
    let mut count = 0;
    let mut lamp_side = 1;
    for [x, z] in line_cells {
        let widen = cols.site().next_float();
        if blocked(x, z, taken, cx, cz) {
            continue;
        }
        cells.push(x);
        cells.push(z);
        let (sx, sz) = if along_x { (0, 1) } else { (1, 0) };
        if widen < 0.5 && !blocked(x + sx, z + sz, taken, cx, cz) {
            cells.push(x + sx);
            cells.push(z + sz);
        }
        if count % 9 == 4 {
            let lx = x + sx * 2 * lamp_side;
            let lz = z + sz * 2 * lamp_side;
            if !blocked(lx, lz, taken, cx, cz) {
                lamps.push(lx);
                lamps.push(lz);
            }
            lamp_side = -lamp_side;
        }
        count += 1;
        if count % SEGMENT == 0 {
            flush(pieces, cols, &mut cells, &mut lamps);
        }
    }
    flush(pieces, cols, &mut cells, &mut lamps);
}

fn blocked(x: i32, z: i32, taken: &[BBox], cx: i32, cz: i32) -> bool {
    let d = f64::from((x - cx) * (x - cx) + (z - cz) * (z - cz)).sqrt();
    if d < f64::from(GREEN) - 1.5 {
        return true;
    }
    taken
        .iter()
        .skip(1)
        .any(|b| x >= b.min[0] && x <= b.max[0] && z >= b.min[2] && z <= b.max[2])
}

fn flush(
    pieces: &mut Vec<Arc<dyn Piece>>,
    cols: &mut Columns,
    cells: &mut Vec<i32>,
    lamps: &mut Vec<i32>,
) {
    if cells.is_empty() {
        lamps.clear();
        return;
    }
    let mid = (cells.len() / 4) * 2;
    let y = cols.ground(cells[mid], cells[mid + 1]);
    let seed = cols.site().next_long();
    pieces.push(Arc::new(PathPiece::new(
        std::mem::take(cells),
        std::mem::take(lamps),
        y,
        seed,
    )));
}

/// Bresenham line from (x0, z0) to (x1, z1), both ends included.
fn line(out: &mut Vec<[i32; 2]>, mut x0: i32, mut z0: i32, x1: i32, z1: i32) {
    let dx = (x1 - x0).abs();
    let dz = -(z1 - z0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sz = if z0 < z1 { 1 } else { -1 };
    let mut err = dx + dz;
    loop {
        out.push([x0, z0]);
        if x0 == x1 && z0 == z1 {
            return;
        }
        let e2 = 2 * err;
        if e2 >= dz {
            err += dz;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            z0 += sz;
        }
    }
}

/// Dry, fairly level and in the right sort of country across the middle of the village.
pub fn is_good_site(cols: &mut Columns, x: i32, z: i32) -> bool {
    if cols.water(x, z) || !cols.biome_allowed(x, z) {
        return false;
    }
    let y = cols.ground(x, z);
    let mut good = 0;
    let mut radius = 12;
    while radius <= 36 {
        for i in 0..8 {
            let angle = (f64::from(i) + f64::from(radius) / 24.0) * std::f64::consts::PI / 4.0;
            let sx = x + jround(angle.cos() * f64::from(radius));
            let sz = z + jround(angle.sin() * f64::from(radius));
            if !cols.water(sx, sz)
                && (cols.ground(sx, sz) - y).abs() <= radius / 3 + 2
                && cols.biome_allowed(sx, sz)
            {
                good += 1;
            }
        }
        radius += 12;
    }
    good >= 19
}
