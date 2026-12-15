//! Ability scores, proficiency and skills (Java `classes/Abilities/`: `Skill`, `Proficiency`, `RollQuery`,
//! `RollFilter`, `Contribution`, `CharacterSheet`, `ClassAbilities`). Pure data and rules; the per-player
//! registry, cache and sync live in `d20::sheet`.

use std::sync::Arc;

use mod_api::{Compound, Host};

use crate::core::{Ability, DndClass};

use super::dice::{Advantage, RollKind};
use super::nbt;

/// Index of an ability in sheet order (Java ordinal).
pub fn idx(a: Ability) -> usize {
    match a {
        Ability::Str => 0,
        Ability::Dex => 1,
        Ability::Con => 2,
        Ability::Int => 3,
        Ability::Wis => 4,
        Ability::Cha => 5,
    }
}

/// 5e modifier: floor((score - 10) / 2).
pub fn modifier(score: i32) -> i32 {
    (score - 10).div_euclid(2)
}

/// Proficiency bonus by class level: +2 at 0-4, +3 at 5-8, +4 at 9-10.
pub fn proficiency_bonus(level: i32) -> i32 {
    if level >= 9 {
        4
    } else if level >= 5 {
        3
    } else {
        2
    }
}

/// Parses "dex", "DEX" or "dexterity" (any prefix longer than 3 of the full name).
pub fn ability_by_id(text: &str) -> Option<Ability> {
    let upper = text.to_ascii_uppercase();
    Ability::ALL
        .into_iter()
        .find(|a| a.short_key() == upper || upper.len() > 3 && full_name(*a).starts_with(&upper))
}

fn full_name(a: Ability) -> &'static str {
    match a {
        Ability::Str => "STRENGTH",
        Ability::Dex => "DEXTERITY",
        Ability::Con => "CONSTITUTION",
        Ability::Int => "INTELLIGENCE",
        Ability::Wis => "WISDOM",
        Ability::Cha => "CHARISMA",
    }
}

/// "ability.dndclasses.dex.save": the "DEX save" style label.
pub fn save_translation_key(a: Ability) -> String {
    format!("{}.save", a.translation_key())
}

pub fn short_translation_key(a: Ability) -> String {
    format!("{}.short", a.translation_key())
}

macro_rules! skills {
    ($($v:ident = $id:literal => $ab:ident),+ $(,)?) => {
        /// Every skill and tool proficiency a check can use, each with its ability (Java `Skill`).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Skill { $($v),+ }

        impl Skill {
            pub const ALL: &'static [Skill] = &[$(Skill::$v),+];

            pub fn ability(self) -> Ability {
                match self { $(Skill::$v => Ability::$ab),+ }
            }

            /// "thieves_tools" (commands, data).
            pub fn id(self) -> &'static str {
                match self { $(Skill::$v => $id),+ }
            }
        }
    };
}

skills!(
    Acrobatics = "acrobatics" => Dex,
    AnimalHandling = "animal_handling" => Wis,
    Arcana = "arcana" => Int,
    Athletics = "athletics" => Str,
    Deception = "deception" => Cha,
    History = "history" => Int,
    Insight = "insight" => Wis,
    Intimidation = "intimidation" => Cha,
    Investigation = "investigation" => Int,
    Medicine = "medicine" => Wis,
    Nature = "nature" => Int,
    Perception = "perception" => Wis,
    Performance = "performance" => Cha,
    Persuasion = "persuasion" => Cha,
    Religion = "religion" => Int,
    SleightOfHand = "sleight_of_hand" => Dex,
    Stealth = "stealth" => Dex,
    Survival = "survival" => Wis,
    ThievesTools = "thieves_tools" => Dex,
    TinkersTools = "tinkers_tools" => Int,
    AlchemistsSupplies = "alchemists_supplies" => Int,
);

impl Skill {
    pub fn index(self) -> usize {
        Skill::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn translation_key(self) -> String {
        format!("skill.dndclasses.{}", self.id())
    }

    /// Parses "stealth" or "STEALTH".
    pub fn by_id(text: &str) -> Option<Skill> {
        Skill::ALL
            .iter()
            .copied()
            .find(|s| s.id().eq_ignore_ascii_case(text))
    }

    /// The Java enum name ("THIEVES_TOOLS"), used in breakdown targets.
    pub fn upper(self) -> String {
        self.id().to_ascii_uppercase()
    }
}

/// How much of the proficiency bonus a save or skill adds. Higher levels win when sources overlap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Proficiency {
    #[default]
    None,
    /// Half, rounded down (the Bard's Jack of All Trades).
    Half,
    Proficient,
    /// Double (Rogue and Bard signature skills).
    Expertise,
}

impl Proficiency {
    pub fn bonus(self, proficiency_bonus: i32) -> i32 {
        match self {
            Proficiency::None => 0,
            Proficiency::Half => proficiency_bonus / 2,
            Proficiency::Proficient => proficiency_bonus,
            Proficiency::Expertise => proficiency_bonus * 2,
        }
    }

