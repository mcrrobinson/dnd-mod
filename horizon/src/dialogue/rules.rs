//! When an option shows (Java `DialogueManager.visible`), over the facts it reads, so the rules are
//! tested without a world.

use std::collections::BTreeSet;

use super::model::{DialogueOption, QuestState};
use crate::faction::ReputationTier;

/// Flag on a quest instance marking a check as tried (one try per instance).
pub const TRIED_FLAG: &str = "tried:";

/// An instance of the quest an option names, as the rules see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstanceFacts {
    pub id: i32,
    /// 0-based.
    pub stage: usize,
    pub flags: BTreeSet<String>,
}

/// What the rules ask about the player.
pub trait Facts {
    /// The player's tier with a loaded faction; `None` if the faction isn't loaded.
    fn tier(&mut self, faction: &str) -> Option<ReputationTier>;
    /// The player's class id (`rogue`).
    fn class(&mut self) -> String;
    fn instance(&mut self, quest: &str) -> Option<InstanceFacts>;
    fn has_finished(&mut self, quest: &str) -> bool;
    /// Whether the quest is loaded and the player could start it now.
    fn can_start(&mut self, quest: &str) -> bool;
    /// Whether the player tried this check outside a quest.
    fn tried_outside(&mut self, key: &str) -> bool;
}

/// Whether an option's requirements are met (and, for a check, it hasn't been tried yet).
pub fn visible(option: &DialogueOption, facts: &mut dyn Facts) -> bool {
    let r = &option.requires;
    for (faction, min) in &r.rep {
        if !facts.tier(faction).is_some_and(|t| t.at_least(*min)) {
            return false;
        }
    }
    if let Some(class) = &r.class
        && !facts.class().eq_ignore_ascii_case(class)
    {
        return false;
    }
    let mut instance = None;
    if let Some(quest) = &r.quest {
        instance = facts.instance(quest);
        let ok = match r.state {
            QuestState::Active => instance.as_ref().is_some_and(|i| {
                (r.stage <= 0 || i.stage as i32 + 1 == r.stage)
                    && r.flags.iter().all(|f| i.flags.contains(f))
                    && !r.not_flags.iter().any(|f| i.flags.contains(f))
            }),
            QuestState::Finished => facts.has_finished(quest),
            QuestState::NotStarted => instance.is_none() && !facts.has_finished(quest),
            QuestState::Available => facts.can_start(quest),
        };
        if !ok {
            return false;
        }
    }
    option.check.is_none() || !tried(option, instance.as_ref(), facts)
}

/// Whether a check was tried: on the quest instance if the option belongs to one, else per player.
pub fn tried(
    option: &DialogueOption,
    instance: Option<&InstanceFacts>,
    facts: &mut dyn Facts,
) -> bool {
    match instance {
        Some(i) => i.flags.contains(&tried_flag(&option.key)),
        None => facts.tried_outside(&option.key),
    }
}

