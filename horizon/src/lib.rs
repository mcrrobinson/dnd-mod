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
    self, AttackEntityEvent, EntityShootBowEvent, Flow, GetEnchantmentLevelEvent, HearsProjectileImpactsEvent, Hooks,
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
    }

    fn player_logged_out(&self, _host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        items::player_logged_out(event.player);
    }

    fn player_tick_post(&self, host: HostSide, event: &mut PlayerTickPostEvent) {
        items::player_tick_post(host, event);
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if let ServerTickPhase::ServerTickEnd { .. } = event.phase {
            items::combat::server_tick_end(host);
            items::staffs::server_tick_end(host);
            enchantments::returning::server_tick_end(host);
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
    }
}
