//! Quest files (Java `QuestDefinition`, `QuestStage`, `QuestObjective`, `QuestAction`,
//! `QuestJson` matchers). Parsing is pure: registry checks the Java made at load time (unknown
//! item or entity ids) happen when the world first uses them, since a data reload runs before the
//! host's registries can be asked.

use std::collections::BTreeMap;

use mod_api::Text;
use mod_api::serde_json::{Map, Value};

use super::util::{self, ParseResult, entity_name, item_name, short_name, split_id, tr, tr_or};
use crate::core::DndRace;
use crate::faction::ReputationTier;

pub const MAX_ACTIVE: usize = 8;
pub const MAX_OBJECTIVES: usize = 4;

/// An id or `#tag` for some registry (entity types, items, structures).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IdOrTag {
    Id(String),
    Tag(String),
}

impl IdOrTag {
    pub fn parse(value: &str, what: &str) -> ParseResult<Self> {
        match value.strip_prefix('#') {
            Some(tag) => Ok(IdOrTag::Tag(util::parse_id(tag, &format!("{what} tag"))?)),
            None => Ok(IdOrTag::Id(util::parse_id(value, what)?)),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            IdOrTag::Id(id) | IdOrTag::Tag(id) => id,
        }
    }

    pub fn is_tag(&self) -> bool {
        matches!(self, IdOrTag::Tag(_))
    }

    /// Whether `id` matches, asking `in_tag` for tag membership.
    pub fn matches(&self, id: &str, in_tag: impl FnOnce(&str) -> bool) -> bool {
        match self {
            IdOrTag::Id(own) => own == id,
            IdOrTag::Tag(tag) => in_tag(tag),
        }
    }

    fn tag_name(kind: &str, tag: &str) -> Text {
        let (ns, path) = split_id(tag);
        tr_or(
            format!("tag.{kind}.{ns}.{}", path.replace('/', ".")),
            short_name(tag),
            vec![],
        )
    }

    /// Entity display name: the type's name, or the tag's lang key falling back to its last word.
    pub fn entity_name(&self) -> Text {
        match self {
            IdOrTag::Id(id) => entity_name(id),
            IdOrTag::Tag(tag) => Self::tag_name("entity_type", tag),
        }
    }

    pub fn item_name(&self) -> Text {
        match self {
            IdOrTag::Id(id) => item_name(id),
            IdOrTag::Tag(tag) => Self::tag_name("item", tag),
        }
    }

    pub fn structure_name(&self) -> Text {
        let id = self.id();
        let (ns, path) = split_id(id);
        tr_or(
            format!("structure.{ns}.{}", path.replace('/', ".")),
            short_name(id),
            vec![],
        )
    }
}

impl std::fmt::Display for IdOrTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdOrTag::Id(id) => f.write_str(id),
            IdOrTag::Tag(tag) => write!(f, "#{tag}"),
        }
    }
}

/// "the Underdark" for `dndclasses:underdark` (lang key `dimension.<ns>.<path>`).
pub fn dimension_name(dimension: &str) -> Text {
    let (ns, path) = split_id(dimension);
    tr_or(
        format!("dimension.{ns}.{}", path.replace('/', ".")),
        short_name(dimension),
        vec![],
    )
}

pub fn role_name(role: &str) -> Text {
    tr_or(
        format!("quest.dndclasses.role.{role}"),
        role.replace('_', " "),
        vec![],
    )
}

pub fn skill_name(skill: &str) -> Text {
    tr_or(format!("skill.dndclasses.{skill}"), skill, vec![])
}

