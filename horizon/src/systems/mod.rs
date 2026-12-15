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

use mod_api::{
    Flow, LivingChangeTargetEvent, LivingDamagePostEvent, LivingIncomingDamageEvent, PickupXpEvent, Registrar,
    ServerHost,
};

/// From `Hooks::register`.
pub fn register(r: &mut dyn Registrar) {
    payloads::register(r);
    lifecycle::register(r);
    commands::register(r);
    party::register(r);
}

/// From `Hooks::server_tick` at the end of a running tick. `tick` counts non-paused server ticks.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    lifecycle::mana_tick(host, tick);
    attribute_rules::server_tick(host, tick);
    progression::server_tick(host, tick);
    party::server_tick(host, tick);
}

/// From `Hooks::server_stopped`: drop per-world state held in memory.
pub fn server_stopped() {
    party::on_server_stopped();
}

/// From `Hooks::living_incoming_damage` (no host: only statics refreshed each tick).
pub fn living_incoming_damage(event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
    if party::events::incoming_damage(event) { Flow::Cancel } else { Flow::Continue }
}

/// From `Hooks::living_damage_post`.
pub fn living_damage_post(event: &LivingDamagePostEvent<'_>) {
    party::events::damage_post(event.entity, event.source.causing);
}

/// From `Hooks::living_change_target`.
pub fn living_change_target(event: &LivingChangeTargetEvent<'_>) {
    if !event.cancelled {
        party::synergies::on_change_target(event.mob.entity().id(), event.new_target.map(|t| t.id()));
    }
}

/// From `Hooks::pickup_xp`.
pub fn pickup_xp(host: &mut dyn ServerHost, event: &mut PickupXpEvent<'_>) {
    party::events::pickup_xp(host, event);
}
