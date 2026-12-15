//! The single obstacle-aura tick (Java `ObstacleAuras`). Each tick it works out which auras are due, looks up each
//! player's nearby obstacle blocks in the [`index`](super::index) once (at the largest range any of them needs,
//! see [`Nearby`]), and hands that to each due type's [`ObstacleType::aura_tick`](super::ObstacleType::aura_tick)
//! in registration order. Before those, the per-player obstacle senses:
//! - Ranger passive Perception (every [`PASSIVE_INTERVAL`] ticks) against the Hidden Doors round them.
//! - Outlines (every [`OUTLINE_INTERVAL`] ticks): a found, still-sealed Hidden Door outlined in gold dust within
//!   [`OUTLINE_RANGE`] blocks.
//! - Lock glint (every [`OUTLINE_INTERVAL`] ticks): Rogues and Rangers see gold on locked chests within
//!   [`GLINT_RANGE`] blocks.
//!
//! TODO(horizon-api): no per-player particle send (`ServerWorld.spawnParticles(player, ...)`). Outlines and glints
//! are drawn for everyone, so they're only drawn while every player within [`PRIVACY_RANGE`] blocks would see
//! them (knows the door / is a Rogue or Ranger); otherwise they'd give the door or the lock away.

use std::collections::{HashMap, HashSet};

use mod_api::{LevelRef, PlayerRef, ServerHost};

use crate::core::DndClass;
use crate::d20::scores::Skill;
use crate::d20::{lockpicking, perception, sheet};

use super::hidden::{self, How, PASSIVE_RANGE};
use super::{At, all, fx, groups, index, is_sealed};

pub const PASSIVE_INTERVAL: i64 = 20;
pub const OUTLINE_INTERVAL: i64 = 10;
pub const OUTLINE_RANGE: i32 = 16;
pub const GLINT_RANGE: i32 = 6;
/// How far round a private outline or glint other players must also be entitled to it.
pub const PRIVACY_RANGE: f64 = 32.0;

const OUTLINE: [f32; 3] = [1.0, 0.82, 0.25];
const GLINT: [f32; 3] = [1.0, 0.9, 0.35];

/// Each player's indexed obstacle blocks this tick, looked up once per player (at `range`) and shared by every
/// aura that asks.
pub struct Nearby {
    level: LevelRef,
    range: i32,
    by_player: HashMap<u128, Vec<[i32; 3]>>,
}

impl Nearby {
    pub fn new(level: LevelRef, range: i32) -> Nearby {
        Nearby {
            level,
            range,
            by_player: HashMap::new(),
        }
    }

    /// The obstacle blocks within `radius` blocks of the player's block position.
    pub fn within(
        &mut self,
        host: &dyn mod_api::Host,
        player: PlayerRef,
        radius: i32,
    ) -> Vec<[i32; 3]> {
        let centre = fx::block_of(fx::pos_of(host, player.entity()));
        if radius > self.range {
            return index::within(host, self.level, centre, radius);
        }
        let (level, range) = (self.level, self.range);
        let all = self
            .by_player
            .entry(player.uuid())
            .or_insert_with(|| index::within(host, level, centre, range))
            .clone();
        if radius == self.range {
            return all;
        }
        let max = f64::from(radius) * f64::from(radius);
        all.into_iter()
            .filter(|p| fx::block_dist_sq(*p, centre) <= max)
            .collect()
    }
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    let auras: Vec<_> = all()
        .into_iter()
        .filter(|t| t.aura_interval() > 0)
        .collect();
    for level in host.levels().list_levels() {
        let players = fx::players(host, level);
        if players.is_empty() {
            continue;
        }
        let time = fx::now(host, level);
        let passive = time % PASSIVE_INTERVAL == 0;
        let outline = time % OUTLINE_INTERVAL == 0;
        let mut range = (if passive {
            PASSIVE_RANGE.ceil() as i32
        } else {
            0
        })
        .max(if outline { OUTLINE_RANGE } else { 0 });
        let due: Vec<_> = auras
            .iter()
            .filter(|t| time % t.aura_interval() == 0)
            .cloned()
            .collect();
        for t in &due {
            range = range.max(t.aura_range());
        }
        if !passive && !outline && due.is_empty() {
            continue;
        }
        let mut nearby = Nearby::new(level, range);
        if passive || outline {
            senses(host, level, &players, &mut nearby, passive, outline);
        }
        for t in due {
            t.aura_tick(host, level, &players, &mut nearby);
        }
    }
}

fn senses(
    host: &mut dyn ServerHost,
    level: LevelRef,
    players: &[PlayerRef],
    nearby: &mut Nearby,
    passive: bool,
    outline: bool,
) {
    for &player in players {
        if !crate::d20::Creature::player(player).alive(host)
            || player.is_spectator(host).unwrap_or(false)
        {
            continue;
        }
        let class = sheet::class_of(host, player.uuid());
        if passive && class == DndClass::Ranger && !fx::creative(host, player) {
            ranger_senses(host, level, player, nearby);
        }
        if outline {
            outline_known_doors(host, level, player, players, nearby);
        }
        if outline && matches!(class, DndClass::Rogue | DndClass::Ranger) {
            lock_glint(host, level, player, players);
        }
    }
}