/// An item that drops from matching kills for quest participants only.
#[derive(Clone, Debug, PartialEq)]
pub struct QuestDrop {
    pub item: String,
    pub chance: f64,
    pub max: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ObjectiveKind {
    Kill {
        entity: IdOrTag,
        count: i32,
        within: Option<IdOrTag>,
        drop: Option<QuestDrop>,
    },
    /// Exactly one of the two is set.
    Visit {
        structure: Option<IdOrTag>,
        dimension: Option<String>,
    },
    Talk {
        role: String,
    },
    Collect {
        item: IdOrTag,
        count: i32,
        consume: bool,
    },
    Deliver {
        item: IdOrTag,
        count: i32,
        role: String,
    },
    Check {
        skill: String,
        dc: i32,
    },
    Defend {
        settlement: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Objective {
    pub kind: ObjectiveKind,
    pub text: Option<Text>,
}

impl Objective {
    pub fn count(&self) -> i32 {
        match &self.kind {
            ObjectiveKind::Kill { count, .. }
            | ObjectiveKind::Collect { count, .. }
            | ObjectiveKind::Deliver { count, .. } => *count,
            _ => 1,
        }
    }

    /// The generated description, used when the file gives no `text`.
    pub fn describe(&self) -> Text {
        match &self.kind {
            ObjectiveKind::Kill {
                entity,
                within: Some(s),
                ..
            } => tr(
                "quest.dndclasses.objective.kill_within",
                vec![entity.entity_name(), s.structure_name()],
            ),
            ObjectiveKind::Kill { entity, .. } => tr(
                "quest.dndclasses.objective.kill",
                vec![entity.entity_name()],
            ),
            ObjectiveKind::Visit {
                structure: Some(s), ..
            } => tr("quest.dndclasses.objective.visit", vec![s.structure_name()]),
            ObjectiveKind::Visit { dimension, .. } => tr(
                "quest.dndclasses.objective.visit_dimension",
                vec![dimension_name(
                    dimension.as_deref().unwrap_or("minecraft:overworld"),
                )],
            ),
            ObjectiveKind::Talk { role } => {
                tr("quest.dndclasses.objective.talk", vec![role_name(role)])
            }
            ObjectiveKind::Collect { item, .. } => {
                tr("quest.dndclasses.objective.collect", vec![item.item_name()])
            }
            ObjectiveKind::Deliver { item, role, .. } => tr(
                "quest.dndclasses.objective.deliver",
                vec![item.item_name(), role_name(role)],
            ),
            ObjectiveKind::Check { skill, dc } => tr(
                "quest.dndclasses.objective.check",
                vec![skill_name(skill), Text::literal(dc.to_string())],
            ),
            ObjectiveKind::Defend { settlement } => tr(
                "quest.dndclasses.objective.defend",
                vec![tr_or(
                    format!("raid.dndclasses.goblin.place.{settlement}"),
                    settlement.clone(),
                    vec![],
                )],
            ),
        }
    }

    pub fn description(&self) -> Text {
        self.text.clone().unwrap_or_else(|| self.describe())
    }

    pub fn parse(value: &Value) -> ParseResult<Self> {
        let json = util::object(Some(value), "objective")?;
        let ty = util::string(json, "type")?;
        let text = util::opt_json_text(json, "text")?;
        let kind = match ty.as_str() {
            "kill" => ObjectiveKind::Kill {
                entity: IdOrTag::parse(&util::string(json, "entity")?, "entity")?,
                count: util::integer(json, "count", 1, 1, 10000)?,
                within: match util::opt_string(json, "within_structure")? {
                    Some(s) => Some(IdOrTag::parse(&s, "structure")?),
                    None => None,
                },
                drop: match json.get("quest_drop") {
                    Some(v) => {
                        let d = util::object(Some(v), "quest_drop")?;
                        Some(QuestDrop {
                            item: util::id_field(d, "item")?,
                            chance: util::number(d, "chance", 1.0, 0.0, 1.0)?,
                            max: util::integer(d, "max", 0, 0, 10000)?,
                        })
                    }
                    None => None,
                },
            },
            "visit" => {
                if json.contains_key("structure") == json.contains_key("dimension") {
                    return Err("visit needs either \"structure\" or \"dimension\"".into());
                }
                if json.contains_key("dimension") {
                    ObjectiveKind::Visit {
                        structure: None,
                        dimension: Some(util::id_field(json, "dimension")?),
                    }
                } else {
                    ObjectiveKind::Visit {
                        structure: Some(IdOrTag::parse(
                            &util::string(json, "structure")?,
                            "structure",
                        )?),
                        dimension: None,
                    }
                }
            }
            "talk" => ObjectiveKind::Talk {
                role: role(json, "role")?,
            },
            "collect" => ObjectiveKind::Collect {
                item: IdOrTag::parse(&util::string(json, "item")?, "item")?,
                count: util::integer(json, "count", 1, 1, 10000)?,
                consume: util::boolean(json, "consume", true)?,
            },
            "deliver" => ObjectiveKind::Deliver {
                item: IdOrTag::parse(&util::string(json, "item")?, "item")?,
                count: util::integer(json, "count", 1, 1, 10000)?,
                role: role(json, "role")?,
            },
            "check" => ObjectiveKind::Check {
                skill: util::string(json, "skill")?,
                dc: util::integer(json, "dc", 10, 1, 40)?,
            },
            "defend" => ObjectiveKind::Defend {
                settlement: util::string(json, "settlement")?,
            },
            other => return Err(format!("unknown objective type \"{other}\"")),
        };
        Ok(Objective { kind, text })
    }
}

/// A role name: lowercase letters, digits and `_` (command tag `dndclasses.role.<role>`).
pub fn role(json: &Map<String, Value>, key: &str) -> ParseResult<String> {
    let r = util::string(json, key)?;
    if r.is_empty() || !r.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_')) {
        return Err(format!(
            "role \"{r}\" must be lowercase letters, digits and _"
        ));
    }
    Ok(r)
}

pub const RARITIES: [&str; 5] = ["common", "uncommon", "rare", "very_rare", "legendary"];

/// Something a quest does: on accept, when a stage completes, or as the final reward.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Give {
        item: String,
        count: i32,
        nbt: Option<String>,
    },
    Loot {
        table: String,
    },
    MagicItem {
        rarity: String,
    },
    Emeralds {
        count: i32,
    },
    Xp {
        amount: i32,
    },
    ClassXp {
        amount: i32,
    },
    Rep {
        deltas: Vec<(String, i32)>,
        race: Option<DndRace>,
    },
    Reveal {
        structure: IdOrTag,
        radius: i32,
        fallback: Option<Text>,
        dimension: Option<String>,
    },
    Narrate {
        text: Text,
    },
    StartQuest {
        quest: String,
    },
    SetFlag {
        flag: String,
    },
    CompleteStage {
        stage: i32,
    },
    Advancement {
        advancement: String,
    },
}

