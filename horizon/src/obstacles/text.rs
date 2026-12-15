//! Text shared by the crosshair hint and the action bar (Java `ObstacleText`).

use crate::core::DndClass;
use crate::d20::checks::Eligibility;
use crate::d20::label::Label;

use super::{ObstacleType, Tier, translation_key};

/// The class's display name, as Java `Progression.name`.
pub fn class_name(c: DndClass) -> &'static str {
    match c {
        DndClass::None => "None",
        DndClass::Barbarian => "Barbarian",
        DndClass::Bard => "Bard",
        DndClass::Cleric => "Cleric",
        DndClass::Druid => "Druid",
        DndClass::Fighter => "Fighter",
        DndClass::Monk => "Monk",
        DndClass::Paladin => "Paladin",
        DndClass::Ranger => "Ranger",
        DndClass::Rogue => "Rogue",
        DndClass::Necromancer => "Necromancer",
        DndClass::Warlock => "Warlock",
        DndClass::Wizard => "Wizard",
        DndClass::Artificer => "Artificer",
        DndClass::BloodHunter => "Blood Hunter",
        DndClass::Alchemist => "Alchemist",
    }
}

/// Classes that may attempt it, primaries first.
pub fn solvers(t: &dyn ObstacleType) -> Vec<DndClass> {
    let classes: Vec<DndClass> = DndClass::ALL
        .iter()
        .copied()
        .filter(|c| *c != DndClass::None)
        .collect();
    let mut out: Vec<DndClass> = classes
        .iter()
        .copied()
        .filter(|c| t.eligibility(*c) == Eligibility::Primary)
        .collect();
    out.extend(
        classes
            .iter()
            .copied()
            .filter(|c| t.eligibility(*c) == Eligibility::Secondary),
    );
    out
}

/// "A Wizard or Warlock" from class names, primaries first.
pub fn solver_list_of(names: &[&str]) -> String {
    let Some(first) = names.first() else {
        return "Nobody".into();
    };
    let mut out = String::from(if first.starts_with(['A', 'E', 'I', 'O', 'U']) {
        "An "
    } else {
        "A "
    });
    for (i, n) in names.iter().enumerate() {
        if i > 0 {
            out.push_str(if i == names.len() - 1 { " or " } else { ", " });
        }
        out.push_str(n);
    }
    out
}

pub fn solver_list(t: &dyn ObstacleType) -> String {
    let names: Vec<&str> = solvers(t).into_iter().map(class_name).collect();
    solver_list_of(&names)
}

/// "Lesser Arcane Seal (Hard)".
pub fn name(t: &dyn ObstacleType, tier: Tier) -> Label {
    Label::tr_args(
        "obstacle.dndclasses.name_tier",
        vec![
            Label::tr(translation_key(t)),
            Label::tr(tier.translation_key()),
        ],
    )
}

/// "A Wizard or Warlock could dispel it".
pub fn who(t: &dyn ObstacleType) -> Label {
    if t.own_who_text() {
        return Label::tr(format!("{}.who", translation_key(t)));
    }
    Label::tr_args(
        "obstacle.dndclasses.who",
        vec![
            Label::literal(solver_list(t)),
            Label::tr(format!("{}.verb", translation_key(t))),
        ],
    )
}

/// "You could dispel it: right-click (sneak to take your time)".
pub fn you(t: &dyn ObstacleType) -> Label {
    Label::tr_args(
        "obstacle.dndclasses.you",
        vec![Label::tr(format!("{}.verb", translation_key(t)))],
    )
}

/// What anyone else can do instead.
pub fn fallback(t: &dyn ObstacleType) -> Label {
    Label::tr(format!("{}.fallback", translation_key(t)))
}

/// The action-bar line for someone who can't attempt it: "<name>. <who>".
pub fn cannot(t: &dyn ObstacleType, tier: Tier) -> Label {
    Label::tr_args("obstacle.dndclasses.cannot", vec![name(t, tier), who(t)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_solvers_with_article() {
        assert_eq!(solver_list_of(&[]), "Nobody");
        assert_eq!(solver_list_of(&["Wizard"]), "A Wizard");
        assert_eq!(
            solver_list_of(&["Wizard", "Warlock"]),
            "A Wizard or Warlock"
        );
        assert_eq!(
            solver_list_of(&["Artificer", "Alchemist", "Warlock"]),
            "An Artificer, Alchemist or Warlock"
        );
    }
}
