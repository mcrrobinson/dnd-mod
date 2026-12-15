//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod blocks;
pub mod classes;
pub mod core;
pub mod dialogue;
pub mod dm;
pub mod enchantments;
pub mod entities;
pub mod faction;
pub mod items;
pub mod magic;
pub mod music;
pub mod quest;
pub mod races;
pub mod tavern;
pub mod world;

use mod_api::{
    self, AddServerReloadListenersEvent, AnvilUpdateEvent, ArrowLooseEvent, AttackEntityEvent,
    BrewingCompleteEvent, BrewingStartEvent, ClientHost, ClientTickPostEvent,
    ComputeFovModifierEvent, ContainerClickEvent, CustomClickActionEvent, ContainerOpenedEvent, CriticalHitEvent,
    EnchantmentLevelSetEvent, EntityInteractEvent, EntityShootBowEvent, Flow,
    FoodLevelChangedEvent, GetEnchantmentLevelEvent, GuiLayerDrawEvent,
    HearsProjectileImpactsEvent, Hooks, Host, HostSide, InteractionResult,
    ItemAttributeModifierEvent, ItemCraftedEvent, ItemPickedUpEvent, ItemTooltipEvent,
    ItemTossEvent, LevelRandomHost, LevelTickPostEvent, LivingChangeTargetEvent, LivingDeathEvent,
    LivingDeathPostEvent, LivingDropsEvent, LivingEntityUseItemFinishEvent,
    LivingEntityUseItemStartEvent, LivingGetProjectileEvent, LivingIncomingDamageEvent,
    LootFunctionEvent, LootTableLoadEvent, MobDiedEvent, MobEffectApplicableEvent,
    ModifyDefaultComponentsEvent, PlayerContainerCloseEvent, PlayerDestroyedBlockEvent,
    PlayerLoggedInEvent, PlayerLoggedOutEvent, PlayerTickPostEvent, PotionBrewPostEvent,
    PotionBrewPreEvent, ProjectileImpactEvent, RegisterCommandsEvent, RegisterGuiLayersEvent,
    Registrar, RegistrationContext, RenderFogEvent, RightClickEmptyEvent, RightClickItemEvent,
    RunModCommandEvent, ServerHost, ServerStoppedEvent, ServerTickEvent, ServerTickPhase,
};

#[derive(Default)]
struct DndMod;

#[mod_api::horizon_mod]
impl Hooks for DndMod {
    fn register(&self, r: &mut dyn Registrar, cx: &RegistrationContext) {
        entities::register(r);
        classes::register(r);
        quest::hooks::register_parts(r);
        items::register(r);
        enchantments::register(r);
        magic::register(r);
        blocks::register(r);
        world::register(r, cx);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        // Touch the character so a first-time player gets the synced default.
        let _ = core::CHARACTER.get(host, mod_api::Holder::Player(event.player));
        quest::hooks::player_logged_in(host, event.player);
        enchantments::use_actions::player_logged_in(host, event.player);
        if let Some(player) = host.player(event.player) {
            magic::player_logged_in(host, player);
        }
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        quest::hooks::player_logged_out(host, event.player);
        classes::player_logged_out(event.player);
        items::player_logged_out(event.player);
        magic::player_logged_out(host, event.player);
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
        magic::commands::register_commands(event.commands);
    }

