//! Who can get past what, read from the obstacle registry (Java `ObstacleCodex`): the guidebook's Obstacle Codex
//! chapter and the "every class has a job" test come from here. The promise: every class (except `None`) is the
//! sole Primary solver of at least one obstacle kind ([`classes_without_exclusive`]).

use std::sync::Arc;

use crate::core::DndClass;
use crate::d20::checks::Eligibility;

use super::{ObstacleType, all};

fn classes_in_order() -> impl Iterator<Item = DndClass> {
    DndClass::ALL
        .iter()
        .copied()
        .filter(|c| *c != DndClass::None)
}

/// The only Primary solver of `t`, or None if it has none or several.
pub fn exclusive_solver(t: &dyn ObstacleType) -> Option<DndClass> {
    let mut primaries = classes_in_order().filter(|c| t.eligibility(*c) == Eligibility::Primary);
    let only = primaries.next()?;
    primaries.next().is_none().then_some(only)
}

/// The classes with this eligibility for `t`, in class order.
pub fn classes(t: &dyn ObstacleType, eligibility: Eligibility) -> Vec<DndClass> {
    classes_in_order()
        .filter(|c| t.eligibility(*c) == eligibility)
        .collect()
}

/// Whether every other class may try it too (untrained).
pub fn anyone_may_try(t: &dyn ObstacleType) -> bool {
    !classes(t, Eligibility::Untrained).is_empty()
}

/// For each class (in class order), the kinds it alone is Primary for (in registry order). Classes with none
/// are left out.
pub fn exclusives(types: &[Arc<dyn ObstacleType>]) -> Vec<(DndClass, Vec<Arc<dyn ObstacleType>>)> {
    classes_in_order()
        .map(|c| {
            (
                c,
                types
                    .iter()
                    .filter(|t| exclusive_solver(&***t) == Some(c))
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        })
        .filter(|(_, ts)| !ts.is_empty())
        .collect()
}

/// Classes (never None) that aren't the sole Primary of any of `types`. Empty when the promise holds.
pub fn classes_without_exclusive(types: &[Arc<dyn ObstacleType>]) -> Vec<DndClass> {
    let exclusives = exclusives(types);
    classes_in_order()
        .filter(|c| !exclusives.iter().any(|(e, _)| e == c))
        .collect()
}

/// The codex's entries: every registered kind, minus look-alike variants, which share the first one's entry.
pub fn entries() -> Vec<Arc<dyn ObstacleType>> {
    entries_of(&all())
}

pub fn entries_of(types: &[Arc<dyn ObstacleType>]) -> Vec<Arc<dyn ObstacleType>> {
    let mut out: Vec<Arc<dyn ObstacleType>> = Vec::new();
    for t in types {
        if !out.iter().any(|seen| variant_of(&**t, &**seen)) {
            out.push(t.clone());
        }
    }
    out
}

/// A kind's fallback line as a sentence of its own: the hint's "Or smash it..." becomes "Smash it...".
pub fn fallback_sentence(fallback: &str) -> String {
    match fallback.strip_prefix("Or ") {
        Some(rest) if !rest.is_empty() => {
            let mut chars = rest.chars();
            let first = chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>())
                .unwrap_or_default();
            first + chars.as_str()
        }
        _ => fallback.to_string(),
    }
}

/// The look-alike variants that share `t`'s codex entry (not `t` itself).
pub fn variants(t: &dyn ObstacleType) -> Vec<Arc<dyn ObstacleType>> {
    all()
        .into_iter()
        .filter(|other| other.id() != t.id() && variant_of(&**other, t))
        .collect()
}

/// `t` is a reskin of `other`: the same family, and every class may try them alike.
pub fn variant_of(t: &dyn ObstacleType, other: &dyn ObstacleType) -> bool {
    t.family() == other.family()
        && DndClass::ALL
            .iter()
            .all(|c| t.eligibility(*c) == other.eligibility(*c))
        && t.skill() == other.skill()
        && t.breakable() == other.breakable()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_class_has_a_job() {
        super::super::register_types();
        let types = all();
        assert_eq!(classes_without_exclusive(&types), Vec::<DndClass>::new());
    }

    #[test]
    fn hidden_doors_share_an_entry() {
        super::super::register_types();
        let entries = entries();
        let doors = entries
            .iter()
            .filter(|t| t.family() == super::super::hidden::HIDDEN_DOOR_ID)
            .count();
        assert_eq!(doors, 1);
        let door = super::super::by_id(super::super::hidden::HIDDEN_DOOR_ID).unwrap();
        assert_eq!(variants(&*door).len(), 2);
    }

    #[test]
    fn fallback_sentences() {
        assert_eq!(
            fallback_sentence("Or smash it with a pickaxe."),
            "Smash it with a pickaxe."
        );
        assert_eq!(fallback_sentence("Burn it."), "Burn it.");
        assert_eq!(fallback_sentence("Or "), "Or ");
    }
}
