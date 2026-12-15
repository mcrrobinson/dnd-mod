//! Obstacle groups (Java `ObstacleGroups`) and the block entity's saved fields (Java `ObstacleBlockEntity`).
//! A group is the touching blocks of one type and `GroupSeed`, flood-filled from the clicked block, so a
//! template author just paints obstacle blocks. Opening, resealing and retiering act on the whole group.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use mod_api::{BlockUpdateFlags, Compound, HostBlockStates, ServerHost};

use crate::core::nbt as cnbt;
use crate::d20::nbt;

use super::{At, ObstacleState, STATE_PROPERTY, Tier, type_at};

/// Most blocks one group can have.
pub const MAX_BLOCKS: usize = 48;
/// Set in `Data` on every block of a group once it has paid out class XP; cleared only by [`reset`].
pub const REWARDED_KEY: &str = "XpEarned";

/// The saved fields of one obstacle block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObstacleFields {
    pub tier: Option<Tier>,
    pub critical: bool,
    pub reseal_ticks: i32,
    pub opened_at: i64,
    pub group_seed: i64,
    pub data: Compound,
}

impl ObstacleFields {
    pub fn tier(&self) -> Tier {
        self.tier.unwrap_or(Tier::Medium)
    }

    pub fn decode(c: &Compound) -> ObstacleFields {
        ObstacleFields {
            tier: cnbt::string(c, "Tier").map(|t| Tier::by_name(&t, Tier::Medium)),
            critical: nbt::bool_or(c, "Critical", false),
            reseal_ticks: cnbt::int_or(c, "ResealTicks", 0),
            opened_at: nbt::long(c, "OpenedAt").unwrap_or(0),
            group_seed: nbt::long(c, "GroupSeed").unwrap_or(0),
            data: nbt::compound(c, "Data").cloned().unwrap_or_default(),
        }
    }

    pub fn encode(&self, c: &mut Compound) {
        cnbt::put_string(c, "Tier", self.tier().id());
        nbt::put_bool(c, "Critical", self.critical);
        cnbt::put_int(c, "ResealTicks", self.reseal_ticks.max(0));
        nbt::put_long(c, "OpenedAt", self.opened_at);
        nbt::put_long(c, "GroupSeed", self.group_seed);
        nbt::put_compound(c, "Data", self.data.clone());
    }
}

pub fn fields(host: &mut dyn ServerHost, at: At) -> Option<ObstacleFields> {
    let be = host.block_entity(at.level, at.pos)?;
    be.data(host).map(|c| ObstacleFields::decode(&c))
}

/// Changes one block's saved fields (saved and synced to clients).
pub fn edit(host: &mut dyn ServerHost, at: At, f: impl FnOnce(&mut ObstacleFields)) -> bool {
    let Some(be) = host.block_entity(at.level, at.pos) else {
        return false;
    };
    let Some(mut c) = be.data(host) else {
        return false;
    };
    let mut fields = ObstacleFields::decode(&c);
    f(&mut fields);
    fields.encode(&mut c);
    be.replace_data(host, c).unwrap_or(false)
}

fn neighbours(p: [i32; 3]) -> [[i32; 3]; 6] {
    [
        [p[0] + 1, p[1], p[2]],
        [p[0] - 1, p[1], p[2]],
        [p[0], p[1] + 1, p[2]],
        [p[0], p[1] - 1, p[2]],
        [p[0], p[1], p[2] + 1],
        [p[0], p[1], p[2] - 1],
    ]
}

/// A breadth-first fill from `origin` over cells `same` accepts, origin first, at most [`MAX_BLOCKS`].
pub fn flood(origin: [i32; 3], mut same: impl FnMut([i32; 3]) -> bool) -> Vec<[i32; 3]> {
    let mut found = Vec::new();
    let mut seen = HashSet::from([origin]);
    let mut queue = VecDeque::from([origin]);
    while let Some(pos) = queue.pop_front() {
        if found.len() >= MAX_BLOCKS {
            break;
        }
        found.push(pos);
        for next in neighbours(pos) {
            if seen.insert(next) && same(next) {
                queue.push_back(next);
            }
        }
    }
    found
}

