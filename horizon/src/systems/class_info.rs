//! Pros, cons, special, party role and subclasses of each class (Java `ClassInfo`), and each race's
//! text, ability bonuses and stat modifiers (Java `RaceInfo`), from `class_info.json` and
//! `race_info.json`. Both sides read them (picker, guidebook, intro chat), so they are compiled in.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use mod_api::serde_json::{self, Value};

use crate::core::{DndClass, DndRace};

// TODO(merge): assets — switch to `../../data/dndclasses/*.json` once horizon/data/ lands; the
// Java resources stay in the branch until the port is done, so they are the source for now.
const CLASS_INFO_JSON: &str =
    include_str!("../../../src/main/resources/data/dndclasses/class_info.json");
const RACE_INFO_JSON: &str =
    include_str!("../../../src/main/resources/data/dndclasses/race_info.json");

/// A class's job in a party (Java `PartyRole`), in the Java order (icon strip order).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartyRole {
    Tank,
    Healer,
    Damage,
    Support,
    Utility,
}

impl PartyRole {
    pub const ALL: [PartyRole; 5] = [
        PartyRole::Tank,
        PartyRole::Healer,
        PartyRole::Damage,
        PartyRole::Support,
        PartyRole::Utility,
    ];
    /// Role icons in `textures/gui/roles.png`: 7x7 each, 8 pixels apart.
    pub const ICON_TEXTURE: &'static str = "dndclasses:textures/gui/roles.png";
    pub const ICON_SIZE: i32 = 7;
    pub const ICON_STRIDE: i32 = 8;

    /// RGB, no alpha.
    pub fn color(self) -> u32 {
        match self {
            PartyRole::Tank => 0x5B8DEF,
            PartyRole::Healer => 0x55D17A,
            PartyRole::Damage => 0xE85D4A,
            PartyRole::Support => 0xE8C14A,
            PartyRole::Utility => 0xB07CE8,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            PartyRole::Tank => "tank",
            PartyRole::Healer => "healer",
            PartyRole::Damage => "damage",
            PartyRole::Support => "support",
            PartyRole::Utility => "utility",
        }
    }

    pub fn by_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|r| r.id().eq_ignore_ascii_case(id))
    }

    pub fn translation_key(self) -> String {
        format!("role.dndclasses.{}", self.id())
    }

    pub fn icon_u(self) -> i32 {
        self as i32 * Self::ICON_STRIDE
    }
}

/// A subclass's text; its rules (which nodes it locks) are in `progression::tree`.
#[derive(Clone, Debug, PartialEq)]
pub struct SubclassInfo {
    /// "barbarian.berserker"
    pub id: String,
    /// "Path of the Berserker"
    pub name: String,
    /// "Berserker Barbarian"
    pub title: String,
    pub flavour: String,
    pub feature_name: String,
    pub feature_description: String,
    /// False while the feature is only described.
    pub feature_ready: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClassInfo {
    pub id: DndClass,
    pub name: String,
    pub pros: Vec<String>,
    pub cons: Vec<String>,
    pub special: Vec<String>,
    pub special_on_key: bool,
    pub role: PartyRole,
    pub secondary_role: PartyRole,
    pub role_blurb: String,
    pub obstacles: Vec<String>,
    pub subclass_term: String,
    pub subclasses: Vec<SubclassInfo>,
    /// Starting ability scores by short key ("STR" -> 15). The d20 package interprets them
    /// (Java `ClassAbilities.parse`).
    pub abilities: BTreeMap<String, i32>,
    pub saves: Vec<String>,
    pub skills: Vec<String>,
    pub expertise: Vec<String>,
}

/// Attribute modifiers a race adds on top of the class (Java `RaceInfo.Stats`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RaceStats {
    /// Fraction of base movement speed.
    pub speed: f64,
    /// Health points.
    pub max_health: f64,
    pub knockback_resistance: f64,
    /// Blocks.
    pub attack_range: f64,
}

