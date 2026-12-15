//! Factions loaded from `data/<ns>/factions/<id>.json` (Java `Faction`, `ReputationTier`,
//! `FactionIds`). Everything a faction does is in its file.

use std::collections::BTreeMap;

use mod_api::Text;
use mod_api::serde_json::{Map, Value};

use crate::quest::util::{self, Color, ParseResult, TextExt, tr};

pub const MIN: i32 = -1000;
pub const MAX: i32 = 1000;

/// The six standings, from Hostile to Exalted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReputationTier {
    Hostile,
    Unfriendly,
    Neutral,
    Friendly,
    Honored,
    Exalted,
}

impl ReputationTier {
    pub const ALL: [ReputationTier; 6] = [
        ReputationTier::Hostile,
        ReputationTier::Unfriendly,
        ReputationTier::Neutral,
        ReputationTier::Friendly,
        ReputationTier::Honored,
        ReputationTier::Exalted,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ReputationTier::Hostile => "hostile",
            ReputationTier::Unfriendly => "unfriendly",
            ReputationTier::Neutral => "neutral",
            ReputationTier::Friendly => "friendly",
            ReputationTier::Honored => "honored",
            ReputationTier::Exalted => "exalted",
        }
    }

    pub fn min(self) -> i32 {
        match self {
            ReputationTier::Hostile => -1000,
            ReputationTier::Unfriendly => -499,
            ReputationTier::Neutral => -99,
            ReputationTier::Friendly => 100,
            ReputationTier::Honored => 400,
            ReputationTier::Exalted => 750,
        }
    }

    pub fn max(self) -> i32 {
        match self {
            ReputationTier::Hostile => -500,
            ReputationTier::Unfriendly => -100,
            ReputationTier::Neutral => 99,
            ReputationTier::Friendly => 399,
            ReputationTier::Honored => 749,
            ReputationTier::Exalted => 1000,
        }
    }

    pub fn color(self) -> Color {
        match self {
            ReputationTier::Hostile => Color::DarkRed,
            ReputationTier::Unfriendly => Color::Red,
            ReputationTier::Neutral => Color::Gray,
            ReputationTier::Friendly => Color::Green,
            ReputationTier::Honored => Color::Aqua,
            ReputationTier::Exalted => Color::Gold,
        }
    }

    pub fn of(value: i32) -> Self {
        Self::ALL
            .into_iter()
            .find(|t| value <= ReputationTier::max(*t))
            .unwrap_or(ReputationTier::Exalted)
    }

    pub fn by_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    pub fn at_least(self, other: ReputationTier) -> bool {
        self >= other
    }

    pub fn display_name(self) -> Text {
        tr(format!("faction.dndclasses.tier.{}", self.id()), vec![]).color(self.color())
    }
}

/// An entity type, entity type tag (`#ns:path`) or command tag (`@tag`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Matcher {
    Type(String),
    Tag(String),
    CommandTag(String),
}

/// What a matcher needs to know about an entity: its type, its command tags and type-tag
/// membership (asked of the host's merged tags).
pub trait EntityFacts {
    fn kind(&self) -> &str;
    fn has_command_tag(&self, tag: &str) -> bool;
    fn type_in_tag(&self, tag: &str) -> bool;
}

/// Entity facts for a bare type (no command tags), e.g. a raider kind.
pub struct TypeOnly<'a, F: Fn(&str) -> bool> {
    pub kind: &'a str,
    pub in_tag: F,
}

impl<F: Fn(&str) -> bool> EntityFacts for TypeOnly<'_, F> {
    fn kind(&self) -> &str {
        self.kind
    }
    fn has_command_tag(&self, _: &str) -> bool {
        false
    }
    fn type_in_tag(&self, tag: &str) -> bool {
        (self.in_tag)(tag)
    }
}

impl Matcher {
    pub fn parse(text: &str) -> ParseResult<Self> {
        if let Some(tag) = text.strip_prefix('@') {
            if tag.is_empty() {
                return Err("empty command tag".into());
            }
            return Ok(Matcher::CommandTag(tag.to_owned()));
        }
        if let Some(tag) = text.strip_prefix('#') {
            return Ok(Matcher::Tag(util::parse_id(tag, "tag")?));
        }
        Ok(Matcher::Type(util::parse_id(text, "entity type")?))
    }