/// The group containing `origin`, origin first (empty if it isn't an obstacle).
pub fn group(host: &mut dyn ServerHost, origin: At) -> Vec<[i32; 3]> {
    let Some(kind) = origin.level.block(host, origin.pos) else {
        return Vec::new();
    };
    if type_at(host, origin).is_none() {
        return Vec::new();
    }
    let Some(seed) = fields(host, origin).map(|f| f.group_seed) else {
        return Vec::new();
    };
    flood(origin.pos, |p| {
        let at = At {
            level: origin.level,
            pos: p,
        };
        at.level.block(host, p) == Some(kind)
            && fields(host, at).is_some_and(|f| f.group_seed == seed)
    })
}

pub fn open(host: &mut dyn ServerHost, origin: At) -> usize {
    set_state(host, origin, ObstacleState::Open)
}

pub fn seal(host: &mut dyn ServerHost, origin: At) -> usize {
    set_state(host, origin, ObstacleState::Sealed)
}

/// Puts the group back as new (a dungeon reset): reseals it and clears its progress keys and reward flag on
/// every block. Returns how many blocks were resealed.
pub fn reset(host: &mut dyn ServerHost, origin: At) -> usize {
    let blocks = group(host, origin);
    let changed = seal(host, origin);
    for pos in blocks {
        let at = At {
            level: origin.level,
            pos,
        };
        let Some(t) = type_at(host, at) else { continue };
        let mut keys = t.progress_keys();
        keys.push(REWARDED_KEY);
        edit(host, at, |f| {
            for k in &keys {
                f.data.remove(&(*k).into());
            }
        });
    }
    changed
}

fn set_state(host: &mut dyn ServerHost, origin: At, target: ObstacleState) -> usize {
    let mut changed = 0;
    let now = origin.level.game_time(host).unwrap_or(0);
    for pos in group(host, origin) {
        let at = At {
            level: origin.level,
            pos,
        };
        if super::state_at(host, at) == Some(target) {
            continue;
        }
        let Some(state) = origin.level.block_state(host, pos) else {
            continue;
        };
        let Ok(next) = state.with(&host.block_states(), STATE_PROPERTY, target.id()) else {
            continue;
        };
        if origin.level.set_block(
            host,
            pos,
            next,
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        ) != Ok(true)
        {
            continue;
        }
        let mut reseal = 0;
        edit(host, at, |f| {
            f.opened_at = if target == ObstacleState::Open {
                now
            } else {
                0
            };
            reseal = f.reseal_ticks;
        });
        if target == ObstacleState::Open && reseal > 0 {
            schedule_reseal(at, now + i64::from(reseal));
        }
        if let Some(t) = type_at(host, at) {
            if target == ObstacleState::Open {
                t.open_effects(host, at, changed == 0);
            } else {
                t.seal_effects(host, at, changed == 0);
            }
        }
        changed += 1;
    }
    changed
}

/// Opens the group for `ticks` (a raised portcullis): it reseals that long from now. Returns the group size.
pub fn open_for(host: &mut dyn ServerHost, origin: At, ticks: i32) -> usize {
    open(host, origin);
    let blocks = group(host, origin);
    let now = origin.level.game_time(host).unwrap_or(0);
    for pos in &blocks {
        edit(
            host,
            At {
                level: origin.level,
                pos: *pos,
            },
            |f| {
                f.reseal_ticks = ticks.max(0);
                f.opened_at = now;
            },
        );
    }
    if ticks > 0 {
        schedule_reseal(origin, now + i64::from(ticks));
    }
    blocks.len()
}

/// Whether the group at `origin` is open and will reseal on a timer.
pub fn open_on_timer(host: &mut dyn ServerHost, origin: At) -> bool {
    !super::is_sealed(host, origin) && fields(host, origin).is_some_and(|f| f.reseal_ticks > 0)
}

pub fn set_tier(host: &mut dyn ServerHost, origin: At, tier: Tier) -> usize {
    for_each(host, origin, |f| f.tier = Some(tier))
}

pub fn set_reseal_ticks(host: &mut dyn ServerHost, origin: At, ticks: i32) -> usize {
    for_each(host, origin, |f| f.reseal_ticks = ticks.max(0))
}

