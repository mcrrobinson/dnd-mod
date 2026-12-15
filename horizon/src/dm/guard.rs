//! Lock-free-of-the-host views of DM state for hooks that get a read-only or level host (damage,
//! targeting, other packages' `&dyn Host` queries): which players are DMs or veiled, and which entity ids
//! are frozen or veiled. Kept up to date from the server tick, freeze/unfreeze, DM mode changes and entity
//! join/leave.

use std::collections::HashSet;
use std::sync::Mutex;

use mod_api::{EntityRef, ServerHost};

use crate::quest::util::PlayerId;

#[derive(Default)]
struct Guard {
    dms: HashSet<PlayerId>,
    veiled: HashSet<PlayerId>,
    /// Entity ids that take no damage: frozen creatures and veiled DMs.
    protected: HashSet<u32>,
    frozen: HashSet<u32>,
}

static GUARD: Mutex<Option<Guard>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Guard) -> R) -> R {
    let mut g = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Guard::default))
}

/// Whether the player is in DM mode, from the cache (for `&dyn Host` callers).
pub fn is_dm(player: PlayerId) -> bool {
    with(|g| g.dms.contains(&player))
}

pub fn is_veiled(player: PlayerId) -> bool {
    with(|g| g.veiled.contains(&player))
}

/// Whether the entity takes no damage (frozen, or a veiled DM): for the level-host damage hook.
pub fn is_protected(entity: i32) -> bool {
    u32::try_from(entity).is_ok_and(|id| with(|g| g.protected.contains(&id)))
}

pub fn is_frozen_entity(entity: u32) -> bool {
    with(|g| g.frozen.contains(&entity))
}

pub fn set_frozen(entity: EntityRef, frozen: bool) {
    with(|g| {
        if frozen {
            g.frozen.insert(entity.id());
        } else {
            g.frozen.remove(&entity.id());
        }
    });
}

/// `entity_join_level`: an entity frozen before a save or chunk unload is frozen again.
pub fn entity_joined(host: &dyn ServerHost, entity: u32) {
    if let Some(e) = host.entity(entity)
        && super::freeze::is_frozen(host, e)
    {
        with(|g| g.frozen.insert(entity));
    }
}

pub fn entity_left(entity: u32) {
    with(|g| {
        g.frozen.remove(&entity);
        g.protected.remove(&entity);
    });
}

/// Every server tick: the online players' DM and veil flags, and the protected entity ids.
pub fn refresh(host: &mut dyn ServerHost) {
    let mut dms = HashSet::new();
    let mut veiled = HashSet::new();
    let mut veiled_ids = Vec::new();
    for p in host.players().server_players() {
        let uuid = p.uuid();
        if super::is_dm(host, uuid) {
            dms.insert(uuid);
        }
        if super::is_veiled(host, uuid) {
            veiled.insert(uuid);
            veiled_ids.push(p.entity().id());
        }
    }
    with(|g| {
        g.dms = dms;
        g.veiled = veiled;
        g.protected = g.frozen.iter().copied().chain(veiled_ids).collect();
    });
}

pub fn clear() {
    *GUARD.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
