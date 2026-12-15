//! Stand-ins for the d20 package's rolls (Java `D20`, `SkillCheck`), so dialogue checks work before
//! the packages merge.
// TODO(merge): d20 — replace with `d20::roll_d20` and the skill check builder (`SkillCheck.builder(
// player, skill, dc, "dialogue").disadvantageIf(..).roll()`), which add the character sheet's skill
// modifier and play the roll on the d20 HUD (`D20.show`).

use mod_api::{ServerHost, Text};

use crate::quest::util::{self, PlayerId};

/// One check's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Roll {
    /// The die (the kept one with disadvantage).
    pub natural: i32,
    pub modifier: i32,
    pub total: i32,
    pub passed: bool,
}

/// A d20: 1 to 20.
pub fn roll_d20() -> i32 {
    util::random_int(20) + 1
}

/// Two dice, the lower kept, with disadvantage.
pub fn roll_with(disadvantage: bool, mut die: impl FnMut() -> i32) -> i32 {
    let first = die();
    if disadvantage {
        first.min(die())
    } else {
        first
    }
}

/// A check outcome from the die and modifier: a natural 20 always passes and a natural 1 always
/// fails, as `D20.Outcome` does for checks.
pub fn outcome(natural: i32, modifier: i32, dc: i32) -> Roll {
    let total = natural + modifier;
    let passed = natural == 20 || natural != 1 && total >= dc;
    Roll {
        natural,
        modifier,
        total,
        passed,
    }
}

/// Rolls `skill` for `player` against `dc`.
pub fn skill_check(
    host: &mut dyn ServerHost,
    player: PlayerId,
    skill: &str,
    dc: i32,
    disadvantage: bool,
) -> Roll {
    let modifier = skill_modifier(host, player, skill);
    outcome(roll_with(disadvantage, roll_d20), modifier, dc)
}

/// The character sheet's modifier for `skill`.
// TODO(merge): d20 — read the sheet (ability modifier + proficiency) from the d20 package.
fn skill_modifier(_host: &mut dyn ServerHost, _player: PlayerId, _skill: &str) -> i32 {
    0
}

/// Shows the roll (Java `D20.show`: the d20 HUD); here a chat line `d20 (n) + m = total vs DC`.
// TODO(merge): d20 — play it on the d20 HUD instead.
pub fn show(host: &mut dyn ServerHost, player: PlayerId, roll: Roll, dc: i32, label: Text) {
    let mut line = label;
    line.children.push(util::lit(format!(
        " (d20 {} {} {} = {} vs DC {dc})",
        roll.natural,
        if roll.modifier < 0 { '-' } else { '+' },
        roll.modifier.abs(),
        roll.total
    )));
    crate::quest::host::tell(host, player, line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_rolls_decide() {
        assert!(outcome(20, -5, 30).passed);
        assert!(!outcome(1, 10, 2).passed);
        assert!(outcome(10, 4, 14).passed);
        assert!(!outcome(10, 3, 14).passed);
    }

    #[test]
    fn disadvantage_keeps_the_lower() {
        let mut dice = [15, 4].into_iter();
        assert_eq!(roll_with(true, || dice.next().unwrap()), 4);
        let mut dice = [15, 4].into_iter();
        assert_eq!(roll_with(false, || dice.next().unwrap()), 15);
        for _ in 0..100 {
            assert!((1..=20).contains(&roll_d20()));
        }
    }
}
