//! A player's progress in one class (Java `ClassProgress`): XP, unlocked nodes, ranks, the equipped
//! loadout (one active, up to two passives), the subclass, the bestiary, ability score improvements
//! and feats. Saved per class in the [`PROGRESSION`] attachment, synced to the owner.

use std::collections::BTreeMap;

use mod_api::{AttachmentCodec, AttachmentError, AttachmentType, Compound, Tag};

use crate::core::{Ability, DndClass, nbt};

use super::{ranks, tree};

/// Total XP needed for each level; the index is the level.
pub const LEVEL_XP: [i32; 11] = [0, 40, 120, 250, 450, 700, 1000, 1350, 1750, 2200, 2700];
pub const MAX_LEVEL: i32 = LEVEL_XP.len() as i32 - 1;
pub const PASSIVE_SLOTS: usize = 2;
/// Class level at which a subclass can be chosen.
pub const SUBCLASS_LEVEL: i32 = 3;
/// Class levels that grant ability score improvement points.
pub const ASI_LEVELS: [i32; 2] = [4, 8];
pub const ASI_POINTS_PER_LEVEL: i32 = 2;
/// Class level that grants one free feat.
pub const FEAT_LEVEL: i32 = 6;
/// Ability points a feat costs when it isn't paid with a free slot.
pub const FEAT_COST: i32 = ASI_POINTS_PER_LEVEL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatSource {
    /// The level-6 slot (or an admin grant).
    Free,
    /// [`FEAT_COST`] ability points.
    Asi,
}

impl FeatSource {
    pub fn id(self) -> &'static str {
        match self {
            FeatSource::Free => "free",
            FeatSource::Asi => "asi",
        }
    }

    pub fn by_id(id: &str) -> Self {
        if id == "asi" {
            FeatSource::Asi
        } else {
            FeatSource::Free
        }
    }
}

/// One feat taken in a class (Java `FeatChoice`). The d20 package owns what feats are and
/// whether one is per-ability; this only keeps the id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatChoice {
    pub feat: String,
    /// Resilient's ability; `None` for other feats.
    pub ability: Option<Ability>,
    pub source: FeatSource,
}