impl RaceStats {
    /// "Speed -8%", "Max health +1 heart"; empty when nothing changes.
    pub fn describe(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.speed != 0.0 {
            lines.push(format!("Speed {}%", signed((self.speed * 100.0).round())));
        }
        if self.max_health != 0.0 {
            let hearts = self.max_health / 2.0;
            let unit = if hearts.abs() == 1.0 {
                " heart"
            } else {
                " hearts"
            };
            lines.push(format!("Max health {}{unit}", signed(hearts)));
        }
        if self.knockback_resistance != 0.0 {
            lines.push(format!(
                "Knockback resistance {}%",
                signed((self.knockback_resistance * 100.0).round())
            ));
        }
        if self.attack_range != 0.0 {
            lines.push(format!("Attack reach {} blocks", signed(self.attack_range)));
        }
        lines
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RaceInfo {
    pub id: DndRace,
    pub name: String,
    pub icon: String,
    pub summary: String,
    /// In file order, short ability keys.
    pub ability_bonuses: Vec<(String, i32)>,
    pub size: String,
    pub scale: f64,
    pub hitbox_width: f64,
    pub model_width: f64,
    pub stats: RaceStats,
    pub traits: Vec<String>,
}

pub const ABILITY_KEYS: [&str; 6] = ["STR", "DEX", "CON", "INT", "WIS", "CHA"];

impl RaceInfo {
    /// "DEX +2, WIS +1", or "+1 to all six".
    pub fn ability_text(&self) -> String {
        if self.ability_bonuses.len() == ABILITY_KEYS.len() {
            let first = self.ability_bonuses[0].1;
            if self.ability_bonuses.iter().all(|(_, n)| *n == first) {
                return format!("{} to all six", signed(f64::from(first)));
            }
        }
        self.ability_bonuses
            .iter()
            .map(|(a, n)| format!("{a} {}", signed(f64::from(*n))))
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn traits_for_game(&self) -> Vec<String> {
        self.traits.iter().map(|t| for_game(t)).collect()
    }
}

/// A Dragonborn's draconic ancestry (Java `DragonAncestry`); every other race has `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DragonAncestry {
    #[default]
    None,
    Ember,
    Frost,
    Storm,
}

impl DragonAncestry {
    pub const ALL: [DragonAncestry; 4] = [
        DragonAncestry::None,
        DragonAncestry::Ember,
        DragonAncestry::Frost,
        DragonAncestry::Storm,
    ];

    pub fn value(self) -> i32 {
        self as i32
    }

    pub fn from_value(value: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.value() == value)
    }

    pub fn display_name(self) -> &'static str {
        match self {
            DragonAncestry::None => "None",
            DragonAncestry::Ember => "Ember",
            DragonAncestry::Frost => "Frost",
            DragonAncestry::Storm => "Storm",
        }
    }

    /// The breath and resistance element, for text.
    pub fn element(self) -> &'static str {
        match self {
            DragonAncestry::None => "none",
            DragonAncestry::Ember => "fire",
            DragonAncestry::Frost => "frost",
            DragonAncestry::Storm => "lightning",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            DragonAncestry::None => "none",
            DragonAncestry::Ember => "ember",
            DragonAncestry::Frost => "frost",
            DragonAncestry::Storm => "storm",
        }
    }

    pub fn by_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|a| a.id().eq_ignore_ascii_case(id))
    }
}

/// Every class in README order (the file's order).
pub fn classes() -> &'static [ClassInfo] {
    static ALL: OnceLock<Vec<ClassInfo>> = OnceLock::new();
    ALL.get_or_init(|| parse_classes(CLASS_INFO_JSON))
}

/// Info for a class, or `None` for `DndClass::None`.
pub fn class(class: DndClass) -> Option<&'static ClassInfo> {
    classes().iter().find(|c| c.id == class)
}

/// A subclass's text by id ("barbarian.berserker").
pub fn subclass(id: &str) -> Option<&'static SubclassInfo> {
    classes()
        .iter()
        .flat_map(|c| c.subclasses.iter())
        .find(|s| s.id == id)
}

/// Every race in picker order.
pub fn races() -> &'static [RaceInfo] {
    static ALL: OnceLock<Vec<RaceInfo>> = OnceLock::new();
    ALL.get_or_init(|| parse_races(RACE_INFO_JSON))
}

pub fn race(race: DndRace) -> Option<&'static RaceInfo> {
    races().iter().find(|r| r.id == race)
}

/// The race name with its ancestry, e.g. "Dragonborn (Frost)" (Java `RaceLifecycle.displayName`).
pub fn race_display_name(info: &RaceInfo, ancestry: DragonAncestry) -> String {
    if ancestry == DragonAncestry::None {
        info.name.clone()
    } else {
        format!("{} ({})", info.name, ancestry.display_name())
    }
}

/// Drops markdown emphasis and any "(done)" marker, for in-game text.
pub fn for_game(text: &str) -> String {
    text.replace(" (done)", "")
        .replace("(done)", "")
        .replace('*', "")
        .trim()
        .to_owned()
}

pub fn join_for_game(points: &[String]) -> String {
    points
        .iter()
        .map(|p| for_game(p))
        .collect::<Vec<_>>()
        .join(". ")
        + "."
}

