//! The rest, charges, Hit Dice and Downed parts of `/dndclass` (Java `DndClassCommand` `rest`,
//! `charges`, `hitdice`, `revive`, `laststand`, `downed`).

use mod_api::{CommandInvocation, CommandSource, Holder, ServerHost};

use super::{RestKind, RestSource, charges, complete, forget_long_rest, hit_dice, view};
use crate::systems::commands::{add, error, feedback, int_arg, player_arg};
use crate::systems::downed::{self, saves};
use crate::systems::{party, util};

pub fn register() {
    add("dndclass rest <player:player> short", 2, |h, _, c| {
        rest(h, c, RestKind::Short)
    });
    add("dndclass rest <player:player> long", 2, |h, _, c| {
        rest(h, c, RestKind::Long)
    });
    add("dndclass rest <player:player> allow", 2, allow);
    add(
        "dndclass charges <player:player> [n:integer]",
        2,
        set_charges,
    );
    add(
        "dndclass hitdice <player:player> [n:integer]",
        2,
        set_hit_dice,
    );
    add("dndclass revive <player:player> [hp:integer]", 2, revive);
    add("dndclass laststand <player:player>", 2, |h, _, c| {
        last_stand(h, c, false)
    });
    add("dndclass laststand <player:player> ready", 2, |h, _, c| {
        last_stand(h, c, true)
    });
    add("dndclass downed <player:player>", 2, downed_info);
}

fn rest(host: &mut dyn ServerHost, c: &CommandInvocation, kind: RestKind) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    complete(host, player, kind, RestSource::Admin);
    let who = util::name(host, player);
    feedback(host, format!("Gave {who} a {}", kind.label()));
    rest_info(host, c);
}

fn allow(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    forget_long_rest(host, player);
    let who = util::name(host, player);
    feedback(host, format!("{who} can take a long rest again today"));
}

fn set_charges(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    if let Some(n) = int_arg(c, "n") {
        charges::set(host, player, n.max(0));
    }
    rest_info(host, c);
}

fn set_hit_dice(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    if let Some(n) = int_arg(c, "n") {
        hit_dice::set_remaining(host, player, n.max(0));
    }
    rest_info(host, c);
}

/// Prints charges, Hit Dice and short rests left (Java `restInfo`).
fn rest_info(host: &mut dyn ServerHost, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let v = view(host, player);
    let who = util::name(host, player);
    let temp = if v.temp > 0 {
        format!(" (+{} temporary)", v.temp)
    } else {
        String::new()
    };
    feedback(
        host,
        format!(
            "{who}: {}/{} charges{temp}, recharge on a {}, {}/{} Hit Dice (d{}), {} short rests left{}",
            v.charges,
            v.max,
            v.group_label(),
            v.hit_dice_left,
            v.hit_dice_max,
            v.die_size,
            v.short_rests_left,
            if v.enabled { "" } else { " (dnd_rests is off)" }
        ),
    );
}

fn revive(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let who = util::name(host, player);
    if !downed::is_downed_now(player.uuid()) {
        error(host, format!("{who} isn't Downed"));
        return;
    }
    let hp = int_arg(c, "hp").unwrap_or(1).max(1);
    downed::revive(host, player, hp as f32);
    let health = util::living(host, player)
        .and_then(|l| l.health(host))
        .unwrap_or(hp as f32);
    feedback(host, format!("Revived {who} with {} HP", health as i32));
}

/// Prints (or clears) the Last Stand cooldown (Java `lastStand`).
fn last_stand(host: &mut dyn ServerHost, c: &CommandInvocation, ready: bool) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let holder = Holder::Player(player.uuid());
    if ready {
        let _ = saves::LAST_STAND_READY.set(host, holder, 0);
    }
    let at = saves::LAST_STAND_READY.get(host, holder).unwrap_or(0);
    let left = at.saturating_sub(party::now()).div_ceil(20);
    let who = util::name(host, player);
    feedback(
        host,
        format!(
            "{who}: Last Stand {}",
            if left == 0 {
                "ready".to_owned()
            } else {
                format!("in {left} s")
            }
        ),
    );
}

fn downed_info(host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let who = util::name(host, player);
    let Some(tally) = downed::tally(player.uuid()) else {
        feedback(host, format!("{who} isn't Downed"));
        return;
    };
    let line = if downed::is_stable(host, player.uuid()) {
        format!("{who}: Downed, stable, standing up in {} s", tally[2])
    } else {
        format!(
            "{who}: Downed, {} passes, {} fails, next save in {} s",
            tally[0], tally[1], tally[2]
        )
    };
    feedback(host, line);
}