    /// Whether every entity of a type matches (command tags never do).
    pub fn matches_type(&self, kind: &str, in_tag: impl Fn(&str) -> bool) -> bool {
        match self {
            Matcher::CommandTag(_) => false,
            Matcher::Tag(tag) => in_tag(tag),
            Matcher::Type(t) => t == kind,
        }
    }

    pub fn matches(&self, entity: &dyn EntityFacts) -> bool {
        match self {
            Matcher::CommandTag(tag) => entity.has_command_tag(tag),
            Matcher::Tag(tag) => entity.type_in_tag(tag),
            Matcher::Type(t) => t == entity.kind(),
        }
    }

    fn pass(&self) -> u8 {
        match self {
            Matcher::CommandTag(_) => 0,
            Matcher::Type(_) => 1,
            Matcher::Tag(_) => 2,
        }
    }
}

/// Command tags first (a king is still a dwarf), then exact types, then type tags.
pub fn lookup<V: Copy>(map: &[(Matcher, V)], entity: &dyn EntityFacts) -> Option<V> {
    for pass in 0..3 {
        for (m, v) in map {
            if m.pass() == pass && m.matches(entity) {
                return Some(*v);
            }
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub struct Faction {
    pub id: String,
    /// A translation key.
    pub name: String,
    pub color: u32,
    pub members: Matcher,
    /// A structure id or `#tag`.
    pub settlements: Option<String>,
    pub start: i32,
    pub start_by_race: BTreeMap<String, i32>,
    pub rivals: Vec<(String, f64)>,
    pub decay_per_day: i32,
    pub hit_member: i32,
    pub kill_member: i32,
    pub kill_member_overrides: Vec<(Matcher, i32)>,
    pub betrayal: i32,
    pub enemy_kills: Vec<(String, i32)>,
    pub enemy_kill_overrides: Vec<(Matcher, i32)>,
    pub kill_cap: i32,
    pub raid_won: i32,
    pub raid_defeated: i32,
    pub raid_lost: i32,
    pub bounty_minor: i32,
    pub bounty_major: i32,
    pub trade: i32,
    pub trade_cap: i32,
    pub theft_witnessed: i32,
    pub monster_kills: Vec<(Matcher, i32)>,
    pub monster_kill_overrides: Vec<(Matcher, i32)>,
}

const FIELDS: [&str; 24] = [
    "name",
    "color",
    "members",
    "settlements",
    "start",
    "start_by_race",
    "rivals",
    "decay_per_day",
    "hit_member",
    "kill_member",
    "kill_member_overrides",
    "betrayal",
    "enemy_kills",
    "enemy_kill_overrides",
    "kill_cap",
    "raid_won",
    "raid_defeated",
    "raid_lost",
    "bounties",
    "trade",
    "trade_cap",
    "theft_witnessed",
    "monster_kills",
    "monster_kill_overrides",
];

fn number(json: &Map<String, Value>, key: &str) -> ParseResult<f64> {
    json.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("\"{key}\" must be a number"))
}

fn integer(json: &Map<String, Value>, key: &str, fallback: i32) -> ParseResult<i32> {
    if !json.contains_key(key) {
        return Ok(fallback);
    }
    let v = number(json, key)?;
    if v != v.round() || v.abs() > 100000.0 {
        return Err(format!("\"{key}\" must be a whole number"));
    }
    Ok(v as i32)
}

fn non_negative(json: &Map<String, Value>, key: &str) -> ParseResult<i32> {
    let v = integer(json, key, 0)?;
    if v < 0 {
        return Err(format!("\"{key}\" can't be negative"));
    }
    Ok(v)
}

fn sub_object<'a>(
    json: &'a Map<String, Value>,
    key: &str,
) -> ParseResult<Option<&'a Map<String, Value>>> {
    match json.get(key) {
        None => Ok(None),
        Some(Value::Object(o)) => Ok(Some(o)),
        Some(_) => Err(format!("\"{key}\" must be an object")),
    }
}

