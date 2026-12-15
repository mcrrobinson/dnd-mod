//! The campaign systems' side of each hook: `lib.rs` calls one function here per hook, and this
//! fans out to quests, factions, dialogue, the tavern, dungeons, DM mode, raids and music.

use mod_api::{
    Command, CommandInvocation, CommandSource, Flow, LevelRef, ServerHost, ServerReloadListeners,
};

use super::host as qh;
use super::util::PlayerId;

pub fn add_server_reload_listeners(listeners: &mut dyn ServerReloadListeners) {
    super::reload::add(listeners, "factions", super::reload::factions);
    super::reload::add(listeners, "quests", super::reload::quests);
    super::reload::add(listeners, "dialogue", crate::dialogue::reload);
    super::reload::add(
        listeners,
        crate::dm::encounter::FOLDER,
        super::reload::encounters,
    );
    super::reload::add(
        listeners,
        crate::dungeon::encounters::FOLDER,
        crate::dungeon::encounters::reload,
    );
}

/// Block, item and entity Parts, and payloads.
pub fn register_parts(r: &mut dyn mod_api::Registrar) {
    crate::tavern::register(r);
    crate::dialogue::net::register(r);
    crate::dungeon::register(r);
    crate::systems::party::command::add_leave_listener(super::on_party_left);
    crate::d20::persuasion::set_dc_shift(crate::faction::effects::dc_shift_with);
    super::client::register();
    crate::hireling::register(r);
    crate::raid::register(r);
    crate::dm::wand::register(r);
    crate::dm::panel::register(r);
    crate::dm::rollcall::register_answer();
    crate::systems::party::synergies::add_excluded(crate::dm::is_dm);
}

pub fn register_commands(commands: &mut Vec<Command>) {
    super::command::register(commands);
    crate::faction::command::register(commands);
    crate::dm::command::register(commands);
    crate::dialogue::register_commands(commands);
    crate::dungeon::command::register(commands);
    crate::hireling::command::register(commands);
    crate::raid::command::register(commands);
}

pub fn run_command(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Flow {
    for handler in [
        super::command::run,
        crate::faction::command::run,
        crate::dm::command::run,
        crate::dialogue::run_command,
        crate::dungeon::command::run,
        crate::hireling::command::run,
        crate::raid::command::run,
    ] {
        if let Flow::Cancel = handler(host, source, command) {
            return Flow::Cancel;
        }
    }
    Flow::Continue
}

pub fn player_logged_in(host: &mut dyn ServerHost, player: PlayerId) {
    crate::faction::sync(host, player);
    super::on_login(host, player);
    crate::dm::on_login(host, player);
    crate::hireling::on_login(host, player);
}

pub fn player_logged_out(_host: &mut dyn ServerHost, player: PlayerId) {
    crate::faction::on_logout(player);
    crate::dialogue::manager::forget(player);
    crate::hireling::on_logout(player);
    crate::dm::wand::on_logout(player);
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    crate::faction::tick(host, tick);
    crate::tavern::server_tick(host, tick);
    super::server_tick(host, tick);
    crate::dm::server_tick(host, tick);
    crate::dialogue::manager::tick(host);
    crate::music::server_tick(host, tick);
    crate::dungeon::server_tick(host, tick);
    crate::hireling::server_tick(host, tick);
    crate::raid::server_tick(host);
}

pub fn level_tick_post(host: &mut dyn ServerHost, level: LevelRef) {
    crate::dungeon::level_tick(host, level);
    crate::raid::level_tick(host, level);
    if level.dimension().id(host).as_deref() == Some("minecraft:overworld") {
        super::overworld_tick(host);
        crate::dm::overworld_tick(host);
        crate::hireling::overworld_tick(host);
    }
}

pub fn server_stopped() {
    super::server_stopped();
    crate::dm::server_stopped();
    crate::dungeon::server_stopped();
    crate::dungeon::ward::clear_runtime();
    crate::hireling::server_stopped();
    crate::raid::server_stopped();
}

/// A mob died: credit its killer (a player, or a pet's owner) for quests and reputation.
pub fn mob_died(host: &mut dyn ServerHost, entity: u32, kind: &str, killer: u32) {
    crate::dungeon::on_mob_died(host, entity, killer);
    crate::hireling::mob_died(host, entity, kind, killer);
    if let Some(e) = host.entity(entity) {
        crate::raid::mob_died(host, e);
    }
    let Some(killed) = host.entity(entity) else {
        return;
    };
    let Some(killer_ref) = host.entity(killer) else {
        return;
    };
    let player = killer_ref
        .known_uuid(host)
        .filter(|u| host.player(*u).is_some())
        .or_else(|| super::contracts::pet_owner(host, killer_ref));
    let Some(player) = player else { return };
    if qh::player(host, player).is_none() {
        return;
    }
    crate::faction::on_kill(host, player, killed);
    super::on_kill(host, player, killed, kind);
    crate::tavern::on_kill(host, player, killed, kind);
}

/// A player right-clicked an entity: NPC dialogue, then hirelings.
pub fn entity_interact(
    host: mod_api::HostSide,
    hand: mod_api::Hand,
    entity: i32,
    stack: Option<&mod_api::ItemStack>,
) -> Option<mod_api::InteractionResult> {
    let mod_api::HostSide::Server(host) = host else {
        return None;
    };
    crate::dm::wand::on_entity_click(host, hand, stack)
        .or_else(|| crate::dialogue::manager::entity_interact(host, hand, entity, stack))
        .or_else(|| crate::hireling::entity_interact(host, hand, entity, stack))
}

/// Once a client tick: event music, the quest view and toasts.
pub fn client_tick(host: &mut dyn mod_api::ClientHost) {
    crate::music::client::tick(host);
    super::client::client_tick(host);
    crate::hireling::hud::client_tick(host);
}

/// An entity joined a level: DM freeze state and hirelings.
pub fn entity_joined(host: &mut dyn ServerHost, entity: u32) {
    crate::dm::guard::entity_joined(host, entity);
    crate::hireling::entity_joined(host, entity);
    crate::raid::entity_joined(host, entity);
}

pub fn entity_left(host: &mut dyn ServerHost, entity: u32) {
    crate::dm::guard::entity_left(entity);
    crate::hireling::entity_left(host, entity);
}

/// `ALLOW_DEATH`: a hired hireling is knocked out instead.
pub fn living_death(host: &mut dyn ServerHost, entity: u32, damage_type: &str) -> Flow {
    crate::hireling::living_death(host, entity, damage_type)
}

/// A player swung at an entity: their hirelings go for it.
pub fn attack_entity(host: &mut dyn ServerHost, entity: i32) {
    if let Ok(target) = u32::try_from(entity) {
        crate::hireling::attack_entity(host, target);
    }
}
