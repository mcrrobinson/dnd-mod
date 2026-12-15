//! The dungeon's plan (Java `DungeonPlanner`): a 7x7 grid of 16-block cells round the entrance, a main path
//! walked from the middle (entrance, antechamber, encounters, trap corridor, gate, puzzle, champion), the boss
//! on a 2x2 block past the champion, the vault (and the Crypt's reliquary) off the boss room, then a secret
//! room and maybe a side vault off the path. Rooms sit in their cells; corridors fill the gaps between them.

use crate::world::layout::canvas::{BBox, Pos};
use crate::world::layout::dir::{Axis, Dir};
use crate::world::layout::random::JavaRandom;
use crate::world::layout::site::{Heightmap, Site};

use super::entrance::entrance_box;
use super::piece::{DungeonPiece, Kind};
use super::rooms::{CORRIDOR_HEIGHT, CORRIDOR_WIDTH};
use super::theme::{DEEP_MAX_Y, DEEP_MIN_Y, Door, HORIZONTAL, Info, RoomRole, Theme, chunk_key};

pub const CELL: i32 = 16;
pub const GRID: i32 = 7;
const MIDDLE: i32 = GRID / 2;
pub const DEPTH: i32 = 20;
pub const FAR_OUT: i32 = 4500;
pub const TIER_STEP: i32 = 1500;
const ATTEMPTS: i32 = 64;
const STAIR_SIZE: i32 = 7;

/// The random draws the planner makes (the structure context's random, or a `JavaRandom`).
pub trait Draws {
    fn next_float(&mut self) -> f32;
    fn next_boolean(&mut self) -> bool;
    fn next_int_bound(&mut self, bound: i32) -> i32;
    fn next_long(&mut self) -> i64;
}

impl Draws for JavaRandom {
    fn next_float(&mut self) -> f32 {
        JavaRandom::next_float(self)
    }
    fn next_boolean(&mut self) -> bool {
        JavaRandom::next_boolean(self)
    }
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        JavaRandom::next_int_bound(self, bound)
    }
    fn next_long(&mut self) -> i64 {
        JavaRandom::next_long(self)
    }
}

/// A site's own random.
pub struct SiteDraws<'a>(pub &'a mut dyn Site);

impl Draws for SiteDraws<'_> {
    fn next_float(&mut self) -> f32 {
        self.0.next_float()
    }
    fn next_boolean(&mut self) -> bool {
        self.0.next_boolean()
    }
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        self.0.next_int_bound(bound)
    }
    fn next_long(&mut self) -> i64 {
        self.0.next_long()
    }
}

/// (width, inner height) of each room.
pub fn size(role: RoomRole) -> (i32, i32) {
    match role {
        RoomRole::Entrance => (STAIR_SIZE, 0),
        RoomRole::Antechamber | RoomRole::Vault => (13, 5),
        RoomRole::EncounterSmall => (13, 6),
        RoomRole::TrapCorridor => (7, 4),
        RoomRole::EncounterLarge | RoomRole::Puzzle => (15, 7),
        RoomRole::Gate | RoomRole::SideVault => (11, 5),
        RoomRole::Champion => (15, 8),
        RoomRole::Boss => (2 * CELL - 1, 12),
        RoomRole::Secret => (9, 4),
        RoomRole::Reliquary => (13, 6),
    }
}

/// The Challenge tier, from how far out the entrance is.
pub fn tier(theme: Theme, x: i32, z: i32, random: &mut dyn Draws) -> i32 {
    let distance = (f64::from(x) * f64::from(x) + f64::from(z) * f64::from(z)).sqrt();
    let mut tier = 1 + (distance / f64::from(TIER_STEP)) as i32;
    if random.next_float() < 0.25 {
        tier += if random.next_boolean() { 1 } else { -1 };
    }
    let max = if distance >= f64::from(FAR_OUT) {
        4
    } else {
        theme.max_near_tier()
    };
    tier.max(theme.min_tier()).min(max).clamp(1, 4)
}