    /// Sheet marker: ● proficient, ◆ expertise, ½ half.
    pub fn symbol(self) -> &'static str {
        match self {
            Proficiency::None => "",
            Proficiency::Half => "½",
            Proficiency::Proficient => "●",
            Proficiency::Expertise => "◆",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Proficiency::None => "none",
            Proficiency::Half => "half",
            Proficiency::Proficient => "proficient",
            Proficiency::Expertise => "expertise",
        }
    }

    fn ordinal(self) -> i32 {
        self as i32
    }

    fn from_ordinal(n: i32) -> Proficiency {
        match n {
            1 => Proficiency::Half,
            2 => Proficiency::Proficient,
            3 => Proficiency::Expertise,
            _ => Proficiency::None,
        }
    }
}

/// Tag of the query `CharacterSheet::passive` uses.
pub const PASSIVE_TAG: &str = "passive";

/// Describes a roll about to be made, so sheet filters can decide whether their advantage applies. Tags are
/// free-form caller keywords: "poison", "obstacle", "trap", "fear", "grapple", "condition", ...
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RollQuery {
    pub kind: RollKind,
    pub ability: Option<Ability>,
    pub skill: Option<Skill>,
    pub tags: Vec<String>,
}

impl RollQuery {
    pub fn check(skill: Skill, tags: &[&str]) -> RollQuery {
        RollQuery {
            kind: RollKind::Check,
            ability: Some(skill.ability()),
            skill: Some(skill),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    pub fn ability_check(ability: Ability, tags: &[&str]) -> RollQuery {
        RollQuery {
            kind: RollKind::Check,
            ability: Some(ability),
            skill: None,
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    pub fn save(ability: Ability, tags: &[&str]) -> RollQuery {
        RollQuery {
            kind: RollKind::Save,
            ability: Some(ability),
            skill: None,
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }
}

/// A live test a filter makes at roll time (Danger Sense: not while blinded). Gets the host, read-only.
pub type LiveFilter = Arc<dyn Fn(&dyn Host, &RollQuery) -> bool + Send + Sync>;

/// Which rolls an advantage or disadvantage applies to (Java `RollFilter`). Combine with `and` / `or`.
#[derive(Clone)]
pub enum RollFilter {
    Any,
    Kind(RollKind),
    /// Checks with this skill.
    Check(Skill),
    /// Saving throws with this ability.
    Save(Ability),
    /// Checks and saves that use this ability (including its skills).
    Ability(Ability),
    Tag(String),
    /// No tags at all (the client's stand-ins for plain saves).
    Untagged,
    And(Box<RollFilter>, Box<RollFilter>),
    Or(Box<RollFilter>, Box<RollFilter>),
    Not(Box<RollFilter>),
    Live(LiveFilter),
}

impl std::fmt::Debug for RollFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RollFilter::Live(_) => f.write_str("Live(..)"),
            RollFilter::Any => f.write_str("Any"),
            RollFilter::Kind(k) => write!(f, "Kind({k:?})"),
            RollFilter::Check(s) => write!(f, "Check({s:?})"),
            RollFilter::Save(a) => write!(f, "Save({a:?})"),
            RollFilter::Ability(a) => write!(f, "Ability({a:?})"),
            RollFilter::Tag(t) => write!(f, "Tag({t})"),
            RollFilter::Untagged => f.write_str("Untagged"),
            RollFilter::And(a, b) => write!(f, "And({a:?}, {b:?})"),
            RollFilter::Or(a, b) => write!(f, "Or({a:?}, {b:?})"),
            RollFilter::Not(a) => write!(f, "Not({a:?})"),
        }
    }
}

impl RollFilter {
    pub fn all_saves() -> RollFilter {
        RollFilter::Kind(RollKind::Save)
    }

    pub fn tag(tag: &str) -> RollFilter {
        RollFilter::Tag(tag.to_string())
    }

    pub fn live(f: impl Fn(&dyn Host, &RollQuery) -> bool + Send + Sync + 'static) -> RollFilter {
        RollFilter::Live(Arc::new(f))
    }

    pub fn and(self, other: RollFilter) -> RollFilter {
        RollFilter::And(Box::new(self), Box::new(other))
    }

    pub fn or(self, other: RollFilter) -> RollFilter {
        RollFilter::Or(Box::new(self), Box::new(other))
    }

    pub fn negate(self) -> RollFilter {
        RollFilter::Not(Box::new(self))
    }

    /// Tests a query. `host` is None on paths with no host to hand (the client's copy); live filters then
    /// count as matching, as the Java sheet line does.
    pub fn test(&self, host: Option<&dyn Host>, q: &RollQuery) -> bool {
        match self {
            RollFilter::Any => true,
            RollFilter::Kind(k) => q.kind == *k,
            RollFilter::Check(s) => q.kind == RollKind::Check && q.skill == Some(*s),
            RollFilter::Save(a) => q.kind == RollKind::Save && q.ability == Some(*a),
            RollFilter::Ability(a) => {
                matches!(q.kind, RollKind::Check | RollKind::Save) && q.ability == Some(*a)
            }
            RollFilter::Tag(t) => q.has_tag(t),
            RollFilter::Untagged => q.tags.is_empty(),
            RollFilter::And(a, b) => a.test(host, q) && b.test(host, q),
            RollFilter::Or(a, b) => a.test(host, q) || b.test(host, q),
            RollFilter::Not(a) => !a.test(host, q),
            RollFilter::Live(f) => host.is_none_or(|h| f(h, q)),
        }
    }
}

/// One entry of the breakdown: who added what to which number ("STR", "save:DEX", "skill:STEALTH", ...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub source: String,
    pub target: String,
    pub detail: String,
}

/// An advantage (or disadvantage) and the rolls it applies to.
#[derive(Clone, Debug)]
pub struct AdvantageSource {
    pub filter: RollFilter,
    pub advantage: bool,
    pub description: String,
    pub source: String,
}

const ABILITIES: usize = 6;
const SKILLS: usize = 21;

/// Race and ability score improvements can't push a score past this.
pub const NATURAL_CAP: i32 = 20;
pub const MIN_SCORE: i32 = 1;
pub const MAX_SCORE: i32 = 30;

fn signed(n: i32) -> String {
    if n < 0 {
        n.to_string()
    } else {
        format!("+{n}")
    }
}

/// What the contributors add to a sheet, collected in registration order and turned into a `CharacterSheet`
/// by `build`. Every call takes a source text the breakdown shows.
#[derive(Clone, Debug)]
pub struct Contribution {
    base: [i32; ABILITIES],
    adds: [i32; ABILITIES],
    at_least: [i32; ABILITIES],
    shifts: [i32; ABILITIES],
    shift_floor: [i32; ABILITIES],
    shift_ceiling: [i32; ABILITIES],
    overrides: [i32; ABILITIES],
    save_flat: [i32; ABILITIES],
    check_flat: [i32; ABILITIES],
    skill_flat: [i32; SKILLS],
    save_prof: [Proficiency; ABILITIES],
    skill_prof: [Proficiency; SKILLS],
    check_prof_floor: Proficiency,
    advantages: Vec<AdvantageSource>,
    reroll_natural_ones: bool,
    crit_range: i32,
    lines: Vec<Line>,
}

impl Default for Contribution {
    fn default() -> Self {
        Contribution {
            base: [10; ABILITIES],
            adds: [0; ABILITIES],
            at_least: [0; ABILITIES],
            shifts: [0; ABILITIES],
            shift_floor: [MIN_SCORE; ABILITIES],
            shift_ceiling: [NATURAL_CAP; ABILITIES],
            overrides: [-1; ABILITIES],
            save_flat: [0; ABILITIES],
            check_flat: [0; ABILITIES],
            skill_flat: [0; SKILLS],
            save_prof: [Proficiency::None; ABILITIES],
            skill_prof: [Proficiency::None; SKILLS],
            check_prof_floor: Proficiency::None,
            advantages: Vec::new(),
            reroll_natural_ones: false,
            crit_range: 20,
            lines: Vec::new(),
        }
    }
}

impl Contribution {
    pub fn new() -> Self {
        Self::default()
    }

