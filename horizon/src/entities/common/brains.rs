//! Per-mob runtime state kept beside the entity, by entity id: what a Java mob kept in fields
//! (a hug's victim, a charge's direction, cooldown times). Goals read it too, since a goal's
//! read view has no attachments. Entity ids are never reused while a world is open; the tables
//! are emptied when an entity leaves its level and when the server stops. Fields the Java saved
//! to NBT are also written to the mob's own attachment by its module.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub struct Brains<T> {
    table: OnceLock<Mutex<HashMap<u32, T>>>,
}

impl<T: Default + Clone> Brains<T> {
    pub const fn new() -> Self {
        Brains {
            table: OnceLock::new(),
        }
    }

    fn table(&self) -> std::sync::MutexGuard<'_, HashMap<u32, T>> {
        let m = self.table.get_or_init(Default::default);
        m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs `f` on the entity's state, made with `T::default()` the first time.
    pub fn with<R>(&self, id: u32, f: impl FnOnce(&mut T) -> R) -> R {
        f(self.table().entry(id).or_default())
    }

    /// A copy of the entity's state, if it has one yet.
    pub fn get(&self, id: u32) -> Option<T> {
        self.table().get(&id).cloned()
    }

    /// Reads the state without making one (`T::default()` when absent).
    pub fn read<R>(&self, id: u32, f: impl FnOnce(&T) -> R) -> R {
        match self.table().get(&id) {
            Some(t) => f(t),
            None => f(&T::default()),
        }
    }

    pub fn contains(&self, id: u32) -> bool {
        self.table().contains_key(&id)
    }

    pub fn forget(&self, id: u32) {
        self.table().remove(&id);
    }

    pub fn clear(&self) {
        self.table().clear();
    }

    /// The ids with state, for sweeps.
    pub fn ids(&self) -> Vec<u32> {
        self.table().keys().copied().collect()
    }
}

impl<T: Default + Clone> Default for Brains<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_reads_and_forgets() {
        static B: Brains<i32> = Brains::new();
        assert_eq!(B.get(1), None);
        B.with(1, |v| *v += 5);
        assert_eq!(B.read(1, |v| *v), 5);
        B.forget(1);
        assert!(!B.contains(1));
    }
}
