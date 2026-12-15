//! Mobs, bosses, AI and their renderers (Java `entity/`, `classes/Entities`, `classes/Goals`,
//! `client/model`, `client/renderer`).
//!
//! Each mob type is declared in `data/dndclasses/horizon/entity_type/<name>.json` (a vanilla
//! template plus attributes, box and sounds) and given its Java behaviour here: an `EntityPart`
//! with its own goals and per-tick rules, a [`common::spec::MobSpec`] that swaps the template's
//! goals for the Java ones when it joins a level, and a [`geo`] renderer on the client.
//!
//! `lib.rs` calls the functions at the bottom of this file from its hooks.

pub mod beasts;
pub mod common;
pub mod geo;
pub mod stubs;

use std::sync::Arc;

use mod_api::{
    ClientHost, EntityJoinLevelEvent, EntityLeaveLevelEvent, Flow, LevelRandomHost, LivingDamagePostEvent,
    LivingDeathEvent, LivingExperienceDropEvent, LivingIncomingDamageEvent, Registrar, RegisterEntityRenderersEvent,
    ServerHost,
};

use beasts::owlbear;
use common::spec::MobSpec;

/// Every mob type this package gives behaviour to.
const SPECS: &[&MobSpec] = &[&owlbear::SPEC];

fn spec(kind: &str) -> Option<&'static MobSpec> {
    SPECS.iter().copied().find(|s| s.id == kind)
}

/// `Hooks::register`: entity parts and particle keys.
pub fn register(r: &mut dyn Registrar) {
    common::register_particles(r);
    // Entity parts are native-only; the wasm check build has none.
    #[cfg(not(target_arch = "wasm32"))]
    r.entity_part(owlbear::ID, owlbear::OwlbearPart);
}

/// `Hooks::register_entity_renderers`.
pub fn register_entity_renderers(event: &mut RegisterEntityRenderersEvent<'_>) {
    geo::renderer::register(event, owlbear::ID, Arc::new(owlbear::OwlbearVisual));
}

/// `Hooks::client_tick_post`.
pub fn client_tick(host: &mut dyn ClientHost) {
    geo::sync::client_tick(host);
}

/// `Hooks::entity_join_level`.
pub fn entity_join(host: &mut dyn ServerHost, event: &mut EntityJoinLevelEvent<'_>) {
    let Some(spec) = spec(event.kind) else {
        return;
    };
    if let Some(entity) = host.entity(event.entity) {
        spec.join(host, entity, !event.loaded_from_disk);
    }
}

/// `Hooks::entity_leave_level`.
pub fn entity_leave(_host: &mut dyn ServerHost, event: &mut EntityLeaveLevelEvent<'_>) {
    if let Some(forget) = spec(event.kind).and_then(|s| s.forget) {
        forget(event.entity);
    }
}

/// `Hooks::living_incoming_damage`: a mob that can't attack now (a stunned owlbear) lands no blow.
pub fn incoming_damage(_level: &mut dyn LevelRandomHost, event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
    let attacker = event.source.causing;
    if attacker > 0 && event.source.damage_type == "minecraft:mob_attack" && owlbear::refuses_attack(attacker as u32) {
        event.cancelled = true;
        return Flow::Cancel;
    }
    Flow::Continue
}

/// `Hooks::living_damage_post`.
pub fn damage_post(_level: &mut dyn LevelRandomHost, event: &mut LivingDamagePostEvent<'_>) {
    if event.entity <= 0 || event.source.causing <= 0 {
        return;
    }
    owlbear::on_damage(
        event.entity as u32,
        event.source.causing as u32,
        event.source.damage_type,
        event.container.original(),
    );
}

/// `Hooks::living_death`.
pub fn living_death(host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) {
    if event.kind == owlbear::ID
        && let Some(e) = host.entity(event.entity) {
            owlbear::on_death(host, e);
        }
}

/// `Hooks::living_experience_drop`: the Java's `experiencePoints` in place of the template's.
pub fn experience_drop(event: &mut LivingExperienceDropEvent<'_>) {
    if let Some(spec) = spec(event.kind)
        && event.original > 0 {
            event.amount = spec.xp;
        }
}

/// `Hooks::server_stopped`: the per-mob tables hold ids of a world that is gone.
pub fn server_stopped() {
    for clear in SPECS.iter().filter_map(|s| s.clear) {
        clear();
    }
}

/// Called by the d20 package's grapple when `victim` struggles free of `holder` (Java
/// `Grapple.Holder.breakFree`).
pub fn grapple_broken(holder: u32, victim: u32) {
    owlbear::break_free(holder, victim);
}

/// Java `Grapple.Holder.isHolding`, for the d20 package's grapple.
pub fn grapple_holding(holder: u32, victim: u32) -> bool {
    owlbear::is_holding(holder, victim)
}
