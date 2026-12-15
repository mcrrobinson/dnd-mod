//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod core;
pub mod dialogue;
pub mod dm;
pub mod faction;
pub mod music;
pub mod quest;
pub mod tavern;

use mod_api::{
    self, AddServerReloadListenersEvent, Flow, Host, HostSide, Hooks, LevelTickPostEvent, MobDiedEvent,
    ClientHost, ClientTickPostEvent, EntityInteractEvent, InteractionResult, MusicEvent, LivingEntityUseItemFinishEvent, PlayerLoggedInEvent, PlayerLoggedOutEvent,
    Registrar, RegistrationContext, RegisterCommandsEvent, RunModCommandEvent, ServerHost,
    ServerStoppedEvent, ServerTickEvent,
};

#[derive(Default)]
struct DndMod;

#[mod_api::horizon_mod]
impl Hooks for DndMod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        quest::hooks::register_parts(r);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        // Touch the character so a first-time player gets the synced default.
        let _ = core::CHARACTER.get(host, mod_api::Holder::Player(event.player));
        quest::hooks::player_logged_in(host, event.player);
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        quest::hooks::player_logged_out(host, event.player);
    }

    fn add_server_reload_listeners(&self, _host: &dyn Host, event: &mut AddServerReloadListenersEvent<'_>) {
        quest::hooks::add_server_reload_listeners(event.listeners);
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        quest::hooks::register_commands(event.commands);
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        quest::hooks::run_command(host, event.source, event.command)
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if matches!(event.phase, mod_api::ServerTickPhase::ServerTickEnd { world_running: true, .. }) {
            quest::hooks::server_tick(host, event.context.tick.get());
        }
    }

    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        if let HostSide::Server(host) = host {
            quest::hooks::level_tick_post(host, event.level);
        }
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        quest::hooks::server_stopped();
    }

    fn mob_died(&self, host: &mut dyn ServerHost, event: &mut MobDiedEvent<'_>) {
        quest::hooks::mob_died(host, event.entity, event.kind, event.killer);
    }

    fn living_entity_use_item_finish(&self, host: HostSide, event: &mut LivingEntityUseItemFinishEvent<'_>) {
        tavern::ale::on_finish(host, event);
    }

    fn entity_interact(&self, host: HostSide, event: &mut EntityInteractEvent<'_>) -> Option<InteractionResult> {
        quest::hooks::entity_interact(host, event.hand, event.entity, event.stack)
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        quest::hooks::client_tick(host);
    }

    fn music(&self, _host: &dyn ClientHost, event: &mut MusicEvent<'_>) {
        music::client::music(event);
    }
}