impl Action {
    /// Per-instance actions run once for the whole quest instance; the rest per hero.
    pub fn per_instance(&self) -> bool {
        matches!(
            self,
            Action::StartQuest { .. } | Action::SetFlag { .. } | Action::CompleteStage { .. }
        )
    }

    pub fn parse(value: &Value) -> ParseResult<Self> {
        let json = util::object(Some(value), "action")?;
        let ty = util::string(json, "type")?;
        Ok(match ty.as_str() {
            "give" => Action::Give {
                item: util::id_field(json, "item")?,
                count: util::integer(json, "count", 1, 1, 64)?,
                nbt: util::opt_string(json, "nbt")?,
            },
            "loot" => Action::Loot {
                table: util::id_field(json, "table")?,
            },
            "magic_item" => {
                let rarity = util::string(json, "rarity")?;
                if !RARITIES.contains(&rarity.as_str()) {
                    return Err(format!("unknown rarity \"{rarity}\""));
                }
                Action::MagicItem { rarity }
            }
            "emeralds" => Action::Emeralds {
                count: util::integer(json, "count", 1, 1, 64 * 36)?,
            },
            "xp" => Action::Xp {
                amount: util::integer(json, "amount", 0, 0, 100000)?,
            },
            "class_xp" => Action::ClassXp {
                amount: util::integer(json, "amount", 0, 0, 100000)?,
            },
            "rep" => {
                let factions = util::object(json.get("factions"), "rep \"factions\"")?;
                let mut deltas = Vec::new();
                for (key, v) in factions {
                    let mut wrapper = Map::new();
                    wrapper.insert("v".into(), v.clone());
                    deltas.push((
                        util::parse_id(key, "rep faction")?,
                        util::integer(&wrapper, "v", 0, -2000, 2000)?,
                    ));
                }
                let race = match util::opt_string(json, "race")? {
                    Some(name) => {
                        let short = name.split_once(':').map_or(name.as_str(), |(_, p)| p);
                        match DndRace::by_id(short) {
                            Some(r) if r != DndRace::None => Some(r),
                            _ => return Err(format!("rep: unknown race \"{name}\"")),
                        }
                    }
                    None => None,
                };
                Action::Rep { deltas, race }
            }
            "reveal" => Action::Reveal {
                structure: IdOrTag::parse(&util::string(json, "structure")?, "structure")?,
                radius: util::integer(json, "radius", 100, 1, 300)?,
                fallback: util::opt_json_text(json, "fallback")?,
                dimension: if json.contains_key("dimension") {
                    Some(util::id_field(json, "dimension")?)
                } else {
                    None
                },
            },
            "narrate" => Action::Narrate {
                text: util::json_text(json.get("text"), "text")?,
            },
            "start_quest" => Action::StartQuest {
                quest: util::id_field(json, "quest")?,
            },
            "set_flag" => Action::SetFlag {
                flag: util::string(json, "flag")?,
            },
            "complete_stage" => Action::CompleteStage {
                stage: util::integer(json, "stage", 0, 0, 64)?,
            },
            "advancement" => Action::Advancement {
                advancement: util::id_field(json, "advancement")?,
            },
            other => return Err(format!("unknown action type \"{other}\"")),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub title: Option<Text>,
    pub text: Text,
    pub objectives: Vec<Objective>,
    pub on_complete: Vec<Action>,
}

impl Stage {
    fn parse(value: &Value) -> ParseResult<Self> {
        let json = util::object(Some(value), "stage")?;
        let objectives = util::list(json, "objectives", Objective::parse)?;
        if objectives.is_empty() || objectives.len() > MAX_OBJECTIVES {
            return Err(format!("a stage needs 1 to {MAX_OBJECTIVES} objectives"));
        }
        Ok(Stage {
            title: util::opt_json_text(json, "title")?,
            text: util::json_text(json.get("text"), "text")?,
            objectives,
            on_complete: util::list(json, "on_complete", Action::parse)?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Requirements {
    pub quests: Vec<String>,
    pub any_quests: Vec<String>,
    pub rep: BTreeMap<String, ReputationTier>,
}

impl Requirements {
    fn parse(value: Option<&Value>) -> ParseResult<Self> {
        let Some(value) = value else {
            return Ok(Requirements::default());
        };
        let json = util::object(Some(value), "requires")?;
        let ids = |v: &Value, what: &str| -> ParseResult<String> {
            util::parse_id(
                v.as_str()
                    .ok_or_else(|| format!("{what} must be a string"))?,
                what,
            )
        };
        let quests = util::list(json, "quests", |v| ids(v, "required quest"))?;
        let any_quests = util::list(json, "any_quests", |v| ids(v, "any_quests entry"))?;
        let mut rep = BTreeMap::new();
        if let Some(r) = json.get("rep") {
            for (faction, tier) in util::object(Some(r), "requires.rep")? {
                let name = tier.as_str().unwrap_or_default();
                let tier = ReputationTier::by_id(name)
                    .ok_or_else(|| format!("requires.rep: unknown tier \"{name}\""))?;
                rep.insert(util::parse_id(faction, "requires.rep faction")?, tier);
            }
        }
        Ok(Requirements {
            quests,
            any_quests,
            rep,
        })
    }
}

/// A quest from `data/<ns>/quests/<path>.json`; its id is `<ns>:<path>`.
#[derive(Clone, Debug, PartialEq)]
pub struct QuestDefinition {
    pub id: String,
    pub title: Text,
    pub description: Option<Text>,
    pub chain: String,
    pub giver: Option<String>,
    pub requires: Requirements,
    /// Days before a repeatable quest can be taken again; -1 if not repeatable.
    pub cooldown_days: i32,
    pub rumour_weight: i32,
    pub on_accept: Vec<Action>,
    pub stages: Vec<Stage>,
    pub rewards: Vec<Action>,
}

impl QuestDefinition {
    pub fn repeatable(&self) -> bool {
        self.cooldown_days >= 0
    }

    pub fn stage(&self, index: usize) -> &Stage {
        &self.stages[index.min(self.stages.len() - 1)]
    }

    pub fn parse(id: &str, json: &Map<String, Value>) -> ParseResult<Self> {
        let title = util::json_text(json.get("title"), "title")?;
        let description = util::opt_json_text(json, "description")?;
        let (ns, path) = split_id(id);
        let folder = path.rsplit_once('/').map_or(path, |(f, _)| f);
        let chain = if json.contains_key("chain") {
            util::id_field(json, "chain")?
        } else {
            format!("{ns}:{folder}")
        };
        let giver = if json.contains_key("giver") {
            Some(role(json, "giver")?)
        } else {
            None
        };
        let cooldown_days = match json.get("repeatable") {
            Some(v) => util::integer(
                util::object(Some(v), "repeatable")?,
                "cooldown_days",
                0,
                0,
                3650,
            )?,
            None => -1,
        };
        let stages = util::list(json, "stages", Stage::parse)?;
        if stages.is_empty() {
            return Err("a quest needs at least one stage".into());
        }
        Ok(QuestDefinition {
            id: id.to_owned(),
            title,
            description,
            chain,
            giver,
            requires: Requirements::parse(json.get("requires"))?,
            cooldown_days,
            rumour_weight: util::integer(json, "rumour_weight", 0, 0, 1000)?,
            on_accept: util::list(json, "on_accept", Action::parse)?,
            stages,
            rewards: util::list(json, "rewards", Action::parse)?,
        })
    }
}

/// The rewards summary ("5 emeralds, 30 XP, 50 class XP"), Java `QuestCommand.describe`.
pub fn describe_rewards(actions: &[Action]) -> Text {
    let mut parts: Vec<Text> = Vec::new();
    for action in actions {
        let part = match action {
            Action::Emeralds { count } => tr(
                "quest.dndclasses.reward.emeralds",
                vec![Text::literal(count.to_string())],
            ),
            Action::Xp { amount } => tr(
                "quest.dndclasses.reward.xp",
                vec![Text::literal(amount.to_string())],
            ),
            Action::ClassXp { amount } => tr(
                "quest.dndclasses.reward.class_xp",
                vec![Text::literal(amount.to_string())],
            ),
            Action::MagicItem { rarity } => tr(
                "quest.dndclasses.reward.magic_item",
                vec![tr_or(
                    format!("quest.dndclasses.rarity.{rarity}"),
                    rarity.replace('_', " "),
                    vec![],
                )],
            ),
            Action::Give { item, count, .. } => {
                if *count > 1 {
                    Text::literal(format!("{count} ")).append(item_name(item))
                } else {
                    item_name(item)
                }
            }
            Action::Loot { .. } => tr("quest.dndclasses.reward.loot", vec![]),
            Action::Rep { deltas, race } => {
                let mut t = util::empty();
                for (i, (faction, delta)) in deltas.iter().enumerate() {
                    if i > 0 {
                        t = t.append(Text::literal(", "));
                    }
                    t = t
                        .append(Text::literal(format!("{} ", util::signed(*delta))))
                        .append(crate::faction::faction_name(faction));
                }
                if let Some(race) = race {
                    t = t.append(Text::literal(" ")).append(tr(
                        "quest.dndclasses.reward.race_only",
                        vec![tr(format!("race.dndclasses.{}", race.id()), vec![])],
                    ));
                }
                t
            }
            _ => continue,
        };
        parts.push(part);
    }
    let mut out = util::empty();
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            out = out.append(Text::literal(", "));
        }
        out = out.append(p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::serde_json::json;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn parses_sample_quest() {
        let q = QuestDefinition::parse(
            "dndclasses:goblin_menace/1",
            &obj(json!({
                "title": "quest.t",
                "giver": "innkeeper",
                "requires": {"quests": ["dndclasses:a/1"], "rep": {"dndclasses:hobbits": "friendly"}},
                "stages": [{"text": "s", "objectives": [
                    {"type": "kill", "entity": "#dndclasses:goblins", "count": 6,
                     "quest_drop": {"item": "minecraft:bone", "chance": 0.25, "max": 3}},
                    {"type": "visit", "dimension": "dndclasses:underdark"}
                ], "on_complete": [{"type": "rep", "factions": {"dndclasses:hobbits": 20}, "race": "elf"}]}],
                "rewards": [{"type": "emeralds", "count": 5}, {"type": "complete_stage", "stage": 2}]
            })),
        )
        .unwrap();
        assert_eq!(q.chain, "dndclasses:goblin_menace");
        assert_eq!(q.cooldown_days, -1);
        assert_eq!(q.stages[0].objectives[0].count(), 6);
        assert_eq!(
            q.requires.rep.get("dndclasses:hobbits"),
            Some(&ReputationTier::Friendly)
        );
        assert!(q.rewards[1].per_instance());
        assert!(matches!(
            q.stages[0].on_complete[0],
            Action::Rep {
                race: Some(DndRace::Elf),
                ..
            }
        ));
    }

    #[test]
    fn rejects_bad_files() {
        let bad = |v: Value| QuestDefinition::parse("a:b", &obj(v)).unwrap_err();
        assert!(bad(json!({"title": "t", "stages": []})).contains("at least one stage"));
        assert!(
            bad(json!({"title": "t", "stages": [{"text": "s", "objectives": [{"type": "fly"}]}]}))
                .contains("stages[0]: objectives[0]: unknown objective type")
        );
        assert!(
            bad(
                json!({"title": "t", "stages": [{"text": "s", "objectives": [{"type": "visit"}]}]})
            )
            .contains("either")
        );
        assert!(bad(json!({"title": "t", "giver": "Bad Role", "stages": []})).contains("role"));
    }

    #[test]
    fn id_or_tag() {
        let t = IdOrTag::parse("#dndclasses:goblins", "entity").unwrap();
        assert!(t.is_tag());
        assert_eq!(t.to_string(), "#dndclasses:goblins");
        assert!(t.matches("dndclasses:goblin", |tag| tag == "dndclasses:goblins"));
        let i = IdOrTag::parse("zombie", "entity").unwrap();
        assert!(i.matches("minecraft:zombie", |_| false));
    }
}
