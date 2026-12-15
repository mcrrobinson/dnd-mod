//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod client;
pub mod core;
pub mod systems;

use mod_api::{
    self, BreakBlockEvent, EntityInteractEvent, InteractionResult, LeftClickBlockEvent, LivingHealEvent, LoopContext,
    PlayerDiedEvent, RightClickBlockEvent, ServerStoppingEvent, SleepFinishedTimeEvent, LivingDeathPostEvent, Host, LevelRandomHost, LivingChangeTargetEvent, LivingDamagePostEvent, LivingIncomingDamageEvent,
    PickupXpEvent, ServerStoppedEvent, AttackEntityEvent, ClientHost, HostSide, LivingDeathEvent, RightClickItemEvent, ClientTickPostEvent, Flow, GuiLayerDrawEvent, Hooks, PlayerChangedDimensionEvent,
    PlayerCloneEvent, PlayerLoggedInEvent, PlayerLoggedOutEvent, PlayerRespawnedEvent, Registrar,
    RegisterCommandsEvent, RegisterGuiLayersEvent, RegistrationContext, RunModCommandEvent, ScreenCharTypedPreEvent,
    ScreenClosingEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent, ScreenMouseButtonReleasedPreEvent,
    ScreenMouseScrolledPreEvent, ScreenRenderPostEvent, ServerHost, ServerTickEvent, ServerTickPhase,
};

#[derive(Default)]
struct DndMod;

#[mod_api::horizon_mod]
impl Hooks for DndMod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        systems::register(r);
        client::register(r);
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if let ServerTickPhase::ServerTickEnd { world_running: true } = event.phase {
            systems::server_tick(host, event.context.tick.get());
        }
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        systems::lifecycle::on_join(host, event.player);
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        systems::lifecycle::on_logout(host, event.player);
    }

    fn player_clone(&self, host: &mut dyn ServerHost, event: &mut PlayerCloneEvent<'_>) {
        systems::lifecycle::on_clone(host, event);
    }

    fn player_respawned(&self, host: &mut dyn ServerHost, event: &mut PlayerRespawnedEvent<'_>) {
        systems::lifecycle::on_respawned(host, event.player);
    }

    fn player_changed_dimension(&self, host: &mut dyn ServerHost, event: &mut PlayerChangedDimensionEvent<'_>) {
        systems::lifecycle::on_changed_dimension(host, event.player);
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        systems::attack_entity(host, event)
    }

    fn right_click_item(&self, host: HostSide, event: &mut RightClickItemEvent<'_>) -> Flow {
        systems::right_click_item(host, event)
    }

    fn right_click_block(&self, host: HostSide, event: &mut RightClickBlockEvent<'_>) -> Flow {
        systems::right_click_block(host, event)
    }

    fn entity_interact(&self, host: HostSide, event: &mut EntityInteractEvent<'_>) -> Option<InteractionResult> {
        systems::entity_interact(host, event)
    }

    fn left_click_block(&self, host: &mut dyn ServerHost, event: &mut LeftClickBlockEvent) -> Flow {
        systems::left_click_block(host, event)
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        systems::break_block(host, event)
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        systems::living_death(host, event)
    }

    fn player_died(&self, host: &mut dyn ServerHost, event: &mut PlayerDiedEvent<'_>) {
        systems::player_died(host, event);
    }

    fn living_heal(&self, _context: &dyn LoopContext, event: &mut LivingHealEvent) -> Flow {
        systems::living_heal(event)
    }

    fn server_stopping(&self, host: &mut dyn ServerHost, _event: &mut ServerStoppingEvent) {
        systems::server_stopping(host);
    }

    fn living_death_post(&self, host: &mut dyn ServerHost, event: &mut LivingDeathPostEvent<'_>) {
        systems::living_death_post(host, event);
    }

    fn sleep_finished_time(&self, host: &mut dyn ServerHost, event: &mut SleepFinishedTimeEvent<'_>) -> Flow {
        systems::sleep_finished_time(host, event.dimension);
        Flow::Continue
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        systems::server_stopped();
    }

    fn living_incoming_damage(&self, _level: &mut dyn LevelRandomHost, event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
        systems::living_incoming_damage(event)
    }

    fn living_damage_post(&self, _level: &mut dyn LevelRandomHost, event: &mut LivingDamagePostEvent<'_>) {
        systems::living_damage_post(event);
    }

    fn living_change_target(&self, _host: &dyn Host, event: &mut LivingChangeTargetEvent<'_>) -> Flow {
        systems::living_change_target(event);
        Flow::Continue
    }

    fn pickup_xp(&self, host: &mut dyn ServerHost, event: &mut PickupXpEvent<'_>) -> Flow {
        systems::pickup_xp(host, event);
        Flow::Continue
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        systems::commands::register_commands(event.commands);
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        systems::commands::run(host, event)
    }

    // ---- Client ----

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        client::client_tick(host);
    }

    fn register_gui_layers(&self, _cx: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        client::hud::register_gui_layers(event.layers);
    }

    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        client::hud::draw(host, event.layer, event.draw);
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        client::screens::render(host, event.draw, event.screen);
    }

    fn screen_mouse_button_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
        flow(client::screens::mouse_pressed(host, event.screen, event.button, event.modifiers))
    }

    fn screen_mouse_button_released_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseButtonReleasedPreEvent<'_>) -> Flow {
        flow(client::screens::mouse_released(host, event.screen, event.button))
    }

    fn screen_mouse_scrolled_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
        flow(client::screens::mouse_scrolled(host, event.screen, event.scroll))
    }

    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
        flow(client::screens::key_pressed(host, event.screen, event.key, event.modifiers))
    }

    fn screen_char_typed_pre(&self, host: &dyn ClientHost, event: &mut ScreenCharTypedPreEvent<'_>) -> Flow {
        flow(client::screens::char_typed(host, event.screen, event.c))
    }

    fn screen_closing(&self, host: &dyn ClientHost, event: &mut ScreenClosingEvent<'_>) {
        client::screens::closing(host, event.screen);
    }
}

fn flow(taken: bool) -> Flow {
    if taken { Flow::Cancel } else { Flow::Continue }
}