    fn line(&mut self, source: &str, target: impl Into<String>, detail: impl Into<String>) {
        self.lines.push(Line {
            source: source.into(),
            target: target.into(),
            detail: detail.into(),
        });
    }

    /// Sets the starting score (the class's array).
    pub fn base(&mut self, a: Ability, score: i32, source: &str) -> &mut Self {
        self.base[idx(a)] = score;
        self.line(source, a.short_key(), score.to_string());
        self
    }

    /// Adds to a score (race +2, an ability score improvement +1). Capped at `NATURAL_CAP` with the base.
    pub fn add(&mut self, a: Ability, amount: i32, source: &str) -> &mut Self {
        self.adds[idx(a)] += amount;
        self.line(source, a.short_key(), signed(amount));
        self
    }

    /// The score is at least this (Gauntlets of Ogre Power: STR 19). Not capped.
    pub fn set_at_least(&mut self, a: Ability, score: i32, source: &str) -> &mut Self {
        let i = idx(a);
        self.at_least[i] = self.at_least[i].max(score);
        self.line(source, a.short_key(), format!("at least {score}"));
        self
    }

    /// Shifts a score after the natural cap: a raise may pass `NATURAL_CAP` up to `ceiling`, a drop stops at
    /// `floor` (the Deck of Many Things). Shifts add up; the highest floor and ceiling count.
    pub fn shift(
        &mut self,
        a: Ability,
        amount: i32,
        floor: i32,
        ceiling: i32,
        source: &str,
    ) -> &mut Self {
        let i = idx(a);
        self.shifts[i] += amount;
        self.shift_floor[i] = self.shift_floor[i].max(floor);
        self.shift_ceiling[i] = self.shift_ceiling[i].max(MAX_SCORE.min(ceiling));
        self.line(source, a.short_key(), signed(amount));
        self
    }

    /// Replaces the score outright (admin testing). The last override wins.
    pub fn override_score(&mut self, a: Ability, score: i32, source: &str) -> &mut Self {
        self.overrides[idx(a)] = score;
        self.line(source, a.short_key(), format!("set to {score}"));
        self
    }

    /// Flat bonus to one save, or to every save when `ability` is None (Cloak of Protection +1).
    pub fn save_bonus(&mut self, ability: Option<Ability>, amount: i32, source: &str) -> &mut Self {
        match ability {
            Some(a) => self.save_flat[idx(a)] += amount,
            None => self.save_flat.iter_mut().for_each(|v| *v += amount),
        }
        let target = ability.map_or("save:ALL".to_string(), |a| {
            format!("save:{}", a.short_key())
        });
        self.line(source, target, signed(amount));
        self
    }

