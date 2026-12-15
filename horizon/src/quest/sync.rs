//! What the Journal and tracker show (Java `QuestSync` + `ClientQuests`), as a synced player
//! attachment instead of the `quest_sync` packet. Texts cross as JSON text components so the
//! client resolves them in its own language.

use mod_api::serde_json::{self, Map, Value};
use mod_api::text::TextContent;
use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, ServerHost, Tag, Text,
};

use super::host as qh;
use super::model::describe_rewards;
use super::util::{self, PlayerId};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectiveView {
    pub text: Text,
    pub progress: i32,
    pub count: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActiveView {
    pub instance: i32,
    pub quest: String,
    pub title: Text,
    pub chain: String,
    pub giver: String,
    pub tracked: bool,
    pub stage: i32,
    pub stages: i32,
    pub stage_title: Text,
    pub stage_text: Text,
    pub objectives: Vec<ObjectiveView>,
    /// Participant names and whether each leads a party.
    pub participants: Vec<(String, bool)>,
    pub description: Text,
    pub rewards: Text,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FinishedView {
    pub quest: String,
    pub title: Text,
    pub chain: String,
    pub reward_waiting: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestView {
    pub active: Vec<ActiveView>,
    pub finished: Vec<FinishedView>,
}

impl QuestView {
    /// The tracked quest, or the newest if none is marked (Java `ClientQuests.tracked`).
    pub fn tracked(&self) -> Option<&ActiveView> {
        self.active
            .iter()
            .find(|a| a.tracked)
            .or_else(|| self.active.iter().max_by_key(|a| a.instance))
    }
}

// ------------------------------------------------------------------ text <-> JSON

pub fn text_to_json(text: &Text) -> Value {
    let mut o = Map::new();
    match &text.content {
        TextContent::Literal(s) => {
            o.insert("text".into(), Value::String(s.clone()));
        }
        TextContent::Translatable {
            key,
            fallback,
            arguments,
        } => {
            o.insert("translate".into(), Value::String(key.clone()));
            if let Some(f) = fallback {
                o.insert("fallback".into(), Value::String(f.clone()));
            }
            if !arguments.is_empty() {
                o.insert(
                    "with".into(),
                    Value::Array(arguments.iter().map(text_to_json).collect()),
                );
            }
        }
        TextContent::Keybind(k) => {
            o.insert("keybind".into(), Value::String(k.clone()));
        }
        _ => {
            o.insert("text".into(), Value::String(text.plain()));
        }
    }
    let st = &text.style;
    if let Some(c) = &st.color {
        o.insert("color".into(), Value::String(c.clone()));
    }
    for (k, v) in [
        ("bold", st.bold),
        ("italic", st.italic),
        ("underlined", st.underlined),
        ("strikethrough", st.strikethrough),
    ] {
        if let Some(b) = v {
            o.insert(k.into(), Value::Bool(b));
        }
    }
    if !text.children.is_empty() {
        o.insert(
            "extra".into(),
            Value::Array(text.children.iter().map(text_to_json).collect()),
        );
    }
    Value::Object(o)
}

fn text_tag(text: &Text) -> Tag {
    Tag::String(text_to_json(text).to_string().as_str().into())
}

fn tag_text(tag: Option<&Tag>) -> Text {
    match tag {
        Some(Tag::String(s)) => serde_json::from_str::<Value>(&s.to_string_lossy())
            .ok()
            .and_then(|v| util::json_text(Some(&v), "sync").ok())
            .unwrap_or_default(),
        _ => Text::default(),
    }
}

// ------------------------------------------------------------------ codec

fn s(v: &str) -> Tag {
    Tag::String(v.into())
}

fn encode(view: &QuestView) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    let active = view
        .active
        .iter()
        .map(|a| {
            let mut n = Compound::new();
            n.insert("instance".into(), Tag::Int(a.instance));
            n.insert("quest".into(), s(&a.quest));
            n.insert("title".into(), text_tag(&a.title));
            n.insert("chain".into(), s(&a.chain));
            n.insert("giver".into(), s(&a.giver));
            n.insert("tracked".into(), Tag::Byte(i8::from(a.tracked)));
            n.insert("stage".into(), Tag::Int(a.stage));
            n.insert("stages".into(), Tag::Int(a.stages));
            n.insert("stage_title".into(), text_tag(&a.stage_title));
            n.insert("stage_text".into(), text_tag(&a.stage_text));
            n.insert(
                "objectives".into(),
                Tag::List(
                    a.objectives
                        .iter()
                        .map(|o| {
                            let mut e = Compound::new();
                            e.insert("text".into(), text_tag(&o.text));
                            e.insert("progress".into(), Tag::Int(o.progress));
                            e.insert("count".into(), Tag::Int(o.count));
                            Tag::Compound(e)
                        })
                        .collect(),
                ),
            );
            n.insert(
                "participants".into(),
                Tag::List(
                    a.participants
                        .iter()
                        .map(|(name, leader)| {
                            let mut e = Compound::new();
                            e.insert("name".into(), s(name));
                            e.insert("leader".into(), Tag::Byte(i8::from(*leader)));
                            Tag::Compound(e)
                        })
                        .collect(),
                ),
            );
            n.insert("description".into(), text_tag(&a.description));
            n.insert("rewards".into(), text_tag(&a.rewards));
            Tag::Compound(n)
        })
        .collect();
    c.insert("active".into(), Tag::List(active));
    let finished = view
        .finished
        .iter()
        .map(|f| {
            let mut n = Compound::new();
            n.insert("quest".into(), s(&f.quest));
            n.insert("title".into(), text_tag(&f.title));
            n.insert("chain".into(), s(&f.chain));
            n.insert("waiting".into(), Tag::Byte(i8::from(f.reward_waiting)));
            Tag::Compound(n)
        })
        .collect();
    c.insert("finished".into(), Tag::List(finished));
    Ok(c)
}

fn list(c: &Compound, key: &str) -> Vec<Compound> {
    match c.get(&key.into()) {
        Some(Tag::List(l)) => l
            .iter()
            .filter_map(|t| {
                if let Tag::Compound(c) = t {
                    Some(c.clone())
                } else {
                    None
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn decode(c: &Compound) -> Result<QuestView, AttachmentError> {
    use crate::core::nbt::{int_or, string};
    let flag = |c: &Compound, k: &str| int_or(c, k, 0) != 0;
    let active = list(c, "active")
        .iter()
        .map(|n| ActiveView {
            instance: int_or(n, "instance", 0),
            quest: string(n, "quest").unwrap_or_default(),
            title: tag_text(n.get(&"title".into())),
            chain: string(n, "chain").unwrap_or_default(),
            giver: string(n, "giver").unwrap_or_default(),
            tracked: flag(n, "tracked"),
            stage: int_or(n, "stage", 0),
            stages: int_or(n, "stages", 1),
            stage_title: tag_text(n.get(&"stage_title".into())),
            stage_text: tag_text(n.get(&"stage_text".into())),
            objectives: list(n, "objectives")
                .iter()
                .map(|e| ObjectiveView {
                    text: tag_text(e.get(&"text".into())),
                    progress: int_or(e, "progress", 0),
                    count: int_or(e, "count", 1),
                })
                .collect(),
            participants: list(n, "participants")
                .iter()
                .map(|e| (string(e, "name").unwrap_or_default(), flag(e, "leader")))
                .collect(),
            description: tag_text(n.get(&"description".into())),
            rewards: tag_text(n.get(&"rewards".into())),
        })
        .collect();
    let finished = list(c, "finished")
        .iter()
        .map(|n| FinishedView {
            quest: string(n, "quest").unwrap_or_default(),
            title: tag_text(n.get(&"title".into())),
            chain: string(n, "chain").unwrap_or_default(),
            reward_waiting: flag(n, "waiting"),
        })
        .collect();
    Ok(QuestView { active, finished })
}

/// The player's quest view, synced to them. Not kept on death: it is rebuilt on respawn and join.
pub static QUEST_VIEW: AttachmentType<QuestView> = AttachmentType {
    namespace: "dndclasses",
    name: "quest_view",
    default: QuestView::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: true,
};

/// Builds and sends the view of `player`'s quests.
pub fn send(host: &mut dyn ServerHost, player: PlayerId) {
    if host.player(player).is_none() {
        return;
    }
    let (active_raw, finished_raw, unclaimed, tracked) = super::read_manager(|m| {
        (
            m.instances_of(player)
                .into_iter()
                .cloned()
                .collect::<Vec<_>>(),
            m.finished(player),
            m.unclaimed(player),
            m.tracked(player),
        )
    });
    let mut active = Vec::new();
    for i in active_raw {
        let Some(q) = super::get(&i.quest) else {
            continue;
        };
        let stage = q.stage(i.stage);
        let participants = i
            .participants
            .iter()
            .map(|p| {
                let leader = super::contracts::party_leader(host, *p) == Some(*p);
                (qh::name(host, *p), leader)
            })
            .collect();
        active.push(ActiveView {
            instance: i.id,
            quest: q.id.clone(),
            title: q.title.clone(),
            chain: q.chain.clone(),
            giver: q.giver.clone().unwrap_or_default(),
            tracked: i.id == tracked,
            stage: i.stage as i32,
            stages: q.stages.len() as i32,
            stage_title: stage.title.clone().unwrap_or_else(|| q.title.clone()),
            stage_text: stage.text.clone(),
            objectives: stage
                .objectives
                .iter()
                .enumerate()
                .map(|(n, o)| ObjectiveView {
                    text: o.description(),
                    progress: i.progress(n).min(o.count()),
                    count: o.count(),
                })
                .collect(),
            participants,
            description: q.description.clone().unwrap_or_default(),
            rewards: describe_rewards(&q.rewards),
        });
    }
    let finished = finished_raw
        .into_iter()
        .map(|(id, _)| {
            let q = super::get(&id);
            FinishedView {
                title: q
                    .as_ref()
                    .map(|q| q.title.clone())
                    .unwrap_or_else(|| util::lit(id.clone())),
                chain: q
                    .as_ref()
                    .map(|q| q.chain.clone())
                    .unwrap_or_else(|| id.clone()),
                reward_waiting: unclaimed.contains(&id),
                quest: id,
            }
        })
        .collect();
    let _ = QUEST_VIEW.set(host, Holder::Player(player), QuestView { active, finished });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::util::{Color, TextExt, lit, tr_or};

    #[test]
    fn view_round_trips() {
        let view = QuestView {
            active: vec![ActiveView {
                instance: 3,
                quest: "a:b".into(),
                title: tr_or("quest.t", "T", vec![lit("x")]).color(Color::Gold),
                objectives: vec![ObjectiveView {
                    text: lit("Slay"),
                    progress: 1,
                    count: 6,
                }],
                participants: vec![("Dev".into(), true)],
                tracked: true,
                ..Default::default()
            }],
            finished: vec![FinishedView {
                quest: "a:c".into(),
                title: lit("C"),
                chain: "a:c".into(),
                reward_waiting: true,
            }],
        };
        let back = decode(&encode(&view).unwrap()).unwrap();
        assert_eq!(back.active[0].title.plain(), view.active[0].title.plain());
        assert_eq!(back.active[0].title.style.color.as_deref(), Some("gold"));
        assert_eq!(back.active[0].objectives, view.active[0].objectives);
        assert_eq!(back.finished, view.finished);
        assert_eq!(back.tracked().map(|a| a.instance), Some(3));
    }
}