fn main_path(random: &mut dyn Draws) -> Vec<RoomRole> {
    let mut roles = vec![
        RoomRole::Entrance,
        RoomRole::Antechamber,
        RoomRole::EncounterSmall,
        RoomRole::TrapCorridor,
        RoomRole::EncounterLarge,
        RoomRole::Gate,
        RoomRole::Puzzle,
    ];
    if random.next_boolean() {
        roles.push(RoomRole::EncounterSmall);
    }
    roles.push(RoomRole::Champion);
    roles
}

fn straight(role: RoomRole) -> bool {
    matches!(role, RoomRole::TrapCorridor | RoomRole::Gate)
}

fn branch_host(role: RoomRole) -> bool {
    matches!(
        role,
        RoomRole::Antechamber
            | RoomRole::EncounterSmall
            | RoomRole::EncounterLarge
            | RoomRole::Puzzle
            | RoomRole::Champion
    )
}

/// Where the dungeon goes: the grid's corner, the ground at the entrance and the dungeon's floor level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanSite {
    pub start_key: i64,
    pub grid_min_x: i32,
    pub grid_min_z: i32,
    pub top: i32,
    pub floor_y: i32,
}

impl PlanSite {
    fn cell_min_x(&self, cell: i32) -> i32 {
        self.grid_min_x + cell * CELL
    }
    fn cell_min_z(&self, cell: i32) -> i32 {
        self.grid_min_z + cell * CELL
    }
    fn cell_centre_x(&self, cell: i32) -> i32 {
        self.cell_min_x(cell) + CELL / 2 - 1
    }
    fn cell_centre_z(&self, cell: i32) -> i32 {
        self.cell_min_z(cell) + CELL / 2 - 1
    }
    pub fn entrance(&self) -> Pos {
        [
            self.cell_centre_x(MIDDLE),
            self.top + 1,
            self.cell_centre_z(MIDDLE),
        ]
    }
}

#[derive(Clone, Debug)]
struct Room {
    id: i32,
    role: RoomRole,
    x: i32,
    z: i32,
    span: i32,
    doors: Vec<Door>,
    bbox: Option<BBox>,
}

#[derive(Clone, Copy, Debug)]
struct Link {
    a: usize,
    b: usize,
    ax: i32,
    az: i32,
    dir: Dir,
    hidden: bool,
}

/// `Direction.getId` order (down, up, north, south, west, east) isn't needed: options carry the `Dir`.
struct Grid {
    cells: [[Option<usize>; GRID as usize]; GRID as usize],
    rooms: Vec<Room>,
    links: Vec<Link>,
}

impl Grid {
    fn new() -> Self {
        Self {
            cells: [[None; GRID as usize]; GRID as usize],
            rooms: Vec::new(),
            links: Vec::new(),
        }
    }

    fn inside(x: i32, z: i32) -> bool {
        x >= 0 && z >= 0 && x < GRID && z < GRID
    }

    fn free(&self, x: i32, z: i32) -> bool {
        Self::inside(x, z) && self.cells[x as usize][z as usize].is_none()
    }

    fn add(&mut self, role: RoomRole, x: i32, z: i32, span: i32) -> usize {
        let id = self.rooms.len();
        self.rooms.push(Room {
            id: id as i32,
            role,
            x,
            z,
            span,
            doors: Vec::new(),
            bbox: None,
        });
        for i in 0..span {
            for j in 0..span {
                self.cells[(x + i) as usize][(z + j) as usize] = Some(id);
            }
        }
        id
    }

    fn free_neighbours(&self, x: i32, z: i32) -> usize {
        HORIZONTAL
            .iter()
            .filter(|d| self.free(x + d.dx(), z + d.dz()))
            .count()
    }