    /// Flat bonus to checks with one skill.
    pub fn skill_bonus(&mut self, skill: Skill, amount: i32, source: &str) -> &mut Self {
        self.skill_flat[skill.index()] += amount;
        self.line(source, format!("skill:{}", skill.upper()), signed(amount));
        self
    }

    /// Flat bonus to every check using an ability, or every check when None.
    pub fn check_bonus(
        &mut self,
        ability: Option<Ability>,
        amount: i32,
        source: &str,
    ) -> &mut Self {
        match ability {
            Some(a) => self.check_flat[idx(a)] += amount,
            None => self.check_flat.iter_mut().for_each(|v| *v += amount),
        }
        let target = ability.map_or("check:ALL".to_string(), |a| {
            format!("check:{}", a.short_key())
        });
        self.line(source, target, signed(amount));
        self
    }

    /// Proficiency in a skill. The best level from any source counts.
    pub fn proficiency(&mut self, skill: Skill, level: Proficiency, source: &str) -> &mut Self {
        let i = skill.index();
        self.skill_prof[i] = self.skill_prof[i].max(level);
        self.line(source, format!("skill:{}", skill.upper()), level.name());
        self
    }

    /// Proficiency in a saving throw.
    pub fn save_proficiency(&mut self, a: Ability, level: Proficiency, source: &str) -> &mut Self {
        let i = idx(a);
        self.save_prof[i] = self.save_prof[i].max(level);
        self.line(source, format!("save:{}", a.short_key()), level.name());
        self
    }

    /// At least this proficiency on every check (Jack of All Trades: Half).
    pub fn check_proficiency_floor(&mut self, level: Proficiency, source: &str) -> &mut Self {
        self.check_prof_floor = self.check_prof_floor.max(level);
        self.line(source, "check:ALL", format!("{} proficiency", level.name()));
        self
    }

    /// Advantage on matching rolls (Rage: STR saves).
    pub fn advantage(&mut self, filter: RollFilter, description: &str, source: &str) -> &mut Self {
        self.advantages.push(AdvantageSource {
            filter,
            advantage: true,
            description: description.into(),
            source: source.into(),
        });
        self.line(source, "adv", description);
        self
    }

    /// Disadvantage on matching rolls (heavy armour on Stealth, Poisoned).
    pub fn disadvantage(
        &mut self,
        filter: RollFilter,
        description: &str,
        source: &str,
    ) -> &mut Self {
        self.advantages.push(AdvantageSource {
            filter,
            advantage: false,
            description: description.into(),
            source: source.into(),
        });
        self.line(source, "dis", description);
        self
    }

    /// Reroll a natural 1 once on checks and saves (Halfling Lucky).
    pub fn reroll_natural_ones(&mut self, source: &str) -> &mut Self {
        self.reroll_natural_ones = true;
        self.line(source, "reroll", "reroll natural 1s");
        self
    }

    /// A feature outside the sheet's numbers (Evasion, Indomitable): a breakdown line only.
    pub fn feature(&mut self, description: &str, source: &str) -> &mut Self {
        self.line(source, "feature", description);
        self
    }

    /// Attacks crit on this natural or higher. The lowest from any source counts.
    pub fn crit_range(&mut self, lowest: i32, source: &str) -> &mut Self {
        self.crit_range = self.crit_range.min(lowest.max(2));
        self.line(source, "crit", format!("crit on {lowest}-20"));
        self
    }

    pub fn build(&self, class: DndClass, level: i32) -> CharacterSheet {
        let mut scores = [0; ABILITIES];
        for (i, out) in scores.iter_mut().enumerate() {
            let mut natural = self.base[i] + self.adds[i];
            if natural > NATURAL_CAP {
                natural = self.base[i].max(NATURAL_CAP);
            }
            if self.shifts[i] > 0 {
                natural = natural.max((natural + self.shifts[i]).min(self.shift_ceiling[i]));
            } else if self.shifts[i] < 0 {
                natural = natural.min((natural + self.shifts[i]).max(self.shift_floor[i]));
            }
            let mut score = natural.max(self.at_least[i]);
            if self.overrides[i] >= 0 {
                score = self.overrides[i];
            }
            *out = score.clamp(MIN_SCORE, MAX_SCORE);
        }
        CharacterSheet {
            class,
            level,
            scores,
            proficiency_bonus: proficiency_bonus(level),
            save_prof: self.save_prof,
            save_flat: self.save_flat,
            skill_prof: self.skill_prof,
            skill_flat: self.skill_flat,
            check_flat: self.check_flat,
            check_prof_floor: self.check_prof_floor,
            crit_range: self.crit_range,
            reroll_natural_ones: self.reroll_natural_ones,
            advantages: self.advantages.clone(),
            lines: self.lines.clone(),
        }
    }
}

/// A player's final ability scores, proficiencies and roll bonuses (Java `CharacterSheet`).
#[derive(Clone, Debug)]
pub struct CharacterSheet {
    pub class: DndClass,
    pub level: i32,
    pub scores: [i32; ABILITIES],
    pub proficiency_bonus: i32,
    pub save_prof: [Proficiency; ABILITIES],
    pub save_flat: [i32; ABILITIES],
    pub skill_prof: [Proficiency; SKILLS],
    pub skill_flat: [i32; SKILLS],
    pub check_flat: [i32; ABILITIES],
    pub check_prof_floor: Proficiency,
    pub crit_range: i32,
    pub reroll_natural_ones: bool,
    pub advantages: Vec<AdvantageSource>,
    pub lines: Vec<Line>,
}

impl Default for CharacterSheet {
    fn default() -> Self {
        CharacterSheet::classless()
    }
}

impl PartialEq for CharacterSheet {
    /// As the Java `equals`: advantage filters can't be compared, their lines can.
    fn eq(&self, o: &Self) -> bool {
        self.class == o.class
            && self.level == o.level
            && self.scores == o.scores
            && self.proficiency_bonus == o.proficiency_bonus
            && self.save_prof == o.save_prof
            && self.save_flat == o.save_flat
            && self.skill_prof == o.skill_prof
            && self.skill_flat == o.skill_flat
            && self.check_flat == o.check_flat
            && self.check_prof_floor == o.check_prof_floor
            && self.crit_range == o.crit_range
            && self.reroll_natural_ones == o.reroll_natural_ones
            && self.lines == o.lines
    }
}

impl CharacterSheet {
    /// Everything 10, no proficiencies, proficiency bonus +2.
    pub fn classless() -> CharacterSheet {
        Contribution::new().build(DndClass::None, 0)
    }

