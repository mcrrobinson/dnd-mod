//! What NPCs with one role say (Java `Dialogue` + the merging half of `Dialogues`): every
//! `data/<ns>/dialogue/**.json` naming that `role`, merged, so a quest pack can add topics and nodes
//! to the innkeeper without copying its file.
//!
//! ```text
//! {
//!   "role": "innkeeper",
//!   "speaker": "...",                       optional, else the NPC's name
//!   "greeting": "..." or {"default": "...", "unfriendly": "...", "friendly": "...", ...},
//!   "topics": [option, ...],                extra options on the first page
//!   "nodes": {"id": {"speaker": ..., "lines": ["..."], "options": [option, ...]}}
//! }
//! option: {"id", "text", "requires", "goto": "node" | "hub", "end": true, "accept": "quest id",
//!          "actions": [quest action, ...],
//!          "check": {"skill", "dc", "success", "failure", "on_success", "on_failure", "disadvantage_races"}}
//! requires: {"quest", "state": "active|finished|not_started|available", "stage", "flags",
//!            "not_flags", "rep": {"faction": "tier"}, "class"}
//! ```

use std::collections::BTreeMap;

use mod_api::Text;
use mod_api::serde_json::{Map, Value};

use crate::core::DndRace;
use crate::faction::ReputationTier;
use crate::quest::model::{self as qm, Action};
use crate::quest::util::{self, ParseResult};

/// The first page: greeting, quest offers, topics, trade and goodbye.
pub const HUB: &str = "hub";

/// Every skill and tool proficiency a check can use (Java `Skill`), as their lower-case ids.
pub const SKILLS: [&str; 21] = [
    "acrobatics",
    "animal_handling",
    "arcana",
    "athletics",
    "deception",
    "history",
    "insight",
    "intimidation",
    "investigation",
    "medicine",
    "nature",
    "perception",
    "performance",
    "persuasion",
    "religion",
    "sleight_of_hand",
    "stealth",
    "survival",
    "thieves_tools",
    "tinkers_tools",
    "alchemists_supplies",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Dialogue {
    pub role: String,
    /// The name shown over the text, or `None` for the NPC's own name.
    pub speaker: Option<Text>,
    /// First-page line by tier id (`default` for the rest), in file order.
    pub greetings: Vec<(String, Text)>,
    /// Options added to the first page, after the quest offers.
    pub topics: Vec<DialogueOption>,
    /// The other pages, by id.
    pub nodes: BTreeMap<String, Node>,
}

impl Dialogue {
    /// The greeting for `tier`, else the `default` one.
    pub fn greeting(&self, tier: ReputationTier) -> Option<&Text> {
        let find = |key: &str| {
            self.greetings
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, t)| t)
        };
        find(tier.id()).or_else(|| find("default"))
    }
}

/// One page: up to three lines and its options.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub speaker: Option<Text>,
    pub lines: Vec<Text>,
    pub options: Vec<DialogueOption>,
}

impl Node {
    fn parse(file_key: &str, id: &str, value: &Value) -> ParseResult<Self> {
        let json = util::object(Some(value), &format!("node {id}"))?;
        let mut lines = util::list(json, "lines", |v| util::json_text(Some(v), "line"))?;
        if lines.is_empty() && json.contains_key("text") {
            lines = vec![util::json_text(json.get("text"), "text")?];
        }
        let options = parse_options(json, "options", &format!("{file_key}/{id}"))?;
        Ok(Node {
            speaker: util::opt_json_text(json, "speaker")?,
            lines,
            options,
        })
    }
}

/// A reply the player can pick.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogueOption {
    /// Stable id for re-validation and the one-try rule of checks.
    pub key: String,
    pub text: Text,
    pub requires: Requires,
    /// The page to show next (`None`: back to the first page).
    pub go: Option<String>,
    /// Close the dialogue after the option's effects.
    pub end: bool,
    /// A quest to start (the dialogue reports why if it can't).
    pub accept: Option<String>,
    /// A d20 roll that picks the next page.
    pub check: Option<Check>,
    /// Quest actions run for the player, in the context of `requires.quest`.
    pub actions: Vec<Action>,
}

