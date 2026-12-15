//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod classes;
pub mod core;
pub mod dialogue;
pub mod dm;
pub mod entities;
pub mod faction;
pub mod music;
pub mod quest;
pub mod races;
pub mod tavern;

use mod_api::{
    self, AddServerReloadListenersEvent, AnvilUpdateEvent, ArrowLooseEvent, AttackEntityEvent,
    BrewingCompleteEvent, BrewingStartEvent, ClientHost, ClientTickPostEvent,
    ComputeFovModifierEvent, ContainerClickEvent, ContainerOpenedEvent, CriticalHitEvent,
    EnchantmentLevelSetEvent, EntityInteractEvent, EntityShootBowEvent, Flow,
    FoodLevelChangedEvent, Hooks, Host, HostSide, InteractionResult, ItemCraftedEvent,
    ItemPickedUpEvent, ItemTossEvent, LevelRandomHost, LevelTickPostEvent, LivingChangeTargetEvent,
    LivingDeathEvent, LivingDropsEvent, LivingEntityUseItemFinishEvent,
    LivingEntityUseItemStartEvent, LivingGetProjectileEvent, LivingIncomingDamageEvent,
    MobDiedEvent, MobEffectApplicableEvent, PlayerContainerCloseEvent, PlayerLoggedInEvent,
    PlayerLoggedOutEvent, PlayerTickPostEvent, ProjectileImpactEvent, RegisterCommandsEvent,
    Registrar, RegistrationContext, RenderFogEvent, RightClickEmptyEvent, RunModCommandEvent,
    ServerHost, ServerStoppedEvent, ServerTickEvent, ServerTickPhase,
};

#[derive(Default)]
struct DndMod;

