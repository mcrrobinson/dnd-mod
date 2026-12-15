//! The campaign systems' side of each hook: `lib.rs` calls one function here per hook, and this
//! fans out to quests, factions, dialogue, the tavern, dungeons, DM mode, raids and music.

use mod_api::{Command, CommandInvocation, CommandSource, Flow, LevelRef, ServerHost, ServerReloadListeners};

use super::host as qh;
use super::util::PlayerId;

pub fn add_server_reload_listeners(listeners: &mut dyn ServerReloadListeners) {
    super::reload::add(listeners, "factions", super::reload::factions);
    super::reload::add(listeners, "quests", super::reload::quests);
    super::reload::add(listeners, crate::dm::encounter::FOLDER, super::reload::encounters);
}

pub fn register_commands(commands: &mut Vec<Command>) {
    super::command::register(commands);
    crate::faction::command::register(commands);
    crate::dm::command::register(commands);
}

pub fn run_command(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) -> Flow {
    for handler in [super::command::run, crate::faction::command::run, crate::dm::command::run] {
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
}

pub fn player_logged_out(_host: &mut dyn ServerHost, player: PlayerId) {
    crate::faction::on_logout(player);
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    crate::faction::tick(host, tick);
    super::server_tick(host, tick);
    crate::dm::server_tick(host, tick);
}

pub fn level_tick_post(host: &mut dyn ServerHost, level: LevelRef) {
    if level.dimension().id(host).as_deref() == Some("minecraft:overworld") {
        super::overworld_tick(host);
        crate::dm::overworld_tick(host);
    }
}

pub fn server_stopped() {
    super::server_stopped();
    crate::dm::server_stopped();
}

/// A mob died: credit its killer (a player, or a pet's owner) for quests and reputation.
pub fn mob_died(host: &mut dyn ServerHost, entity: u32, kind: &str, killer: u32) {
    let Some(killed) = host.entity(entity) else { return };
    let Some(killer_ref) = host.entity(killer) else { return };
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
}
