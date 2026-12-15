//! Keeps the fortress inside its mountain (Java `CladdingPiece`). Where the mountainside is too thin to cover a
//! room, this heaps rock over and around it, sloping down to the natural ground, so no bare walls or roofs
//! stick out. It only fills open air from above (never a room's inside, which is roofed over) and leaves the
//! approach to the gate clear. Added after every room, so it runs last.

use super::mc_hash;
use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::canvas::{BBox, Canvas, Pos, Probe};
use crate::world::layout::dir::Dir;
use crate::world::layout::{Piece, PieceData};
use std::collections::HashMap;

/// How far out from a room the heap spreads.
const MARGIN: i32 = 7;
/// Rock over a room's roof.
pub const COVER: i32 = 2;
/// How quickly the heap falls away from a room's walls, per block out.
const SLOPE: f64 = 2.5;
/// How far below the fortress floor a column is filled at most.
const MAX_FILL: i32 = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CladdingPiece {
    /// Room boxes as minX, minZ, maxX, maxZ, maxY.
    rooms: Vec<[i32; 5]>,
    bbox: BBox,
    gate_x: i32,
    gate_z: i32,
    inward: Dir,
    clear_depth: i32,
}

impl CladdingPiece {
    pub fn new(rooms: &[BBox], gate: Pos, inward: Dir, clear_depth: i32) -> Self {
        let mut all = rooms[0];
        for r in rooms {
            all.encapsulate(r);
        }
        let bbox = BBox::new(
            [
                all.min[0] - MARGIN,
                all.min[1] - MAX_FILL,
                all.min[2] - MARGIN,
            ],
            [all.max[0] + MARGIN, all.max[1] + COVER, all.max[2] + MARGIN],
        );
        let rooms = rooms
            .iter()
            .map(|b| [b.min[0], b.min[2], b.max[0], b.max[2], b.max[1]])
            .collect();
        Self {
            rooms,
            bbox,
            gate_x: gate[0],
            gate_z: gate[2],
            inward,
            clear_depth,
        }
    }

    pub fn load(f: &PieceData) -> Result<Self, String> {
        let count = f.get_int("RoomCount")?;
        let mut rooms = Vec::with_capacity(count as usize);
        for i in 0..count {
            let a = f.get_pos(&format!("RoomA{i}"))?;
            let b = f.get_pos(&format!("RoomB{i}"))?;
            rooms.push([a[0], a[1], a[2], b[0], b[1]]);
        }
        Ok(Self {
            rooms,
            bbox: BBox::new(f.get_pos("Min")?, f.get_pos("Max")?),
            gate_x: f.get_int("GateX")?,
            gate_z: f.get_int("GateZ")?,
            inward: Dir::from_horizontal(f.get_int("In")?),
            clear_depth: f.get_int("ClearDepth")?,
        })
    }

    /// The top of the heap over a column, or `None` where there isn't one.
    fn heap_top(&self, x: i32, z: i32) -> Option<i32> {
        // In front of the facade stays open.
        let along = (x - self.gate_x) * self.inward.dx() + (z - self.gate_z) * self.inward.dz();
        if along < self.clear_depth {
            return None;
        }
        let mut top = None;
        for r in &self.rooms {
            let dx = 0.max((r[0] - x).max(x - r[2]));
            let dz = 0.max((r[1] - z).max(z - r[3]));
            let d = f64::from(dx * dx + dz * dz).sqrt();
            if d > f64::from(MARGIN) {
                continue;
            }
            // A little lumpiness so the heap doesn't look poured from a mould.
            let lump = (((mc_hash(x, 0, z) as u64) >> 20) & 1) as i32;
            let t = r[4] + COVER + lump - (d * SLOPE).round() as i32;
            top = Some(top.map_or(t, |old: i32| old.max(t)));
        }
        top
    }
}

/// Small and tall flowers (`minecraft:flowers`), which a heap of rock piles through.
const FLOWERS: &[&str] = &[
    "minecraft:dandelion",
    "minecraft:poppy",
    "minecraft:blue_orchid",
    "minecraft:allium",
    "minecraft:azure_bluet",
    "minecraft:red_tulip",
    "minecraft:orange_tulip",
    "minecraft:white_tulip",
    "minecraft:pink_tulip",
    "minecraft:oxeye_daisy",
    "minecraft:cornflower",
    "minecraft:lily_of_the_valley",
    "minecraft:wither_rose",
    "minecraft:torchflower",
    "minecraft:sunflower",
    "minecraft:lilac",
    "minecraft:rose_bush",
    "minecraft:peony",
    "minecraft:pitcher_plant",
    "minecraft:pink_petals",
    "minecraft:wildflowers",
    "minecraft:flowering_azalea",
    "minecraft:flowering_azalea_leaves",
    "minecraft:mangrove_propagule",
    "minecraft:cherry_leaves",
    "minecraft:chorus_flower",
    "minecraft:spore_blossom",
    "minecraft:open_eyeblossom",
    "minecraft:closed_eyeblossom",
    "minecraft:cactus_flower",
];