fn signed(v: f64) -> String {
    let s = if v == v.round() {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    };
    if v > 0.0 { format!("+{s}") } else { s }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn str_of(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_classes(json: &str) -> Vec<ClassInfo> {
    let root: Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(e) => {
            crate::systems::log::error!("Couldn't load class info: {e}");
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for e in root
        .get("classes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = str_of(e, "id").and_then(|id| DndClass::by_id(&id)) else {
            crate::systems::log::error!("class_info.json: unknown class {:?}", e.get("id"));
            continue;
        };
        let subclasses = e
            .get("subclasses")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|sub| {
                let feature = for_game(&str_of(sub, "feature").unwrap_or_default());
                let (feature_name, feature_description) = match feature.find(": ") {
                    Some(colon) => (
                        feature[..colon].to_owned(),
                        capitalize(&feature[colon + 2..]),
                    ),
                    None => (feature.clone(), String::new()),
                };
                SubclassInfo {
                    id: str_of(sub, "id").unwrap_or_default(),
                    name: str_of(sub, "name").unwrap_or_default(),
                    title: str_of(sub, "title").unwrap_or_default(),
                    flavour: str_of(sub, "flavour").unwrap_or_default(),
                    feature_name,
                    feature_description,
                    feature_ready: sub
                        .get("featureReady")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                }
            })
            .collect();
        let abilities = e
            .get("abilities")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_i64()? as i32)))
                    .collect()
            })
            .unwrap_or_default();
        let role = |key: &str, default: PartyRole| {
            str_of(e, key)
                .and_then(|r| PartyRole::by_id(&r))
                .unwrap_or(default)
        };
        out.push(ClassInfo {
            id,
            name: str_of(e, "name").unwrap_or_default(),
            pros: strings(e, "pros"),
            cons: strings(e, "cons"),
            special: strings(e, "special"),
            special_on_key: e
                .get("specialOnKey")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            role: role("role", PartyRole::Damage),
            secondary_role: role("secondaryRole", PartyRole::Utility),
            role_blurb: str_of(e, "roleBlurb").unwrap_or_default(),
            obstacles: strings(e, "obstacles"),
            subclass_term: str_of(e, "subclassTerm").unwrap_or_else(|| "subclass".to_owned()),
            subclasses,
            abilities,
            saves: strings(e, "saves"),
            skills: strings(e, "skills"),
            expertise: strings(e, "expertise"),
        });
    }
    out
}

fn parse_races(json: &str) -> Vec<RaceInfo> {
    let root: Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(e) => {
            crate::systems::log::error!("Couldn't load race info: {e}");
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for e in root
        .get("races")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = str_of(e, "id").and_then(|id| DndRace::by_id(&id.replace('_', ""))) else {
            crate::systems::log::error!("race_info.json: unknown race {:?}", e.get("id"));
            continue;
        };
        let mut ability_bonuses = Vec::new();
        if let Some(map) = e.get("abilityBonuses").and_then(Value::as_object) {
            for (ability, n) in map {
                if ABILITY_KEYS.contains(&ability.as_str()) {
                    ability_bonuses.push((ability.clone(), n.as_i64().unwrap_or(0) as i32));
                } else {
                    crate::systems::log::error!(
                        "race_info.json: {id:?} has unknown ability {ability}"
                    );
                }
            }
        }
        // serde_json's map is sorted unless preserve_order is on; keep sheet order instead.
        ability_bonuses.sort_by_key(|(a, _)| ABILITY_KEYS.iter().position(|k| k == a));
        let stats = e.get("stats").and_then(Value::as_object);
        let stat = |key: &str| {
            stats
                .and_then(|s| s.get(key))
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        };
        let scale = e.get("scale").and_then(Value::as_f64).unwrap_or(1.0);
        out.push(RaceInfo {
            id,
            name: str_of(e, "name").unwrap_or_default(),
            icon: str_of(e, "icon").unwrap_or_default(),
            summary: str_of(e, "summary").unwrap_or_default(),
            ability_bonuses,
            size: str_of(e, "size").unwrap_or_else(|| "Medium".to_owned()),
            scale,
            hitbox_width: e
                .get("hitboxWidth")
                .and_then(Value::as_f64)
                .unwrap_or(scale),
            model_width: e.get("modelWidth").and_then(Value::as_f64).unwrap_or(scale),
            stats: RaceStats {
                speed: stat("speed"),
                max_health: stat("maxHealth"),
                knockback_resistance: stat("knockbackResistance"),
                attack_range: stat("attackRange"),
            },
            traits: strings(e, "traits"),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_class_and_race_loads() {
        for c in DndClass::ALL.iter().filter(|c| **c != DndClass::None) {
            let info = class(*c).unwrap_or_else(|| panic!("no class info for {c:?}"));
            assert!(!info.name.is_empty());
        }
        for r in DndRace::ALL.iter().filter(|r| **r != DndRace::None) {
            assert!(race(*r).is_some(), "no race info for {r:?}");
        }
        let barbarian = class(DndClass::Barbarian).unwrap();
        assert_eq!(barbarian.role, PartyRole::Tank);
        assert_eq!(barbarian.abilities.get("STR"), Some(&15));
        let berserker = subclass("barbarian.berserker").unwrap();
        assert_eq!(berserker.feature_name, "Frenzy");
        assert!(berserker.feature_description.starts_with("While Rage"));
    }

    #[test]
    fn race_text() {
        assert_eq!(
            race(DndRace::Human).unwrap().ability_text(),
            "+1 to all six"
        );
        assert_eq!(race(DndRace::Elf).unwrap().ability_text(), "DEX +2, WIS +1");
        assert_eq!(
            RaceStats {
                speed: 0.05,
                max_health: 2.0,
                ..Default::default()
            }
            .describe(),
            vec!["Speed +5%".to_owned(), "Max health +1 heart".to_owned()]
        );
    }

    #[test]
    fn for_game_strips_markdown() {
        assert_eq!(for_game("**Rage** (done): x"), "Rage: x");
        assert_eq!(join_for_game(&["a".into(), "**b**".into()]), "a. b.");
    }
}
