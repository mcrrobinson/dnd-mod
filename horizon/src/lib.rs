//! Dungeons & Dragons for Horizon: a port of the Fabric 1.19.4 mod in `../src` (see PORTING.md).
//!
//! This file holds the one `impl Hooks`. Each hook only delegates to the systems that need it, so
//! work packages add a line here and keep their logic in their own module.
#![allow(dead_code)]

pub mod blocks;
pub mod classes;
pub mod client;
pub mod core;
pub mod d20;
pub mod dialogue;
pub mod dm;
pub mod dungeon;
pub mod enchantments;
pub mod entities;
pub mod faction;
pub mod hireling;
pub mod items;
pub mod magic;
pub mod music;
pub mod obstacles;
pub mod quest;
pub mod races;
pub mod raid;
pub mod systems;
pub mod tavern;
pub mod world;

use mod_api::{
    self, AddServerReloadListenersEvent, AnvilUpdateEvent, ArrowLooseEvent, AttackEntityEvent,
    BlocksEvent, BreakBlockEvent, BrewingStartEvent, ClientHost, ClientTickPostEvent,
    ComputeFovModifierEvent, ContainerClickEvent, ContainerOpenedEvent, CriticalHitEvent,
    CustomClickActionEvent, EnchantmentLevelSetEvent, EntityInteractEvent, EntityShootBowEvent,
    Flow, FoodLevelChangedEvent, GetEnchantmentLevelEvent, GuiLayerDrawEvent,
    HearsProjectileImpactsEvent, Hooks, Host, HostSide, InteractionResult,
    ItemAttributeModifierEvent, ItemCraftedEvent, ItemPickedUpEvent, ItemTooltipEvent,
    ItemTossEvent, LeftClickBlockEvent, LevelRandomHost, LevelTickPostEvent,
    LivingChangeTargetEvent, LivingDeathEvent, LivingDeathPostEvent, LivingDropsEvent,
    LivingEntityUseItemFinishEvent, LivingEntityUseItemStartEvent, LivingGetProjectileEvent,
    LivingHealEvent, LivingIncomingDamageEvent, LivingVisibilityEvent, LoopContext,
    LootFunctionEvent, LootTableLoadEvent, MobDiedEvent, MobEffectAddedDetailEvent,
    MobEffectApplicableEvent, ModifyDefaultComponentsEvent, PickupXpEvent,
    PlayerChangedDimensionEvent, PlayerCloneEvent, PlayerContainerCloseEvent,
    PlayerDestroyedBlockEvent, PlayerDiedEvent, PlayerLoggedInEvent, PlayerLoggedOutEvent,
    PlayerRespawnedEvent, PlayerTickPostEvent, PotionBrewPostEvent, PotionBrewPreEvent,
    ProjectileImpactEvent, RegisterCommandsEvent, RegisterGuiLayersEvent, Registrar,
    RegistrationContext, RenderFogEvent, RightClickBlockEvent, RightClickEmptyEvent,
    RightClickItemEvent, RunModCommandEvent, ScreenCharTypedPreEvent, ScreenClosingEvent,
    ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent, ScreenMouseButtonReleasedPreEvent,
    ScreenMouseScrolledPreEvent, ScreenRenderPostEvent, ServerHost, ServerStoppedEvent,
    ServerStoppingEvent, ServerTickEvent, ServerTickPhase, SleepFinishedTimeEvent,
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
        d20::register(r);
        obstacles::register(r);
        systems::register(r);
        client::register(r);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        // Touch the character so a first-time player gets the synced default.
        let _ = core::CHARACTER.get(host, mod_api::Holder::Player(event.player));
        quest::hooks::player_logged_in(host, event.player);
        enchantments::use_actions::player_logged_in(host, event.player);
        if let Some(player) = host.player(event.player) {
            magic::player_logged_in(host, player);
        }
        d20::player_logged_in(host, event.player);
        systems::lifecycle::on_join(host, event.player);
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        quest::hooks::player_logged_out(host, event.player);
        classes::player_logged_out(event.player);
        items::player_logged_out(event.player);
        magic::player_logged_out(host, event.player);
        d20::player_logged_out(event.player);
        obstacles::player_logged_out(event.player);
        systems::lifecycle::on_logout(host, event.player);
        entities::settlement::orc_trial::player_logged_out(host, event.player);
    }

    fn add_server_reload_listeners(
        &self,
        _host: &dyn Host,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        quest::hooks::add_server_reload_listeners(event.listeners);
        d20::add_server_reload_listeners(event);
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        quest::hooks::register_commands(event.commands);
        magic::commands::register_commands(event.commands);
        world::commands::register_commands(event.commands);
        d20::register_commands(event.commands);
        systems::commands::register_commands(event.commands);
    }

    fn run_mod_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RunModCommandEvent<'_>,
    ) -> Flow {
        if let Flow::Cancel = {
            if let Flow::Cancel = {
                if let Flow::Cancel =
                    { quest::hooks::run_command(host, event.source, event.command) }
                {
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
                if let Flow::Cancel = { world::commands::run(host, event.source, event.command) } {
                    return Flow::Cancel;
                }
                Flow::Continue
            } {
                return Flow::Cancel;
            }
            if let Flow::Cancel = { cancel_if(d20::run_command(host, event.command)) } {
                return Flow::Cancel;
            }
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = { systems::commands::run(host, event) } {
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
            world::underdark::travel::server_tick(host);
            world::underdark::maps::server_tick(host, event.context.tick.get());
            world::traps::server_tick(host, event.context.tick.get());
            world::sanctum_refuge::server_tick(host, event.context.tick.get());
            world::underdark::captives::server_tick(host);
            entities::settlement::orc_trial::server_tick(host, event.context.tick.get());
            entities::dragons::lair_guards::server_tick(host, event.context.tick.get());
        }
        d20::server_tick(host);
        obstacles::server_tick(host);
        if let ServerTickPhase::ServerTickEnd {
            world_running: true,
        } = event.phase
        {
            systems::server_tick(host, event.context.tick.get());
        }
    }

    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        if let HostSide::Server(host) = host {
            quest::hooks::level_tick_post(host, event.level);
            classes::effect_modifiers::level_tick(host, event.level);
        }
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        quest::hooks::server_stopped();
        entities::server_stopped();
        d20::server_stopped();
        classes::effect_modifiers::server_stopped();
        obstacles::server_stopped();
        systems::server_stopped();
    }

    fn mob_died(&self, host: &mut dyn ServerHost, event: &mut MobDiedEvent<'_>) {
        quest::hooks::mob_died(host, event.entity, event.kind, event.killer);
    }

    fn living_entity_use_item_finish(
        &self,
        mut host: HostSide,
        event: &mut LivingEntityUseItemFinishEvent<'_>,
    ) {
        if let (HostSide::Server(h), Some(entity)) = (&mut host, event.entity) {
            classes::skills::item_used(*h, entity, event.stack);
        }
        tavern::ale::on_finish(host, event);
    }

    fn entity_interact(
        &self,
        mut host: HostSide,
        event: &mut EntityInteractEvent<'_>,
    ) -> Option<InteractionResult> {
        let answer = {
            let answer = {
                let answer = {
                    quest::hooks::entity_interact(
                        host.reborrow(),
                        event.hand,
                        event.entity,
                        event.stack,
                    )
                };
                if answer.is_some() {
                    return answer;
                }
                let answer = { items::misc::entity_interact(host.reborrow(), event) };
                if answer.is_some() {
                    return answer;
                }
                None
            };
            if answer.is_some() {
                return answer;
            }
            let answer = {
                let host = host.reborrow();
                match host {
                    HostSide::Server(host) if matches!(event.hand, mod_api::Hand::Main) => {
                        (d20::interact_entity(host, event.entity)
                            || obstacles::nature::use_beast(host, event.entity))
                        .then_some(InteractionResult::Fail)
                    }
                    HostSide::Server(host) => d20::player_action_blocked(host, None, "use entity")
                        .then_some(InteractionResult::Fail),
                    HostSide::Client(_) => None,
                }
            };
            if answer.is_some() {
                return answer;
            }
            None
        };
        if answer.is_some() {
            return answer;
        }
        let answer = {
            let host = host.reborrow();
            systems::entity_interact(host, event)
        };
        if answer.is_some() {
            return answer;
        }
        entities::interact(host, event)
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        quest::hooks::client_tick(host);
        entities::client_tick(host);
        classes::client::tick(host);
        d20::client_tick(host);
        client::client_tick(host);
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

    fn render_level_stage(
        &self,
        _host: &dyn ClientHost,
        event: &mut mod_api::RenderLevelStageEvent<'_>,
    ) {
        classes::wizard::render_level_stage(event);
    }

    fn register_particle_providers(
        &self,
        _context: &mod_api::RegistrationContext,
        event: &mut mod_api::RegisterParticleProvidersEvent<'_>,
    ) {
        classes::particles::register_providers(event);
    }

    fn entity_join_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityJoinLevelEvent<'_>,
    ) -> mod_api::Flow {
        if let Flow::Cancel = {
            entities::entity_join(host, event);
            quest::hooks::entity_joined(host, event.entity);
            mod_api::Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            d20::entity_join_level(host, event.entity, event.kind);
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        classes::effect_modifiers::entity_joined(host, event.entity);
        world::underdark::captives::entity_joined(host, event.entity);
        Flow::Continue
    }

    fn entity_leave_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityLeaveLevelEvent<'_>,
    ) {
        entities::entity_leave(host, event);
        quest::hooks::entity_left(host, event.entity);
        d20::entity_leave_level(event.entity, event.kind);
        world::underdark::captives::entity_left(event.entity);
    }

    fn living_damage_post(
        &self,
        level: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::LivingDamagePostEvent<'_>,
    ) {
        entities::damage_post(level, event);
        items::combat::living_damage_post(event);
        systems::living_damage_post(event);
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
        if let Flow::Cancel = hireling::incoming_damage(event) {
            return Flow::Cancel;
        }
        // A Tiefling in their own Brimstone Sanctum is immune to fire.
        if world::sanctum_refuge::fire_immune(event.entity, event.source.damage_type) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            if let Flow::Cancel = {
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
            } {
                return Flow::Cancel;
            }
            if let Flow::Cancel = {
                d20::living_incoming_damage(
                    event.entity,
                    event.source,
                    event.victim.position,
                    event.container,
                );
                Flow::Continue
            } {
                return Flow::Cancel;
            }
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        // The Trial of Strength's non-lethal clamp, before the Downed check.
        entities::settlement::orc_trial::incoming_damage(event);
        if let Flow::Cancel = { systems::living_incoming_damage(event) } {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        // A hired hireling is knocked out instead.
        if let Flow::Cancel =
            quest::hooks::living_death(host, event.entity, event.source.damage_type)
        {
            return Flow::Cancel;
        }
        // The Deck's Fates comes before the Downed rules and the locket.
        if let Some(p) = host
            .entity(event.entity)
            .and_then(|e| e.known_uuid(host))
            .and_then(|u| host.player(u))
            && magic::wondrous::deck::fates(host, p, event.source.damage_type)
        {
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            if let Flow::Cancel = {
                if let Flow::Cancel = {
                    let flow = classes::living_death(host, event.entity, event.source);
                    if let Flow::Cancel = flow {
                        return flow;
                    }
                    // A refused death (the troll falls instead) stops here.
                    entities::living_death(host, event)
                } {
                    return Flow::Cancel;
                }
                if let Flow::Cancel = { magic::wondrous::boss::living_death(host, event) } {
                    return Flow::Cancel;
                }
                Flow::Continue
            } {
                return Flow::Cancel;
            }
            if let Flow::Cancel = {
                d20::living_death(host, event.entity);
                obstacles::nature::beast_died(host, event.entity);
                Flow::Continue
            } {
                return Flow::Cancel;
            }
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = { systems::living_death(host, event) } {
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
        // A player the DM froze can't swing.
        if host
            .players()
            .acting_player()
            .is_some_and(|p| dm::guard::is_frozen_entity(p.entity().id()))
        {
            return Flow::Cancel;
        }
        quest::hooks::attack_entity(host, event.entity);
        if let Flow::Cancel = {
            if let Flow::Cancel = {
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
            } {
                return Flow::Cancel;
            }
            if let Flow::Cancel = {
                cancel_if(u32::try_from(event.entity).is_ok_and(|id| d20::attack_entity(host, id)))
            } {
                return Flow::Cancel;
            }
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = { systems::attack_entity(host, event) } {
            return Flow::Cancel;
        }
        // After the d20 attack roll: the Vorpal Sword reads its natural.
        items::combat::after_attack_roll(host, event);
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
        if let Flow::Cancel = {
            if let Flow::Cancel = {
                if let Some(target) = *event.new_target
                    && (classes::blocks_target(host, event.mob, target)
                        || dm::untargetable_entity(host, target.entity()))
                {
                    *event.new_target = None;
                }
                Flow::Continue
            } {
                return Flow::Cancel;
            }
            if let Flow::Cancel = {
                d20::living_change_target(host, event.mob.entity(), event.new_target);
                if let Some(target) = *event.new_target
                    && obstacles::nature::blocks_target(host, event.mob, target)
                {
                    *event.new_target = None;
                }
                Flow::Continue
            } {
                return Flow::Cancel;
            }
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            systems::living_change_target(event);
            Flow::Continue
        } {
            return Flow::Cancel;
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
        items::potions::brewing_start(host, event);
    }

    fn projectile_impact(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ProjectileImpactEvent<'_>,
    ) -> Flow {
        if let Flow::Cancel = {
            // Danger Sense / Entropic Ward, then the Alchemist's and skills' flask impacts.
            if let Flow::Cancel = classes::projectile_impact(host, event) {
                return Flow::Cancel;
            }
            if let Flow::Cancel = { enchantments::returning::projectile_impact(host, event) } {
                return Flow::Cancel;
            }
            if event.entity.is_none() {
                world::traps::projectile_impact(
                    host,
                    event.dimension,
                    event.projectile,
                    event.block,
                );
            }
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        obstacles::divine::on_projectile_impact(
            host,
            event.dimension,
            event.kind,
            event.owner,
            event.at,
        );
        if let Flow::Cancel = { entities::projectile_impact(host, event) } {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn item_crafted(&self, host: &mut dyn ServerHost, event: &mut ItemCraftedEvent<'_>) {
        classes::artificer::on_item_crafted(host, event.player, event.stack);
        races::passives::tinker(host, event.player, event.stack);
    }

    fn render_fog(&self, _host: &dyn ClientHost, event: &mut RenderFogEvent<'_>) {
        classes::client::render_fog(event.fog);
    }

    fn compute_fov_modifier(&self, host: &dyn ClientHost, event: &mut ComputeFovModifierEvent<'_>) {
        classes::client::compute_fov(host, event);
    }

    fn critical_hit(&self, host: &mut dyn ServerHost, event: &mut CriticalHitEvent<'_>) {
        classes::skills::critical_hit(host, event.critical, &mut event.damage_multiplier);
    }

    fn living_shield_block(
        &self,
        _level: &mut dyn LevelRandomHost,
        event: &mut mod_api::LivingShieldBlockEvent<'_>,
    ) {
        classes::skills::shield_block(event.entity, event.source, event.block.blocked);
    }

    fn player_break_speed(
        &self,
        mut host: HostSide,
        event: &mut mod_api::PlayerBreakSpeedEvent,
    ) -> Flow {
        if let Flow::Cancel = {
            let host = host.reborrow();
            races::passives::stonecunning(host, event.player, event.pos, &mut event.new_speed);
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            let host = host.reborrow();
            obstacles::player_break_speed(host, event);
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn render_player_post(
        &self,
        host: &dyn ClientHost,
        event: &mut mod_api::RenderPlayerPostEvent<'_>,
    ) {
        races::features::render_player(host, event.player.id, event.parts, event.draw);
    }

    fn entity_outline(&self, host: &dyn ClientHost, event: &mut mod_api::EntityOutlineEvent<'_>) {
        races::passives::keen_senses(host, event.entity_id, event.kind, event.outline);
    }

    fn right_click_empty(&self, host: &mut dyn ClientHost, event: &mut RightClickEmptyEvent) {
        classes::client::right_click_empty(host, event.hand);
    }

    fn right_click_item(&self, mut host: HostSide, event: &mut RightClickItemEvent<'_>) -> Flow {
        if let Flow::Cancel = {
            if let Flow::Cancel = {
                let host = host.reborrow();
                enchantments::use_actions::right_click_item(host, event)
            } {
                return Flow::Cancel;
            }
            if let Flow::Cancel = {
                let host = host.reborrow();
                match host {
                    HostSide::Server(host) => {
                        let blocked =
                            d20::player_action_blocked(host, Some(event.click.player), "use item");
                        if !blocked {
                            obstacles::divine::on_use_item(
                                host,
                                event.click.player,
                                event.click.stack,
                            );
                            entities::use_item(host, event.click.player, Some(event.click.stack));
                        }
                        let drew = !blocked
                            && world::moonwell::use_item(
                                host,
                                event.click.player,
                                event.click.hand,
                                event.click.stack,
                            );
                        if drew {
                            *event.cancellation_result = mod_api::InteractionResult::Success;
                        }
                        cancel_if(blocked || drew)
                    }
                    HostSide::Client(_) => Flow::Continue,
                }
            } {
                return Flow::Cancel;
            }
            Flow::Continue
        } {
            return Flow::Cancel;
        }
        if let Flow::Cancel = {
            let host = host.reborrow();
            systems::right_click_item(host, event)
        } {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn player_destroyed_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerDestroyedBlockEvent,
    ) {
        enchantments::mining::player_destroyed_block(host, event);
        entities::player_destroyed_block(host, event);
    }

    fn mob_spawned(&self, host: &mut dyn ServerHost, event: &mut mod_api::MobSpawnedEvent<'_>) {
        entities::mob_spawned(host, event);
    }

    fn trade_with_villager(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::TradeWithVillagerEvent<'_>,
    ) {
        entities::trade_with_villager(host, event);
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

    fn item_durability_cancel(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::ItemDurabilityCancelEvent<'_>,
    ) -> Flow {
        classes::skills::artificer::item_durability_cancel(host, event);
        Flow::Continue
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
        systems::living_death_post(host, event);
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

    fn custom_click_action(
        &self,
        host: &mut dyn ServerHost,
        event: &mut CustomClickActionEvent<'_>,
    ) -> Flow {
        magic::wondrous::sending::custom_click_action(host, event)
    }

    fn loot_function(&self, event: &mut LootFunctionEvent<'_>) {
        magic::wondrous::sending::loot_function(event.kind, event.stack);
        magic::loot::loot_function(event.kind, event.data, event.stack);
    }

    fn loot_condition(&self, event: &mut mod_api::LootConditionEvent<'_>) {
        dungeon::loot_condition(event.kind, event.data, event.ctx, &mut event.holds);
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
        d20::register_gui_layers(event.layers);
        client::hud::register_gui_layers(event.layers);
    }

    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        items::goggles::gui_layer_draw(host, event);
        d20::gui_layer_draw(host, event.layer, event.draw);
        client::hud::draw(host, event.layer, event.draw);
    }

    fn blocks(&self, _cx: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        obstacles::blocks(event.blocks);
    }

    fn mob_effect_added_detail(
        &self,
        host: &mut dyn ServerHost,
        event: &mut MobEffectAddedDetailEvent<'_>,
    ) {
        d20::mob_effect_added(host, event);
        classes::effect_modifiers::effect_added(host, event.effect, event.entity);
    }

    fn player_respawned(&self, host: &mut dyn ServerHost, event: &mut PlayerRespawnedEvent<'_>) {
        d20::player_respawned(host, event.player);
        systems::lifecycle::on_respawned(host, event.player);
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        if let Flow::Cancel =
            { cancel_if(d20::break_block(host, event.pos) || obstacles::on_break(host, event.pos)) }
        {
            return Flow::Cancel;
        }
        if let Flow::Cancel = { systems::break_block(host, event) } {
            return Flow::Cancel;
        }
        classes::skills::block_broken(host, event.pos, event.state);
        raid::break_block(event.pos);
        Flow::Continue
    }

    fn right_click_block(&self, mut host: HostSide, event: &mut RightClickBlockEvent<'_>) -> Flow {
        if let Flow::Cancel = {
            let host = host.reborrow();
            match host {
                HostSide::Server(host) => {
                    let c = event.click;
                    let main = matches!(c.hand, mod_api::Hand::Main);
                    cancel_if(
                        dm::wand::on_block_click(host, c.player, c.hand, c.stack)
                            || obstacles::before_use(host, c.player, c.pos, main)
                            || d20::use_block(host, c.player, c.pos, main, c.stack.is_some())
                            || (main
                                && entities::settlement::orc_trial::use_block(
                                    host, c.player, c.pos,
                                ))
                            || obstacles::on_use(host, c.player, c.pos, c.hit.face, main, c.stack)
                            || world::layout::temple::shrine::on_use(host, c),
                    )
                }
                HostSide::Client(_) => Flow::Continue,
            }
        } {
            return Flow::Cancel;
        }
        if let HostSide::Server(h) = host.reborrow() {
            let c = event.click;
            if matches!(c.hand, mod_api::Hand::Main) {
                let sneaking = h
                    .entity(c.player_entity_id.max(0) as u32)
                    .and_then(|e| e.is_crouching(h))
                    .unwrap_or(false);
                entities::use_block(h, c.player, c.pos, sneaking && c.stack.is_some(), c.stack);
                world::sanctum_refuge::use_block(h, c.player, c.pos);
            }
        }
        if let Flow::Cancel = {
            let host = host.reborrow();
            systems::right_click_block(host, event)
        } {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn living_visibility(&self, host: &dyn Host, event: &mut LivingVisibilityEvent) {
        d20::living_visibility(host, event.entity.entity(), &mut event.visibility);
    }

    fn player_clone(&self, host: &mut dyn ServerHost, event: &mut PlayerCloneEvent<'_>) {
        systems::lifecycle::on_clone(host, event);
    }

    fn player_changed_dimension(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerChangedDimensionEvent<'_>,
    ) {
        systems::lifecycle::on_changed_dimension(host, event.player);
    }

    fn left_click_block(&self, host: &mut dyn ServerHost, event: &mut LeftClickBlockEvent) -> Flow {
        if obstacles::left_click(host, event.pos) {
            return Flow::Cancel;
        }
        systems::left_click_block(host, event)
    }

    fn player_died(&self, host: &mut dyn ServerHost, event: &mut PlayerDiedEvent<'_>) {
        world::sanctum_refuge::player_died(host, event.player);
        systems::player_died(host, event);
    }

    fn living_heal(&self, _context: &dyn LoopContext, event: &mut LivingHealEvent) -> Flow {
        systems::living_heal(event)
    }

    fn server_stopping(&self, host: &mut dyn ServerHost, _event: &mut ServerStoppingEvent) {
        systems::server_stopping(host);
    }

    fn sleep_finished_time(
        &self,
        host: &mut dyn ServerHost,
        event: &mut SleepFinishedTimeEvent<'_>,
    ) -> Flow {
        systems::sleep_finished_time(host, event.dimension);
        Flow::Continue
    }

    fn pickup_xp(&self, host: &mut dyn ServerHost, event: &mut PickupXpEvent<'_>) -> Flow {
        systems::pickup_xp(host, event);
        Flow::Continue
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        client::screens::render(host, event.draw, event.screen);
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        flow(client::screens::mouse_pressed(
            host,
            event.screen,
            event.button,
            event.modifiers,
        ))
    }

    fn screen_mouse_button_released_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        flow(client::screens::mouse_released(
            host,
            event.screen,
            event.button,
        ))
    }

    fn screen_mouse_scrolled_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        flow(client::screens::mouse_scrolled(
            host,
            event.screen,
            event.scroll,
        ))
    }

    fn screen_key_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        flow(client::screens::key_pressed(
            host,
            event.screen,
            event.key,
            event.modifiers,
        ))
    }

    fn screen_char_typed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenCharTypedPreEvent<'_>,
    ) -> Flow {
        flow(client::screens::char_typed(host, event.screen, event.c))
    }

    fn screen_closing(&self, host: &dyn ClientHost, event: &mut ScreenClosingEvent<'_>) {
        client::screens::closing(host, event.screen);
    }

    fn mob_spawn_placement_check(
        &self,
        host: &dyn Host,
        event: &mut mod_api::MobSpawnPlacementCheckEvent<'_>,
    ) {
        world::spawns::placement_check(host, event);
    }

    fn potential_spawns(
        &self,
        _host: &dyn Host,
        event: &mut mod_api::PotentialSpawnsEvent<'_>,
    ) -> Flow {
        world::spawns::potential_spawns(event);
        Flow::Continue
    }

    fn entity_place(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityPlaceEvent,
    ) -> Flow {
        let cancel = obstacles::entity_place(host, event);
        if !cancel {
            entities::kobold_snare::entity_place(host, event);
        }
        cancel_if(cancel)
    }

    fn finalize_spawn(&self, host: &dyn Host, event: &mut mod_api::FinalizeSpawnEvent<'_>) -> Flow {
        if obstacles::finalize_spawn_event(host, event) {
            event.spawn_cancelled = true;
        }
        Flow::Continue
    }

    fn chunk_load(&self, _host: &mut dyn ServerHost, event: &mut mod_api::ChunkLoadEvent<'_>) {
        obstacles::chunk_load(event);
    }
}

fn cancel_if(cancel: bool) -> Flow {
    if cancel { Flow::Cancel } else { Flow::Continue }
}

fn flow(taken: bool) -> Flow {
    if taken { Flow::Cancel } else { Flow::Continue }
}
