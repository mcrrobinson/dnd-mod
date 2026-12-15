//! Every class's skill tree (Java `SkillNode`, `Subclass`, `ClassTrees`). The nodes and ranks come
//! from each class's [`ClassSpecial`](crate::systems::specials::ClassSpecial); this indexes them.
//!
//! Each tree has the same shape:
//!
//! ```text
//!        [Capstone]          row 0
//!      /            \
//!   [B3]            [A3]     row 1
//!   [B2]            [A2]     row 2
//!   [B1]  [ Root ]  [A1]     row 3
//! ```
//!
//! The root is the class's original power-up and is always unlocked. The two branches are the
//! class's subclasses: right (A, column 2) then left (B, column 0). Only the chosen one's rows 2
//! and 1 can be unlocked; both first nodes stay open.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, RwLock};

use crate::core::DndClass;

use super::ranks::Ranks;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Active,
    Passive,
}

/// One node of a class skill tree.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillNode {
    /// "barbarian.war_cry"
    pub id: String,
    pub name: String,
    pub description: String,
    /// Item id drawn in the tree, e.g. "minecraft:goat_horn".
    pub icon: String,
    pub kind: Kind,
    /// Mana pips an active uses; 0 for passives.
    pub mana_cost: i32,
    /// Skill points to unlock; 0 for the root.
    pub point_cost: i32,
    /// 0 (left) to 2 (right).
    pub col: i32,
    /// 0 (top) to 3 (bottom).
    pub row: i32,
    /// Unlocking needs any one of these unlocked.
    pub requires: Vec<String>,
}

impl SkillNode {
    #[allow(clippy::too_many_arguments)]
    pub fn active(
        id: &str,
        name: &str,
        description: &str,
        icon: &str,
        mana_cost: i32,
        point_cost: i32,
        col: i32,
        row: i32,
        requires: &[&str],
    ) -> Self {
        Self::new(
            id,
            name,
            description,
            icon,
            Kind::Active,
            mana_cost,
            point_cost,
            col,
            row,
            requires,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn passive(
        id: &str,
        name: &str,
        description: &str,
        icon: &str,
        point_cost: i32,
        col: i32,
        row: i32,
        requires: &[&str],
    ) -> Self {
        Self::new(
            id,
            name,
            description,
            icon,
            Kind::Passive,
            0,
            point_cost,
            col,
            row,
            requires,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        id: &str,
        name: &str,
        description: &str,
        icon: &str,
        kind: Kind,
        mana_cost: i32,
        point_cost: i32,
        col: i32,
        row: i32,
        requires: &[&str],
    ) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            description: description.to_owned(),
            icon: icon.to_owned(),
            kind,
            mana_cost,
            point_cost,
            col,
            row,
            requires: requires.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.kind == Kind::Active
    }

    pub fn is_root(&self) -> bool {
        self.requires.is_empty()
    }

    /// Charges it costs on top of its mana when rests are on: the root special 1, the row-0
    /// capstone 2, any other active costing 7+ mana 1, everything else 0.
    pub fn charge_cost(&self) -> i32 {
        if !self.is_active() {
            0
        } else if self.is_root() {
            1
        } else if self.row == 0 {
            2
        } else if self.mana_cost >= 7 {
            1
        } else {
            0
        }
    }

    /// How many ranks it has; 1 without [`Ranks`].
    pub fn max_rank(&self) -> i32 {
        max_rank(&self.id)
    }
}

/// One of a class's two subclasses: one branch of its tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Subclass {
    /// "barbarian.berserker"
    pub id: String,
    pub class: DndClass,
    /// 2 (right, listed first) or 0 (left).
    pub col: i32,
    /// The branch's first (row 3) node, open to both subclasses.
    pub dabble: String,
    /// The rest of the branch: only this subclass can unlock them.
    pub nodes: BTreeSet<String>,
}

impl Subclass {
    pub fn info(&self) -> crate::systems::class_info::SubclassInfo {
        crate::systems::class_info::subclass(&self.id)
            .cloned()
            .unwrap_or_else(|| crate::systems::class_info::SubclassInfo {
                id: self.id.clone(),
                name: self.id.clone(),
                title: String::new(),
                flavour: String::new(),
                feature_name: String::new(),
                feature_description: String::new(),
                feature_ready: false,
            })
    }
}

/// One class's indexed tree.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    /// Root first.
    pub nodes: Vec<SkillNode>,
    /// Right branch first.
    pub subclasses: Vec<Subclass>,
}