pub fn tried_flag(key: &str) -> String {
    format!("{TRIED_FLAG}{key}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::model::{Check, Requires};
    use std::collections::{HashMap, HashSet};

    #[derive(Default)]
    struct Fake {
        tiers: HashMap<String, ReputationTier>,
        class: String,
        instances: HashMap<String, InstanceFacts>,
        finished: HashSet<String>,
        startable: HashSet<String>,
        tried: HashSet<String>,
    }

    impl Facts for Fake {
        fn tier(&mut self, faction: &str) -> Option<ReputationTier> {
            self.tiers.get(faction).copied()
        }
        fn class(&mut self) -> String {
            self.class.clone()
        }
        fn instance(&mut self, quest: &str) -> Option<InstanceFacts> {
            self.instances.get(quest).cloned()
        }
        fn has_finished(&mut self, quest: &str) -> bool {
            self.finished.contains(quest)
        }
        fn can_start(&mut self, quest: &str) -> bool {
            self.startable.contains(quest)
        }
        fn tried_outside(&mut self, key: &str) -> bool {
            self.tried.contains(key)
        }
    }

    fn option(requires: Requires, check: bool) -> DialogueOption {
        DialogueOption {
            key: "k".into(),
            text: mod_api::Text::literal("t"),
            requires,
            go: None,
            end: false,
            accept: None,
            check: check.then(|| Check {
                skill: "persuasion".into(),
                dc: 10,
                success: None,
                failure: None,
                on_success: vec![],
                on_failure: vec![],
                disadvantage_races: vec![],
            }),
            actions: vec![],
        }
    }

    fn quest(state: QuestState) -> Requires {
        Requires {
            quest: Some("q".into()),
            state,
            ..Requires::default()
        }
    }

    #[test]
    fn no_requirements_always_shows() {
        assert!(visible(
            &option(Requires::default(), false),
            &mut Fake::default()
        ));
    }

    #[test]
    fn rep_and_class() {
        let mut f = Fake {
            class: "rogue".into(),
            ..Fake::default()
        };
        let rep = Requires {
            rep: vec![("h".into(), ReputationTier::Friendly)],
            ..Requires::default()
        };
        assert!(
            !visible(&option(rep.clone(), false), &mut f),
            "unloaded faction hides"
        );
        f.tiers.insert("h".into(), ReputationTier::Neutral);
        assert!(!visible(&option(rep.clone(), false), &mut f));
        f.tiers.insert("h".into(), ReputationTier::Honored);
        assert!(visible(&option(rep, false), &mut f));
        let class = Requires {
            class: Some("rogue".into()),
            ..Requires::default()
        };
        assert!(visible(&option(class.clone(), false), &mut f));
        f.class = "bard".into();
        assert!(!visible(&option(class, false), &mut f));
    }

    #[test]
    fn quest_states() {
        let mut f = Fake::default();
        assert!(!visible(&option(quest(QuestState::Active), false), &mut f));
        assert!(visible(
            &option(quest(QuestState::NotStarted), false),
            &mut f
        ));
        assert!(!visible(
            &option(quest(QuestState::Finished), false),
            &mut f
        ));
        assert!(!visible(
            &option(quest(QuestState::Available), false),
            &mut f
        ));
        f.startable.insert("q".into());
        assert!(visible(
            &option(quest(QuestState::Available), false),
            &mut f
        ));
        f.finished.insert("q".into());
        assert!(visible(&option(quest(QuestState::Finished), false), &mut f));
        assert!(!visible(
            &option(quest(QuestState::NotStarted), false),
            &mut f
        ));
        f.finished.clear();
        f.instances.insert("q".into(), InstanceFacts::default());
        assert!(visible(&option(quest(QuestState::Active), false), &mut f));
        assert!(!visible(
            &option(quest(QuestState::NotStarted), false),
            &mut f
        ));
    }

    #[test]
    fn stage_and_flags() {
        let mut f = Fake::default();
        f.instances.insert(
            "q".into(),
            InstanceFacts {
                id: 1,
                stage: 2,
                flags: ["a".to_owned()].into(),
            },
        );
        let at = |stage, flags: &[&str], not: &[&str]| Requires {
            stage,
            flags: flags.iter().map(|s| s.to_string()).collect(),
            not_flags: not.iter().map(|s| s.to_string()).collect(),
            ..quest(QuestState::Active)
        };
        assert!(
            visible(&option(at(3, &[], &[]), false), &mut f),
            "stage is 1-based"
        );
        assert!(!visible(&option(at(2, &[], &[]), false), &mut f));
        assert!(visible(&option(at(0, &["a"], &[]), false), &mut f));
        assert!(!visible(&option(at(0, &["a", "b"], &[]), false), &mut f));
        assert!(!visible(&option(at(0, &[], &["a"]), false), &mut f));
        assert!(visible(&option(at(0, &[], &["b"]), false), &mut f));
    }

    #[test]
    fn checks_get_one_try() {
        let mut f = Fake::default();
        assert!(visible(&option(Requires::default(), true), &mut f));
        f.tried.insert("k".into());
        assert!(!visible(&option(Requires::default(), true), &mut f));
        assert!(
            visible(&option(Requires::default(), false), &mut f),
            "only checks are one-try"
        );
        // Within a quest the instance flag counts, not the player's list.
        f.instances.insert("q".into(), InstanceFacts::default());
        assert!(visible(&option(quest(QuestState::Active), true), &mut f));
        f.instances
            .get_mut("q")
            .unwrap()
            .flags
            .insert(tried_flag("k"));
        assert!(!visible(&option(quest(QuestState::Active), true), &mut f));
    }
}