impl DialogueOption {
    fn parse(key: &str, value: &Value) -> ParseResult<Self> {
        let json = util::object(Some(value), "option")?;
        let id = match json.get("id") {
            Some(_) => util::string(json, "id")?,
            None => key.to_owned(),
        };
        let requires = Requires::parse(json.get("requires"))?;
        let actions = util::list(json, "actions", Action::parse)?;
        let check = match json.get("check") {
            Some(v) => Some(Check::parse(v)?),
            None => None,
        };
        if (!actions.is_empty() || check.as_ref().is_some_and(Check::has_actions))
            && requires.quest.is_none()
        {
            return Err(
                "an option with actions needs requires.quest (the quest they belong to)".into(),
            );
        }
        let accept = match json.get("accept") {
            Some(_) => Some(util::id_field(json, "accept")?),
            None => None,
        };
        Ok(DialogueOption {
            key: id,
            text: util::json_text(json.get("text"), "text")?,
            requires,
            go: util::opt_string(json, "goto")?,
            end: util::boolean(json, "end", false)?,
            accept,
            check,
            actions,
        })
    }
}

/// A skill check in dialogue. The DC is shifted by the player's standing with the NPC's faction;
/// each player (or quest instance, with `requires.quest`) gets one try.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub skill: String,
    pub dc: i32,
    pub success: Option<String>,
    pub failure: Option<String>,
    pub on_success: Vec<Action>,
    pub on_failure: Vec<Action>,
    pub disadvantage_races: Vec<DndRace>,
}

impl Check {
    pub fn has_actions(&self) -> bool {
        !self.on_success.is_empty() || !self.on_failure.is_empty()
    }

    fn parse(value: &Value) -> ParseResult<Self> {
        let json = util::object(Some(value), "check")?;
        let name = util::string(json, "skill")?;
        let skill = name.to_ascii_lowercase();
        if !SKILLS.contains(&skill.as_str()) {
            return Err(format!("check: unknown skill \"{name}\""));
        }
        let disadvantage_races = util::list(json, "disadvantage_races", |v| {
            let raw = v.as_str().ok_or("check: a race must be a string")?;
            let short = raw.rsplit(':').next().unwrap_or(raw);
            match DndRace::by_id(short) {
                Some(r) if r != DndRace::None => Ok(r),
                _ => Err(format!("check: unknown race \"{raw}\"")),
            }
        })?;
        Ok(Check {
            skill,
            dc: util::integer(json, "dc", 10, 1, 40)?,
            success: util::opt_string(json, "success")?,
            failure: util::opt_string(json, "failure")?,
            on_success: util::list(json, "on_success", Action::parse)?,
            on_failure: util::list(json, "on_failure", Action::parse)?,
            disadvantage_races,
        })
    }
}

/// When an option shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestState {
    /// On the quest now (the default when a quest is named).
    Active,
    /// Finished it at least once.
    Finished,
    /// Neither on it nor finished it.
    NotStarted,
    /// Could start it now (requirements met, not on it, not finished or off cooldown).
    Available,
}