#[mod_api::horizon_mod]
impl Hooks for DndMod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        entities::register(r);
        classes::register(r);
        quest::hooks::register_parts(r);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        // Touch the character so a first-time player gets the synced default.
        let _ = core::CHARACTER.get(host, mod_api::Holder::Player(event.player));
        quest::hooks::player_logged_in(host, event.player);
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        quest::hooks::player_logged_out(host, event.player);
        classes::player_logged_out(event.player);
    }

    fn add_server_reload_listeners(
        &self,
        _host: &dyn Host,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        quest::hooks::add_server_reload_listeners(event.listeners);
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        quest::hooks::register_commands(event.commands);
    }

    fn run_mod_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RunModCommandEvent<'_>,
    ) -> Flow {
        quest::hooks::run_command(host, event.source, event.command)
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if matches!(
            event.phase,
            mod_api::ServerTickPhase::ServerTickEnd {
                world_running: true,
                ..
            }
        ) {
            quest::hooks::server_tick(host, event.context.tick.get());
        }
        entities::server_tick(host);
        if let ServerTickPhase::ServerTickEnd { .. } = event.phase {
            classes::server_tick(host, event.context.tick.get());
        }
    }

    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        if let HostSide::Server(host) = host {
            quest::hooks::level_tick_post(host, event.level);
        }
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        quest::hooks::server_stopped();
        entities::server_stopped();
    }

    fn mob_died(&self, host: &mut dyn ServerHost, event: &mut MobDiedEvent<'_>) {
        quest::hooks::mob_died(host, event.entity, event.kind, event.killer);
    }

    fn living_entity_use_item_finish(
        &self,
        host: HostSide,
        event: &mut LivingEntityUseItemFinishEvent<'_>,
    ) {
        tavern::ale::on_finish(host, event);
    }

    fn entity_interact(
        &self,
        host: HostSide,
        event: &mut EntityInteractEvent<'_>,
    ) -> Option<InteractionResult> {
        quest::hooks::entity_interact(host, event.hand, event.entity, event.stack)
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        quest::hooks::client_tick(host);
        entities::client_tick(host);
        classes::client::tick(host);
    }

    fn music(&self, host: &dyn mod_api::ClientHost, event: &mut mod_api::MusicEvent<'_>) {
        music::client::music(event);
        entities::music(host, event);
    }

    fn register_entity_renderers(
        &self,
        _context: &mod_api::RegistrationContext,
        event: &mut mod_api::RegisterEntityRenderersEvent<'_>,
    ) {
        entities::register_entity_renderers(event);
    }

    fn entity_join_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityJoinLevelEvent<'_>,
    ) -> mod_api::Flow {
        entities::entity_join(host, event);
        quest::hooks::entity_joined(host, event.entity);
        mod_api::Flow::Continue
    }

    fn entity_leave_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityLeaveLevelEvent<'_>,
    ) {
        entities::entity_leave(host, event);
        quest::hooks::entity_left(event.entity);
    }

    fn living_damage_post(
        &self,
        level: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::LivingDamagePostEvent<'_>,
    ) {
        entities::damage_post(level, event);
    }

    fn living_experience_drop(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::LivingExperienceDropEvent<'_>,
    ) -> mod_api::Flow {
        entities::experience_drop(host, event);
        mod_api::Flow::Continue
    }

    fn living_incoming_damage(
        &self,
        level: &mut dyn LevelRandomHost,
        event: &mut LivingIncomingDamageEvent<'_>,
    ) -> Flow {
        // Frozen creatures and veiled DMs take no damage.
        if dm::guard::is_protected(event.entity) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if let Flow::Cancel = entities::incoming_damage(level, event) {
            return Flow::Cancel;
        }
        classes::incoming_damage(level, event)
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        let flow = classes::living_death(host, event.entity, event.source);
        if let Flow::Cancel = flow {
            return flow;
        }
        entities::living_death(host, event);
        Flow::Continue
    }

    fn living_drops(&self, host: &mut dyn ServerHost, event: &mut LivingDropsEvent<'_>) -> Flow {
        if let Flow::Cancel = entities::drops(host, event) {
            return Flow::Cancel;
        }
        classes::living_drops(host, event.entity, event.drops);
        Flow::Continue
    }

    fn player_tick_post(&self, host: HostSide, event: &mut PlayerTickPostEvent) {
        if let HostSide::Server(host) = host {
            classes::player_tick(host, event.player);
        }
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        // A player the DM froze can't swing.
        if host.players().acting_player().is_some_and(|p| dm::guard::is_frozen_entity(p.entity().id())) {
            return Flow::Cancel;
        }
        classes::attack_entity(host, event.entity)
    }

    fn mob_effect_applicable(
        &self,
        host: &mut dyn ServerHost,
        event: &mut MobEffectApplicableEvent,
    ) -> Option<mod_api::EffectApplicable> {
        classes::effect_applicable(host, event.entity, event.effect)
    }

    fn living_change_target(
        &self,
        host: &dyn Host,
        event: &mut LivingChangeTargetEvent<'_>,
    ) -> Flow {
        if let Some(target) = *event.new_target
            && (classes::blocks_target(host, event.mob, target) || dm::untargetable_entity(host, target.entity()))
        {
            *event.new_target = None;
        }
        Flow::Continue
    }

    fn living_entity_use_item_start(
        &self,
        host: HostSide,
        event: &mut LivingEntityUseItemStartEvent<'_>,
    ) -> Flow {
        if event.entity.is_some() {
            return Flow::Continue;
        }
        classes::use_item_start(host, event.stack)
    }

    fn food_level_changed(
        &self,
        host: &mut dyn ServerHost,
        event: &mut FoodLevelChangedEvent<'_>,
    ) -> Flow {
        classes::food_level_changed(host, event.player, event.from, event.to)
    }

    fn item_toss(&self, host: &mut dyn ServerHost, event: &mut ItemTossEvent) -> Flow {
        classes::item_toss(host, event.player, event.item)
    }

    fn item_picked_up(&self, host: &mut dyn ServerHost, event: &mut ItemPickedUpEvent<'_>) {
        classes::item_picked_up(host, event);
    }

    fn arrow_loose(&self, host: &mut dyn ServerHost, event: &mut ArrowLooseEvent<'_>) -> Flow {
        classes::ranger::on_arrow_loose(host, event);
        Flow::Continue
    }

    fn entity_shoot_bow(&self, host: &mut dyn ServerHost, event: &mut EntityShootBowEvent<'_>) {
        classes::ranger::on_shoot_bow(host, event.player, event.projectile);
    }

    fn living_get_projectile(&self, host: HostSide, event: &mut LivingGetProjectileEvent<'_>) {
        classes::get_projectile(host, event);
    }

    fn container_opened(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ContainerOpenedEvent<'_>,
    ) -> Flow {
        classes::container_opened(host, event.player, event.kind, event.pos)
    }

    fn player_container_close(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut PlayerContainerCloseEvent<'_>,
    ) {
        classes::alchemist::on_container_closed(event.player);
    }

    fn container_click(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ContainerClickEvent<'_>,
    ) -> Flow {
        let menu = if event.window == 0 {
            None
        } else {
            classes::alchemist::open_menu(event.player)
        };
        classes::paladin::on_container_click(host, event.player, menu.as_deref(), event.slot)
    }

    fn enchantment_level_set(
        &self,
        host: &mut dyn ServerHost,
        event: &mut EnchantmentLevelSetEvent<'_>,
    ) {
        classes::alchemist::on_enchantment_level_set(host, event.pos, &mut event.level);
    }

    fn anvil_update(&self, host: HostSide, event: &mut AnvilUpdateEvent<'_>) -> Flow {
        classes::anvil_update(host, event);
        Flow::Continue
    }

    fn brewing_start(&self, host: &mut dyn ServerHost, event: &mut BrewingStartEvent<'_>) {
        classes::alchemist::on_brewing_start(host, event.pos);
    }

    fn brewing_complete(&self, host: &mut dyn ServerHost, event: &mut BrewingCompleteEvent) {
        classes::alchemist::on_brewing_complete(host, event.pos);
    }

    fn projectile_impact(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ProjectileImpactEvent<'_>,
    ) -> Flow {
        classes::alchemist::on_projectile_impact(host, event.projectile, event.at);
        Flow::Continue
    }

    fn item_crafted(&self, host: &mut dyn ServerHost, event: &mut ItemCraftedEvent<'_>) {
        classes::artificer::on_item_crafted(host, event.player);
    }

    fn render_fog(&self, _host: &dyn ClientHost, event: &mut RenderFogEvent<'_>) {
        classes::client::render_fog(event.fog);
    }

    fn compute_fov_modifier(&self, host: &dyn ClientHost, event: &mut ComputeFovModifierEvent<'_>) {
        classes::client::compute_fov(host, event);
    }

    fn critical_hit(&self, host: &mut dyn ServerHost, event: &mut CriticalHitEvent<'_>) {
        races::critical_hit(host, event.critical, &mut event.damage_multiplier);
    }

    fn right_click_empty(&self, host: &mut dyn ClientHost, event: &mut RightClickEmptyEvent) {
        classes::client::right_click_empty(host, event.hand);
    }
}
