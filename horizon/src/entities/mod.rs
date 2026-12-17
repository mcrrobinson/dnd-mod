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
pub mod beholder;
pub mod boss;
pub mod common;
pub mod deck_avatar;
pub mod dragons;
pub mod geo;
pub mod goblins;
pub mod interop;
pub mod kobold_snare;
pub mod kobolds;
pub mod lich;
pub mod medusa;
pub mod rest_seat;
pub mod sentinel;
pub mod settlement;
pub mod underdark;

use mod_api::{
    ClientHost, EntityJoinLevelEvent, EntityLeaveLevelEvent, Flow, LevelRandomHost,
    LivingDamagePostEvent, LivingDeathEvent, LivingExperienceDropEvent, LivingIncomingDamageEvent,
    RegisterEntityRenderersEvent, Registrar, ServerHost,
};

use beasts::owlbear;
use common::spec::MobSpec;

/// Every mob type this package gives behaviour to.
const SPECS: &[&MobSpec] = &[
    &owlbear::SPEC,
    &beasts::rust_monster::SPEC,
    &beasts::troll::SPEC,
    &beasts::basilisk::SPEC,
    &beasts::gelatinous_cube::SPEC,
    &beasts::mimic::SPEC,
    &beasts::magmamuncher::MUNCHER_SPEC,
    &beasts::magmamuncher::ALPHA_SPEC,
    &goblins::WARRIOR_SPEC,
    &goblins::WARLORD_SPEC,
    &underdark::mind_flayer::SPEC,
    &kobolds::KOBOLD_SPEC,
    &kobolds::SLINGER_SPEC,
    &kobolds::TRAPMAKER_SPEC,
    &kobolds::DRAGONSHIELD_SPEC,
    &lich::LICH_SPEC,
    &lich::PHYLACTERY_SPEC,
    &settlement::orcs::WARRIOR_SPEC,
    &settlement::orcs::ARCHER_SPEC,
    &settlement::orcs::CHAMPION_SPEC,
    &settlement::orcs::QUARTERMASTER_SPEC,
    &settlement::orcs::WAR_CHIEF_SPEC,
    &beholder::SPEC,
    &medusa::SPEC,
    &underdark::drow::WARRIOR_SPEC,
    &underdark::drow::MAGE_SPEC,
    &underdark::drow::PRIESTESS_SPEC,
    &underdark::drow::ELITE_SPEC,
    &underdark::drow::MATRON_SPEC,
    &settlement::dwarves::SPEC,
    &settlement::elves::WOOD_ELF_SPEC,
    &settlement::elves::FLETCHER_SPEC,
    &settlement::elves::SPEAKER_SPEC,
    &settlement::elves::WARDEN_SPEC,
    &settlement::hobbits::SPEC,
    &settlement::tieflings::EXILE_SPEC,
    &settlement::tieflings::PACTBROKER_SPEC,
    &settlement::folk::GNOME_SPEC,
    &settlement::dragonborn::ELDER_SPEC,
    &settlement::dragonborn::TEMPLAR_SPEC,
    &settlement::duergar::SOLDIER_SPEC,
    &settlement::duergar::ARBALESTER_SPEC,
    &settlement::duergar::FACTOR_SPEC,
    &settlement::duergar::TASKMASTER_SPEC,
    &dragons::WYVERN_SPEC,
    &dragons::EMBER_SPEC,
    &dragons::BONE_SPEC,
    &dragons::CHASER_SPEC,
    &dragons::FROST_SPEC,
    &dragons::ANCIENT_SPEC,
    &dragons::pikehorn::SPEC,
    &sentinel::SPEC,
    &deck_avatar::SPEC,
];

fn spec(kind: &str) -> Option<&'static MobSpec> {
    SPECS.iter().copied().find(|s| s.id == kind)
}

