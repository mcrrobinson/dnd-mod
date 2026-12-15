//! `/dndcondition` (op level 2), Java `ConditionCommand`:
//! - `apply <targets> <condition> [<ticks>]`, `... <ticks> from <source>`,
//!   `... <ticks> save <ability> <dc> <every> [escalate <next> <nextTicks>]`
//! - `remove <targets> <condition>|all`
//! - `list <target>`
//! - `immune <target> <condition>`: prints the reason; fails when not immune
//!
//! The dm package mounts the same tree under `/dm condition` by calling `usages("dm condition")` and `run`.

use mod_api::{
    ChoiceArgument, Command, CommandArgumentValue, CommandInvocation, EntityRef, Registrar,
    ServerHost, Text,
};

use crate::core::Ability;

use super::super::Creature;
use super::super::scores::ability_by_id;
use super::{Condition, EndReason, all, immune_reason, mask, reason_word};

pub const ROOT: &str = "dndcondition";
const CONDITION_ARG: &str = "dndclasses:condition";
const CONDITION_OR_ALL_ARG: &str = "dndclasses:condition_or_all";
const ABILITY_ARG: &str = "dndclasses:ability";

pub(crate) fn register_arguments(r: &mut dyn Registrar) {
    let ids: Vec<String> = Condition::ALL.iter().map(|c| c.id().to_string()).collect();
    let mut or_all = ids.clone();
    or_all.push("all".into());
    r.register_command_argument("condition", ChoiceArgument::new(ids));
    r.register_command_argument("condition_or_all", ChoiceArgument::new(or_all));
    r.register_command_argument(
        "ability",
        ChoiceArgument::new(Ability::ALL.iter().map(|a| a.id())),
    );
}

/// The usages under `prefix` ("dndcondition", "dm condition").
pub fn usages(prefix: &str) -> Vec<Command> {
    let c = CONDITION_ARG;
    let apply = format!("{prefix} apply <targets:entities> <condition:{c}>");
    let save = format!(
        "{apply} <ticks:integer> save <ability:{ABILITY_ARG}> <dc:integer> <every:integer>"
    );
    [
        format!("{apply} [ticks:integer]"),
        format!("{apply} <ticks:integer> from <source:entity>"),
        save.clone(),
        format!("{save} escalate <next:{c}> <nextTicks:integer>"),
        format!("{prefix} remove <targets:entities> <condition:{CONDITION_OR_ALL_ARG}>"),
        format!("{prefix} list <target:entity>"),
        format!("{prefix} immune <target:entity> <condition:{c}>"),
    ]
    .iter()
    .map(|u| Command::op(u, 2))
    .collect()
}

pub(crate) fn commands(out: &mut Vec<Command>) {
    out.extend(usages(ROOT));
}

fn word(cmd: &CommandInvocation, name: &str) -> Option<String> {
    match cmd.argument(name)? {
        CommandArgumentValue::String(s) => Some(s.clone()),
        CommandArgumentValue::Custom { value, .. } => Some(value.clone()),
        CommandArgumentValue::Id(id) => Some(id.to_string()),
        _ => None,
    }
}

fn int(cmd: &CommandInvocation, name: &str) -> Option<i32> {
    match cmd.argument(name)? {
        CommandArgumentValue::Integer(n) => Some(*n),
        _ => None,
    }
}

fn entities(cmd: &CommandInvocation, name: &str) -> Vec<EntityRef> {
    match cmd.argument(name) {
        Some(CommandArgumentValue::Entities(v)) => v.clone(),
        Some(CommandArgumentValue::Entity(e)) => vec![*e],
        Some(CommandArgumentValue::Players(v)) => v.iter().map(|p| p.entity()).collect(),
        Some(CommandArgumentValue::Player(p)) => vec![p.entity()],
        _ => Vec::new(),
    }
}

fn ok(host: &mut dyn ServerHost, line: String) {
    let _ = host.commands().feedback(Text::literal(line));
}

fn styled(host: &mut dyn ServerHost, text: Text, color: &str) {
    let _ = host
        .commands()
        .feedback(super::effects::colored(text, color));
}

