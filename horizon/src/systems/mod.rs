//! The class and character plumbing every package uses (see PORTING.md "Shared core API").

pub mod attribute_rules;
pub mod class_events;
pub mod class_info;
pub mod class_stats;
pub mod commands;
pub mod downed;
pub mod guidebook;
pub mod lifecycle;
pub mod log;
pub mod party;
pub mod payloads;
pub mod progression;
pub mod rest;
pub mod specials;
pub mod util;

use mod_api::{Registrar, ServerHost};

/// From `Hooks::register`.
pub fn register(r: &mut dyn Registrar) {
    payloads::register(r);
    lifecycle::register(r);
    commands::register(r);
}

/// From `Hooks::server_tick` at the end of a running tick. `tick` counts non-paused server ticks.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    lifecycle::mana_tick(host, tick);
    attribute_rules::server_tick(host, tick);
    progression::server_tick(host, tick);
}
