//! `/quest` (Java `QuestCommand`):
//! `list`, `info <quest>`, `track|abandon <quest>`, `join [instance]`, and for ops
//! `admin <players> start|complete|reset <quest>`, `admin <players> stage <quest> <n>`,
//! `admin <players> talk <role>`, `admin <players> pass <skill>`.

use std::collections::HashSet;

use mod_api::{Command, CommandInvocation, CommandSource, Flow, ServerHost, Text};

use super::host as qh;
use super::manager::{QuestError, objective_line};
use super::model::{MAX_ACTIVE, describe_rewards, role_name};
use super::util::{Color, TextExt, lit, tr};

pub fn register(commands: &mut Vec<Command>) {
    for usage in [
        "quest list",
        "quest info <quest:id>",
        "quest track <quest:id>",
        "quest abandon <quest:id>",
        "quest join [instance:integer]",
    ] {
        commands.push(Command::new(usage));
    }
    for usage in [
        "quest admin <players:players> start <quest:id>",
        "quest admin <players:players> complete <quest:id>",
        "quest admin <players:players> reset <quest:id>",
        "quest admin <players:players> stage <quest:id> <stage:integer>",
        "quest admin <players:players> talk <role:word>",
        "quest admin <players:players> pass <skill:word>",
    ] {
        commands.push(Command::op(usage, 2));
    }
}

fn unknown(id: &str) -> Text {
    tr("quest.dndclasses.error.unknown", vec![lit(id)])
}

pub fn run(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) -> Flow {
    if !qh::literals_are(command, &["quest"]) {
        return Flow::Continue;
    }
    let sub = command.literals.get(1).map(String::as_str).unwrap_or("");
    if sub == "admin" {
        admin(host, command);
        return Flow::Cancel;
    }
    let Some(player) = qh::source_player(source) else {
        qh::feedback_error(host, lit("A player is required to run this command here"));
        return Flow::Cancel;
    };
    let uuid = player.uuid();
    let quest_arg = qh::arg_string(command, "quest").unwrap_or_default();
    match sub {
        "list" => list(host, uuid),
        "info" => info(
            host,
            uuid,
            &quest_arg,
            source.permission() >= mod_api::PermissionLevel::Gamemasters,
        ),
        "track" => match super::with_manager(host, |m, _| m.track(uuid, &quest_arg)) {
            Ok(()) => {
                super::sync::send(host, uuid);
                let title = title(&quest_arg);
                qh::feedback(
                    host,
                    tr("quest.dndclasses.tracking", vec![title]).color(Color::Green),
                );
            }
            Err(QuestError(t)) => qh::feedback_error(host, *t),
        },
        "abandon" => match super::with_manager(host, |m, w| m.abandon(w, uuid, &quest_arg)) {
            Ok(title) => qh::feedback(
                host,
                tr("quest.dndclasses.abandoned", vec![title]).color(Color::Yellow),
            ),
            Err(QuestError(t)) => qh::feedback_error(host, *t),
        },
        "join" => {
            let result = super::with_manager(host, |m, w| {
                let id = match qh::arg_int(command, "instance") {
                    Some(id) => id,
                    None => match m.latest_offer(w, uuid) {
                        Some(id) => id,
                        None => {
                            return Err(QuestError(Box::new(tr(
                                "quest.dndclasses.error.no_offer",
                                vec![],
                            ))));
                        }
                    },
                };
                m.join(w, uuid, id)
            });
            if let Err(QuestError(t)) = result {
                qh::feedback_error(host, *t);
            }
        }
        _ => return Flow::Continue,
    }
    Flow::Cancel
}

fn title(id: &str) -> Text {
    super::get(id)
        .map(|q| q.title.clone())
        .unwrap_or_else(|| lit(id))
}

