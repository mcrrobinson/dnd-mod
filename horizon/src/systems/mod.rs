//! The class and character plumbing every package uses (see PORTING.md "Shared core API").

pub mod attribute_rules;
pub mod class_events;
pub mod class_info;
pub mod class_stats;
pub mod commands;
pub mod downed;
pub mod guidebook;
pub mod integration;
pub mod lifecycle;
pub mod log;
pub mod party;
pub mod payloads;
pub mod progression;
pub mod rest;
pub mod specials;
pub mod util;

use mod_api::{
    AttackEntityEvent, BreakBlockEvent, EntityInteractEvent, Flow, HostSide, InteractionResult,
    LeftClickBlockEvent, LivingChangeTargetEvent, LivingDamagePostEvent, LivingDeathEvent,
    LivingHealEvent, LivingIncomingDamageEvent, PickupXpEvent, PlayerDiedEvent, Registrar,
    RightClickBlockEvent, RightClickItemEvent, ServerHost,
};

/// From `Hooks::register`.
pub fn register(r: &mut dyn Registrar) {
    payloads::register(r);
    lifecycle::register(r);
    rest::register(r);
    commands::register(r);
    party::register(r);
    downed::events::register();
    integration::register();
}

/// From `Hooks::server_tick` at the end of a running tick. `tick` counts non-paused server ticks.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    lifecycle::mana_tick(host, tick);
    attribute_rules::server_tick(host, tick);
    progression::server_tick(host, tick);
    party::server_tick(host, tick);
    downed::events::server_tick(host, tick);
    rest::server_tick(host, tick);
}

/// From `Hooks::server_stopping`.
pub fn server_stopping(host: &mut dyn ServerHost) {
    downed::events::on_server_stopping();
    rest::on_server_stopping(host);
}

/// From `Hooks::sleep_finished_time`: the night was slept through.
pub fn sleep_finished_time(host: &mut dyn ServerHost, dimension: &str) {
    rest::bed::on_sleepers_woken(host, dimension);
}

/// From `Hooks::server_stopped`: drop per-world state held in memory.
pub fn server_stopped() {
    party::on_server_stopped();
    downed::events::reset();
    rest::on_server_stopped();
    progression::actions::reset();
}

/// From `Hooks::living_incoming_damage` (no host: only statics refreshed each tick).
///
/// TODO(horizon-api): `ClassSpecial::modify_dealt_damage` / `modify_taken_damage` (Java
/// `ProgressionEvents.modifyDamage`) need a server host, which damage hooks don't get.
pub fn living_incoming_damage(event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
    if downed::events::incoming_damage(event) || party::events::incoming_damage(event) {
        Flow::Cancel
    } else {
        rest::incoming_damage(event);
        Flow::Continue
    }
}

/// From `Hooks::living_damage_post`.
pub fn living_damage_post(event: &LivingDamagePostEvent<'_>) {
    party::events::damage_post(event.entity, event.source.causing);
    downed::events::damage_post(
        event.entity,
        event.source.damage_type,
        event.container.health_damage(),
        event.container.original(),
    );
}

/// From `Hooks::living_death`.
pub fn living_death(host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
    progression::events::remember_kind(event.entity, event.kind);
    if let Flow::Cancel = downed::events::living_death(host, event) {
        return Flow::Cancel;
    }
    class_events::living_death(host, event)
}

/// From `Hooks::living_death_post` (Java `AFTER_DEATH`): kill XP and the bestiary.
pub fn living_death_post(host: &mut dyn ServerHost, event: &mod_api::LivingDeathPostEvent<'_>) {
    progression::events::on_kill(host, event);
}

/// From `Hooks::player_died`.
pub fn player_died(host: &mut dyn ServerHost, event: &PlayerDiedEvent<'_>) {
    if let Some(player) = host.player(event.player) {
        downed::events::on_died(host, player);
    }
}

/// From `Hooks::living_heal` (no host).
pub fn living_heal(event: &LivingHealEvent) -> Flow {
    if downed::revives::on_heal(event.entity, event.amount) {
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// From `Hooks::attack_entity`.
pub fn attack_entity(host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
    if downed::events::blocked_server(host) {
        return Flow::Cancel;
    }
    rest::session::interrupt_acting(host, "you attacked");
    class_events::attack_entity(host, event)
}

/// From `Hooks::right_click_item`.
pub fn right_click_item(mut host: HostSide<'_>, event: &mut RightClickItemEvent<'_>) -> Flow {
    if downed::events::blocked(&host) {
        *event.cancellation_result = InteractionResult::Fail;
        return Flow::Cancel;
    }
    if crate::client::guidebook::right_click_item(&host, event) {
        *event.cancellation_result = InteractionResult::Success;
        return Flow::Cancel;
    }
    let player = event.click.player;
    rest::session::interrupt_player(host.reborrow(), player, "you used an item");
    class_events::right_click_item(host, event)
}

/// From `Hooks::right_click_block`.
pub fn right_click_block(host: HostSide<'_>, event: &mut RightClickBlockEvent<'_>) -> Flow {
    if downed::events::blocked(&host) {
        *event.cancellation_result = InteractionResult::Fail;
        return Flow::Cancel;
    }
    if rest::session::right_click_block(host, event) {
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// From `Hooks::entity_interact`: feeding a Downed player, and no interacting while Downed.
pub fn entity_interact(
    host: HostSide<'_>,
    event: &mut EntityInteractEvent<'_>,
) -> Option<InteractionResult> {
    if downed::events::blocked(&host) {
        return Some(InteractionResult::Fail);
    }
    match host {
        HostSide::Server(h) => {
            rest::session::interrupt_acting(h, "you used something");
            downed::revives::feed(h, event.entity, event.hand)
        }
        HostSide::Client(_) => None,
    }
}

/// From `Hooks::left_click_block`.
pub fn left_click_block(host: &mut dyn ServerHost, _event: &mut LeftClickBlockEvent) -> Flow {
    if downed::events::blocked_server(host) {
        return Flow::Cancel;
    }
    rest::session::interrupt_acting(host, "you started digging");
    Flow::Continue
}

/// From `Hooks::break_block`.
pub fn break_block(host: &mut dyn ServerHost, _event: &mut BreakBlockEvent<'_>) -> Flow {
    if downed::events::blocked_server(host) {
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// From `Hooks::living_change_target`.
pub fn living_change_target(event: &mut LivingChangeTargetEvent<'_>) {
    if let Some(target) = *event.new_target
        && downed::events::block_target(target.id(), false)
    {
        *event.new_target = None;
    }
    if !event.cancelled {
        party::synergies::on_change_target(
            event.mob.entity().id(),
            event.new_target.map(|t| t.id()),
        );
    }
}

/// From `Hooks::pickup_xp`.
pub fn pickup_xp(host: &mut dyn ServerHost, event: &mut PickupXpEvent<'_>) {
    party::events::pickup_xp(host, event);
}