fn id_map(json: &Map<String, Value>, key: &str) -> ParseResult<Vec<(String, i32)>> {
    let mut out = Vec::new();
    if let Some(o) = sub_object(json, key)? {
        for k in o.keys() {
            out.push((util::parse_id(k, "id")?, integer(o, k, 0)?));
        }
    }
    Ok(out)
}

fn matcher_map(json: &Map<String, Value>, key: &str) -> ParseResult<Vec<(Matcher, i32)>> {
    let mut out = Vec::new();
    if let Some(o) = sub_object(json, key)? {
        for k in o.keys() {
            out.push((Matcher::parse(k)?, integer(o, k, 0)?));
        }
    }
    Ok(out)
}

fn string(json: &Map<String, Value>, key: &str) -> ParseResult<Option<String>> {
    match json.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("\"{key}\" must be a string")),
    }
}

impl Faction {
    pub fn display_name(&self) -> Text {
        tr(self.name.clone(), vec![]).rgb(self.color)
    }

    pub fn is_member(&self, entity: &dyn EntityFacts) -> bool {
        self.members.matches(entity)
    }

    /// What killing one of ours costs: an override or the plain kill penalty.
    pub fn kill_penalty(&self, entity: &dyn EntityFacts) -> i32 {
        lookup(&self.kill_member_overrides, entity).unwrap_or(self.kill_member)
    }

    pub fn parse(id: &str, json: &Map<String, Value>) -> ParseResult<Self> {
        for key in json.keys() {
            if !FIELDS.contains(&key.as_str()) {
                return Err(format!("unknown field \"{key}\""));
            }
        }
        let (ns, path) = util::split_id(id);
        let name = string(json, "name")?
            .unwrap_or_else(|| format!("faction.{ns}.{}", path.replace('/', ".")));
        let color_text = string(json, "color")?.unwrap_or_else(|| "#AAAAAA".into());
        let color = color_text
            .strip_prefix('#')
            .filter(|h| h.len() == 6)
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .ok_or_else(|| format!("\"color\" must look like #RRGGBB, got {color_text}"))?;
        let members = Matcher::parse(&string(json, "members")?.ok_or("missing \"members\"")?)?;
        let settlements = match string(json, "settlements")? {
            Some(s) => {
                let bare = s.strip_prefix('#').unwrap_or(&s);
                util::parse_id(bare, "settlements")?;
                Some(s)
            }
            None => None,
        };
        let (mut minor, mut major) = (0, 0);
        if let Some(b) = sub_object(json, "bounties")? {
            for k in b.keys() {
                let v = integer(b, k, 0)?;
                match k.as_str() {
                    "minor" => minor = v,
                    "major" => major = v,
                    other => return Err(format!("unknown bounty tier \"{other}\"")),
                }
            }
        }
        let mut rivals = Vec::new();
        if let Some(r) = sub_object(json, "rivals")? {
            for k in r.keys() {
                let f = number(r, k)?;
                if !(-1.0..=0.0).contains(&f) {
                    return Err(format!("rival factor for {k} must be between -1 and 0"));
                }
                rivals.push((util::parse_id(k, "rival")?, f));
            }
        }
        Ok(Faction {
            id: id.to_owned(),
            name,
            color,
            members,
            settlements,
            start: integer(json, "start", 0)?.clamp(MIN, MAX),
            start_by_race: id_map(json, "start_by_race")?.into_iter().collect(),
            rivals,
            decay_per_day: non_negative(json, "decay_per_day")?,
            hit_member: integer(json, "hit_member", 0)?,
            kill_member: integer(json, "kill_member", 0)?,
            kill_member_overrides: matcher_map(json, "kill_member_overrides")?,
            betrayal: integer(json, "betrayal", 0)?,
            enemy_kills: id_map(json, "enemy_kills")?,
            enemy_kill_overrides: matcher_map(json, "enemy_kill_overrides")?,
            kill_cap: non_negative(json, "kill_cap")?,
            raid_won: integer(json, "raid_won", 0)?,
            raid_defeated: integer(json, "raid_defeated", 0)?,
            raid_lost: integer(json, "raid_lost", 0)?,
            bounty_minor: minor,
            bounty_major: major,
            trade: integer(json, "trade", 0)?,
            trade_cap: non_negative(json, "trade_cap")?,
            theft_witnessed: integer(json, "theft_witnessed", 0)?,
            monster_kills: matcher_map(json, "monster_kills")?,
            monster_kill_overrides: matcher_map(json, "monster_kill_overrides")?,
        })
    }
}