#[derive(Default)]
struct Index {
    trees: HashMap<DndClass, Arc<Tree>>,
    nodes: HashMap<String, (DndClass, SkillNode)>,
    ranks: HashMap<String, Arc<Ranks>>,
}

static INDEX: RwLock<Option<Index>> = RwLock::new(None);

fn read<R>(f: impl FnOnce(&Index) -> R) -> R {
    let guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(index) => f(index),
        None => f(&Index::default()),
    }
}

/// Adds (or replaces) one class's tree. Called by `specials::register`. Panics on a tree that
/// doesn't fit the shape, as the Java's static initialiser threw.
pub fn insert(class: DndClass, nodes: Vec<SkillNode>, subclass_ids: &[&str], ranks: Vec<Ranks>) {
    let mut guard = INDEX.write().unwrap_or_else(|e| e.into_inner());
    let index = guard.get_or_insert_with(Index::default);
    if let Some(old) = index.trees.remove(&class) {
        for n in &old.nodes {
            index.nodes.remove(&n.id);
            index.ranks.remove(&n.id);
        }
    }
    for node in &nodes {
        if index
            .nodes
            .insert(node.id.clone(), (class, node.clone()))
            .is_some()
        {
            panic!("Duplicate skill id {}", node.id);
        }
    }
    for r in ranks {
        assert!(
            index.nodes.contains_key(r.skill()),
            "Ranks declared for unknown skill {}",
            r.skill()
        );
        if let Err(e) = r.validate() {
            panic!("{e}");
        }
        assert!(
            index
                .ranks
                .insert(r.skill().to_owned(), Arc::new(r.clone()))
                .is_none(),
            "Ranks declared twice for {}",
            r.skill()
        );
    }
    let subclasses = match build_subclasses(class, &nodes, subclass_ids) {
        Ok(s) => s,
        Err(e) => panic!("{e}"),
    };
    index
        .trees
        .insert(class, Arc::new(Tree { nodes, subclasses }));
}

/// Works out each subclass's nodes from the tree's shape: its column, plus any middle-column node
/// that only hangs off that column. A middle node that only needs the root is shared.
pub fn build_subclasses(
    class: DndClass,
    nodes: &[SkillNode],
    ids: &[&str],
) -> Result<Vec<Subclass>, String> {
    let Some(root) = nodes.first() else {
        return Ok(Vec::new());
    };
    if ids.len() != 2 {
        return Err(format!("{class:?} needs exactly 2 subclasses, has {ids:?}"));
    }
    let prefix = &root.id[..root.id.find('.').map_or(0, |i| i + 1)];
    let mut subclasses = Vec::new();
    let mut claimed = BTreeSet::new();
    for (i, col) in [2, 0].into_iter().enumerate() {
        let id = ids[i];
        if !id.starts_with(prefix) {
            return Err(format!(
                "Subclass {id} should start with its class's skill prefix"
            ));
        }
        let firsts: Vec<&SkillNode> = nodes
            .iter()
            .filter(|n| n.col == col && n.row == 3 && n.requires == [root.id.clone()])
            .collect();
        if firsts.len() != 1 {
            return Err(format!("{id} needs one first (row 3) node in column {col}"));
        }
        let dabble = firsts[0].id.clone();
        let mut branch: Vec<String> = nodes
            .iter()
            .filter(|n| n.col == col && !n.is_root() && n.row != 0)
            .map(|n| n.id.clone())
            .collect();
        let mut grew = true;
        while grew {
            grew = false;
            for node in nodes {
                if !node.is_root()
                    && node.row != 0
                    && !branch.contains(&node.id)
                    && node.requires.iter().all(|r| branch.contains(r))
                {
                    branch.push(node.id.clone());
                    grew = true;
                }
            }
        }
        branch.retain(|n| *n != dabble);
        for node_id in &branch {
            if !claimed.insert(node_id.clone()) {
                return Err(format!("{node_id} is in both of {class:?}'s subclasses"));
            }
        }
        subclasses.push(Subclass {
            id: id.to_owned(),
            class,
            col,
            dabble,
            nodes: branch.into_iter().collect(),
        });
    }
    for node in nodes {
        let branch_node =
            claimed.contains(&node.id) || subclasses.iter().any(|s| s.dabble == node.id);
        if !node.is_root() && node.row != 0 && !branch_node && node.requires != [root.id.clone()] {
            return Err(format!(
                "{} is in neither of {class:?}'s subclasses and isn't a shared node off the root",
                node.id
            ));
        }
    }
    Ok(subclasses)
}