impl QuestState {
    fn by_id(id: &str) -> Option<Self> {
        match id.to_ascii_lowercase().as_str() {
            "active" => Some(QuestState::Active),
            "finished" => Some(QuestState::Finished),
            "not_started" => Some(QuestState::NotStarted),
            "available" => Some(QuestState::Available),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Requires {
    pub quest: Option<String>,
    pub state: QuestState,
    /// 1-based stage the quest must be on; 0 for any.
    pub stage: i32,
    pub flags: Vec<String>,
    pub not_flags: Vec<String>,
    /// Faction id to the minimum tier.
    pub rep: Vec<(String, ReputationTier)>,
    /// Lower-case class id.
    pub class: Option<String>,
}

impl Default for Requires {
    fn default() -> Self {
        Requires {
            quest: None,
            state: QuestState::Active,
            stage: 0,
            flags: Vec::new(),
            not_flags: Vec::new(),
            rep: Vec::new(),
            class: None,
        }
    }
}

impl Requires {
    fn parse(value: Option<&Value>) -> ParseResult<Self> {
        let Some(value) = value else {
            return Ok(Requires::default());
        };
        let json = util::object(Some(value), "requires")?;
        let quest = match json.get("quest") {
            Some(_) => Some(util::id_field(json, "quest")?),
            None => None,
        };
        let mut state = QuestState::Active;
        if json.contains_key("state") {
            let name = util::string(json, "state")?;
            state = QuestState::by_id(&name)
                .ok_or_else(|| format!("requires.state: unknown state \"{name}\""))?;
        }
        let stage = util::integer(json, "stage", 0, 0, 100)?;
        let strings = |v: &Value| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "must be a string".to_owned())
        };
        let flags = util::list(json, "flags", strings)?;
        let not_flags = util::list(json, "not_flags", strings)?;
        if quest.is_none()
            && (stage > 0
                || !flags.is_empty()
                || !not_flags.is_empty()
                || json.contains_key("state"))
        {
            return Err("requires: stage, state and flags need a quest".into());
        }
        if (stage > 0 || !flags.is_empty()) && state != QuestState::Active {
            return Err("requires: stage and flags need state active".into());
        }
        let mut rep = Vec::new();
        if let Some(r) = json.get("rep") {
            for (faction, tier) in util::object(Some(r), "requires.rep")? {
                let faction = util::parse_id(faction, "requires.rep faction")?;
                rep.push((faction, tier_named(tier.as_str().unwrap_or_default())?));
            }
        }
        let class = match json.get("class") {
            Some(_) => Some(util::string(json, "class")?.to_ascii_lowercase()),
            None => None,
        };
        Ok(Requires {
            quest,
            state,
            stage,
            flags,
            not_flags,
            rep,
            class,
        })
    }
}

fn tier_named(name: &str) -> ParseResult<ReputationTier> {
    ReputationTier::by_id(name).ok_or_else(|| format!("unknown tier \"{name}\""))
}

fn parse_options(
    json: &Map<String, Value>,
    field: &str,
    key_prefix: &str,
) -> ParseResult<Vec<DialogueOption>> {
    let Some(raw) = json.get(field) else {
        return Ok(Vec::new());
    };
    let raw = raw
        .as_array()
        .ok_or_else(|| format!("field \"{field}\" must be a list"))?;
    raw.iter()
        .enumerate()
        .map(|(i, v)| {
            DialogueOption::parse(&format!("{key_prefix}#{i}"), v)
                .map_err(|e| format!("{field}[{i}]: {e}"))
        })
        .collect()
}

/// One file, before merging by role.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub role: String,
    pub speaker: Option<Text>,
    pub greetings: Vec<(String, Text)>,
    pub topics: Vec<DialogueOption>,
    /// In file order.
    pub nodes: Vec<(String, Node)>,
}

impl Part {
    pub fn parse(file: &str, json: &Map<String, Value>) -> ParseResult<Self> {
        let role = qm::role(json, "role")?;
        let mut greetings = Vec::new();
        match json.get("greeting") {
            Some(Value::Object(map)) => {
                for (key, value) in map {
                    if key != "default" {
                        tier_named(key)?;
                    }
                    greetings.push((
                        key.clone(),
                        util::json_text(Some(value), &format!("greeting.{key}"))?,
                    ));
                }
            }
            Some(other) => greetings.push((
                "default".to_owned(),
                util::json_text(Some(other), "greeting")?,
            )),
            None => {}
        }
        let topics = parse_options(json, "topics", &format!("{file}/{HUB}"))?;
        let mut nodes = Vec::new();
        if let Some(n) = json.get("nodes") {
            for (id, value) in util::object(Some(n), "nodes")? {
                if id == HUB {
                    return Err(format!(
                        "nodes: \"{HUB}\" is the first page; add to it with topics"
                    ));
                }
                nodes.push((
                    id.clone(),
                    Node::parse(file, id, value).map_err(|e| format!("nodes.{id}: {e}"))?,
                ));
            }
        }
        Ok(Part {
            role,
            speaker: util::opt_json_text(json, "speaker")?,
            greetings,
            topics,
            nodes,
        })
    }
}

