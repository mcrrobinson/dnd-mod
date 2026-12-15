//! `/dndclass feat <player> list | toggle on|off | add <feat> [ability] | remove <feat|all> [ability]`
//! (Java `Commands/FeatCommand`). Works on the player's current class; `add` skips the table and
//! points and pays as a free feat (which may go past the slots), `remove` refunds.

use mod_api::{ChoiceArgument, CommandInvocation, Registrar, ServerHost};

use super::{actions, current, name};
use crate::core::{Ability, DndClass};
use crate::d20::feats::{self, Feat};
use crate::d20::scores::ability_by_id;
use crate::systems::commands::{add, error, feedback, player_arg, string_arg};
use crate::systems::util;

pub fn register(r: &mut dyn Registrar) {
    let ids: Vec<&str> = Feat::ALL.iter().map(|f| f.id()).collect();
    let mut with_all = vec!["all"];
    with_all.extend(ids.iter().copied());
    r.register_command_argument("feat", ChoiceArgument::new(ids));
    r.register_command_argument("feat_or_all", ChoiceArgument::new(with_all));
    // `dndclasses:ability` is d20's (`d20::conditions::command`), registered before this.

    add("dndclass feat <player:player> list", 2, |h, _, c| {
        list(h, c)
    });
    add("dndclass feat <player:player> toggle on", 2, |h, _, c| {
        toggle(h, c, true)
    });
    add("dndclass feat <player:player> toggle off", 2, |h, _, c| {
        toggle(h, c, false)
    });
    add(
        "dndclass feat <player:player> add <feat:dndclasses:feat> [ability:dndclasses:ability]",
        2,
        |h, _, c| add_feat(h, c),
    );
    add(
        "dndclass feat <player:player> remove <feat:dndclasses:feat_or_all> [ability:dndclasses:ability]",
        2,
        |h, _, c| remove_feat(h, c),
    );
}

fn ability_arg(c: &CommandInvocation) -> Option<Ability> {
    string_arg(c, "ability").and_then(|a| ability_by_id(&a))
}

fn add_feat(host: &mut dyn ServerHost, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let id = string_arg(c, "feat").unwrap_or_default();
    let Some(feat) = Feat::by_id(&id) else {
        error(host, format!("Unknown feat {id}"));
        return;
    };
    let ability = ability_arg(c);
    if feat.per_ability() && ability.is_none() {
        error(
            host,
            format!(
                "{} needs an ability (str, dex, con, int, wis, cha)",
                feat.display_name()
            ),
        );
        return;
    }
    if super::class_of(host, player.uuid()) == DndClass::None {
        let who = util::name(host, player);
        error(host, format!("{who} has no class"));
        return;
    }
    if !actions::choose_feat(host, player, feat, ability, true) {
        error(
            host,
            format!("Couldn't add {} (already taken?)", feat.display_name()),
        );
        return;
    }
    list(host, c);
}

fn remove_feat(host: &mut dyn ServerHost, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let id = string_arg(c, "feat").unwrap_or_default();
    let all = id.eq_ignore_ascii_case("all");
    let feat = if all { None } else { Feat::by_id(&id) };
    if feat.is_none() && !all {
        error(host, format!("Unknown feat {id}"));
        return;
    }
    let removed = actions::remove_feats(host, player, feat, ability_arg(c));
    let who = util::name(host, player);
    if removed == 0 {
        error(
            host,
            format!(
                "{who} doesn't have {}",
                feat.map_or("any feats", Feat::display_name)
            ),
        );
        return;
    }
    feedback(
        host,
        format!(
            "Removed {removed} feat{} from {who} (refunded)",
            if removed == 1 { "" } else { "s" }
        ),
    );
    list(host, c);
}

fn toggle(host: &mut dyn ServerHost, c: &CommandInvocation, on: bool) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    feats::set_toggle(host, player.uuid(), on);
    let who = util::name(host, player);
    feedback(
        host,
        format!(
            "{who}'s Power Attack / Steady Aim: {}",
            if on { "on" } else { "off" }
        ),
    );
}

fn list(host: &mut dyn ServerHost, c: &CommandInvocation) {
    let Some(player) = player_arg(c, "player") else {
        return;
    };
    let progress = current(host, player.uuid());
    let mut line = format!(
        "{}'s {} feats ({}):",
        util::name(host, player),
        name(progress.class),
        progress.feats.len()
    );
    if progress.feats.is_empty() {
        line.push_str(" none");
    }
    for choice in &progress.feats {
        let label = match (Feat::by_id(&choice.feat), choice.ability) {
            (Some(f), Some(a)) => format!("{} ({})", f.display_name(), a.short_key()),
            (Some(f), None) => f.display_name().to_owned(),
            (None, _) => choice.feat.clone(),
        };
        line.push_str(&format!(" {label} [{}]", choice.source.id()));
    }
    line.push_str(&format!(
        ". Free feat slots left {}, ability points {}",
        progress.free_feat_slots_left(),
        progress.asi_points()
    ));
    if progress.has_feat(Feat::Lucky.id(), None) {
        line.push_str(&format!(
            ", luck points {}",
            feats::luck_points(host, player.uuid())
        ));
    }
    if progress.has_feat(Feat::GreatWeaponMaster.id(), None)
        || progress.has_feat(Feat::Sharpshooter.id(), None)
    {
        line.push_str(&format!(
            ", toggle {}",
            if feats::toggle_on(host, player.uuid()) {
                "on"
            } else {
                "off"
            }
        ));
    }
    feedback(host, line);
}