    pub fn score(&self, a: Ability) -> i32 {
        self.scores[idx(a)]
    }

    pub fn modifier(&self, a: Ability) -> i32 {
        modifier(self.score(a))
    }

    pub fn save_proficiency(&self, a: Ability) -> Proficiency {
        self.save_prof[idx(a)]
    }

    /// Saving throw bonus: modifier + proficiency + flat save bonuses.
    pub fn save(&self, a: Ability) -> i32 {
        self.modifier(a)
            + self.save_proficiency(a).bonus(self.proficiency_bonus)
            + self.save_flat[idx(a)]
    }

    /// Proficiency in a skill, including the check floor (Jack of All Trades).
    pub fn skill_proficiency(&self, s: Skill) -> Proficiency {
        self.skill_prof[s.index()].max(self.check_prof_floor)
    }

    /// Check bonus with a skill: ability modifier + proficiency + flat bonuses.
    pub fn check(&self, s: Skill) -> i32 {
        let a = s.ability();
        self.modifier(a)
            + self.skill_proficiency(s).bonus(self.proficiency_bonus)
            + self.skill_flat[s.index()]
            + self.check_flat[idx(a)]
    }

    /// Plain ability check (no skill): modifier + the check floor + flat check bonuses.
    pub fn ability_check(&self, a: Ability) -> i32 {
        self.modifier(a)
            + self.check_prof_floor.bonus(self.proficiency_bonus)
            + self.check_flat[idx(a)]
    }

    /// Advantage, disadvantage or neither for a roll, from the sheet's sources (they cancel out).
    pub fn advantage(&self, host: Option<&dyn Host>, q: &RollQuery) -> Advantage {
        let (mut adv, mut dis) = (0, 0);
        for s in &self.advantages {
            if s.filter.test(host, q) {
                if s.advantage { adv += 1 } else { dis += 1 }
            }
        }
        Advantage::resolve(adv, dis)
    }

    /// Passive score: 10 + check bonus, +5 with advantage, -5 with disadvantage.
    pub fn passive(&self, host: Option<&dyn Host>, s: Skill) -> i32 {
        let base = 10 + self.check(s);
        match self.advantage(host, &RollQuery::check(s, &[PASSIVE_TAG])) {
            Advantage::Advantage => base + 5,
            Advantage::Disadvantage => base - 5,
            Advantage::Normal => base,
        }
    }

    /// Melee attack bonus: the better of STR and DEX modifier, plus proficiency.
    pub fn attack_bonus(&self) -> i32 {
        self.modifier(Ability::Str).max(self.modifier(Ability::Dex)) + self.proficiency_bonus
    }

    /// Breakdown lines for one number.
    pub fn lines_for<'a>(&'a self, target: &'a str) -> impl Iterator<Item = &'a Line> + 'a {
        self.lines.iter().filter(move |l| l.target == target)
    }