/// A Ranger's passive Perception against the hidden doors round them.
fn ranger_senses(
    host: &mut dyn ServerHost,
    level: LevelRef,
    ranger: PlayerRef,
    nearby: &mut Nearby,
) {
    let me = fx::pos_of(host, ranger.entity());
    for pos in nearby.within(host, ranger, PASSIVE_RANGE.ceil() as i32) {
        let at = At { level, pos };
        if fx::dist_sq(me, fx::centre(pos)) > PASSIVE_RANGE * PASSIVE_RANGE || !is_sealed(host, at)
        {
            continue;
        }
        let Some(door) = hidden::door_at(host, at) else {
            continue;
        };
        if !door.hidden_to(host, at, ranger) {
            continue;
        }
        let tier = groups::fields(host, at).map_or(super::Tier::Medium, |f| f.tier());
        if perception::notices_passively(host, ranger, Skill::Investigation, tier.dc()) {
            door.reveal(host, at, ranger, How::Passive);
        }
    }
}

/// Whether every other player within [`PRIVACY_RANGE`] of `at` passes `entitled`.
pub(crate) fn private_ok(
    host: &mut dyn ServerHost,
    players: &[PlayerRef],
    at: [f64; 3],
    mut entitled: impl FnMut(&mut dyn ServerHost, PlayerRef) -> bool,
) -> bool {
    players.iter().all(|p| {
        fx::dist_sq(fx::pos_of(host, p.entity()), at) > PRIVACY_RANGE * PRIVACY_RANGE
            || entitled(host, *p)
    })
}

/// Gold outlines round the found doors this player knows about.
fn outline_known_doors(
    host: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    players: &[PlayerRef],
    nearby: &mut Nearby,
) {
    let mut done = HashSet::new();
    for pos in nearby.within(host, player, OUTLINE_RANGE) {
        if done.contains(&pos) {
            continue;
        }
        let at = At { level, pos };
        if !is_sealed(host, at)
            || hidden::door_at(host, at).is_none()
            || !hidden::knows(host, at, player.uuid())
        {
            continue;
        }
        let group = groups::group(host, at);
        done.extend(group.iter().copied());
        let mut lo = [i32::MAX; 3];
        let mut hi = [i32::MIN; 3];
        for p in &group {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i] + 1);
            }
        }
        let centre = fx::centre(pos);
        if !private_ok(host, players, centre, |h, p| hidden::knows(h, at, p.uuid())) {
            continue;
        }
        let lo = [
            f64::from(lo[0]) - 0.02,
            f64::from(lo[1]) - 0.02,
            f64::from(lo[2]) - 0.02,
        ];
        let hi = [
            f64::from(hi[0]) + 0.02,
            f64::from(hi[1]) + 0.02,
            f64::from(hi[2]) + 0.02,
        ];
        draw_box(host, level, lo, hi);
    }
}

/// The 12 edges of a box in dust, one point every quarter block.
fn draw_box(host: &mut dyn ServerHost, level: LevelRef, lo: [f64; 3], hi: [f64; 3]) {
    let mut points = Vec::new();
    for (a, b) in box_edges(lo, hi) {
        let length = (0..3).map(|i| (b[i] - a[i]).abs()).fold(0.0, f64::max);
        let steps = ((length * 4.0).round() as i32).max(1);
        for s in 0..=steps {
            let t = f64::from(s) / f64::from(steps);
            points.push([
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]);
        }
    }
    if let Some(p) = fx::particle("minecraft:dust") {
        level.send_particles_at(
            host,
            &mod_api::ParticleOptions::dust(p, OUTLINE, 0.8),
            None,
            &points,
            [0.0; 3],
            0.0,
            1,
        );
    }
}

/// The 12 edges of the box from `lo` to `hi`.
pub fn box_edges(lo: [f64; 3], hi: [f64; 3]) -> Vec<([f64; 3], [f64; 3])> {
    let mut out = Vec::with_capacity(12);
    for y in [lo[1], hi[1]] {
        for z in [lo[2], hi[2]] {
            out.push(([lo[0], y, z], [hi[0], y, z]));
        }
        for x in [lo[0], hi[0]] {
            out.push(([x, y, lo[2]], [x, y, hi[2]]));
        }
    }
    for x in [lo[0], hi[0]] {
        for z in [lo[2], hi[2]] {
            out.push(([x, lo[1], z], [x, hi[1], z]));
        }
    }
    out
}

/// A glint of gold on each locked chest near a Rogue or Ranger.
fn lock_glint(
    host: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    players: &[PlayerRef],
) {
    let at = fx::block_of(fx::pos_of(host, player.entity()));
    let r = GLINT_RANGE;
    let Some(found) = level.block_entities(
        host,
        [at[0] - r, at[1] - r, at[2] - r],
        [at[0] + r + 1, at[1] + r + 1, at[2] + r + 1],
    ) else {
        return;
    };
    let max = f64::from(r * r);
    for be in found {
        if !matches!(
            be.id.as_str(),
            "minecraft:chest" | "minecraft:trapped_chest"
        ) || fx::block_dist_sq(be.pos, at) > max
            || !lockpicking::is_locked(host, level, be.pos)
        {
            continue;
        }
        let spot = [
            f64::from(be.pos[0]) + 0.5,
            f64::from(be.pos[1]) + 0.75,
            f64::from(be.pos[2]) + 0.5,
        ];
        if private_ok(host, players, spot, |h, p| {
            matches!(
                sheet::class_of(h, p.uuid()),
                DndClass::Rogue | DndClass::Ranger
            )
        }) {
            fx::dust(host, level, spot, GLINT, 0.6, 4, [0.3, 0.2, 0.3], 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_has_twelve_edges() {
        let edges = box_edges([0.0; 3], [1.0, 2.0, 3.0]);
        assert_eq!(edges.len(), 12);
        let total: f64 = edges
            .iter()
            .map(|(a, b)| (0..3).map(|i| (b[i] - a[i]).abs()).sum::<f64>())
            .sum();
        assert!((total - 4.0 * (1.0 + 2.0 + 3.0)).abs() < 1e-9);
    }
}
