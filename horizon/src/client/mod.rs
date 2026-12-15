//! Shared client plumbing (see PORTING.md "Shared client API"): key mappings and a press
//! dispatcher, HUD layers, the mod's one screen slot, a `&mut` outbox for hooks that only get
//! `&dyn ClientHost`, and a snapshot of the local player's synced state. Feature UIs live with
//! their feature; the class picker and mana bar are the systems package's.

pub mod character_tab;
pub mod downed_hud;
pub mod events;
pub mod feat_picker;
pub mod guidebook;
pub mod hud;
pub mod keys;
pub mod mana_hud;
pub mod outbox;
pub mod party_hud;
pub mod picker;
pub mod screens;
pub mod skill_tree;
pub mod state;

use mod_api::{ClientHost, Registrar};

/// From `Hooks::register`.
pub fn register(r: &mut dyn Registrar) {
    keys::register(r);
    keys::on_press(keys::POWER_UP, crate::systems::payloads::send_power_up);
    mana_hud::register();
    party_hud::register();
    downed_hud::register();
    skill_tree::register();
    character_tab::register();
}

/// From `Hooks::client_tick_post`.
pub fn client_tick(host: &mut dyn ClientHost) {
    state::client_tick(host);
    if host.local_player().is_none() {
        picker::reset();
    }
    keys::client_tick(host);
    downed_hud::client_tick(host);
    outbox::client_tick(host);
}