    fn walk(&mut self, random: &mut dyn Draws, path: &[RoomRole]) -> bool {
        let mut previous = self.add(path[0], MIDDLE, MIDDLE, 1);
        let (mut last_x, mut last_z) = (MIDDLE, MIDDLE);
        let mut last_dir: Option<Dir> = None;
        for &role in &path[1..] {
            let mut options = Vec::new();
            for d in HORIZONTAL {
                let nx = last_x + d.dx();
                let nz = last_z + d.dz();
                if !self.free(nx, nz) {
                    continue;
                }
                if straight(self.rooms[previous].role) && Some(d) != last_dir {
                    continue;
                }
                // A room walked straight through needs the cell beyond it free too.
                if straight(role) && !self.free(nx + d.dx(), nz + d.dz()) {
                    continue;
                }
                // Don't walk into a dead end before the path is done.
                self.cells[nx as usize][nz as usize] = Some(previous);
                let exits = self.free_neighbours(nx, nz);
                self.cells[nx as usize][nz as usize] = None;
                if exits == 0 {
                    continue;
                }
                options.push(d);
            }
            if options.is_empty() {
                return false;
            }
            // Mostly keep going the same way, so the path wanders rather than coils.
            let d = match last_dir {
                Some(l) if options.contains(&l) && random.next_float() < 0.4 => l,
                _ => options[random.next_int_bound(options.len() as i32) as usize],
            };
            let nx = last_x + d.dx();
            let nz = last_z + d.dz();
            let room = self.add(role, nx, nz, 1);
            self.links.push(Link {
                a: previous,
                b: room,
                ax: last_x,
                az: last_z,
                dir: d,
                hidden: false,
            });
            previous = room;
            last_x = nx;
            last_z = nz;
            last_dir = Some(d);
        }
        true
    }

    fn place_boss(&mut self, random: &mut dyn Draws) -> bool {
        let champion = self.rooms.len() - 1;
        let (cx, cz) = (self.rooms[champion].x, self.rooms[champion].z);
        let mut options = Vec::new();
        for d in HORIZONTAL {
            let ex = cx + d.dx();
            let ez = cz + d.dz();
            for shift in -1..=0 {
                // The block's corner, so that (ex, ez) is one of its cells on the champion's side
                let bx = if d.axis() == Axis::X {
                    if d.dx() > 0 { ex } else { ex - 1 }
                } else {
                    ex + shift
                };
                let bz = if d.axis() == Axis::Z {
                    if d.dz() > 0 { ez } else { ez - 1 }
                } else {
                    ez + shift
                };
                if self.free(bx, bz)
                    && self.free(bx + 1, bz)
                    && self.free(bx, bz + 1)
                    && self.free(bx + 1, bz + 1)
                {
                    options.push((bx, bz, d));
                }
            }
        }
        if options.is_empty() {
            return false;
        }
        let (bx, bz, d) = options[random.next_int_bound(options.len() as i32) as usize];
        let boss = self.add(RoomRole::Boss, bx, bz, 2);
        self.links.push(Link {
            a: champion,
            b: boss,
            ax: cx,
            az: cz,
            dir: d,
            hidden: false,
        });
        true
    }

    /// The vault or reliquary: one cell off the boss room's 2x2.
    fn place_off_boss(&mut self, random: &mut dyn Draws, boss: usize, role: RoomRole) -> bool {
        let (bx, bz) = (self.rooms[boss].x, self.rooms[boss].z);
        let mut options = Vec::new();
        for i in 0..2 {
            for j in 0..2 {
                let cx = bx + i;
                let cz = bz + j;
                for d in HORIZONTAL {
                    if self.free(cx + d.dx(), cz + d.dz()) {
                        options.push((cx, cz, d));
                    }
                }
            }
        }
        if options.is_empty() {
            return false;
        }
        let (cx, cz, d) = options[random.next_int_bound(options.len() as i32) as usize];
        let room = self.add(role, cx + d.dx(), cz + d.dz(), 1);
        self.links.push(Link {
            a: boss,
            b: room,
            ax: cx,
            az: cz,
            dir: d,
            hidden: false,
        });
        true
    }

    fn place_vault(&mut self, random: &mut dyn Draws) -> bool {
        let boss = self.rooms.len() - 1;
        self.place_off_boss(random, boss, RoomRole::Vault)
    }

    fn place_reliquary(&mut self, random: &mut dyn Draws) -> bool {
        match self.rooms.iter().rposition(|r| r.role == RoomRole::Boss) {
            Some(boss) => self.place_off_boss(random, boss, RoomRole::Reliquary),
            None => false,
        }
    }

