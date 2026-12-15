//! `/party` (Java `PartyCommand`), open to every player:
//! `create`, `invite <player>`, `accept [inviter]`, `leave`, `list`, `kick <player>` (leader only).

use std::sync::RwLock;

use mod_api::text::{TextClick, TextHover};
use mod_api::{CommandInvocation, CommandSource, PlayerRef, ServerHost, Text};

use super::{INVITE_TIMEOUT_TICKS, MAX_PARTY_SIZE, Party, broadcast, events, now, with};
use crate::systems::commands::{self, error, player_arg, string_arg};
use crate::systems::util;

const ALREADY_IN_PARTY: &str = "You're already in a party. Use /party leave first.";
const NOT_IN_PARTY: &str = "You're not in a party. Use /party create.";
const NO_INVITES: &str = "You have no pending party invites.";
const NO_INVITE_FROM: &str = "You have no invite from that player.";
const NOT_LEADER: &str = "Only the party leader can do that.";
const NOT_A_MEMBER: &str = "That player isn't in your party.";

fn party_full() -> String {
    format!("That party is full ({MAX_PARTY_SIZE} players).")
}

/// Called with a player who left or was removed from a party (Java `QuestEvents.onPartyLeft`).
pub type LeaveListener = fn(&mut dyn ServerHost, u128);
static LEAVE_LISTENERS: RwLock<Vec<LeaveListener>> = RwLock::new(Vec::new());

/// The campaign package's quests add `onPartyLeft` here.
pub fn add_leave_listener(f: LeaveListener) {
    LEAVE_LISTENERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

fn party_left(host: &mut dyn ServerHost, player: u128) {
    for f in LEAVE_LISTENERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        f(host, player);
    }
}

pub fn register() {
    commands::add("party create", 0, create);
    commands::add("party invite <player:player>", 0, invite);
    commands::add("party accept [inviter:word]", 0, accept);
    commands::add("party leave", 0, leave);
    commands::add("party list", 0, list);
    commands::add("party kick <player:word>", 0, kick);
}

fn source_player(host: &mut dyn ServerHost, source: &CommandSource) -> Option<PlayerRef> {
    match source {
        CommandSource::Player { player, .. } => Some(*player),
        _ => {
            error(host, "A player is required to run this command here");
            None
        }
    }
}

fn say(host: &mut dyn ServerHost, line: Text) {
    let _ = host.commands().feedback(line);
}

fn create(host: &mut dyn ServerHost, source: &CommandSource, _: &CommandInvocation) {
    let Some(player) = source_player(host, source) else {
        return;
    };
    let name = util::name(host, player);
    let created = with(host, |m| {
        if m.party(player.uuid()).is_some() {
            return false;
        }
        m.create(player.uuid(), &name);
        true
    });
    if !created {
        return error(host, ALREADY_IN_PARTY);
    }
    say(
        host,
        util::colored(
            "Party created. Invite players with /party invite <player>.",
            "green",
        ),
    );
    events::sync_hud(host);
}

fn invite(host: &mut dyn ServerHost, source: &CommandSource, c: &CommandInvocation) {
    let Some(player) = source_player(host, source) else {
        return;
    };
    let Some(target) = player_arg(c, "player") else {
        return;
    };
    if target.uuid() == player.uuid() {
        return error(host, "You can't invite yourself.");
    }
    let name = util::name(host, player);
    let target_name = util::name(host, target);
    let now = now();
    enum Outcome {
        Created,
        Existing,
    }
    let result: Result<Outcome, String> = with(host, |m| {
        let mut outcome = Outcome::Existing;
        if m.party(player.uuid()).is_none() {
            // Inviting without a party starts one, so two commands are enough.
            m.create(player.uuid(), &name);
            outcome = Outcome::Created;
        }
        let party = m.party(player.uuid()).expect("created above");
        if party.contains(target.uuid()) {
            return Err(format!("{target_name} is already in your party."));
        }
        if m.party(target.uuid()).is_some() {
            return Err(format!("{target_name} is already in another party."));
        }
        if party.size() >= MAX_PARTY_SIZE {
            return Err(party_full());
        }
        m.invite(player.uuid(), target.uuid(), now);
        Ok(outcome)
    });
    let outcome = match result {
        Ok(o) => o,
        Err(e) => return error(host, e),
    };
    if matches!(outcome, Outcome::Created) {
        say(host, util::colored("Party created.", "green"));
    }
    let command = format!("/party accept {name}");
    let accept = util::style(Text::literal("[Accept]"), |s| {
        s.color = Some("green".into());
        s.bold = Some(true);
        s.click = Some(TextClick::RunCommand(command.clone()));
        s.hover = Some(TextHover::Text(Box::new(Text::literal(command.clone()))));
    });
    util::tell(
        host,
        target,
        util::colored(format!("{name} invited you to their party. "), "gold").append(accept),
    );
    say(
        host,
        util::colored(
            format!(
                "Invited {target_name} (expires in {}s).",
                INVITE_TIMEOUT_TICKS / 20
            ),
            "green",
        ),
    );
}