// TODO(horizon-api): `Commands::feedback` is success feedback only; there is no `sendError`, so failures are red
// feedback lines (and `execute store` sees no result count).
fn error(host: &mut dyn ServerHost, line: String) {
    styled(host, Text::literal(line), "red");
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Runs the command when its literals (after `base` root words) are this tree's. True when handled.
pub fn run(host: &mut dyn ServerHost, cmd: &CommandInvocation, base: usize) -> bool {
    let Some(sub) = cmd.literals.get(base) else {
        return false;
    };
    match sub.as_str() {
        "apply" => apply(host, cmd, base),
        "remove" => remove(host, cmd),
        "list" => list(host, cmd),
        "immune" => immune(host, cmd),
        _ => return false,
    }
    true
}

pub(crate) fn run_root(host: &mut dyn ServerHost, cmd: &CommandInvocation) -> bool {
    cmd.literals
        .first()
        .is_some_and(|r| r.trim_start_matches('/') == ROOT)
        && run(host, cmd, 1)
}

fn condition_arg(
    host: &mut dyn ServerHost,
    cmd: &CommandInvocation,
    name: &str,
) -> Option<Condition> {
    let id = word(cmd, name).unwrap_or_default();
    let c = Condition::by_id(&id);
    if c.is_none() {
        error(host, format!("Unknown condition {id}"));
    }
    c
}

fn apply(host: &mut dyn ServerHost, cmd: &CommandInvocation, base: usize) {
    let Some(condition) = condition_arg(host, cmd, "condition") else {
        return;
    };
    let ticks = int(cmd, "ticks")
        .unwrap_or(condition.default_ticks())
        .max(-1);
    let mode = cmd.literals.get(base + 1).map(String::as_str);
    let source = match mode {
        Some("from") => entities(cmd, "source").first().copied(),
        _ => None,
    };
    let save = if matches!(mode, Some("save")) {
        let id = word(cmd, "ability").unwrap_or_default();
        let Some(ability) = ability_by_id(&id) else {
            error(host, format!("Unknown ability {id}"));
            return;
        };
        let (dc, every) = (
            int(cmd, "dc").unwrap_or(10).clamp(1, 40),
            int(cmd, "every").unwrap_or(20).max(1),
        );
        let escalate = if cmd.literals.iter().any(|l| l == "escalate") {
            let Some(next) = condition_arg(host, cmd, "next") else {
                return;
            };
            Some((next, int(cmd, "nextTicks").unwrap_or(-1).max(-1)))
        } else {
            None
        };
        Some((ability, dc, every, escalate))
    } else {
        None
    };
    let mut landed = 0usize;
    for e in entities(cmd, "targets") {
        if host.living(e).is_none() {
            continue;
        }
        let target = Creature::of(host, e);
        let mut b = super::of(target, condition).ticks(ticks);
        b = match source {
            Some(s) => b.source(host, Some(s)),
            None => b.source_name_key("condition.dndclasses.source.command"),
        };
        if let Some((ability, dc, every, escalate)) = save {
            b = b.repeat_save(ability, dc, every);
            if let Some((next, next_ticks)) = escalate {
                b = b.escalate_on_failure(next, next_ticks);
            }
        }
        if b.apply(host).is_some() {
            landed += 1;
        }
    }
    if landed == 0 {
        error(host, format!("No target took {}", condition.id()));
    } else {
        ok(
            host,
            format!(
                "Applied {} to {landed} target{}",
                condition.id(),
                plural(landed)
            ),
        );
    }
}

fn remove(host: &mut dyn ServerHost, cmd: &CommandInvocation) {
    let id = word(cmd, "condition").unwrap_or_default();
    let condition = if id == "all" {
        None
    } else {
        let Some(c) = condition_arg(host, cmd, "condition") else {
            return;
        };
        Some(c)
    };
    let mut n = 0usize;
    for e in entities(cmd, "targets") {
        if host.living(e).is_none() {
            continue;
        }
        let target = Creature::of(host, e);
        let ended = match condition {
            None => super::end_matching(host, target, |_| true, EndReason::Removed, None),
            Some(c) => super::remove(host, target, c),
        };
        if ended {
            n += 1;
        }
    }
    if n == 0 {
        error(host, "Nothing to remove".into());
    } else {
        ok(host, format!("Removed {id} from {n} target{}", plural(n)));
    }
}

fn list(host: &mut dyn ServerHost, cmd: &CommandInvocation) {
    let Some(e) = entities(cmd, "target").first().copied() else {
        return;
    };
    if host.living(e).is_none() {
        error(host, "Not a living entity".into());
        return;
    }
    let target = Creature::of(host, e);
    let name = target.name(host);
    let list = all(target);
    if list.is_empty() {
        ok(host, format!("{name} has no conditions"));
        return;
    }
    let now = target.game_time(host);
    styled(
        host,
        Text::literal(format!("{name} conditions (mask {}):", mask(target))),
        "gold",
    );
    for inst in list {
        let mut line = format!(" {} ({}) ", inst.condition.id(), inst.key);
        let left = inst.remaining_ticks(now);
        line += &if left < 0 {
            "indefinite".to_string()
        } else {
            format!("{left}t")
        };
        if let Some(src) = inst.source_label() {
            let src = host
                .text_string(&src.to_text())
                .unwrap_or_else(|_| src.key_or_text().to_string());
            line += &format!(" from {src}");
        }
        if let Some(s) = &inst.save {
            line += &format!(
                ", save {} {} every {}t (next in {}t)",
                s.ability.short_key(),
                s.dc,
                s.every,
                (s.next_at - now).max(0)
            );
            if let Some(next) = s.escalate_to {
                line += &format!(" -> {} {}t", next.id(), s.escalate_ticks);
            }
        }
        if inst.ends_with_source {
            line += ", ends with source";
        }
        if inst.transient {
            line += ", transient";
        }
        ok(host, line);
    }
}

fn immune(host: &mut dyn ServerHost, cmd: &CommandInvocation) {
    let Some(e) = entities(cmd, "target").first().copied() else {
        return;
    };
    let Some(condition) = condition_arg(host, cmd, "condition") else {
        return;
    };
    if host.living(e).is_none() {
        error(host, "Not a living entity".into());
        return;
    }
    let target = Creature::of(host, e);
    let name = target.name(host);
    match immune_reason(host, target, condition, None) {
        None => error(host, format!("{name} is not immune to {}", condition.id())),
        Some(reason) => {
            let text = Text::literal(format!(
                "{name} is immune to {}: {} (",
                condition.id(),
                reason_word(&reason)
            ))
            .append(Text::translate(&reason, vec![]))
            .append(Text::literal(")"));
            let _ = host.commands().feedback(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usages_are_op_level_two() {
        let u = usages(ROOT);
        assert_eq!(u.len(), 7);
        assert!(u.iter().all(|c| c.level == 2));
        assert!(u[0].usage.ends_with("[ticks:integer]"));
    }
}