    /// The score before items and overrides: base plus everything added (race, improvements), uncapped.
    /// Worked out from the breakdown lines, so it works on the client's copy too (Java `naturalScore`).
    pub fn natural_score(&self, a: Ability) -> i32 {
        let (mut base, mut adds) = (10, 0);
        for l in self.lines_for(a.short_key()) {
            let d = l.detail.as_str();
            if !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()) {
                base = d.parse().unwrap_or(base);
            } else if d.len() > 1
                && (d.starts_with('+') || d.starts_with('-'))
                && d[1..].bytes().all(|b| b.is_ascii_digit())
            {
                adds += d.parse::<i32>().unwrap_or(0);
            }
        }
        base + adds
    }

    /// Whether one more improvement would still raise the score.
    pub fn below_cap(&self, a: Ability) -> bool {
        self.natural_score(a) < NATURAL_CAP
    }

    /// The synced form. Advantage filters can't be sent, so it carries what they come to for each plain save
    /// and each passive check, and `decode` rebuilds stand-ins for just those (as the Java packet does).
    pub fn encode(&self, host: Option<&dyn Host>) -> Compound {
        let mut c = Compound::new();
        nbt::put_int(&mut c, "class", self.class.value());
        nbt::put_int(&mut c, "level", self.level);
        nbt::put_ints(&mut c, "scores", &self.scores);
        nbt::put_int(&mut c, "prof", self.proficiency_bonus);
        nbt::put_ints(
            &mut c,
            "saveProf",
            &self.save_prof.map(Proficiency::ordinal),
        );
        nbt::put_ints(&mut c, "saveFlat", &self.save_flat);
        nbt::put_ints(
            &mut c,
            "skillProf",
            &self.skill_prof.map(Proficiency::ordinal),
        );
        nbt::put_ints(&mut c, "skillFlat", &self.skill_flat);
        nbt::put_ints(&mut c, "checkFlat", &self.check_flat);
        nbt::put_int(&mut c, "floor", self.check_prof_floor.ordinal());
        nbt::put_int(&mut c, "crit", self.crit_range);
        nbt::put_bool(&mut c, "reroll", self.reroll_natural_ones);
        let lines: Vec<String> = self
            .lines
            .iter()
            .flat_map(|l| [l.source.clone(), l.target.clone(), l.detail.clone()])
            .collect();
        nbt::put_strings(&mut c, "lines", &lines);
        let saves: Vec<i32> = Ability::ALL
            .iter()
            .map(|a| self.advantage(host, &RollQuery::save(*a, &[])).ordinal())
            .collect();
        nbt::put_ints(&mut c, "saveAdv", &saves);
        let passives: Vec<i32> = Skill::ALL
            .iter()
            .map(|s| {
                self.advantage(host, &RollQuery::check(*s, &[PASSIVE_TAG]))
                    .ordinal()
            })
            .collect();
        nbt::put_ints(&mut c, "passiveAdv", &passives);
        c
    }

    pub fn decode(c: &Compound) -> CharacterSheet {
        fn arr<const N: usize>(v: Vec<i32>, default: i32) -> [i32; N] {
            let mut out = [default; N];
            for (o, x) in out.iter_mut().zip(v) {
                *o = x;
            }
            out
        }
        let mut sheet = CharacterSheet::classless();
        sheet.class = DndClass::from_value(nbt::int_or(c, "class", 0)).unwrap_or_default();
        sheet.level = nbt::int_or(c, "level", 0);
        sheet.scores = arr(nbt::ints(c, "scores"), 10);
        sheet.proficiency_bonus = nbt::int_or(c, "prof", 2);
        sheet.save_prof =
            arr::<ABILITIES>(nbt::ints(c, "saveProf"), 0).map(Proficiency::from_ordinal);
        sheet.save_flat = arr(nbt::ints(c, "saveFlat"), 0);
        sheet.skill_prof =
            arr::<SKILLS>(nbt::ints(c, "skillProf"), 0).map(Proficiency::from_ordinal);
        sheet.skill_flat = arr(nbt::ints(c, "skillFlat"), 0);
        sheet.check_flat = arr(nbt::ints(c, "checkFlat"), 0);
        sheet.check_prof_floor = Proficiency::from_ordinal(nbt::int_or(c, "floor", 0));
        sheet.crit_range = nbt::int_or(c, "crit", 20);
        sheet.reroll_natural_ones = nbt::bool_or(c, "reroll", false);
        sheet.lines = nbt::strings(c, "lines")
            .as_chunks::<3>()
            .0
            .iter()
            .map(|w| Line {
                source: w[0].clone(),
                target: w[1].clone(),
                detail: w[2].clone(),
            })
            .collect();
        let mut synced = |adv: Advantage, filter: RollFilter| {
            if adv != Advantage::Normal {
                sheet.advantages.push(AdvantageSource {
                    filter,
                    advantage: adv == Advantage::Advantage,
                    description: "synced".into(),
                    source: "server".into(),
                });
            }
        };
        for (a, n) in Ability::ALL.iter().zip(nbt::ints(c, "saveAdv")) {
            synced(
                Advantage::from_ordinal(n),
                RollFilter::Save(*a).and(RollFilter::Untagged),
            );
        }
        for (s, n) in Skill::ALL.iter().zip(nbt::ints(c, "passiveAdv")) {
            synced(
                Advantage::from_ordinal(n),
                RollFilter::Check(*s).and(RollFilter::tag(PASSIVE_TAG)),
            );
        }
        sheet
    }
}

/// A class's starting scores, save proficiencies, skills and expertise (Java `ClassAbilities`, from the
/// `abilities`, `saves`, `skills`, `expertise` fields of `data/dndclasses/class_info.json`; the table is
/// the same data, checked by the tests below as the Java `validateAll` checks it at startup).
#[derive(Clone, Copy, Debug)]
pub struct ClassAbilities {
    pub name: &'static str,
    /// STR, DEX, CON, INT, WIS, CHA.
    pub scores: [i32; 6],
    pub saves: &'static [Ability],
    pub skills: &'static [Skill],
    pub expertise: &'static [Skill],
}

/// The 5e standard array: every class's scores are a permutation of it.
pub const STANDARD_ARRAY: [i32; 6] = [15, 14, 13, 12, 10, 8];
pub const MAX_SAVES: usize = 2;