fn accept(host: &mut dyn ServerHost, source: &CommandSource, c: &CommandInvocation) {
    let Some(player) = source_player(host, source) else {
        return;
    };
    let inviter_name = string_arg(c, "inviter");
    let name = util::name(host, player);
    let now = now();
    let result: Result<(Party, String), String> = with(host, |m| {
        if m.party(player.uuid()).is_some() {
            return Err(ALREADY_IN_PARTY.to_owned());
        }
        let pending = m.pending_invites(player.uuid(), now);
        if pending.is_empty() {
            return Err(NO_INVITES.to_owned());
        }
        let inviter = match &inviter_name {
            // Most recent invite
            None => *pending.last().expect("not empty"),
            Some(wanted) => *pending
                .iter()
                .find(|u| m.name(**u).eq_ignore_ascii_case(wanted))
                .ok_or(NO_INVITE_FROM.to_owned())?,
        };
        let party = m.party(inviter).cloned().ok_or(NO_INVITES.to_owned())?;
        if party.size() >= MAX_PARTY_SIZE {
            m.remove_invite(player.uuid(), inviter);
            return Err(party_full());
        }
        let leader = m.name(party.leader());
        m.join(inviter, player.uuid(), &name);
        Ok((party, leader))
    });
    let (party, leader) = match result {
        Ok(v) => v,
        Err(e) => return error(host, e),
    };
    // The members before the join hear about it.
    broadcast(
        host,
        &party,
        util::colored(format!("{name} joined the party."), "green"),
    );
    say(
        host,
        util::colored(format!("You joined {leader}'s party."), "green"),
    );
    events::sync_hud(host);
}

fn leave(host: &mut dyn ServerHost, source: &CommandSource, _: &CommandInvocation) {
    let Some(player) = source_player(host, source) else {
        return;
    };
    let result = with(host, |m| {
        let was_leader = m.party(player.uuid())?.is_leader(player.uuid());
        let party = m.leave(player.uuid())?;
        let new_leader = party.members().first().map(|l| m.name(*l));
        Some((was_leader, party, new_leader))
    });
    let Some((was_leader, party, new_leader)) = result else {
        return error(host, NOT_IN_PARTY);
    };
    party_left(host, player.uuid());
    say(host, util::colored("You left the party.", "yellow"));
    let name = util::name(host, player);
    broadcast(
        host,
        &party,
        util::colored(format!("{name} left the party."), "yellow"),
    );
    if was_leader && let Some(leader) = new_leader {
        broadcast(
            host,
            &party,
            util::colored(format!("{leader} is now the party leader."), "gold"),
        );
    }
    events::sync_hud(host);
}

fn kick(host: &mut dyn ServerHost, source: &CommandSource, c: &CommandInvocation) {
    let Some(player) = source_player(host, source) else {
        return;
    };
    let wanted = string_arg(c, "player").unwrap_or_default();
    let result: Result<(Party, u128, String), &str> = with(host, |m| {
        let party = m.party(player.uuid()).ok_or(NOT_IN_PARTY)?;
        if !party.is_leader(player.uuid()) {
            return Err(NOT_LEADER);
        }
        let target = *party
            .members()
            .iter()
            .find(|u| **u != player.uuid() && m.name(**u).eq_ignore_ascii_case(&wanted))
            .ok_or(NOT_A_MEMBER)?;
        let target_name = m.name(target);
        let party = m.leave(target).ok_or(NOT_A_MEMBER)?;
        Ok((party, target, target_name))
    });
    let (party, target, target_name) = match result {
        Ok(v) => v,
        Err(e) => return error(host, e),
    };
    party_left(host, target);
    if let Some(kicked) = host.player(target) {
        util::tell(
            host,
            kicked,
            util::colored("You were removed from the party.", "yellow"),
        );
    }
    broadcast(
        host,
        &party,
        util::colored(
            format!("{target_name} was removed from the party."),
            "yellow",
        ),
    );
    events::sync_hud(host);
}

fn list(host: &mut dyn ServerHost, source: &CommandSource, _: &CommandInvocation) {
    let Some(player) = source_player(host, source) else {
        return;
    };
    let now = now();
    let (party, names, pending) = with(host, |m| {
        let party = m.party(player.uuid()).cloned();
        let names: Vec<String> = party
            .iter()
            .flat_map(|p| p.members().iter().map(|u| m.name(*u)))
            .collect();
        let pending: Vec<String> = if party.is_none() {
            m.pending_invites(player.uuid(), now)
                .iter()
                .map(|u| m.name(*u))
                .collect()
        } else {
            Vec::new()
        };
        (party, names, pending)
    });
    let Some(party) = party else {
        if pending.is_empty() {
            return error(host, NOT_IN_PARTY);
        }
        return say(
            host,
            Text::literal(format!(
                "You're not in a party. Pending invites from: {}",
                pending.join(", ")
            )),
        );
    };
    let mut text = util::colored(
        format!("Party ({}/{MAX_PARTY_SIZE}):", party.size()),
        "gold",
    );
    for (i, uuid) in party.members().iter().enumerate() {
        let member = host.player(*uuid);
        let marker = if party.is_leader(*uuid) { "★ " } else { "- " };
        let mut line = util::colored(
            format!("\n {marker}{}", names[i]),
            if member.is_some() { "white" } else { "gray" },
        );
        match member.and_then(|m| util::living(host, m)) {
            Some(l) => {
                let hp = l.health(host).unwrap_or(0.0);
                let max = l.max_health(host).unwrap_or(20.0);
                line = line.append(util::colored(format!(" {hp:.0}/{max:.0} HP"), "red"));
            }
            None => line = line.append(util::colored(" (offline)", "dark_gray")),
        }
        text = text.append(line);
    }
    say(host, text);
}