    fn place_branches(&mut self, random: &mut dyn Draws) -> bool {
        let mut branches = vec![RoomRole::Secret];
        if random.next_boolean() {
            branches.push(RoomRole::SideVault);
        }
        for role in branches {
            let mut options = Vec::new();
            for (host, r) in self.rooms.iter().enumerate() {
                if !branch_host(r.role) {
                    continue;
                }
                for d in HORIZONTAL {
                    if self.free(r.x + d.dx(), r.z + d.dz()) {
                        options.push((host, r.x, r.z, d));
                    }
                }
            }
            if options.is_empty() {
                if role == RoomRole::Secret {
                    return false;
                }
                continue;
            }
            let (host, ax, az, d) = options[random.next_int_bound(options.len() as i32) as usize];
            let room = self.add(role, ax + d.dx(), az + d.dz(), 1);
            self.links.push(Link {
                a: host,
                b: room,
                ax,
                az,
                dir: d,
                hidden: role == RoomRole::Secret,
            });
        }
        true
    }
}

/// The planned dungeon: its pieces in the Java's order, and its rooms' roles.
pub struct Layout {
    pub info: Info,
    pub pieces: Vec<DungeonPiece>,
    pub roles: Vec<RoomRole>,
}

/// Plans a dungeon on `site`, or `None` if 64 tries all failed.
pub fn plan(random: &mut dyn Draws, site: &PlanSite, theme: Theme) -> Option<Layout> {
    let entrance = site.entrance();
    let tier = tier(theme, entrance[0], entrance[2], random);
    let info = Info {
        start_key: site.start_key,
        theme,
        tier,
        floor_y: site.floor_y,
    };
    let path = main_path(random);
    for _ in 0..ATTEMPTS {
        let mut grid = Grid::new();
        if grid.walk(random, &path)
            && grid.place_boss(random)
            && grid.place_vault(random)
            && (!theme.has_reliquary() || grid.place_reliquary(random))
            && grid.place_branches(random)
        {
            return Some(layout(info, site, grid, random));
        }
    }
    None
}

fn link_along(site: &PlanSite, link: &Link) -> i32 {
    if link.dir.axis() == Axis::Z {
        site.cell_centre_x(link.ax)
    } else {
        site.cell_centre_z(link.az)
    }
}

fn layout(info: Info, site: &PlanSite, mut grid: Grid, random: &mut dyn Draws) -> Layout {
    // Doors first: a room's shape (the trap corridor's direction) depends on them.
    for link in grid.links.clone() {
        let along = link_along(site, &link);
        grid.rooms[link.a].doors.push(Door {
            side: link.dir,
            along,
            hidden: link.hidden,
        });
        grid.rooms[link.b].doors.push(Door {
            side: link.dir.opposite(),
            along,
            hidden: false,
        });
    }
    let mut pieces = Vec::new();
    for i in 0..grid.rooms.len() {
        let piece = room_piece(info, site, &grid.rooms[i], random);
        grid.rooms[i].bbox = Some(piece.bbox);
        pieces.push(piece);
        if grid.rooms[i].role == RoomRole::Entrance {
            let cx = site.cell_centre_x(grid.rooms[i].x);
            let cz = site.cell_centre_z(grid.rooms[i].z);
            pieces.push(DungeonPiece {
                kind: Kind::Entrance,
                info,
                bbox: entrance_box(cx, cz, site.top),
                seed: random.next_long(),
                room_id: -1,
                role: None,
                height: 0,
                doors: Vec::new(),
                top: site.top,
                axis: Axis::X,
            });
        }
    }
    for link in &grid.links {
        let along = link_along(site, link);
        let a = grid.rooms[link.a].bbox.expect("room placed");
        let b = grid.rooms[link.b].bbox.expect("room placed");
        let seed = random.next_long();
        if let Some(corridor) = corridor_between(info, &a, &b, link.dir.axis(), along, seed) {
            pieces.push(corridor);
        }
    }
    // TODO(merge): campaign — the Java hands every room the whole plan (`DungeonState` summary) for its ward.
    Layout {
        info,
        pieces,
        roles: grid.rooms.iter().map(|r| r.role).collect(),
    }
}

