//! Client moments other packages react to without owning the payload.

use std::sync::RwLock;

pub type Listener = fn();

static SPECIAL_FIRED: RwLock<Vec<Listener>> = RwLock::new(Vec::new());

/// The server said the player's special fired (Java `MusicStings.onSpecialFired`).
pub fn on_special_fired(f: Listener) {
    SPECIAL_FIRED
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

pub fn special_fired() {
    for f in SPECIAL_FIRED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        f();
    }
}

/// The server opened an Attunement Table (Java `S2C_OPEN_ATTUNEMENT`).
pub fn open_attunement() {
    super::skill_tree::open_attunement();
}