/// `Hooks::register`: entity parts and particle keys.
pub fn register(r: &mut dyn Registrar) {
    common::register_particles(r);
    interop::register();
    rest_seat::register();
    dragons::register();
    kobolds::register_blocks(r);
    settlement::orc_trial::register(r);
    for f in SPECS.iter().filter_map(|s| s.register) {
        f(r);
    }
}

/// `Hooks::register_entity_renderers`.
pub fn register_entity_renderers(event: &mut RegisterEntityRenderersEvent<'_>) {
    for f in SPECS.iter().filter_map(|s| s.renderer) {
        f(event);
    }
}

/// `Hooks::client_tick_post`.
pub fn client_tick(host: &mut dyn ClientHost) {
    geo::sync::client_tick(host);
    beasts::gelatinous_cube::client_tick(host);
}

/// `Hooks::entity_join_level`.
pub fn entity_join(host: &mut dyn ServerHost, event: &mut EntityJoinLevelEvent<'_>) {
    goblins::note_entity(event.entity, event.kind, true);
    kobolds::note_entity(event.entity, event.kind, true);
    lich::note_entity(host, event.entity, event.kind, true);
    settlement::orcs::note_entity(event.entity, event.kind, true);
    underdark::drow::note_entity(event.entity, event.kind, true);
    settlement::dwarves::note_entity(event.entity, event.kind, true);
    settlement::folk::note_entity(event.entity, event.kind, true);
    dragons::note_entity(event.entity, event.kind, true);
    if event.kind == "minecraft:marker" {
        boss::structures::note_marker(host, event.entity, true);
        dragons::lair_guards::note_marker(host, event.entity, true);
    }
    let Some(spec) = spec(event.kind) else {
        return;
    };
    if let Some(entity) = host.entity(event.entity) {
        spec.join(host, entity, !event.loaded_from_disk);
    }
}

/// `Hooks::entity_leave_level`.
pub fn entity_leave(host: &mut dyn ServerHost, event: &mut EntityLeaveLevelEvent<'_>) {
    boss::on_leave(host, event.entity);
    common::melee::forget(event.entity);
    interop::d20::forget_holder(event.entity);
    goblins::note_entity(event.entity, event.kind, false);
    kobolds::note_entity(event.entity, event.kind, false);
    lich::note_entity(host, event.entity, event.kind, false);
    settlement::orcs::note_entity(event.entity, event.kind, false);
    underdark::drow::note_entity(event.entity, event.kind, false);
    settlement::dwarves::note_entity(event.entity, event.kind, false);
    settlement::folk::note_entity(event.entity, event.kind, false);
    dragons::note_entity(event.entity, event.kind, false);
    if event.kind == "minecraft:marker" {
        boss::structures::note_marker(host, event.entity, false);
        dragons::lair_guards::note_marker(host, event.entity, false);
    }
    if let Some(forget) = spec(event.kind).and_then(|s| s.forget) {
        forget(event.entity);
    }
}

/// `Hooks::living_incoming_damage`.
pub fn incoming_damage(
    level: &mut dyn LevelRandomHost,
    event: &mut LivingIncomingDamageEvent<'_>,
) -> Flow {
    for f in SPECS.iter().filter_map(|s| s.on_incoming) {
        f(level, event);
        if event.cancelled {
            return Flow::Cancel;
        }
    }
    Flow::Continue
}

/// `Hooks::living_damage_post`.
pub fn damage_post(_level: &mut dyn LevelRandomHost, event: &mut LivingDamagePostEvent<'_>) {
    if event.entity <= 0 {
        return;
    }
    let hit = common::spec::Hit {
        victim: event.entity as u32,
        attacker: event.source.causing.max(0) as u32,
        direct: event.source.direct.max(0) as u32,
        damage_type: event.source.damage_type,
        amount: event.container.original(),
    };
    for f in SPECS.iter().filter_map(|s| s.on_hit) {
        f(hit);
    }
}

