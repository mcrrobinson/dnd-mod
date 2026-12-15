//! Block keys for every id the structures place, requested once at startup.

use mod_api::{BlockKey, Registrar};
use std::collections::HashMap;

pub struct Palette {
    keys: HashMap<&'static str, BlockKey>,
}

impl Palette {
    pub fn request(
        registrar: &mut dyn Registrar,
        names: impl Iterator<Item = &'static str>,
    ) -> Self {
        let mut keys = HashMap::new();
        for name in names {
            keys.entry(name)
                .or_insert_with(|| registrar.block_key(name));
        }
        Self { keys }
    }

    pub fn key(&self, name: &str) -> Option<BlockKey> {
        self.keys.get(name).copied()
    }
}
