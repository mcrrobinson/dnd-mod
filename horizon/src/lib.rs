//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod blocks;
pub mod core;
pub mod enchantments;
pub mod items;
pub mod magic;

use mod_api::{
    self, AttackEntityEvent, BrewingStartEvent, ClientHost, EntityInteractEvent, EntityShootBowEvent, GuiLayerDrawEvent,
    EffectApplicable, InteractionResult, ItemAttributeModifierEvent, LootFunctionEvent, LootTableLoadEvent, MobEffectApplicableEvent, ItemTooltipEvent, LivingDeathEvent, LivingDeathPostEvent, ModifyDefaultComponentsEvent,
    PotionBrewPostEvent, PotionBrewPreEvent, RegisterCommandsEvent, RegisterGuiLayersEvent, RunModCommandEvent, Flow, GetEnchantmentLevelEvent, HearsProjectileImpactsEvent, Hooks,
    HostSide, LevelRandomHost, LivingDamagePostEvent, LivingIncomingDamageEvent, PlayerDestroyedBlockEvent,
    PlayerLoggedInEvent, PlayerLoggedOutEvent, PlayerTickPostEvent, ProjectileImpactEvent, Registrar,
    RegistrationContext, RightClickItemEvent, ServerHost, ServerTickEvent, ServerTickPhase,
};

#[derive(Default)]
struct DndMod;

#[mod_api::horizon_mod]
impl Hooks for DndMod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        items::register(r);
        enchantments::register(r);
        magic::register(r);
        blocks::register(r);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        // Touch the character so a first-time player gets the synced default.
        let _ = core::CHARACTER.get(host, mod_api::Holder::Player(event.player));
        enchantments::use_actions::player_logged_in(host, event.player);
        if let Some(player) = host.player(event.player) {
            magic::player_logged_in(host, player);
        }
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        items::player_logged_out(event.player);
        magic::player_logged_out(host, event.player);
    }

    fn player_tick_post(&self, host: HostSide, event: &mut PlayerTickPostEvent) {
        items::player_tick_post(host, event);
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if let ServerTickPhase::ServerTickEnd { .. } = event.phase {
            items::combat::server_tick_end(host);
            items::staffs::server_tick_end(host);
            enchantments::returning::server_tick_end(host);
            magic::attunement::server_tick_end(host);
            magic::wondrous::vorpal::server_tick_end(host);
            blocks::server_tick_end(host);
        }
    }

    fn right_click_item(&self, host: HostSide, event: &mut RightClickItemEvent<'_>) -> Flow {
        enchantments::use_actions::right_click_item(host, event)
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        if items::combat::attack_entity(host, event) { Flow::Continue } else { Flow::Cancel }
    }

    fn living_incoming_damage(&self, _level: &mut dyn LevelRandomHost, event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
        items::combat::living_incoming_damage(event)
    }

    fn living_damage_post(&self, _level: &mut dyn LevelRandomHost, event: &mut LivingDamagePostEvent<'_>) {
        items::combat::living_damage_post(event);
    }

    fn player_destroyed_block(&self, host: &mut dyn ServerHost, event: &mut PlayerDestroyedBlockEvent) {
        enchantments::mining::player_destroyed_block(host, event);
    }

    fn hears_projectile_impacts(&self, _host: &dyn mod_api::Host, event: &mut HearsProjectileImpactsEvent) {
        event.hears = true;
    }

    fn projectile_impact(&self, host: &mut dyn ServerHost, event: &mut ProjectileImpactEvent<'_>) -> Flow {
        enchantments::returning::projectile_impact(host, event)
    }

    fn get_enchantment_level(&self, event: &mut GetEnchantmentLevelEvent<'_>) {
        items::weapons::get_enchantment_level(event);
    }

    fn entity_shoot_bow(&self, host: &mut dyn ServerHost, event: &mut EntityShootBowEvent<'_>) {
        items::weapons::entity_shoot_bow(host, event.player, event.projectile);
        magic::gear::entity_shoot_bow(host, event.player, event.projectile);
    }

    fn item_attribute_modifier(&self, event: &mut ItemAttributeModifierEvent<'_>) {
        magic::gear::item_attribute_modifier(event.stack, event.modifiers);
    }

    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        magic::names::item_tooltip(host, event.player, event.stack, event.lines);
    }

    fn modify_default_components(&self, _context: &dyn mod_api::DataLoadContext, event: &mut ModifyDefaultComponentsEvent<'_>) {
        magic::names::modify_default_components(event.item, event.components);
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        magic::wondrous::boss::living_death(host, event)
    }

    fn living_death_post(&self, host: &mut dyn ServerHost, event: &mut LivingDeathPostEvent<'_>) {
        let (Some(killed), Some(killer)) = (host.entity(event.entity), host.entity(event.attacker)) else { return };
        if let Some(uuid) = killer.known_uuid(host)
            && host.player(uuid).is_some()
        {
            magic::curse::on_kill(host, uuid, killed);
        }
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        magic::commands::register_commands(event.commands);
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        if magic::commands::run(host, event.command) { Flow::Cancel } else { Flow::Continue }
    }

    fn entity_interact(&self, host: HostSide, event: &mut EntityInteractEvent<'_>) -> Option<InteractionResult> {
        items::misc::entity_interact(host, event)
    }

    fn brewing_start(&self, host: &mut dyn ServerHost, event: &mut BrewingStartEvent<'_>) {
        items::potions::brewing_start(host, event);
    }

    fn potion_brew_pre(&self, host: &mut dyn ServerHost, event: &mut PotionBrewPreEvent<'_>) -> Flow {
        items::potions::potion_brew_pre(host, event)
    }

    fn potion_brew_post(&self, host: &mut dyn ServerHost, event: &mut PotionBrewPostEvent<'_>) {
        items::potions::potion_brew_post(host, event);
    }

    fn loot_function(&self, event: &mut LootFunctionEvent<'_>) {
        magic::loot::loot_function(event.kind, event.data, event.stack);
    }

    fn loot_table_load(&self, _context: &dyn mod_api::DataLoadContext, event: &mut LootTableLoadEvent<'_>) {
        magic::loot::loot_table_load(event.id, event.table);
    }

    fn mob_effect_applicable(&self, host: &mut dyn ServerHost, event: &mut MobEffectApplicableEvent) -> Option<EffectApplicable> {
        magic::effects::effect_applicable(host, event.entity, event.effect)
    }

    fn register_gui_layers(&self, _context: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        items::goggles::register_gui_layers(event);
    }

    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        items::goggles::gui_layer_draw(host, event);
    }
}