/// Air, plants, snow layers and the like: things a heap of rock can be piled through.
fn is_open(p: &Probe) -> bool {
    p.air || (p.replaceable && !p.fluid) || p.leaves || FLOWERS.contains(&p.name.as_str())
}

/// The heap's top block, to blend in with the natural ground it rests on; `None` if it isn't natural.
fn natural_surface(name: &str) -> Option<&'static str> {
    match name {
        "minecraft:grass_block" | "minecraft:dirt" | "minecraft:podzol" => {
            Some("minecraft:grass_block")
        }
        "minecraft:snow_block" | "minecraft:powder_snow" | "minecraft:packed_ice" => {
            Some("minecraft:snow_block")
        }
        "minecraft:gravel" => Some("minecraft:gravel"),
        "minecraft:calcite" => Some("minecraft:calcite"),
        "minecraft:andesite" => Some("minecraft:andesite"),
        "minecraft:stone" => Some("minecraft:stone"),
        "minecraft:granite" => Some("minecraft:granite"),
        "minecraft:diorite" => Some("minecraft:diorite"),
        _ => None,
    }
}

/// The commonest natural ground at the surface of this chunk, for heaps that rest on roofs.
fn local_surface(c: &mut dyn Canvas) -> &'static str {
    let b = c.chunk_box();
    let mut counts: HashMap<&'static str, i32> = HashMap::new();
    let mut order = Vec::new();
    for x in (b.min[0]..=b.max[0]).step_by(5) {
        for z in (b.min[2]..=b.max[2]).step_by(5) {
            // TODO(horizon-api): the Java read MOTION_BLOCKING_NO_LEAVES; the canvas offers WORLD_SURFACE_WG.
            let Some(top) = c.surface(x, z, false) else {
                continue;
            };
            let Some(probe) = c.probe([x, top - 1, z]) else {
                continue;
            };
            if let Some(block) = natural_surface(&probe.name) {
                if !counts.contains_key(block) {
                    order.push(block);
                }
                *counts.entry(block).or_insert(0) += 1;
            }
        }
    }
    order
        .into_iter()
        .max_by_key(|b| counts[b])
        .unwrap_or("minecraft:stone")
}

impl Piece for CladdingPiece {
    fn kind(&self) -> &'static str {
        "cladding"
    }

    fn bbox(&self) -> BBox {
        self.bbox
    }

    fn save(&self, out: &mut PieceData) {
        out.pos("Min", self.bbox.min).pos("Max", self.bbox.max);
        out.int("RoomCount", self.rooms.len() as i32);
        for (i, r) in self.rooms.iter().enumerate() {
            out.pos(&format!("RoomA{i}"), [r[0], r[1], r[2]]);
            out.pos(&format!("RoomB{i}"), [r[3], r[4], 0]);
        }
        out.int("GateX", self.gate_x)
            .int("GateZ", self.gate_z)
            .int("In", self.inward.horizontal())
            .int("ClearDepth", self.clear_depth);
    }

    fn build(&self, c: &mut dyn Canvas) {
        let bottom = self.bbox.min[1];
        let chunk = c.chunk_box();
        let local = local_surface(c);
        for x in chunk.min[0]..=chunk.max[0] {
            for z in chunk.min[2]..=chunk.max[2] {
                let Some(top) = self.heap_top(x, z) else {
                    continue;
                };
                // Find what the heap would rest on: the first solid block down from its top.
                let mut y = top;
                let mut ground = c.probe([x, y, z]);
                while y > bottom && ground.as_ref().is_some_and(is_open) {
                    y -= 1;
                    ground = c.probe([x, y, z]);
                }
                if y >= top {
                    continue;
                }
                // Resting on a room roof: blend in with the hillside around instead.
                let surface = ground
                    .as_ref()
                    .and_then(|g| natural_surface(&g.name))
                    .unwrap_or(local);
                for fy in y + 1..=top {
                    let depth = top - fy;
                    let state = if depth == 0 {
                        surface
                    } else if surface == "minecraft:grass_block" && depth <= 2 {
                        "minecraft:dirt"
                    } else if ((mc_hash(x, fy, z) as u64) >> 24) & 7 == 0 {
                        "minecraft:andesite"
                    } else {
                        "minecraft:stone"
                    };
                    c.set([x, fy, z], BlockSpec::new(state));
                }
                // The top half of a tall plant that stood on the old ground would be left floating.
                if let Some(above) = c.probe([x, top + 1, z])
                    && !above.air
                    && is_open(&above)
                {
                    c.set([x, top + 1, z], AIR);
                }
            }
        }
    }
}