/// Parses every file (`id`, bytes) and merges them by role in id order: the first speaker wins,
/// greetings first file wins per tier, topics are appended, nodes are added and a duplicate node id
/// keeps the first (logged). A file with a bad field is logged and skipped.
pub fn load(files: &[(String, Vec<u8>)]) -> BTreeMap<String, Dialogue> {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut parts = Vec::new();
    for (id, bytes) in sorted {
        match util::parse_object(bytes).and_then(|json| Part::parse(id, &json)) {
            Ok(part) => parts.push((id.clone(), part)),
            Err(e) => util::log_warn("Dialogue", format!("Skipping dialogue {id}: {e}")),
        }
    }
    let merged = merge(parts);
    util::log_info(
        "Dialogue",
        format!("Loaded dialogue for {} roles", merged.len()),
    );
    merged
}

/// Merges parsed parts (already in id order) by role.
pub fn merge(parts: Vec<(String, Part)>) -> BTreeMap<String, Dialogue> {
    let mut out: BTreeMap<String, Dialogue> = BTreeMap::new();
    for (file, part) in parts {
        let d = out.entry(part.role.clone()).or_insert_with(|| Dialogue {
            role: part.role.clone(),
            speaker: None,
            greetings: Vec::new(),
            topics: Vec::new(),
            nodes: BTreeMap::new(),
        });
        if d.speaker.is_none() {
            d.speaker = part.speaker;
        }
        for (tier, text) in part.greetings {
            if !d.greetings.iter().any(|(k, _)| *k == tier) {
                d.greetings.push((tier, text));
            }
        }
        d.topics.extend(part.topics);
        for (id, node) in part.nodes {
            match d.nodes.entry(id) {
                std::collections::btree_map::Entry::Occupied(e) => {
                    util::log_warn(
                        "Dialogue",
                        format!(
                            "{file}: node \"{}\" of role {} is already defined; keeping the first",
                            e.key(),
                            part.role
                        ),
                    );
                }
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(node);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::serde_json;

    fn part(file: &str, json: &str) -> ParseResult<Part> {
        let value: Value = serde_json::from_str(json).unwrap();
        Part::parse(file, value.as_object().unwrap())
    }

    #[test]
    fn parses_options_and_keys() {
        let p = part(
            "dndclasses:innkeeper",
            r#"{"role": "innkeeper", "greeting": {"default": "hi", "friendly": "hey"},
                "topics": [{"text": "work", "goto": "work"},
                           {"id": "inn/advance", "text": "adv", "requires": {"quest": "dndclasses:goblin_menace/1"},
                            "check": {"skill": "Persuasion", "dc": 14, "success": "yes",
                                      "on_success": [{"type": "emeralds", "count": 3}],
                                      "disadvantage_races": ["dndclasses:dwarf"]}}],
                "nodes": {"work": {"text": "line", "options": [{"text": "back", "goto": "hub", "end": true}]}}}"#,
        )
        .unwrap();
        assert_eq!(p.topics[0].key, "dndclasses:innkeeper/hub#0");
        assert_eq!(p.topics[0].go.as_deref(), Some("work"));
        assert_eq!(p.topics[1].key, "inn/advance");
        let check = p.topics[1].check.as_ref().unwrap();
        assert_eq!((check.skill.as_str(), check.dc), ("persuasion", 14));
        assert_eq!(check.disadvantage_races, [DndRace::Dwarf]);
        assert_eq!(check.on_success.len(), 1);
        let (id, node) = &p.nodes[0];
        assert_eq!(id, "work");
        assert_eq!(node.lines.len(), 1);
        assert_eq!(node.options[0].key, "dndclasses:innkeeper/work#0");
        assert!(node.options[0].end);
    }

    #[test]
    fn rejects_bad_fields() {
        let err = |j: &str| part("f", j).unwrap_err();
        assert!(err(r#"{"role": "x", "topics": [{"text": "t", "actions": [{"type": "xp", "amount": 5}]}]}"#)
            .contains("requires.quest"));
        assert!(
            err(r#"{"role": "x", "topics": [{"text": "t", "requires": {"stage": 2}}]}"#)
                .contains("need a quest")
        );
        assert!(err(r#"{"role": "x", "topics": [{"text": "t", "requires": {"quest": "a:b", "state": "finished", "flags": ["f"]}}]}"#)
            .contains("state active"));
        assert!(
            err(r#"{"role": "x", "topics": [{"text": "t", "check": {"skill": "juggling"}}]}"#)
                .contains("unknown skill")
        );
        assert!(err(r#"{"role": "x", "greeting": {"grumpy": "g"}}"#).contains("unknown tier"));
        assert!(err(r#"{"role": "x", "nodes": {"hub": {"lines": []}}}"#).contains("first page"));
        assert!(err(r#"{"role": "x", "topics": [{"text": "t", "requires": {"quest": "a:b", "state": "later"}}]}"#)
            .contains("unknown state"));
        assert!(err(r#"{"role": "x", "topics": [{"text": "t", "check": {"skill": "insight", "disadvantage_races": ["none"]}}]}"#)
            .contains("unknown race"));
    }

    #[test]
    fn requires_defaults_and_rep() {
        let p = part(
            "f",
            r#"{"role": "x", "topics": [{"text": "t", "requires": {"quest": "dndclasses:q", "stage": 2,
                "flags": ["a"], "not_flags": ["b"], "rep": {"dndclasses:hobbits": "friendly"}, "class": "Rogue"}}]}"#,
        )
        .unwrap();
        let r = &p.topics[0].requires;
        assert_eq!(r.state, QuestState::Active);
        assert_eq!(r.stage, 2);
        assert_eq!(
            r.rep,
            [("dndclasses:hobbits".to_owned(), ReputationTier::Friendly)]
        );
        assert_eq!(r.class.as_deref(), Some("rogue"));
    }

    #[test]
    fn greeting_by_tier_falls_back_to_default() {
        let p = part(
            "f",
            r#"{"role": "x", "greeting": {"default": "d", "friendly": "f"}}"#,
        )
        .unwrap();
        let d = merge(vec![("f".into(), p)]).remove("x").unwrap();
        let plain = |t: Option<&Text>| t.map(Text::plain);
        assert_eq!(
            plain(d.greeting(ReputationTier::Friendly)),
            Some("f".into())
        );
        assert_eq!(plain(d.greeting(ReputationTier::Hostile)), Some("d".into()));
        let single = part("g", r#"{"role": "y", "greeting": "only"}"#).unwrap();
        let d = merge(vec![("g".into(), single)]).remove("y").unwrap();
        assert_eq!(
            plain(d.greeting(ReputationTier::Exalted)),
            Some("only".into())
        );
        let none = part("h", r#"{"role": "z"}"#).unwrap();
        assert!(
            merge(vec![("h".into(), none)])["z"]
                .greeting(ReputationTier::Neutral)
                .is_none()
        );
    }

    #[test]
    fn merges_by_role_first_wins() {
        let a = part(
            "a",
            r#"{"role": "inn", "speaker": "A", "greeting": {"default": "a"},
            "topics": [{"text": "ta"}], "nodes": {"n": {"text": "from a"}}}"#,
        )
        .unwrap();
        let b = part(
            "b",
            r#"{"role": "inn", "speaker": "B", "greeting": {"default": "b", "friendly": "bf"},
            "topics": [{"text": "tb"}], "nodes": {"n": {"text": "from b"}, "m": {"text": "m"}}}"#,
        )
        .unwrap();
        let d = merge(vec![("a".into(), a), ("b".into(), b)])
            .remove("inn")
            .unwrap();
        assert_eq!(d.speaker.as_ref().map(Text::plain), Some("A".into()));
        assert_eq!(d.greetings.len(), 2);
        assert_eq!(
            d.greeting(ReputationTier::Neutral).map(Text::plain),
            Some("a".into())
        );
        assert_eq!(d.topics.len(), 2);
        assert_eq!(d.nodes["n"].lines[0].plain(), "from a");
        assert!(d.nodes.contains_key("m"));
    }

    #[test]
    fn load_sorts_and_skips_bad_files() {
        let files = vec![
            (
                "dndclasses:b".to_owned(),
                br#"{"role": "inn", "speaker": "B"}"#.to_vec(),
            ),
            (
                "dndclasses:a".to_owned(),
                br#"{"role": "inn", "speaker": "A"}"#.to_vec(),
            ),
            (
                "dndclasses:bad".to_owned(),
                br#"{"role": "Bad Role"}"#.to_vec(),
            ),
        ];
        let loaded = load(&files);
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded["inn"].speaker.as_ref().map(Text::plain),
            Some("A".into())
        );
    }
}