/// `Hooks::living_death`.
pub fn living_death(host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
    kobolds::on_any_death(host, event.kind, event.source.causing);
    if event.source.causing > 0
        && let Some(killed) = host.entity(event.entity)
    {
        settlement::grudges::on_kill(host, killed, event.source.causing as u32);
    }
    if let Some(f) = spec(event.kind).and_then(|s| s.prevent_death)
        && let Some(e) = host.entity(event.entity)
        && f(host, e, event.source.damage_type)
    {
        event.cancelled = true;
        return Flow::Cancel;
    }
    if let Some(f) = spec(event.kind).and_then(|s| s.on_death)
        && let Some(e) = host.entity(event.entity)
    {
        f(host, e);
    }
    Flow::Continue
}

fn no_drops(kind: &str, id: u32) -> bool {
    spec(kind).and_then(|s| s.no_drops).is_some_and(|f| f(id))
}

/// `Hooks::living_experience_drop`: the Java's `experiencePoints` in place of the template's.
/// Boss minions and no-loot encounter mobs drop none.
pub fn experience_drop(host: &mut dyn ServerHost, event: &mut LivingExperienceDropEvent<'_>) {
    if let Some(spec) = spec(event.kind)
        && event.original > 0
    {
        event.amount = lich::experience(event.kind, event.entity).unwrap_or(spec.xp);
    }
    if no_drops(event.kind, event.entity)
        || host
            .entity(event.entity)
            .is_some_and(|e| boss::minions::gives_nothing(host, e))
    {
        event.amount = 0;
    }
}

/// `Hooks::living_drops`: boss minions and no-loot encounter mobs drop nothing (Java
/// `BossMinionDropMixin`).
pub fn drops(host: &mut dyn ServerHost, event: &mut mod_api::LivingDropsEvent<'_>) -> Flow {
    if no_drops(event.kind, event.entity)
        || host
            .entity(event.entity)
            .is_some_and(|e| boss::minions::gives_nothing(host, e))
    {
        event.drops.clear();
        event.cancelled = true;
        return Flow::Cancel;
    }
    if let Some(f) = spec(event.kind).and_then(|s| s.extra_drops)
        && let Some(e) = host.entity(event.entity)
    {
        f(host, e, event.drops);
    }
    Flow::Continue
}

/// `Hooks::server_tick`: pending structure bosses.
pub fn server_tick(host: &mut dyn ServerHost) {
    boss::structures::tick(host);
    kobold_snare::server_tick(host);
    underdark::drow::server_tick(host);
    rest_seat::server_tick(host);
    dragons::server_tick(host);
}

/// `Hooks::music`: boss fight tracks.
pub fn music(host: &dyn ClientHost, event: &mut mod_api::MusicEvent<'_>) {
    boss::music(host, event);
}

/// `Hooks::server_stopped`: the per-mob tables hold ids of a world that is gone.
pub fn server_stopped() {
    boss::clear();
    common::melee::clear();
    interop::d20::clear_holders();
    settlement::orcs::clear();
    settlement::tieflings::clear();
    rest_seat::clear();
    underdark::drow::clear();
    dragons::server_stopped();
    for clear in SPECS.iter().filter_map(|s| s.clear) {
        clear();
    }
}

/// Called by the d20 package's grapple when `victim` struggles free of `holder` (Java
/// `Grapple.Holder.breakFree`).
pub fn grapple_broken(holder: u32, victim: u32) {
    owlbear::break_free(holder, victim);
    beasts::gelatinous_cube::break_free(holder, victim);
    beasts::mimic::break_free(holder, victim);
    underdark::mind_flayer::break_free(holder, victim);
}