    fn run_mod_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RunModCommandEvent<'_>,
    ) -> Flow {
        if let Flow::Cancel = { quest::hooks::run_command(host, event.source, event.command) } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            if magic::commands::run(host, event.command) {
                Flow::Cancel
            } else {
                Flow::Continue
            }
        } {
            return Flow::Cancel;
        }
        Flow::Continue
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
        if let ServerTickPhase::ServerTickEnd { .. } = event.phase {
            items::combat::server_tick_end(host);
            items::staffs::server_tick_end(host);
            enchantments::returning::server_tick_end(host);
            magic::attunement::server_tick_end(host);
            magic::wondrous::vorpal::server_tick_end(host);
            magic::wondrous::holding::server_tick_end(host);
            magic::wondrous::passages::server_tick_end(host);
            magic::wondrous::deck::server_tick_end(host);
            blocks::server_tick_end(host);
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
        mut host: HostSide,
        event: &mut EntityInteractEvent<'_>,
    ) -> Option<InteractionResult> {
        let answer = {
            quest::hooks::entity_interact(host.reborrow(), event.hand, event.entity, event.stack)
        };
        if answer.is_some() {
            return answer;
        }
        let answer = { items::misc::entity_interact(host.reborrow(), event) };
        if answer.is_some() {
            return answer;
        }
        None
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
        items::combat::living_damage_post(event);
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
        if let Flow::Cancel = {
            if let Flow::Cancel = entities::incoming_damage(level, event) {
                return Flow::Cancel;
            }
            classes::incoming_damage(level, event)
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = { items::combat::living_incoming_damage(event) } {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        // The Deck's Fates comes before the Downed rules and the locket.
        if let Some(p) = host.entity(event.entity).and_then(|e| e.known_uuid(host)).and_then(|u| host.player(u))
            && magic::wondrous::deck::fates(host, p, event.source.damage_type)
        {
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            let flow = classes::living_death(host, event.entity, event.source);
            if let Flow::Cancel = flow {
                return flow;
            }
            entities::living_death(host, event);
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = { magic::wondrous::boss::living_death(host, event) } {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn living_drops(&self, host: &mut dyn ServerHost, event: &mut LivingDropsEvent<'_>) -> Flow {
        if let Flow::Cancel = entities::drops(host, event) {
            return Flow::Cancel;
        }
        classes::living_drops(host, event.entity, event.drops);
        Flow::Continue
    }

    fn player_tick_post(&self, mut host: HostSide, event: &mut PlayerTickPostEvent) {
        if let HostSide::Server(host) = host.reborrow() {
            classes::player_tick(host, event.player);
        }
        items::player_tick_post(host.reborrow(), event);
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        if let Flow::Cancel = { classes::attack_entity(host, event.entity) } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            if items::combat::attack_entity(host, event) {
                Flow::Continue
            } else {
                Flow::Cancel
            }
        } {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn mob_effect_applicable(
        &self,
        host: &mut dyn ServerHost,
        event: &mut MobEffectApplicableEvent,
    ) -> Option<mod_api::EffectApplicable> {
        let answer = { classes::effect_applicable(host, event.entity, event.effect) };
        if answer.is_some() {
            return answer;
        }
        let answer = { magic::effects::effect_applicable(host, event.entity, event.effect) };
        if answer.is_some() {
            return answer;
        }
        None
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
        items::weapons::entity_shoot_bow(host, event.player, event.projectile);
        magic::gear::entity_shoot_bow(host, event.player, event.projectile);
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
        let read: &dyn mod_api::Host = match &host {
            HostSide::Server(h) => &**h,
            HostSide::Client(h) => &**h,
        };
        magic::corrosion::anvil_update(read, event.update);
        classes::anvil_update(host, event);
        Flow::Continue
    }

    fn brewing_start(&self, host: &mut dyn ServerHost, event: &mut BrewingStartEvent<'_>) {
        classes::alchemist::on_brewing_start(host, event.pos);
        items::potions::brewing_start(host, event);
    }

    fn brewing_complete(&self, host: &mut dyn ServerHost, event: &mut BrewingCompleteEvent) {
        classes::alchemist::on_brewing_complete(host, event.pos);
    }

    fn projectile_impact(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ProjectileImpactEvent<'_>,
    ) -> Flow {
        if let Flow::Cancel = {
            classes::alchemist::on_projectile_impact(host, event.projectile, event.at);
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = { enchantments::returning::projectile_impact(host, event) } {
            return Flow::Cancel;
        }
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

    fn right_click_item(&self, host: HostSide, event: &mut RightClickItemEvent<'_>) -> Flow {
        enchantments::use_actions::right_click_item(host, event)
    }

    fn player_destroyed_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerDestroyedBlockEvent,
    ) {
        enchantments::mining::player_destroyed_block(host, event);
    }

    fn hears_projectile_impacts(
        &self,
        _host: &dyn mod_api::Host,
        event: &mut HearsProjectileImpactsEvent,
    ) {
        event.hears = true;
    }

    fn get_enchantment_level(&self, event: &mut GetEnchantmentLevelEvent<'_>) {
        items::weapons::get_enchantment_level(event);
    }

    fn item_attribute_modifier(&self, event: &mut ItemAttributeModifierEvent<'_>) {
        magic::gear::item_attribute_modifier(event.stack, event.modifiers);
        magic::corrosion::item_attribute_modifier(event.stack, event.modifiers);
    }

    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        magic::names::item_tooltip(host, event.player, event.stack, event.lines);
        magic::corrosion::item_tooltip(host, event.stack, event.lines);
    }

    fn modify_default_components(
        &self,
        _context: &dyn mod_api::DataLoadContext,
        event: &mut ModifyDefaultComponentsEvent<'_>,
    ) {
        magic::names::modify_default_components(event.item, event.components);
    }

    fn living_death_post(&self, host: &mut dyn ServerHost, event: &mut LivingDeathPostEvent<'_>) {
        let (Some(killed), Some(killer)) = (host.entity(event.entity), host.entity(event.attacker))
        else {
            return;
        };
        if let Some(uuid) = killer.known_uuid(host)
            && host.player(uuid).is_some()
        {
            magic::curse::on_kill(host, uuid, killed);
        }
    }

    fn potion_brew_pre(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PotionBrewPreEvent<'_>,
    ) -> Flow {
        items::potions::potion_brew_pre(host, event)
    }

    fn potion_brew_post(&self, host: &mut dyn ServerHost, event: &mut PotionBrewPostEvent<'_>) {
        items::potions::potion_brew_post(host, event);
    }

    fn custom_click_action(&self, host: &mut dyn ServerHost, event: &mut CustomClickActionEvent<'_>) -> Flow {
        magic::wondrous::sending::custom_click_action(host, event)
    }

    fn loot_function(&self, event: &mut LootFunctionEvent<'_>) {
        magic::wondrous::sending::loot_function(event.kind, event.stack);
        magic::loot::loot_function(event.kind, event.data, event.stack);
    }

    fn loot_table_load(
        &self,
        _context: &dyn mod_api::DataLoadContext,
        event: &mut LootTableLoadEvent<'_>,
    ) {
        magic::loot::loot_table_load(event.id, event.table);
    }

    fn register_gui_layers(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterGuiLayersEvent<'_>,
    ) {
        items::goggles::register_gui_layers(event);
    }

    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        items::goggles::gui_layer_draw(host, event);
    }
}
