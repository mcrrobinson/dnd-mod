//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod classes;
pub mod core;
pub mod entities;
pub mod races;

use mod_api::{
    self, AnvilUpdateEvent, ArrowLooseEvent, AttackEntityEvent, BrewingCompleteEvent,
    BrewingStartEvent, ClientHost, ClientTickPostEvent, ComputeFovModifierEvent,
    ContainerClickEvent, ContainerOpenedEvent, CriticalHitEvent, EnchantmentLevelSetEvent,
    EntityShootBowEvent, Flow, FoodLevelChangedEvent, Hooks, Host, HostSide, ItemCraftedEvent,
    ItemPickedUpEvent, ItemTossEvent, LevelRandomHost, LivingChangeTargetEvent, LivingDeathEvent,
    LivingDropsEvent, LivingEntityUseItemStartEvent, LivingGetProjectileEvent,
    LivingIncomingDamageEvent, MobEffectApplicableEvent, PlayerContainerCloseEvent,
    PlayerLoggedInEvent, PlayerLoggedOutEvent, PlayerTickPostEvent, ProjectileImpactEvent,
    Registrar, RegistrationContext, RenderFogEvent, RightClickEmptyEvent, ServerHost,
    ServerTickEvent, ServerTickPhase,
};

#[derive(Default)]
struct DndMod;

#[mod_api::horizon_mod]
impl Hooks for DndMod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        entities::register(r);
        classes::register(r);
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

    fn entity_join_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityJoinLevelEvent<'_>,
    ) -> mod_api::Flow {
        entities::entity_join(host, event);
        mod_api::Flow::Continue
    }

    fn entity_leave_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityLeaveLevelEvent<'_>,
    ) {
        entities::entity_leave(host, event);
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

    fn music(&self, host: &dyn mod_api::ClientHost, event: &mut mod_api::MusicEvent<'_>) {
        entities::music(host, event);
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut mod_api::ServerStoppedEvent) {
        entities::server_stopped();
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        entities::client_tick(host);
        classes::client::tick(host);
    }

    fn living_incoming_damage(
        &self,
        level: &mut dyn LevelRandomHost,
        event: &mut LivingIncomingDamageEvent<'_>,
    ) -> Flow {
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

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        entities::server_tick(host);
        if let ServerTickPhase::ServerTickEnd { .. } = event.phase {
            classes::server_tick(host, event.context.tick.get());
        }
    }

    fn player_logged_out(&self, _host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        classes::player_logged_out(event.player);
    }

    fn player_tick_post(&self, host: HostSide, event: &mut PlayerTickPostEvent) {
        if let HostSide::Server(host) = host {
            classes::player_tick(host, event.player);
        }
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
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
            && classes::blocks_target(host, event.mob, target)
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
        classes::projectile_impact(host, event)
    }

    fn item_crafted(&self, host: &mut dyn ServerHost, event: &mut ItemCraftedEvent<'_>) {
        classes::artificer::on_item_crafted(host, event.player);
        races::passives::tinker(host, event.player, event.stack);
    }

    fn render_fog(&self, _host: &dyn ClientHost, event: &mut RenderFogEvent<'_>) {
        classes::client::render_fog(event.fog);
    }

    fn compute_fov_modifier(&self, host: &dyn ClientHost, event: &mut ComputeFovModifierEvent<'_>) {
        classes::client::compute_fov(host, event);
    }

    fn critical_hit(&self, host: &mut dyn ServerHost, event: &mut CriticalHitEvent<'_>) {
        races::critical_hit(host, event.critical, &mut event.damage_multiplier);
        classes::skills::critical_hit(host, event.critical, &mut event.damage_multiplier);
    }

    fn break_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::BreakBlockEvent<'_>,
    ) -> Flow {
        classes::skills::block_broken(host, event.pos, event.state);
        Flow::Continue
    }

    fn living_shield_block(
        &self,
        _level: &mut dyn LevelRandomHost,
        event: &mut mod_api::LivingShieldBlockEvent<'_>,
    ) {
        classes::skills::shield_block(event.entity, event.source, event.block.blocked);
    }

    fn living_entity_use_item_finish(
        &self,
        host: HostSide,
        event: &mut mod_api::LivingEntityUseItemFinishEvent<'_>,
    ) {
        if let (HostSide::Server(host), Some(entity)) = (host, event.entity) {
            classes::skills::item_used(host, entity, event.stack);
        }
    }

    fn player_break_speed(
        &self,
        host: HostSide,
        event: &mut mod_api::PlayerBreakSpeedEvent,
    ) -> Flow {
        races::passives::stonecunning(host, event.player, event.pos, &mut event.new_speed);
        Flow::Continue
    }

    fn entity_outline(&self, host: &dyn ClientHost, event: &mut mod_api::EntityOutlineEvent<'_>) {
        races::passives::keen_senses(host, event.entity_id, event.kind, event.outline);
    }

    fn right_click_empty(&self, host: &mut dyn ClientHost, event: &mut RightClickEmptyEvent) {
        classes::client::right_click_empty(host, event.hand);
    }
}