fn list(host: &mut dyn ServerHost, uuid: u128) {
    let (active, tracked, finished, unclaimed) = super::read_manager(|m| {
        (
            m.instances_of(uuid)
                .into_iter()
                .cloned()
                .collect::<Vec<_>>(),
            m.tracked(uuid),
            m.finished(uuid),
            m.unclaimed(uuid),
        )
    });
    qh::feedback(
        host,
        tr(
            "quest.dndclasses.list.header",
            vec![lit(active.len().to_string()), lit(MAX_ACTIVE.to_string())],
        )
        .color(Color::Gold),
    );
    for i in &active {
        let Some(q) = super::get(&i.quest) else {
            qh::feedback(
                host,
                lit(format!(" #{} {} (not loaded)", i.id, i.quest)).color(Color::DarkGray),
            );
            continue;
        };
        let mut line = lit(format!(" #{} ", i.id))
            .color(Color::DarkGray)
            .append(q.title.clone().color(Color::Yellow))
            .append(lit(format!(" [{}] ", q.id)).color(Color::DarkGray))
            .append(
                tr(
                    "quest.dndclasses.list.stage",
                    vec![
                        lit((i.stage + 1).to_string()),
                        lit(q.stages.len().to_string()),
                    ],
                )
                .color(Color::Gray),
            );
        for (n, o) in q.stage(i.stage).objectives.iter().enumerate() {
            line = line
                .append(lit(if n == 0 { ": " } else { ", " }).color(Color::Gray))
                .append(o.description().color(Color::White))
                .append(
                    lit(format!(" {}/{}", i.progress(n).min(o.count()), o.count()))
                        .color(Color::White),
                );
        }
        if i.participants.len() > 1 {
            let names: Vec<String> = i.participants.iter().map(|p| qh::name(host, *p)).collect();
            line = line.append(lit(format!(" ({})", names.join(", "))).color(Color::Aqua));
        }
        if i.id == tracked {
            line = line.append(tr("quest.dndclasses.list.tracked", vec![]).color(Color::Green));
        }
        qh::feedback(host, line);
    }
    if !finished.is_empty() {
        let mut line = tr("quest.dndclasses.list.finished", vec![]).color(Color::Gold);
        for (n, (id, _)) in finished.iter().enumerate() {
            line = line
                .append(lit(if n == 0 { " " } else { ", " }).color(Color::Gray))
                .append(title(id).color(Color::Gray));
            if unclaimed.contains(id) {
                line =
                    line.append(tr("quest.dndclasses.list.unclaimed", vec![]).color(Color::Yellow));
            }
        }
        qh::feedback(host, line);
    }
}

fn info(host: &mut dyn ServerHost, uuid: u128, id: &str, op: bool) {
    let quest = super::get(id);
    let (instance, finished) =
        super::read_manager(|m| (m.instance_of(uuid, id).cloned(), m.has_finished(uuid, id)));
    let Some(quest) = quest.filter(|_| instance.is_some() || op || finished) else {
        qh::feedback_error(host, unknown(id));
        return;
    };
    qh::feedback(
        host,
        quest
            .title
            .clone()
            .color(Color::Gold)
            .bold()
            .append(lit(format!(" [{}]", quest.id)).color(Color::DarkGray)),
    );
    if let Some(d) = &quest.description {
        qh::feedback(host, d.clone().color(Color::Gray));
    }
    if let Some(g) = &quest.giver {
        qh::feedback(
            host,
            tr("quest.dndclasses.info.giver", vec![role_name(g)]).color(Color::Gray),
        );
    }
    match instance {
        Some(i) => {
            let stage = quest.stage(i.stage);
            let stage_title = stage.title.clone().unwrap_or_else(|| quest.title.clone());
            qh::feedback(
                host,
                tr(
                    "quest.dndclasses.info.stage",
                    vec![
                        lit((i.stage + 1).to_string()),
                        lit(quest.stages.len().to_string()),
                        stage_title,
                    ],
                )
                .color(Color::Yellow),
            );
            qh::feedback(
                host,
                lit("  ").append(stage.text.clone()).color(Color::Gray),
            );
            for (n, o) in stage.objectives.iter().enumerate() {
                qh::feedback(host, objective_line(o, i.progress(n)));
            }
            let my_leader = super::contracts::party_leader(host, uuid);
            let mut who = tr("quest.dndclasses.info.participants", vec![]).color(Color::Aqua);
            for (n, p) in i.participants.iter().enumerate() {
                let leader = my_leader == Some(*p);
                let name = qh::name(host, *p);
                who = who.append(
                    lit(format!(
                        "{}{}{name}",
                        if n == 0 { " " } else { ", " },
                        if leader { "★" } else { "" }
                    ))
                    .color(Color::White),
                );
            }
            who = who.append(lit(format!(" (#{})", i.id)).color(Color::DarkGray));
            qh::feedback(host, who);
        }
        None => {
            for (n, stage) in quest.stages.iter().enumerate() {
                let stage_title = stage.title.clone().unwrap_or_else(|| quest.title.clone());
                qh::feedback(
                    host,
                    tr(
                        "quest.dndclasses.info.stage",
                        vec![
                            lit((n + 1).to_string()),
                            lit(quest.stages.len().to_string()),
                            stage_title,
                        ],
                    )
                    .color(Color::Yellow),
                );
                for o in &stage.objectives {
                    qh::feedback(host, objective_line(o, 0));
                }
            }
        }
    }
    if !quest.rewards.is_empty() {
        qh::feedback(
            host,
            tr("quest.dndclasses.info.rewards", vec![])
                .color(Color::Gold)
                .append(lit(" "))
                .append(describe_rewards(&quest.rewards).color(Color::White)),
        );
    }
}