/// `Hooks::entity_interact`: right-clicking a mob (a dormant mimic wakes and bites).
pub fn interact(
    host: mod_api::HostSide<'_>,
    event: &mut mod_api::EntityInteractEvent<'_>,
) -> Option<mod_api::InteractionResult> {
    if event.kind == dragons::pikehorn::ID {
        return dragons::pikehorn::interact(host, event);
    }
    if dragons::refuses_interact(event.kind) {
        // The `wolf` template would take a bone, sit or wear armour: none of it is the Java dragons'.
        return Some(mod_api::InteractionResult::Consume);
    }
    if event.kind == beasts::magmamuncher::MUNCHER {
        let refused = match &host {
            mod_api::HostSide::Server(h) => beasts::magmamuncher::refuses_item(&**h, event.stack),
            mod_api::HostSide::Client(h) => beasts::magmamuncher::refuses_item(&**h, event.stack),
        };
        return refused.then_some(mod_api::InteractionResult::Consume);
    }
    if event.kind == settlement::dwarves::ID {
        // The `wandering_trader` template would open its own trades: a dwarf's click is always consumed.
        if let mod_api::HostSide::Server(host) = host
            && let (Some(dwarf), Some(player)) = (
                host.entity(event.entity as u32),
                host.players().acting_player(),
            )
        {
            settlement::dwarves::interact(host, dwarf, player, event.hand, event.stack);
        }
        return Some(mod_api::InteractionResult::Consume);
    }
    if event.kind == sentinel::ID {
        // The `wandering_trader` template would open its own trades: a Sentinel's click is always consumed.
        if let mod_api::HostSide::Server(host) = host
            && let (Some(me), Some(player)) = (
                host.entity(event.entity as u32),
                host.players().acting_player(),
            )
            && sentinel::interact(host, me, player, event.hand, event.stack)
        {
            return Some(mod_api::InteractionResult::SuccessServer);
        }
        return Some(mod_api::InteractionResult::Consume);
    }
    if let Some(kind) = settlement::folk::kind_of(event.kind) {
        if let mod_api::HostSide::Server(host) = host
            && let (Some(npc), Some(player)) = (
                host.entity(event.entity as u32),
                host.players().acting_player(),
            )
        {
            return settlement_interact_server(host, npc, player, kind, event);
        }
        // A merchant's click goes on to the template's trade screen; the server sets its offers first.
        return (!settlement::merchant::is_merchant(kind.id))
            .then_some(mod_api::InteractionResult::Consume);
    }
    if settlement::orcs::Kind::of(event.kind).is_some() {
        // The `wandering_trader` template would open its own trades: an orc's click is consumed, but the
        // Quartermaster's goes on to his trade screen once the server has set his offers.
        if let mod_api::HostSide::Server(host) = host
            && let (Some(orc), Some(player)) = (
                host.entity(event.entity as u32),
                host.players().acting_player(),
            )
        {
            return settlement::orcs::interact(host, orc, player, event.hand, event.stack);
        }
        return (event.kind != settlement::orcs::QUARTERMASTER)
            .then_some(mod_api::InteractionResult::Consume);
    }
    if event.kind == crate::tavern::INNKEEPER {
        // What the dialogue didn't take: bounty notices, identification and the trades.
        if let mod_api::HostSide::Server(host) = host
            && let (Some(me), Some(player)) = (
                host.entity(event.entity as u32),
                host.players().acting_player(),
            )
        {
            return settlement::merchant::innkeeper_interact(
                host,
                me,
                player,
                event.hand,
                event.stack,
            );
        }
        return None;
    }
    if event.kind != beasts::mimic::ID {
        return None;
    }
    match host {
        mod_api::HostSide::Server(host) => {
            let e = host.entity(event.entity as u32)?;
            beasts::mimic::interact(host, e).then_some(mod_api::InteractionResult::SuccessServer)
        }
        // The client can't see dormancy here; the server answers.
        mod_api::HostSide::Client(_) => None,
    }
}

/// Java `Grapple.Holder.isHolding`, for the d20 package's grapple.
pub fn grapple_holding(holder: u32, victim: u32) -> bool {
    owlbear::is_holding(holder, victim)
        || beasts::gelatinous_cube::is_holding(holder, victim)
        || beasts::mimic::is_holding(holder, victim)
        || underdark::mind_flayer::is_holding(holder, victim)
}