/// Sets a block's tier, critical flag and group seed (structure placement).
pub fn configure(
    host: &mut dyn ServerHost,
    at: At,
    tier: Tier,
    critical: bool,
    group_seed: i64,
) -> bool {
    edit(host, at, |f| {
        f.tier = Some(tier);
        f.critical = critical;
        f.group_seed = group_seed;
    })
}

fn for_each(host: &mut dyn ServerHost, origin: At, f: impl Fn(&mut ObstacleFields)) -> usize {
    let blocks = group(host, origin);
    for pos in &blocks {
        edit(
            host,
            At {
                level: origin.level,
                pos: *pos,
            },
            &f,
        );
    }
    blocks.len()
}

/// Claims the group's class XP: true the first time since it was placed or last reset. Marks every block.
pub fn claim_reward(host: &mut dyn ServerHost, origin: At) -> bool {
    let Some(f) = fields(host, origin) else {
        return false;
    };
    if nbt::bool_or(&f.data, REWARDED_KEY, false) {
        return false;
    }
    for_each(host, origin, |f| {
        nbt::put_bool(&mut f.data, REWARDED_KEY, true)
    });
    true
}

/// A per-type integer kept in the group's `Data` (0 if unset).
pub fn data_int(host: &mut dyn ServerHost, origin: At, key: &str) -> i32 {
    fields(host, origin).map_or(0, |f| cnbt::int_or(&f.data, key, 0))
}

/// Writes a per-type integer to every block of the group, so it reads the same whichever is clicked next.
pub fn set_data_int(host: &mut dyn ServerHost, origin: At, key: &str, value: i32) {
    for_each(host, origin, |f| cnbt::put_int(&mut f.data, key, value));
}

// ---------------------------------------------------------------- reseal timers

/// Groups waiting to reseal, by the tick they're due.
// TODO(horizon-api): Java's block entity ticker read `ResealTicks`/`OpenedAt` every tick, which survives a
// restart; the timers here are in memory, so a group open across a restart stays open until it's worked again.
static RESEALS: Mutex<Option<HashMap<At, i64>>> = Mutex::new(None);

pub(crate) fn schedule_reseal(at: At, due: i64) {
    if let Ok(mut r) = RESEALS.lock() {
        r.get_or_insert_with(HashMap::new).insert(at, due);
    }
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    let pending: Vec<(At, i64)> = match RESEALS.lock() {
        Ok(r) => r
            .as_ref()
            .map(|m| m.iter().map(|(a, t)| (*a, *t)).collect())
            .unwrap_or_default(),
        Err(_) => return,
    };
    for (at, due) in pending {
        let now = at.level.game_time(host).unwrap_or(0);
        if now < due {
            continue;
        }
        if let Ok(mut r) = RESEALS.lock()
            && let Some(m) = r.as_mut()
        {
            m.remove(&at);
        }
        // Still open on a timer that's up (a re-opening may have pushed it back)
        if let Some(f) = fields(host, at)
            && super::state_at(host, at) == Some(ObstacleState::Open)
            && f.reseal_ticks > 0
        {
            if now >= f.opened_at + i64::from(f.reseal_ticks) {
                seal(host, at);
            } else {
                schedule_reseal(at, f.opened_at + i64::from(f.reseal_ticks));
            }
        }
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut r) = RESEALS.lock() {
        *r = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floods_touching_cells_up_to_the_cap() {
        let wall: HashSet<[i32; 3]> = (0..3)
            .flat_map(|x| (0..3).map(move |y| [x, y, 0]))
            .collect();
        let g = flood([1, 1, 0], |p| wall.contains(&p));
        assert_eq!(g.len(), 9);
        assert_eq!(g[0], [1, 1, 0]);
        let big = flood([0, 0, 0], |p| p[2] == 0 && p[1] == 0);
        assert_eq!(big.len(), MAX_BLOCKS);
    }

    #[test]
    fn fields_round_trip() {
        let f = ObstacleFields {
            tier: Some(Tier::Hard),
            critical: true,
            reseal_ticks: 40,
            opened_at: 7,
            group_seed: -3,
            data: Compound::new(),
        };
        let mut c = Compound::new();
        f.encode(&mut c);
        assert_eq!(ObstacleFields::decode(&c), f);
        assert_eq!(
            ObstacleFields::decode(&Compound::new()).tier(),
            Tier::Medium
        );
    }
}
