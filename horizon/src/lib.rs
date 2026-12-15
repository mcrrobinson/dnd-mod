//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod core;
pub mod d20;
pub mod obstacles;

use mod_api::{
    self, AddServerReloadListenersEvent, AttackEntityEvent, BlocksEvent, BreakBlockEvent, ClientHost, ClientTickPostEvent, EntityInteractEvent, EntityJoinLevelEvent,
    EntityLeaveLevelEvent, Flow, GuiLayerDrawEvent, Host, HostSide, Hooks, InteractionResult, LevelRandomHost,
    LivingChangeTargetEvent, LivingDeathEvent, LivingVisibilityEvent, LivingIncomingDamageEvent, MobEffectAddedDetailEvent, PlayerLoggedInEvent, PlayerLoggedOutEvent,
    PlayerRespawnedEvent, RegisterCommandsEvent, RegisterGuiLayersEvent, Registrar, RegistrationContext,
    RightClickBlockEvent, RightClickItemEvent, RunModCommandEvent, ServerHost, ServerStoppedEvent, ServerTickEvent,
};

fn cancel_if(cancel: bool) -> Flow {
    if cancel { Flow::Cancel } else { Flow::Continue }
}

#[derive(Default)]
struct DndMod;

#[mod_api::horizon_mod]
impl Hooks for DndMod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        d20::register(r);
        obstacles::register(r);
    }

    fn register_gui_layers(&self, _cx: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        d20::register_gui_layers(event.layers);
    }

    fn blocks(&self, _cx: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        obstacles::blocks(event.blocks);
    }

    fn add_server_reload_listeners(&self, _host: &dyn Host, event: &mut AddServerReloadListenersEvent<'_>) {
        d20::add_server_reload_listeners(event);
    }

    fn mob_effect_added_detail(&self, host: &mut dyn ServerHost, event: &mut MobEffectAddedDetailEvent<'_>) {
        d20::mob_effect_added(host, event);
    }

    fn server_tick(&self, host: &mut dyn ServerHost, _event: &mut ServerTickEvent<'_>) {
        d20::server_tick(host);
        obstacles::server_tick(host);
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        d20::server_stopped();
        obstacles::server_stopped();
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        // Touch the character so a first-time player gets the synced default.
        let _ = core::CHARACTER.get(host, mod_api::Holder::Player(event.player));
        d20::player_logged_in(host, event.player);
    }

    fn player_logged_out(&self, _host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        d20::player_logged_out(event.player);
        obstacles::player_logged_out(event.player);
    }

    fn player_respawned(&self, host: &mut dyn ServerHost, event: &mut PlayerRespawnedEvent<'_>) {
        d20::player_respawned(host, event.player);
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        d20::client_tick(host);
    }

    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        d20::gui_layer_draw(host, event.layer, event.draw);
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        d20::register_commands(event.commands);
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        cancel_if(d20::run_command(host, event.command))
    }

    fn entity_join_level(&self, host: &mut dyn ServerHost, event: &mut EntityJoinLevelEvent<'_>) -> Flow {
        d20::entity_join_level(host, event.entity, event.kind);
        Flow::Continue
    }

    fn entity_leave_level(&self, _host: &mut dyn ServerHost, event: &mut EntityLeaveLevelEvent<'_>) {
        d20::entity_leave_level(event.entity, event.kind);
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        d20::living_death(host, event.entity);
        Flow::Continue
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        cancel_if(u32::try_from(event.entity).is_ok_and(|id| d20::attack_entity(host, id)))
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        cancel_if(d20::break_block(host, event.pos) || obstacles::on_break(host, event.pos))
    }

    fn right_click_block(&self, host: HostSide, event: &mut RightClickBlockEvent<'_>) -> Flow {
        match host {
            HostSide::Server(host) => {
                let c = event.click;
                let main = matches!(c.hand, mod_api::Hand::Main);
                cancel_if(d20::use_block(host, c.player, c.pos, main, c.stack.is_some()) || obstacles::on_use(host, c.player, c.pos, c.hit.face, main, c.stack))
            }
            HostSide::Client(_) => Flow::Continue,
        }
    }

    fn right_click_item(&self, host: HostSide, event: &mut RightClickItemEvent<'_>) -> Flow {
        match host {
            HostSide::Server(host) => cancel_if(d20::player_action_blocked(host, Some(event.click.player), "use item")),
            HostSide::Client(_) => Flow::Continue,
        }
    }

    fn entity_interact(&self, host: HostSide, event: &mut EntityInteractEvent<'_>) -> Option<InteractionResult> {
        match host {
            HostSide::Server(host) if matches!(event.hand, mod_api::Hand::Main) => {
                d20::interact_entity(host, event.entity).then_some(InteractionResult::Fail)
            }
            HostSide::Server(host) => d20::player_action_blocked(host, None, "use entity").then_some(InteractionResult::Fail),
            HostSide::Client(_) => None,
        }
    }

    fn living_incoming_damage(&self, _level: &mut dyn LevelRandomHost, event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
        d20::living_incoming_damage(event.entity, event.source, event.victim.position, event.container);
        Flow::Continue
    }

    fn living_change_target(&self, host: &dyn Host, event: &mut LivingChangeTargetEvent<'_>) -> Flow {
        d20::living_change_target(host, event.mob.entity(), event.new_target);
        Flow::Continue
    }

    fn living_visibility(&self, host: &dyn Host, event: &mut LivingVisibilityEvent) {
        d20::living_visibility(host, event.entity.entity(), &mut event.visibility);
    }
}