/// `Hooks::projectile_impact`: sling stones, the Kobold Dragonshield's shield, Lich bolts and drow bolts.
pub fn projectile_impact(
    host: &mut dyn ServerHost,
    event: &mod_api::ProjectileImpactEvent<'_>,
) -> Flow {
    if kobolds::projectile_impact(host, event)
        || lich::projectile_impact(host, event)
        || underdark::drow::projectile_impact(host, event)
    {
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// `Hooks::player_destroyed_block`: the Mountain Dwarves' hoard (gold blocks and coin piles broken in sight of
/// a dwarf).
pub fn player_destroyed_block(
    host: &mut dyn ServerHost,
    event: &mod_api::PlayerDestroyedBlockEvent,
) {
    let Some(player) = host.players().acting_player() else {
        return;
    };
    let block = host.block_state_string(event.state).unwrap_or_default();
    settlement::grudges::offence(
        host,
        player,
        event.pos,
        &block,
        settlement::grudges::Offence::Break,
    );
}

/// `Hooks::right_click_block` (server): a chest or barrel opened in sight of a settlement's folk, or fire set
/// in an enclave.
pub fn use_block(
    host: &mut dyn ServerHost,
    player: u128,
    pos: [i32; 3],
    sneaking_with_item: bool,
    held: Option<&mod_api::ItemStack>,
) {
    let Some(player) = host.player(player) else {
        return;
    };
    settlement::grudges::on_use(host, player, pos, held);
    if !sneaking_with_item && let Some(level) = player.entity().level(host) {
        let block = level
            .block_state(host, pos)
            .and_then(|s| host.block_state_string(s))
            .unwrap_or_default();
        settlement::grudges::offence(
            host,
            player,
            pos,
            &block,
            settlement::grudges::Offence::Open,
        );
    }
}

/// `Hooks::right_click_item` (server): a lava bucket emptied in an enclave.
pub fn use_item(host: &mut dyn ServerHost, player: u128, held: Option<&mod_api::ItemStack>) {
    if let Some(player) = host.player(player)
        && let Some(pos) = player.entity().block_position(host)
    {
        settlement::grudges::on_use(host, player, pos, held);
    }
}

/// A settlement NPC's click on the server. The `wandering_trader` template's own trades never open: a merchant's
/// offers are set for the customer first (`merchant::interact`), every other kind's click is consumed.
fn settlement_interact_server(
    host: &mut dyn ServerHost,
    npc: mod_api::EntityRef,
    player: mod_api::PlayerRef,
    kind: &'static settlement::folk::Kind,
    event: &mod_api::EntityInteractEvent<'_>,
) -> Option<mod_api::InteractionResult> {
    if event.kind == settlement::hobbits::ID {
        let empty = event.stack.is_none_or(|s| s.count() == 0);
        settlement::hobbits::interact(host, npc, player, event.hand, empty);
    }
    if settlement::merchant::is_merchant(kind.id) {
        return settlement::merchant::interact(host, npc, player, kind.id, event.hand, event.stack);
    }
    Some(mod_api::InteractionResult::Consume)
}

/// `Hooks::trade_with_villager`: a settlement merchant's trade.
pub fn trade_with_villager(host: &mut dyn ServerHost, event: &mut mod_api::TradeWithVillagerEvent<'_>) {
    settlement::merchant::traded(host, event.merchant, event.kind, event.offer);
}

/// `Hooks::mob_spawned`: natural kobold packs.
pub fn mob_spawned(host: &mut dyn ServerHost, event: &mod_api::MobSpawnedEvent<'_>) {
    kobolds::mob_spawned(host, event.dimension, event.kind, event.pos, event.natural);
    if event.natural && settlement::duergar::KINDS.contains(&event.kind) {
        settlement::duergar::mark_natural_at(host, event.kind, event.pos);
    }
}