/// The ids of the built-in factions, for code that names one.
pub mod ids {
    pub const HOBBITS: &str = "dndclasses:hobbits";
    pub const MOUNTAIN_DWARVES: &str = "dndclasses:mountain_dwarves";
    pub const SYLVAN_COURT: &str = "dndclasses:sylvan_court";
    pub const DRAGONSWORN: &str = "dndclasses:dragonsworn";
    pub const BLOODTUSK_HORDE: &str = "dndclasses:bloodtusk_horde";
    pub const BRIMSTONE_COVENANT: &str = "dndclasses:brimstone_covenant";
    pub const TINKERS_GUILD: &str = "dndclasses:tinkers_guild";
    pub const GOBLINS: &str = "dndclasses:goblins";
    pub const KOBOLDS: &str = "dndclasses:kobolds";
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::serde_json::json;

    #[test]
    fn tiers() {
        assert_eq!(ReputationTier::of(-1000), ReputationTier::Hostile);
        assert_eq!(ReputationTier::of(-500), ReputationTier::Hostile);
        assert_eq!(ReputationTier::of(-499), ReputationTier::Unfriendly);
        assert_eq!(ReputationTier::of(99), ReputationTier::Neutral);
        assert_eq!(ReputationTier::of(100), ReputationTier::Friendly);
        assert_eq!(ReputationTier::of(750), ReputationTier::Exalted);
        assert!(ReputationTier::Honored.at_least(ReputationTier::Friendly));
    }

    #[test]
    fn parses_hobbits() {
        let f = Faction::parse(
            "dndclasses:hobbits",
            json!({
              "name": "faction.dndclasses.hobbits", "color": "#7FBF4F",
              "members": "#dndclasses:faction/hobbits", "settlements": "#dndclasses:faction/hobbits",
              "start_by_race": {"dndclasses:halfling": 150}, "rivals": {"dndclasses:goblins": -0.5},
              "kill_member_overrides": {"dndclasses:innkeeper": -300}, "bounties": {"minor": 8, "major": 20}
            })
            .as_object()
            .unwrap(),
        )
        .unwrap();
        assert_eq!(f.color, 0x7FBF4F);
        assert_eq!(f.start_by_race.get("dndclasses:halfling"), Some(&150));
        assert_eq!(f.bounty_major, 20);
        assert!(
            Faction::parse(
                "a:b",
                json!({"members": "x", "oops": 1}).as_object().unwrap()
            )
            .is_err()
        );
        assert!(Faction::parse("a:b", json!({"color": "#AAAAAA"}).as_object().unwrap()).is_err());
    }

    struct E(
        &'static str,
        &'static [&'static str],
        &'static [&'static str],
    );
    impl EntityFacts for E {
        fn kind(&self) -> &str {
            self.0
        }
        fn has_command_tag(&self, t: &str) -> bool {
            self.1.contains(&t)
        }
        fn type_in_tag(&self, t: &str) -> bool {
            self.2.contains(&t)
        }
    }

    #[test]
    fn lookup_prefers_command_tags_then_types() {
        let map = vec![
            (Matcher::Tag("dndclasses:dwarves".into()), 1),
            (Matcher::Type("dndclasses:dwarf".into()), 2),
            (Matcher::CommandTag("dndclasses.role.dwarf_king".into()), 3),
        ];
        let king = E(
            "dndclasses:dwarf",
            &["dndclasses.role.dwarf_king"],
            &["dndclasses:dwarves"],
        );
        assert_eq!(lookup(&map, &king), Some(3));
        let dwarf = E("dndclasses:dwarf", &[], &["dndclasses:dwarves"]);
        assert_eq!(lookup(&map, &dwarf), Some(2));
        let other = E("dndclasses:x", &[], &["dndclasses:dwarves"]);
        assert_eq!(lookup(&map, &other), Some(1));
    }
}
