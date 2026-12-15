//! Every key the mod puts on Options > Controls (Java `KeyBindingHelper` calls across the mod), and
//! a press dispatcher. Features add a handler with [`on_press`]; the client tick takes each
//! mapping's clicks and calls its handlers. Ids are the Java translation keys' last part, so the
//! lang file's `key.dnd-classes.<id>` labels them.

use std::sync::RwLock;

use mod_api::{ClientHost, KeyConflictContext, KeyRegistration, Registrar};

use crate::core::MOD_ID;

pub const POWER_UP: &str = "power-up";
pub const SKILL_TREE: &str = "skill-tree";
pub const DM_PANEL: &str = "dm-panel";
pub const FEAT_TOGGLE: &str = "feat-toggle";
pub const STUDY: &str = "study";
pub const JOURNAL: &str = "journal";
pub const PLAY_INSTRUMENT: &str = "play-instrument";
pub const RACIAL: &str = "racial";
pub const ROLL: &str = "roll";

/// `(id, default key)`, in the Java's registration order.
pub const KEYS: &[(&str, &str)] = &[
    (FEAT_TOGGLE, "key.keyboard.n"),
    (SKILL_TREE, "key.keyboard.o"),
    (DM_PANEL, "key.keyboard.k"),
    (POWER_UP, "key.keyboard.z"),
    (STUDY, "key.keyboard.v"),
    (JOURNAL, "key.keyboard.j"),
    (PLAY_INSTRUMENT, "key.keyboard.g"),
    (RACIAL, "key.keyboard.b"),
    (ROLL, "key.keyboard.y"),
];

pub const CATEGORY: &str = "category.dnd-classes.dnd-classes";

pub fn label(id: &str) -> String {
    format!("key.dnd-classes.{id}")
}

/// Registers every mapping (from `Hooks::register`).
pub fn register(r: &mut dyn Registrar) {
    for (id, key) in KEYS {
        r.register_key_mapping(
            KeyRegistration::new(id, key)
                .label(&label(id))
                .category(CATEGORY)
                .context(KeyConflictContext::InGame),
        );
    }
}

pub type PressHandler = fn(&mut dyn ClientHost);

static HANDLERS: RwLock<Vec<(&'static str, PressHandler)>> = RwLock::new(Vec::new());

/// Calls `handler` once per press of mapping `id` (one of the consts above).
pub fn on_press(id: &'static str, handler: PressHandler) {
    HANDLERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push((id, handler));
}

/// Whether mapping `id` is held.
pub fn is_down(host: &dyn ClientHost, id: &str) -> bool {
    host.is_down(MOD_ID, id)
}

/// Client tick: hands each mapping's clicks to its handlers. A mapping nobody handles keeps its
/// clicks for whoever polls it with `consume_click`.
pub fn client_tick(host: &mut dyn ClientHost) {
    let handlers = HANDLERS.read().unwrap_or_else(|e| e.into_inner()).clone();
    for (id, _) in KEYS {
        if !handlers.iter().any(|(h, _)| h == id) {
            continue;
        }
        while host.consume_click(MOD_ID, id) {
            for (_, handler) in handlers.iter().filter(|(h, _)| h == id) {
                handler(host);
            }
        }
    }
}