/// The class's tree; empty if the class has none (yet).
pub fn get(class: DndClass) -> Arc<Tree> {
    read(|i| i.trees.get(&class).cloned()).unwrap_or_default()
}

pub fn has(class: DndClass) -> bool {
    !get(class).nodes.is_empty()
}

pub fn node(id: &str) -> Option<SkillNode> {
    read(|i| i.nodes.get(id).map(|(_, n)| n.clone()))
}

/// The class a node belongs to.
pub fn class_of_node(id: &str) -> Option<DndClass> {
    read(|i| i.nodes.get(id).map(|(c, _)| *c))
}

pub fn root(class: DndClass) -> Option<SkillNode> {
    get(class).nodes.first().cloned()
}

pub fn subclasses(class: DndClass) -> Vec<Subclass> {
    get(class).subclasses.clone()
}

pub fn subclass(id: &str) -> Option<Subclass> {
    read(|i| {
        i.trees
            .values()
            .flat_map(|t| t.subclasses.iter())
            .find(|s| s.id == id)
            .cloned()
    })
}

/// The subclass that alone can unlock this node, or `None` if anyone can.
pub fn subclass_of(node_id: &str) -> Option<Subclass> {
    read(|i| {
        i.trees
            .values()
            .flat_map(|t| t.subclasses.iter())
            .find(|s| s.nodes.contains(node_id))
            .cloned()
    })
}

/// A node in neither branch that still needs some subclass: the middle column off the root.
pub fn is_shared(node: &SkillNode) -> bool {
    !node.is_root() && node.row != 0 && node.row != 3 && subclass_of(&node.id).is_none()
}

pub fn belongs_to(node: &SkillNode, class: DndClass) -> bool {
    class_of_node(&node.id) == Some(class)
}

/// The skill's ranks, or `None` if it only has one.
pub fn ranks(skill: &str) -> Option<Arc<Ranks>> {
    read(|i| i.ranks.get(skill).cloned())
}

pub fn max_rank(skill: &str) -> i32 {
    ranks(skill).map_or(1, |r| r.max_rank())
}

/// Class level needed to reach this rank of the skill.
pub fn level_for(skill: &str, rank: i32) -> i32 {
    super::ranks::level_for(ranks(skill).as_deref(), rank)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tree in the Java shape, for tests.
    pub fn sample_nodes() -> Vec<SkillNode> {
        vec![
            SkillNode::active("t.root", "Root", "", "", 9, 0, 1, 3, &[]),
            SkillNode::passive("t.a1", "A1", "", "", 1, 2, 3, &["t.root"]),
            SkillNode::active("t.a2", "A2", "", "", 3, 1, 2, 2, &["t.a1"]),
            SkillNode::passive("t.a3", "A3", "", "", 1, 2, 1, &["t.a2"]),
            SkillNode::passive("t.b1", "B1", "", "", 1, 0, 3, &["t.root"]),
            SkillNode::active("t.b2", "B2", "", "", 7, 1, 0, 2, &["t.b1"]),
            SkillNode::passive("t.b3", "B3", "", "", 1, 0, 1, &["t.b2"]),
            SkillNode::active("t.cap", "Cap", "", "", 9, 2, 1, 0, &["t.a3", "t.b3"]),
        ]
    }

    #[test]
    fn subclasses_from_shape() {
        let subs =
            build_subclasses(DndClass::None, &sample_nodes(), &["t.right", "t.left"]).unwrap();
        assert_eq!(subs[0].dabble, "t.a1");
        assert_eq!(subs[0].nodes, ["t.a2".to_owned(), "t.a3".to_owned()].into());
        assert_eq!(subs[1].col, 0);
        assert!(build_subclasses(DndClass::None, &sample_nodes(), &["x.right", "t.left"]).is_err());
    }

    #[test]
    fn charge_costs() {
        let n = sample_nodes();
        assert_eq!(n[0].charge_cost(), 1);
        assert_eq!(n[7].charge_cost(), 2);
        assert_eq!(n[5].charge_cost(), 1);
        assert_eq!(n[2].charge_cost(), 0);
        assert_eq!(n[1].charge_cost(), 0);
    }
}
