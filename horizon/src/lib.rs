//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod core;
pub mod entities;

use mod_api::{self, Hooks, PlayerLoggedInEvent, ServerHost};

#[derive(Default)]
struct DndMod;

#[mod_api::horizon_mod]
impl Hooks for DndMod {
    fn register(&self, r: &mut dyn mod_api::Registrar, _cx: &mod_api::RegistrationContext) {
        entities::register(r);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        // Touch the character so a first-time player gets the synced default.
        let _ = core::CHARACTER.get(host, mod_api::Holder::Player(event.player));
    }

    fn register_entity_renderers(
        &self,
        _context: &mod_api::RegistrationContext,
        event: &mut mod_api::RegisterEntityRenderersEvent<'_>,
    ) {
        entities::register_entity_renderers(event);
    }

    fn client_tick_post(&self, host: &mut dyn mod_api::ClientHost, _event: &mut mod_api::ClientTickPostEvent) {
        entities::client_tick(host);
    }

    fn entity_join_level(&self, host: &mut dyn ServerHost, event: &mut mod_api::EntityJoinLevelEvent<'_>) -> mod_api::Flow {
        entities::entity_join(host, event);
        mod_api::Flow::Continue
    }

    fn entity_leave_level(&self, host: &mut dyn ServerHost, event: &mut mod_api::EntityLeaveLevelEvent<'_>) {
        entities::entity_leave(host, event);
    }

    fn living_incoming_damage(
        &self,
        level: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::LivingIncomingDamageEvent<'_>,
    ) -> mod_api::Flow {
        entities::incoming_damage(level, event)
    }

    fn living_damage_post(&self, level: &mut dyn mod_api::LevelRandomHost, event: &mut mod_api::LivingDamagePostEvent<'_>) {
        entities::damage_post(level, event);
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut mod_api::LivingDeathEvent<'_>) -> mod_api::Flow {
        entities::living_death(host, event)
    }

    fn living_experience_drop(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::LivingExperienceDropEvent<'_>,
    ) -> mod_api::Flow {
        entities::experience_drop(host, event);
        mod_api::Flow::Continue
    }

    fn living_drops(&self, host: &mut dyn ServerHost, event: &mut mod_api::LivingDropsEvent<'_>) -> mod_api::Flow {
        entities::drops(host, event)
    }

    fn entity_interact(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::EntityInteractEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        entities::interact(host, event)
    }

    fn server_tick(&self, host: &mut dyn ServerHost, _event: &mut mod_api::ServerTickEvent<'_>) {
        entities::server_tick(host);
    }

    fn music(&self, host: &dyn mod_api::ClientHost, event: &mut mod_api::MusicEvent<'_>) {
        entities::music(host, event);
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut mod_api::ServerStoppedEvent) {
        entities::server_stopped();
    }
}
