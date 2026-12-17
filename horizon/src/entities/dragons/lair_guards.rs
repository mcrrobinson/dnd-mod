//! The Ancient lairs' kobold guards (Java `AncientLairGuards`), kept as data so the lair needs nothing from the
//! kobolds. The lair's pieces leave guard posts (`world::layout::ancient::guard_post`): markers tagged [`POST_TAG`],
//! with `data: {Role: "warrior"|"slinger"|"trapmaker"|"leader", Lair: {X, Y, Z}}`. When a loaded post's entity type
//! tag `#dndclasses:lair_guards/<role>` has anything in it, and the difficulty isn't Peaceful, a random type from the
//! tag takes the post: it's tagged [`GUARD_TAG`], made persistent and kept within [`GUARD_RANGE`] of the post, and the
//! marker goes. Until then the posts wait.
//!
//! Posts are checked as they load and every [`CHECK_INTERVAL`] ticks. A lair guard always stands its ground
//! (`kobolds::at_home` reads the tag).

use std::collections::HashSet;
use std::sync::Mutex;

use mod_api::{EntityRef, ServerHost, SpawnReason, Tag};

use crate::entities::common::{self as c, placed};

pub const POST_TAG: &str = "dndclasses.lair_guard_post";
pub const GUARD_TAG: &str = crate::entities::kobolds::LAIR_GUARD_TAG;
pub const CHECK_INTERVAL: u64 = 200;
/// How far a guard strays from its post.
pub const GUARD_RANGE: i32 = 12;

#[derive(Default)]
struct Posts {
    all: HashSet<u32>,
    new: HashSet<u32>,
}

static POSTS: Mutex<Option<Posts>> = Mutex::new(None);

fn posts<R>(f: impl FnOnce(&mut Posts) -> R) -> R {
    f(POSTS.lock().unwrap().get_or_insert_with(Posts::default))
}

/// `entity_join_level` / `entity_leave_level` of a marker: keeps the loaded posts.
pub fn note_marker(host: &mut dyn ServerHost, id: u32, joined: bool) {
    if !joined {
        posts(|p| {
            p.all.remove(&id);
            p.new.remove(&id);
        });
        return;
    }
    let is_post = host
        .entity(id)
        .and_then(|e| e.tags(host))
        .is_some_and(|t| t.iter().any(|t| t == POST_TAG));
    if is_post {
        posts(|p| {
            p.all.insert(id);
            p.new.insert(id);
        });
    }
}

pub fn clear() {
    *POSTS.lock().unwrap() = None;
}

/// The entity type tag a post of `role` raises its guard from.
pub fn tag(role: &str) -> String {
    format!("{}:lair_guards/{role}", crate::core::MOD_ID)
}

/// `AncientLairGuards.tick` (end of each server tick).
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let all = tick.is_multiple_of(CHECK_INTERVAL);
    let due: Vec<u32> = posts(|p| {
        if p.all.is_empty() || !all && p.new.is_empty() {
            return Vec::new();
        }
        let due = if all { &p.all } else { &p.new };
        let due = due.iter().copied().collect();
        p.new.clear();
        due
    });
    for id in due {
        let Some(marker) = host.entity(id) else {
            posts(|p| p.all.remove(&id));
            continue;
        };
        if raise(host, marker).is_some() {
            posts(|p| p.all.remove(&id));
        }
    }
}

/// The post's role (`data.Role`).
fn role(host: &mut dyn ServerHost, marker: EntityRef) -> Option<String> {
    let nbt = marker.nbt(host)?;
    match nbt.get(&"data".into()) {
        Some(Tag::Compound(data)) => crate::core::nbt::string(data, "Role"),
        _ => None,
    }
}

/// The entity types in `#dndclasses:lair_guards/<role>`.
fn guard_types(host: &mut dyn ServerHost, role: &str) -> Vec<String> {
    let tag = tag(role);
    let keys = host.entity_type_keys();
    keys.into_iter()
        .map(|k| k.id(host))
        .filter(|id| host.entity_type_in_tag(id, &tag))
        .collect()
}

/// `AncientLairGuards.raise`: raises the post's guard if it can; the guard, or None if the post has to wait.
pub fn raise(host: &mut dyn ServerHost, marker: EntityRef) -> Option<EntityRef> {
    let level = marker.level(host)?;
    if level.difficulty(host).is_none_or(|d| d == "peaceful") {
        return None;
    }
    let role = role(host, marker).unwrap_or_default();
    let types = guard_types(host, &role);
    if types.is_empty() {
        return None;
    }
    let pick = &types[c::rand_int(types.len() as i32) as usize];
    let pos = marker.block_position(host)?;
    let at = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]),
        f64::from(pos[2]) + 0.5,
    ];
    let Some(guard) = level.spawn_mob(host, pick, at, SpawnReason::Structure) else {
        log::warn!("[LairGuards] {pick} in #{} isn't a mob", tag(&role));
        return None;
    };
    let yaw = c::rand_f32() * 360.0;
    guard.set_rotation(host, yaw, 0.0);
    guard.add_tag(host, GUARD_TAG);
    if let Some(mob) = host.mob(guard) {
        mob.set_persistence_required(host);
    }
    placed::set_home(host, guard, pos, Some(GUARD_RANGE));
    placed::restrict(host, guard, pos, GUARD_RANGE);
    log::info!("[LairGuards] a {pick} ({role}) takes the guard post at {pos:?}");
    marker.discard(host);
    Some(guard)
}

#[cfg(test)]
mod tests {
    #[test]
    fn role_tags() {
        assert_eq!(super::tag("leader"), "dndclasses:lair_guards/leader");
    }
}