/// `DungeonCorridorPiece.between`: the corridor filling the gap between two rooms' walls, if there is one.
fn corridor_between(
    info: Info,
    a: &BBox,
    b: &BBox,
    axis: Axis,
    line: i32,
    seed: i64,
) -> Option<DungeonPiece> {
    let y1 = info.floor_y - 1;
    let y2 = info.floor_y + CORRIDOR_HEIGHT + 2;
    let half = CORRIDOR_WIDTH / 2;
    let bbox = if axis == Axis::X {
        let from = a.max[0].min(b.max[0]) + 1;
        let to = a.min[0].max(b.min[0]) - 1;
        if to < from {
            return None;
        }
        BBox::new([from, y1, line - half], [to, y2, line + half])
    } else {
        let from = a.max[2].min(b.max[2]) + 1;
        let to = a.min[2].max(b.min[2]) - 1;
        if to < from {
            return None;
        }
        BBox::new([line - half, y1, from], [line + half, y2, to])
    };
    Some(DungeonPiece {
        kind: Kind::Corridor,
        info,
        bbox,
        seed,
        room_id: -1,
        role: None,
        height: CORRIDOR_HEIGHT,
        doors: Vec::new(),
        top: 0,
        axis,
    })
}

fn room_piece(info: Info, site: &PlanSite, room: &Room, random: &mut dyn Draws) -> DungeonPiece {
    let seed = random.next_long();
    let mut cx = site.cell_centre_x(room.x);
    let mut cz = site.cell_centre_z(room.z);
    if room.role == RoomRole::Entrance {
        let side = room.doors[0].side;
        return DungeonPiece {
            kind: Kind::Stair,
            info,
            bbox: BBox::new(
                [cx - 3, info.floor_y - 1, cz - 3],
                [cx + 3, site.top + 7, cz + 3],
            ),
            seed,
            room_id: room.id,
            role: Some(RoomRole::Entrance),
            height: site.top - info.floor_y,
            doors: vec![Door {
                side,
                along: if side.axis() == Axis::Z { cx } else { cz },
                hidden: false,
            }],
            top: site.top,
            axis: Axis::X,
        };
    }
    let (w, h) = size(room.role);
    let (mut width, mut depth) = (w, w);
    if room.span == 2 {
        cx = site.cell_min_x(room.x) + CELL - 1;
        cz = site.cell_min_z(room.z) + CELL - 1;
    }
    if room.role == RoomRole::TrapCorridor {
        let along_x = room.doors[0].side.axis() == Axis::X;
        width = if along_x { CELL } else { w };
        depth = if along_x { w } else { CELL };
    }
    let kind = match room.role {
        RoomRole::Antechamber => Kind::Antechamber,
        RoomRole::EncounterSmall | RoomRole::EncounterLarge => Kind::Encounter,
        RoomRole::TrapCorridor => Kind::TrapCorridor,
        RoomRole::Gate => Kind::Gate,
        RoomRole::Puzzle => Kind::Puzzle,
        RoomRole::Champion => Kind::Champion,
        RoomRole::Boss => Kind::Boss,
        RoomRole::Vault | RoomRole::SideVault => Kind::Vault,
        RoomRole::Secret => Kind::Secret,
        RoomRole::Reliquary => Kind::Reliquary,
        RoomRole::Entrance => unreachable!(),
    };
    DungeonPiece {
        kind,
        info,
        bbox: DungeonPiece::room_box(cx, cz, width, depth, info.floor_y, h),
        seed,
        room_id: room.id,
        role: Some(room.role),
        height: h,
        doors: room.doors.clone(),
        top: 0,
        axis: Axis::X,
    }
}

