//! The d20 parts of `/dndclass` (Java `DndClassCommand`), op level 2:
//! - `sheet <player>`: the character sheet the rolls use
//! - `score <player> <ability> <value>|clear`: override an ability score
//! - `forceroll <player> <naturals>|clear`: rig the next d20 rolls (tests)

use mod_api::{Command, CommandArgumentValue, CommandInvocation, ServerHost, Text};

use crate::core::Ability;

use super::label::Label;
use super::scores::{self, MAX_SCORE, MIN_SCORE, Skill};
use super::{Creature, dice, sheet, stealth};

pub(crate) fn commands(out: &mut Vec<Command>) {
    for usage in [
        "dndclass sheet <player:player>",
        "dndclass score <player:player> <ability:word> clear",
        "dndclass score <player:player> <ability:word> <value:integer>",
        "dndclass forceroll <player:entity> clear",
        "dndclass forceroll <player:entity> <naturals:text>",
    ] {
        out.push(Command::op(usage, 2));
    }
}

fn say(host: &mut dyn ServerHost, line: Text) {
    let _ = host.commands().feedback(line);
}

fn signed(n: i32) -> String {
    if n < 0 {
        n.to_string()
    } else {
        format!("+{n}")
    }
}

fn tr(key: String) -> Text {
    Label::tr(key).to_text()
}

/// The naturals of `forceroll`: 1-20, split on spaces and commas. Err names the first bad one.
pub fn parse_naturals(text: &str) -> Result<Vec<i32>, String> {
    text.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|p| !p.is_empty())
        .map(|p| {
            p.parse::<i32>()
                .ok()
                .filter(|n| (1..=20).contains(n))
                .ok_or_else(|| p.to_string())
        })
        .collect()
}

/// True when a d20 `/dndclass` usage handled it.
pub(crate) fn run(host: &mut dyn ServerHost, cmd: &CommandInvocation) -> bool {
    if cmd.literals.len() < 2 || cmd.literals[0].trim_start_matches('/') != "dndclass" {
        return false;
    }
    match cmd.literals[1].as_str() {
        "sheet" => {
            let Some(CommandArgumentValue::Player(p)) = cmd.argument("player") else {
                return false;
            };
            show_sheet(host, *p);
        }
        "score" => {
            let Some(CommandArgumentValue::Player(p)) = cmd.argument("player") else {
                return false;
            };
            let p = *p;
            let name = match cmd.argument("ability") {
                Some(CommandArgumentValue::String(s)) => s.clone(),
                _ => String::new(),
            };
            let Some(ability) = scores::ability_by_id(&name) else {
                say(
                    host,
                    Text::literal(format!(
                        "Unknown ability {name} (STR, DEX, CON, INT, WIS, CHA)"
                    )),
                );
                return true;
            };
            let value = match cmd.argument("value") {
                Some(CommandArgumentValue::Integer(v)) => Some((*v).clamp(MIN_SCORE, MAX_SCORE)),
                _ => None,
            };
            sheet::set_override(host, p, ability, value);
            let score = sheet::score(host, p, ability);
            let who = Creature::player(p).name(host);
            say(
                host,
                Text::literal(format!(
                    "{}{who}'s {} to {score} ({})",
                    if value.is_none() {
                        "Cleared the override: "
                    } else {
                        "Set "
                    },
                    ability.short_key(),
                    signed(scores::modifier(score))
                )),
            );
        }
        "forceroll" => {
            let Some(CommandArgumentValue::Entity(e)) = cmd.argument("player") else {
                return false;
            };
            let e = *e;
            let who = Creature::of(host, e).name(host);
            let Some(uuid) = e.uuid(host) else {
                return true;
            };
            if cmd.literals.get(2).is_some_and(|l| l == "clear") {
                let dropped = dice::clear_forced(uuid);
                say(
                    host,
                    Text::literal(format!("Cleared {dropped} rigged rolls for {who}")),
                );
                return true;
            }
            let text = match cmd.argument("naturals") {
                Some(CommandArgumentValue::String(s)) => s.clone(),
                _ => String::new(),
            };
            match parse_naturals(&text) {
                Ok(naturals) => {
                    dice::force(uuid, &naturals);
                    say(
                        host,
                        Text::literal(format!("Rigged {who}'s next d20 rolls: {naturals:?}")),
                    );
                }
                Err(bad) => say(
                    host,
                    Text::literal(format!("Not a d20 roll: {bad} (use 1-20)")),
                ),
            }
        }
        _ => return false,
    }
    true
}

fn show_sheet(host: &mut dyn ServerHost, player: mod_api::PlayerRef) {
    let s = sheet::sheet(host, player);
    let who = Creature::player(player).name(host);
    say(
        host,
        Text::literal(format!(
            "{who} ({}, level {}): proficiency {}, crit {}-20, attack {}{}",
            s.class.id(),
            s.level,
            signed(s.proficiency_bonus),
            s.crit_range,
            signed(s.attack_bonus()),
            if s.reroll_natural_ones {
                ", rerolls natural 1s"
            } else {
                ""
            }
        )),
    );
    let mut score_line = Text::literal("Scores:");
    let mut save_line = Text::literal("Saves:");
    for a in Ability::ALL {
        score_line = score_line
            .append(Text::literal(" "))
            .append(tr(scores::short_translation_key(a)))
            .append(Text::literal(format!(
                " {} ({})",
                s.score(a),
                signed(s.modifier(a))
            )));
        save_line = save_line
            .append(Text::literal(" "))
            .append(tr(scores::short_translation_key(a)))
            .append(Text::literal(format!(
                " {}{}",
                signed(s.save(a)),
                s.save_proficiency(a).symbol()
            )));
    }
    say(host, score_line);
    say(host, save_line);
    let mut skills = Text::literal("Skills:");
    for (i, sk) in Skill::ALL.iter().enumerate() {
        skills = skills
            .append(Text::literal(if i == 0 { " " } else { ", " }))
            .append(tr(sk.translation_key()))
            .append(Text::literal(format!(
                " {}{}",
                signed(s.check(*sk)),
                s.skill_proficiency(*sk).symbol()
            )));
    }
    say(host, skills);
    let passive = |sk: Skill| s.passive(Some(&*host as &dyn mod_api::Host), sk);
    let (perception, insight, stealth_p) = (
        passive(Skill::Perception),
        passive(Skill::Insight),
        passive(Skill::Stealth),
    );
    say(
        host,
        Text::literal("Passive: ")
            .append(tr(Skill::Perception.translation_key()))
            .append(Text::literal(format!(" {perception}, ")))
            .append(tr(Skill::Insight.translation_key()))
            .append(Text::literal(format!(" {insight}, ")))
            .append(tr(Skill::Stealth.translation_key()))
            .append(Text::literal(format!(
                " {stealth_p} (sneaking: noticed at x{:.2} range)",
                0.8 * stealth::factor(stealth_p)
            ))),
    );
    let class_name = crate::obstacles::text::class_name(s.class);
    for line in s.lines.iter().filter(|l| l.source != class_name) {
        say(
            host,
            Text::literal(format!(
                "  {}: {} {}",
                line.source, line.target, line.detail
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naturals_parse() {
        assert_eq!(parse_naturals("20, 1 5"), Ok(vec![20, 1, 5]));
        assert_eq!(parse_naturals("21"), Err("21".into()));
        assert_eq!(parse_naturals("x"), Err("x".into()));
    }
}