const NONE_ABILITIES: ClassAbilities = ClassAbilities {
    name: "",
    scores: [10; 6],
    saves: &[],
    skills: &[],
    expertise: &[],
};

impl ClassAbilities {
    pub fn of(class: DndClass) -> &'static ClassAbilities {
        use Ability::*;
        use Skill::*;
        macro_rules! c {
            ($name:literal, $s:expr, [$($sv:ident),*], [$($sk:ident),*], [$($ex:ident),*]) => {{
                const C: ClassAbilities = ClassAbilities { name: $name, scores: $s, saves: &[$($sv),*], skills: &[$($sk),*], expertise: &[$($ex),*] };
                &C
            }};
        }
        match class {
            DndClass::None => &NONE_ABILITIES,
            DndClass::Barbarian => c!(
                "Barbarian",
                [15, 13, 14, 8, 12, 10],
                [Str, Con],
                [Athletics, Survival, Intimidation],
                []
            ),
            DndClass::Bard => c!(
                "Bard",
                [8, 14, 12, 10, 13, 15],
                [Dex, Cha],
                [Persuasion, Performance, Insight, AnimalHandling],
                [Persuasion, Performance]
            ),
            DndClass::Cleric => c!(
                "Cleric",
                [13, 10, 14, 8, 15, 12],
                [Wis, Cha],
                [Insight, Medicine, Religion],
                []
            ),
            DndClass::Druid => c!(
                "Druid",
                [8, 13, 14, 12, 15, 10],
                [Int, Wis],
                [Nature, AnimalHandling, Survival, Perception],
                []
            ),
            DndClass::Fighter => c!(
                "Fighter",
                [15, 12, 14, 10, 13, 8],
                [Str, Con],
                [Athletics, Perception, Intimidation],
                []
            ),
            DndClass::Monk => c!(
                "Monk",
                [10, 15, 13, 8, 14, 12],
                [Str, Dex],
                [Acrobatics, Athletics, Insight, Stealth],
                []
            ),
            DndClass::Paladin => c!(
                "Paladin",
                [15, 8, 13, 10, 12, 14],
                [Wis, Cha],
                [Athletics, Persuasion, Religion],
                []
            ),
            DndClass::Ranger => c!(
                "Ranger",
                [12, 15, 13, 10, 14, 8],
                [Str, Dex],
                [Perception, Survival, Stealth, Nature],
                []
            ),
            DndClass::Rogue => c!(
                "Rogue",
                [8, 15, 12, 14, 13, 10],
                [Dex, Int],
                [
                    Stealth,
                    ThievesTools,
                    Perception,
                    Acrobatics,
                    Investigation,
                    SleightOfHand
                ],
                [Stealth, ThievesTools]
            ),
            DndClass::Necromancer => c!(
                "Necromancer",
                [8, 14, 10, 15, 12, 13],
                [Int, Wis],
                [Arcana, Religion, Intimidation],
                []
            ),
            DndClass::Warlock => c!(
                "Warlock",
                [8, 14, 13, 12, 10, 15],
                [Wis, Cha],
                [Arcana, Deception, Intimidation],
                []
            ),
            DndClass::Wizard => c!(
                "Wizard",
                [8, 14, 12, 15, 13, 10],
                [Int, Wis],
                [Arcana, Investigation, History],
                []
            ),
            DndClass::Artificer => c!(
                "Artificer",
                [10, 13, 14, 15, 12, 8],
                [Con, Int],
                [Arcana, Investigation, ThievesTools, TinkersTools],
                []
            ),
            DndClass::BloodHunter => c!(
                "Blood Hunter",
                [15, 13, 14, 12, 10, 8],
                [Dex, Int],
                [Athletics, Survival, Insight],
                []
            ),
            DndClass::Alchemist => c!(
                "Alchemist",
                [8, 13, 14, 15, 12, 10],
                [Con, Int],
                [Arcana, Medicine, Nature, AlchemistsSupplies],
                []
            ),
        }
    }

    pub fn score(&self, a: Ability) -> i32 {
        self.scores[idx(a)]
    }

    pub fn proficiency(&self, s: Skill) -> Proficiency {
        if self.expertise.contains(&s) {
            Proficiency::Expertise
        } else if self.skills.contains(&s) {
            Proficiency::Proficient
        } else {
            Proficiency::None
        }
    }

    /// The built-in `dndclasses:class` contributor's work: array, proficiencies, Fighter's Improved Critical.
    pub fn contribute(class: DndClass, c: &mut Contribution) {
        if class == DndClass::None {
            return;
        }
        let info = Self::of(class);
        for a in Ability::ALL {
            c.base(a, info.score(a), info.name);
        }
        for a in info.saves {
            c.save_proficiency(*a, Proficiency::Proficient, info.name);
        }
        for s in info.skills {
            c.proficiency(*s, info.proficiency(*s), info.name);
        }
        if class == DndClass::Fighter {
            c.crit_range(19, "Improved Critical");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers() {
        assert_eq!(modifier(8), -1);
        assert_eq!(modifier(10), 0);
        assert_eq!(modifier(15), 2);
        assert_eq!(modifier(20), 5);
        assert_eq!(modifier(1), -5);
        assert_eq!(proficiency_bonus(4), 2);
        assert_eq!(proficiency_bonus(5), 3);
        assert_eq!(proficiency_bonus(9), 4);
    }

    #[test]
    fn ability_ids() {
        assert_eq!(ability_by_id("dex"), Some(Ability::Dex));
        assert_eq!(ability_by_id("Dexterity"), Some(Ability::Dex));
        assert_eq!(ability_by_id("CHAR"), Some(Ability::Cha));
        assert_eq!(ability_by_id("st"), None);
        assert_eq!(Skill::by_id("THIEVES_TOOLS"), Some(Skill::ThievesTools));
        assert_eq!(Skill::ALL.len(), SKILLS);
    }

    #[test]
    fn class_table_is_valid() {
        for class in DndClass::ALL.iter().filter(|c| **c != DndClass::None) {
            let info = ClassAbilities::of(*class);
            let mut sorted = info.scores;
            sorted.sort_unstable_by(|a, b| b.cmp(a));
            assert_eq!(sorted, STANDARD_ARRAY, "{class:?}");
            assert!(info.saves.len() <= MAX_SAVES);
            assert!(info.expertise.iter().all(|e| info.skills.contains(e)));
        }
    }

    fn sheet(class: DndClass, level: i32) -> CharacterSheet {
        let mut c = Contribution::new();
        ClassAbilities::contribute(class, &mut c);
        c.build(class, level)
    }

    #[test]
    fn doc_examples() {
        // Rogue lockpick (DEX + Thieves' Tools expertise): +6 / +8 / +10.
        assert_eq!(sheet(DndClass::Rogue, 1).check(Skill::ThievesTools), 6);
        assert_eq!(sheet(DndClass::Rogue, 5).check(Skill::ThievesTools), 8);
        assert_eq!(sheet(DndClass::Rogue, 10).check(Skill::ThievesTools), 10);
        assert_eq!(sheet(DndClass::Bard, 1).check(Skill::Persuasion), 6);
        assert_eq!(sheet(DndClass::Barbarian, 1).attack_bonus(), 4);
        assert_eq!(sheet(DndClass::Barbarian, 10).attack_bonus(), 6);
        assert_eq!(sheet(DndClass::Fighter, 1).crit_range, 19);
        assert_eq!(CharacterSheet::classless().save(Ability::Dex), 0);
    }

    #[test]
    fn natural_cap_and_items() {
        let mut c = Contribution::new();
        ClassAbilities::contribute(DndClass::Rogue, &mut c);
        c.add(Ability::Dex, 2, "Elf").add(Ability::Dex, 3, "ASI");
        c.set_at_least(Ability::Str, 19, "Gauntlets");
        let s = c.build(DndClass::Rogue, 10);
        assert_eq!(s.score(Ability::Dex), 20);
        assert_eq!(s.natural_score(Ability::Dex), 20);
        assert!(!s.below_cap(Ability::Dex));
        assert_eq!(s.score(Ability::Str), 19);
        c.override_score(Ability::Dex, 30, "Admin");
        assert_eq!(c.build(DndClass::Rogue, 10).score(Ability::Dex), 30);
    }

    #[test]
    fn shifts_pass_the_cap() {
        let mut c = Contribution::new();
        c.base(Ability::Str, 19, "x")
            .shift(Ability::Str, 2, 1, 24, "Star");
        assert_eq!(c.build(DndClass::None, 0).score(Ability::Str), 21);
        let mut c = Contribution::new();
        c.base(Ability::Str, 5, "x")
            .shift(Ability::Str, -4, 3, 20, "Idiot");
        assert_eq!(c.build(DndClass::None, 0).score(Ability::Str), 3);
    }

    #[test]
    fn jack_of_all_trades_and_passive() {
        let mut c = Contribution::new();
        ClassAbilities::contribute(DndClass::Bard, &mut c);
        c.check_proficiency_floor(Proficiency::Half, "Jack of All Trades");
        c.advantage(RollFilter::Check(Skill::Perception), "x", "y");
        let s = c.build(DndClass::Bard, 5);
        // WIS 13 (+1) + half of +3 = +2
        assert_eq!(s.check(Skill::Perception), 2);
        assert_eq!(s.passive(None, Skill::Perception), 17);
        assert_eq!(s.ability_check(Ability::Str), -1 + 1);
    }

    #[test]
    fn sheet_sync_round_trips() {
        let mut c = Contribution::new();
        ClassAbilities::contribute(DndClass::Rogue, &mut c);
        c.advantage(RollFilter::Save(Ability::Dex), "Danger", "x");
        c.disadvantage(RollFilter::Check(Skill::Stealth), "armour", "y");
        let s = c.build(DndClass::Rogue, 3);
        let back = CharacterSheet::decode(&s.encode(None));
        assert_eq!(back, s);
        assert_eq!(
            back.advantage(None, &RollQuery::save(Ability::Dex, &[])),
            Advantage::Advantage
        );
        assert_eq!(
            back.advantage(None, &RollQuery::save(Ability::Dex, &["poison"])),
            Advantage::Normal
        );
        assert_eq!(
            back.passive(None, Skill::Stealth),
            s.passive(None, Skill::Stealth)
        );
    }
}