impl FeatChoice {
    pub fn matches(&self, feat: &str, ability: Option<Ability>) -> bool {
        self.feat == feat
            && (self.ability.is_none() || ability.is_none() || self.ability == ability)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubclassLock {
    Open,
    /// A branch node above the first, or a shared one, before a subclass is chosen.
    NeedsSubclass,
    /// Belongs to the other subclass.
    OtherSubclass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankUp {
    Ok,
    Locked,
    MaxRank,
    Level,
    Points,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassProgress {
    pub class: DndClass,
    pub xp: i32,
    /// In unlock order.
    pub unlocked: Vec<String>,
    pub active: String,
    pub passives: Vec<String>,
    /// Ranks above 1, by node id.
    pub ranks: BTreeMap<String, i32>,
    /// Entity type ids killed while playing this class (bestiary classes).
    pub learned: Vec<String>,
    /// Learned entities unlocked at an Attunement Table.
    pub bestiary: Vec<String>,
    /// The chosen subclass id, or "".
    pub subclass: String,
    pub increases: BTreeMap<String, i32>,
    pub feats: Vec<FeatChoice>,
}

impl ClassProgress {
    pub fn new(class: DndClass) -> Self {
        Self {
            class,
            xp: 0,
            unlocked: Vec::new(),
            active: String::new(),
            passives: Vec::new(),
            ranks: BTreeMap::new(),
            learned: Vec::new(),
            bestiary: Vec::new(),
            subclass: String::new(),
            increases: BTreeMap::new(),
            feats: Vec::new(),
        }
    }

    pub fn level_for(xp: i32) -> i32 {
        let mut level = 0;
        while level < MAX_LEVEL && xp >= LEVEL_XP[(level + 1) as usize] {
            level += 1;
        }
        level
    }

    pub fn level(&self) -> i32 {
        Self::level_for(self.xp)
    }

    pub fn points_spent(&self) -> i32 {
        let mut spent: i32 = self
            .unlocked
            .iter()
            .filter_map(|id| tree::node(id))
            .map(|n| n.point_cost)
            .sum();
        for (id, rank) in &self.ranks {
            if tree::node(id).is_some() {
                spent += (rank - 1).max(0) * ranks::POINT_COST;
            }
        }
        spent
    }

    /// Unspent skill points, never below 0.
    pub fn points(&self) -> i32 {
        (self.level() - self.points_spent()).max(0)
    }

    pub fn asi_points_earned(&self) -> i32 {
        ASI_LEVELS.iter().filter(|l| self.level() >= **l).count() as i32 * ASI_POINTS_PER_LEVEL
    }

    pub fn asi_points_spent(&self) -> i32 {
        self.increases.values().sum::<i32>()
            + self
                .feats
                .iter()
                .filter(|f| f.source == FeatSource::Asi)
                .count() as i32
                * FEAT_COST
    }

    pub fn asi_points(&self) -> i32 {
        (self.asi_points_earned() - self.asi_points_spent()).max(0)
    }

    pub fn free_feat_slots(&self) -> i32 {
        i32::from(self.level() >= FEAT_LEVEL)
    }

    pub fn free_feat_slots_left(&self) -> i32 {
        let used = self
            .feats
            .iter()
            .filter(|f| f.source == FeatSource::Free)
            .count() as i32;
        (self.free_feat_slots() - used).max(0)
    }

    pub fn can_afford_feat(&self) -> bool {
        self.free_feat_slots_left() > 0 || self.asi_points() >= FEAT_COST
    }

    /// What the next feat would be paid with.
    pub fn next_feat_source(&self) -> Option<FeatSource> {
        if self.free_feat_slots_left() > 0 {
            Some(FeatSource::Free)
        } else if self.asi_points() >= FEAT_COST {
            Some(FeatSource::Asi)
        } else {
            None
        }
    }

    pub fn has_feat(&self, feat: &str, ability: Option<Ability>) -> bool {
        self.feats.iter().any(|f| f.matches(feat, ability))
    }

    /// Whether this feat can still be taken (`per_ability`: Resilient-style, once per ability).
    pub fn feat_available(&self, feat: &str, per_ability: bool, ability: Option<Ability>) -> bool {
        if !per_ability {
            return !self.has_feat(feat, None);
        }
        match ability {
            Some(a) => !self.has_feat(feat, Some(a)),
            None => Ability::ALL.iter().any(|a| !self.has_feat(feat, Some(*a))),
        }
    }

    pub fn increase(&self, ability: Ability) -> i32 {
        self.increases
            .get(ability.short_key())
            .copied()
            .unwrap_or(0)
    }

    pub fn is_unlocked(&self, id: &str) -> bool {
        tree::node(id).is_some_and(|n| n.is_root() || self.unlocked.iter().any(|u| u == id))
    }

    /// Next in line: a requirement is unlocked but it isn't.
    pub fn is_reachable(&self, node: &tree::SkillNode) -> bool {
        !self.is_unlocked(&node.id) && node.requires.iter().any(|r| self.is_unlocked(r))
    }

    pub fn can_unlock(&self, node: &tree::SkillNode) -> bool {
        tree::belongs_to(node, self.class)
            && self.is_reachable(node)
            && self.points() >= node.point_cost
            && self.subclass_lock(node) == SubclassLock::Open
    }

    pub fn subclass_lock(&self, node: &tree::SkillNode) -> SubclassLock {
        let owner = tree::subclass_of(&node.id);
        if owner.is_none() && !tree::is_shared(node) {
            return SubclassLock::Open;
        }
        if self.subclass.is_empty() {
            return SubclassLock::NeedsSubclass;
        }
        match owner {
            Some(o) if o.id != self.subclass => SubclassLock::OtherSubclass,
            _ => SubclassLock::Open,
        }
    }

    /// The chosen subclass, if it is this class's.
    pub fn chosen_subclass(&self) -> Option<tree::Subclass> {
        tree::subclass(&self.subclass).filter(|s| s.class == self.class)
    }

    pub fn has_subclass(&self, id: &str) -> bool {
        !self.subclass.is_empty() && self.subclass == id
    }

    pub fn can_choose_subclass(&self) -> bool {
        self.subclass.is_empty()
            && self.level() >= SUBCLASS_LEVEL
            && !tree::subclasses(self.class).is_empty()
    }

    /// Takes away the nodes only this subclass can have, then anything that needed them.
    /// Returns the points refunded.
    pub fn remove_subclass_nodes(&mut self, sub: &tree::Subclass) -> i32 {
        let before = self.points_spent();
        for id in &sub.nodes {
            self.remove_node(id);
        }
        self.prune_unreachable();
        before - self.points_spent()
    }

    fn prune_unreachable(&mut self) {
        let mut removed = true;
        while removed {
            removed = false;
            for id in self.unlocked.clone() {
                if let Some(node) = tree::node(&id)
                    && !node.is_root()
                    && !node.requires.iter().any(|r| self.is_unlocked(r))
                {
                    self.remove_node(&id);
                    removed = true;
                }
            }
        }
    }

    pub fn remove_node(&mut self, id: &str) {
        self.unlocked.retain(|u| u != id);
        self.ranks.remove(id);
        self.passives.retain(|p| p != id);
        if self.active == id {
            self.active.clear();
        }
    }

    /// For progress saved before subclasses: picks the subclass from the branch the player has
    /// gone furthest down. Returns the points refunded, or -1 if none was picked.
    pub fn migrate_subclass(&mut self) -> i32 {
        let subs = tree::subclasses(self.class);
        if subs.len() != 2 || !self.subclass.is_empty() {
            return -1;
        }
        let mut spent = [0; 2];
        for (i, sub) in subs.iter().enumerate() {
            for id in &sub.nodes {
                if self.unlocked.contains(id)
                    && let Some(node) = tree::node(id)
                {
                    spent[i] += node.point_cost
                        + (self.ranks.get(id).copied().unwrap_or(1) - 1).max(0) * ranks::POINT_COST;
                }
            }
        }
        if spent == [0, 0] {
            return -1;
        }
        let winner = if spent[0] != spent[1] {
            usize::from(spent[0] <= spent[1])
        } else {
            usize::from(subs[1].nodes.contains(&self.active))
        };
        self.subclass = subs[winner].id.clone();
        let loser = &subs[1 - winner];
        if spent[1 - winner] == 0 {
            0
        } else {
            self.remove_subclass_nodes(loser)
        }
    }

    /// The node's rank, from 1 (also for locked nodes).
    pub fn rank(&self, id: &str) -> i32 {
        self.ranks
            .get(id)
            .copied()
            .unwrap_or(1)
            .min(tree::max_rank(id))
            .max(1)
    }

    pub fn can_rank_up(&self, node: &tree::SkillNode) -> RankUp {
        if !tree::belongs_to(node, self.class) || !self.is_unlocked(&node.id) {
            return RankUp::Locked;
        }
        let next = self.rank(&node.id) + 1;
        if next > node.max_rank() {
            RankUp::MaxRank
        } else if self.level() < tree::level_for(&node.id, next) {
            RankUp::Level
        } else if self.points() < ranks::POINT_COST {
            RankUp::Points
        } else {
            RankUp::Ok
        }
    }

    pub fn uses_bestiary(&self) -> bool {
        crate::systems::specials::get(self.class).is_some_and(|s| s.uses_bestiary())
    }

    /// Rank of the root special needed to unlock a learned entity; `i32::MAX` if it can't be.
    pub fn bestiary_rank(&self, entity_id: &str) -> i32 {
        crate::systems::specials::get(self.class).map_or(i32::MAX, |s| s.bestiary_rank(entity_id))
    }

    pub fn can_unlock_bestiary(&self, entity_id: &str) -> bool {
        let Some(root) = tree::root(self.class) else {
            return false;
        };
        self.uses_bestiary()
            && self.learned.iter().any(|l| l == entity_id)
            && !self.bestiary.iter().any(|b| b == entity_id)
            && self.rank(&root.id) >= self.bestiary_rank(entity_id)
    }

    /// The equipped active, falling back to the class's root power-up.
    pub fn active_node(&self) -> Option<tree::SkillNode> {
        tree::node(&self.active)
            .filter(|n| n.is_active() && tree::belongs_to(n, self.class) && self.is_unlocked(&n.id))
            .or_else(|| tree::root(self.class))
    }

    pub fn has_passive(&self, id: &str) -> bool {
        self.passives.iter().any(|p| p == id) && self.is_unlocked(id)
    }

    pub fn to_nbt(&self) -> Compound {
        let mut data = Compound::new();
        nbt::put_int(&mut data, "xp", self.xp);
        data.insert("unlocked".into(), string_list(&self.unlocked));
        nbt::put_string(&mut data, "active", &self.active);
        data.insert("passives".into(), string_list(&self.passives));
        let mut ranks = Compound::new();
        for (id, r) in &self.ranks {
            nbt::put_int(&mut ranks, id, *r);
        }
        data.insert("ranks".into(), Tag::Compound(ranks));
        data.insert("learned".into(), string_list(&self.learned));
        data.insert("bestiary".into(), string_list(&self.bestiary));
        nbt::put_string(&mut data, "subclass", &self.subclass);
        if !self.increases.is_empty() {
            let mut asi = Compound::new();
            for (a, n) in &self.increases {
                nbt::put_int(&mut asi, a, *n);
            }
            data.insert("asi".into(), Tag::Compound(asi));
        }
        if !self.feats.is_empty() {
            let feats = self
                .feats
                .iter()
                .map(|f| {
                    let mut c = Compound::new();
                    nbt::put_string(&mut c, "id", &f.feat);
                    if let Some(a) = f.ability {
                        nbt::put_string(&mut c, "ability", a.short_key());
                    }
                    nbt::put_string(&mut c, "source", f.source.id());
                    Tag::Compound(c)
                })
                .collect();
            data.insert("feats".into(), Tag::List(feats));
        }
        data
    }

    pub fn from_nbt(class: DndClass, data: &Compound) -> Self {
        let mut p = Self::new(class);
        p.xp = nbt::int_or(data, "xp", 0);
        p.unlocked = strings(data, "unlocked");
        p.active = nbt::string(data, "active").unwrap_or_default();
        p.passives = strings(data, "passives");
        if let Some(Tag::Compound(ranks)) = data.get(&"ranks".into()) {
            for key in ranks.keys() {
                let id = key.to_string_lossy();
                if let Some(r) = nbt::int(ranks, &id) {
                    p.ranks.insert(id, r);
                }
            }
        }
        p.learned = strings(data, "learned");
        p.bestiary = strings(data, "bestiary");
        p.subclass = nbt::string(data, "subclass").unwrap_or_default();
        if let Some(Tag::Compound(asi)) = data.get(&"asi".into()) {
            for key in asi.keys() {
                let k = key.to_string_lossy();
                if let (Some(a), Some(n)) = (
                    Ability::ALL
                        .iter()
                        .find(|a| a.short_key().eq_ignore_ascii_case(&k)),
                    nbt::int(asi, &k),
                ) && n > 0
                {
                    p.increases.insert(a.short_key().to_owned(), n);
                }
            }
        }
        if let Some(Tag::List(feats)) = data.get(&"feats".into()) {
            for f in feats {
                let Tag::Compound(c) = f else { continue };
                let Some(feat) = nbt::string(c, "id").filter(|s| !s.is_empty()) else {
                    continue;
                };
                let ability = nbt::string(c, "ability").and_then(|k| {
                    Ability::ALL
                        .iter()
                        .copied()
                        .find(|a| a.short_key().eq_ignore_ascii_case(&k))
                });
                if !p.has_feat(&feat, ability) {
                    p.feats.push(FeatChoice {
                        feat,
                        ability,
                        source: FeatSource::by_id(&nbt::string(c, "source").unwrap_or_default()),
                    });
                }
            }
        }
        p
    }
}

fn string_list(values: &[String]) -> Tag {
    Tag::List(
        values
            .iter()
            .map(|v| Tag::String(v.as_str().into()))
            .collect(),
    )
}

fn strings(data: &Compound, key: &str) -> Vec<String> {
    match data.get(&key.into()) {
        Some(Tag::List(items)) => items
            .iter()
            .filter_map(|t| match t {
                Tag::String(s) => Some(s.to_string_lossy()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Every class's progress, by class (Java's `dndProgression` compound, keyed by the enum name).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllProgress {
    pub classes: BTreeMap<i32, ClassProgress>,
}

impl AllProgress {
    /// The progress in a class (a fresh one if none is saved).
    pub fn get(&self, class: DndClass) -> ClassProgress {
        self.classes
            .get(&class.value())
            .cloned()
            .unwrap_or_else(|| ClassProgress::new(class))
    }

    pub fn put(&mut self, progress: ClassProgress) {
        self.classes.insert(progress.class.value(), progress);
    }
}

fn encode(all: &AllProgress) -> Result<Compound, AttachmentError> {
    let mut data = Compound::new();
    for p in all.classes.values() {
        data.insert(p.class.id().into(), Tag::Compound(p.to_nbt()));
    }
    Ok(data)
}

fn decode(data: &Compound) -> Result<AllProgress, AttachmentError> {
    let mut all = AllProgress::default();
    for (key, tag) in data {
        if let (Some(class), Tag::Compound(c)) = (DndClass::by_id(&key.to_string_lossy()), tag) {
            all.put(ClassProgress::from_nbt(class, c));
        }
    }
    Ok(all)
}

/// Saved, synced to the client (the attunement table and HUD read it), kept on death.
pub static PROGRESSION: AttachmentType<AllProgress> = AttachmentType {
    namespace: "dndclasses",
    name: "progression",
    default: AllProgress::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(ClassProgress::level_for(0), 0);
        assert_eq!(ClassProgress::level_for(39), 0);
        assert_eq!(ClassProgress::level_for(40), 1);
        assert_eq!(ClassProgress::level_for(2700), 10);
        assert_eq!(ClassProgress::level_for(99999), 10);
    }

    #[test]
    fn asi_and_feats() {
        let mut p = ClassProgress::new(DndClass::Fighter);
        p.xp = LEVEL_XP[8];
        assert_eq!(p.asi_points_earned(), 4);
        assert_eq!(p.free_feat_slots_left(), 1);
        p.feats.push(FeatChoice {
            feat: "tough".into(),
            ability: None,
            source: FeatSource::Free,
        });
        p.feats.push(FeatChoice {
            feat: "resilient".into(),
            ability: Some(Ability::Con),
            source: FeatSource::Asi,
        });
        assert_eq!(p.asi_points(), 2);
        assert!(p.feat_available("resilient", true, Some(Ability::Dex)));
        assert!(!p.feat_available("resilient", true, Some(Ability::Con)));
        assert!(!p.feat_available("tough", false, None));
        assert_eq!(p.next_feat_source(), Some(FeatSource::Asi));
    }

    #[test]
    fn nbt_round_trip() {
        let mut p = ClassProgress::new(DndClass::Wizard);
        p.xp = 300;
        p.unlocked = vec!["wizard.a".into()];
        p.active = "wizard.a".into();
        p.ranks.insert("wizard.root".into(), 2);
        p.subclass = "wizard.evocation".into();
        p.increases.insert("INT".into(), 1);
        p.feats.push(FeatChoice {
            feat: "lucky".into(),
            ability: None,
            source: FeatSource::Free,
        });
        assert_eq!(ClassProgress::from_nbt(DndClass::Wizard, &p.to_nbt()), p);
        let mut all = AllProgress::default();
        all.put(p.clone());
        assert_eq!(decode(&encode(&all).unwrap()).unwrap(), all);
    }

    #[test]
    fn tree_rules() {
        use crate::systems::progression::tree::{self, tests::sample_nodes};
        // A class id no real test uses for its tree.
        tree::insert(
            DndClass::Alchemist,
            sample_nodes(),
            &["t.right", "t.left"],
            vec![ranks::Ranks::of("t.root").ranks(3)],
        );
        let mut p = ClassProgress::new(DndClass::Alchemist);
        p.xp = LEVEL_XP[3];
        let a1 = tree::node("t.a1").unwrap();
        let a2 = tree::node("t.a2").unwrap();
        assert!(p.can_unlock(&a1));
        p.unlocked.push("t.a1".into());
        assert_eq!(p.subclass_lock(&a2), SubclassLock::NeedsSubclass);
        p.subclass = "t.left".into();
        assert_eq!(p.subclass_lock(&a2), SubclassLock::OtherSubclass);
        p.subclass = "t.right".into();
        assert!(p.can_unlock(&a2));
        assert_eq!(p.can_rank_up(&tree::node("t.root").unwrap()), RankUp::Ok);
        assert_eq!(p.active_node().unwrap().id, "t.root");
        // Migration picks the branch with the most points.
        p.unlocked.push("t.a2".into());
        p.subclass.clear();
        assert_eq!(p.migrate_subclass(), 0);
        assert_eq!(p.subclass, "t.right");
    }
}