fn admin(host: &mut dyn ServerHost, command: &CommandInvocation) {
    let players = qh::arg_players(command, "players");
    let action = command.literals.get(2).map(String::as_str).unwrap_or("");
    match action {
        "talk" => {
            let role = qh::arg_string(command, "role").unwrap_or_default();
            for p in players {
                let r = super::talked_to(host, p.uuid(), &role);
                let name = p.name(host).unwrap_or_default();
                qh::feedback(
                    host,
                    lit(format!(
                        "{name} talked to {role}: {} hand-ins, {} paid",
                        r.hand_ins,
                        r.rewarded.len()
                    )),
                );
            }
            return;
        }
        "pass" => {
            let skill = qh::arg_string(command, "skill").unwrap_or_default();
            for p in players {
                super::check_passed(host, p.uuid(), &skill);
                let name = p.name(host).unwrap_or_default();
                qh::feedback(host, lit(format!("{name} passed a {skill} check")));
            }
            return;
        }
        _ => {}
    }
    let id = qh::arg_string(command, "quest").unwrap_or_default();
    let Some(quest) = super::get(&id) else {
        qh::feedback_error(host, unknown(&id));
        return;
    };
    let mut added = HashSet::new();
    for p in players {
        let uuid = p.uuid();
        let name = p.name(host).unwrap_or_default();
        let result: Result<String, QuestError> = match action {
            "start" => {
                if added.contains(&uuid) {
                    continue;
                }
                super::with_manager(host, |m, w| {
                    let iid = m.start(w, uuid, &quest, true)?;
                    let parts = m
                        .instance(iid)
                        .map(|i| i.participants.clone())
                        .unwrap_or_default();
                    added.extend(parts.iter().copied());
                    Ok(format!(
                        "Started {} for {name} (#{iid}, {} participants)",
                        quest.id,
                        parts.len()
                    ))
                })
            }
            "complete" => super::with_manager(host, |m, w| m.complete(w, uuid, &quest.id))
                .map(|()| format!("Completed {} for {name}", quest.id)),
            "reset" => {
                super::with_manager(host, |m, _| m.reset(uuid, &quest.id));
                Ok(format!("Reset {} for {name}", quest.id))
            }
            "stage" => {
                let stage = qh::arg_int(command, "stage").unwrap_or(1);
                super::with_manager(host, |m, w| m.set_stage(w, uuid, &quest.id, stage))
                    .map(|()| format!("Set {} to stage {stage} for {name}", quest.id))
            }
            _ => continue,
        };
        match result {
            Ok(msg) => qh::feedback(host, lit(msg)),
            Err(QuestError(t)) => qh::feedback_error(host, lit(format!("{name}: ")).append(*t)),
        }
    }
}