/// `Terrain.findSite`: dry land at the entrance, the footprint well under dry ground, and room below.
pub fn find_site(site: &mut dyn Site, theme: Theme, anywhere: bool) -> Option<PlanSite> {
    let [chunk_x, chunk_z] = site.chunk();
    let grid_min_x = chunk_x * 16 - MIDDLE * CELL;
    let grid_min_z = chunk_z * 16 - MIDDLE * CELL;
    let ex = grid_min_x + MIDDLE * CELL + CELL / 2 - 1;
    let ez = grid_min_z + MIDDLE * CELL + CELL / 2 - 1;
    let sea_level = site.sea_level();
    let height = |s: &mut dyn Site, x: i32, z: i32, kind: Heightmap| s.height(x, z, kind) - 1;
    // The entrance: dry land in an allowed biome
    let top = height(site, ex, ez, Heightmap::WorldSurfaceWg);
    if !anywhere && (top != height(site, ex, ez, Heightmap::OceanFloorWg) || top < sea_level) {
        return None;
    }
    if !anywhere && !site.biome_ok(ex, top, ez) {
        return None;
    }
    // The whole footprint has to be well under dry ground
    let samples = 5;
    let mut lowest = top;
    let mut wet = 0;
    let step = (GRID * CELL - 8) / (samples - 1);
    for i in 0..samples {
        for j in 0..samples {
            let x = grid_min_x + 4 + i * step;
            let z = grid_min_z + 4 + j * step;
            let surface = height(site, x, z, Heightmap::WorldSurfaceWg);
            let floor = height(site, x, z, Heightmap::OceanFloorWg);
            if floor < surface {
                wet += 1;
            }
            lowest = lowest.min(floor);
        }
    }
    if !anywhere && wet > 2 {
        return None;
    }
    let key = chunk_key(chunk_x, chunk_z);
    let mut floor_y = lowest.min(sea_level) - DEPTH;
    if theme.deep() {
        // The Dwarven Ruin: deep down, at a level of its own between y -30 and 0.
        let mut depth =
            JavaRandom::new(site.seed() ^ key.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64));
        floor_y = floor_y.min(depth.next_int_bound(DEEP_MAX_Y - DEEP_MIN_Y + 1) + DEEP_MIN_Y);
    }
    if floor_y - 4 <= site.min_y() {
        return None;
    }
    Some(PlanSite {
        start_key: key,
        grid_min_x,
        grid_min_z,
        top,
        floor_y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> PlanSite {
        PlanSite {
            start_key: chunk_key(10, -4),
            grid_min_x: 160 - 48,
            grid_min_z: -64 - 48,
            top: 70,
            floor_y: 43,
        }
    }

    #[test]
    fn plans_every_room_of_the_main_path() {
        for theme in Theme::ALL {
            for seed in 0..40 {
                let mut r = JavaRandom::new(seed);
                let layout = plan(&mut r, &site(), theme).expect("plans");
                let roles = &layout.roles;
                assert_eq!(roles[0], RoomRole::Entrance);
                for role in [
                    RoomRole::Boss,
                    RoomRole::Vault,
                    RoomRole::Secret,
                    RoomRole::Champion,
                    RoomRole::Puzzle,
                ] {
                    assert_eq!(
                        roles.iter().filter(|&&r| r == role).count(),
                        1,
                        "{role:?} in {roles:?}"
                    );
                }
                assert_eq!(roles.contains(&RoomRole::Reliquary), theme.has_reliquary());
                // No two rooms overlap
                let rooms: Vec<_> = layout.pieces.iter().filter(|p| p.room_id >= 0).collect();
                for (i, a) in rooms.iter().enumerate() {
                    for b in &rooms[i + 1..] {
                        assert!(
                            !a.bbox.intersects(&b.bbox),
                            "{:?} overlaps {:?}",
                            a.kind,
                            b.kind
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn tier_grows_with_distance() {
        let mut r = JavaRandom::new(1);
        assert!(tier(Theme::Crypt, 0, 0, &mut r) <= 2);
        let mut r = JavaRandom::new(1);
        assert!(tier(Theme::GoblinWarren, 9000, 0, &mut r) >= 3);
        let mut r = JavaRandom::new(1);
        assert!(tier(Theme::DwarvenRuin, 0, 0, &mut r) >= 2);
    }
}
