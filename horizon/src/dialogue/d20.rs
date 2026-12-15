//! Dialogue checks on the d20 package (Java `SkillCheck.builder(player, skill, dc, "dialogue")
//! .disadvantageIf(..).roll()` and `D20.show`).

use mod_api::ServerHost;

use crate::d20::{Label, Skill, checks};
use crate::quest::util::PlayerId;

/// One check's result, as the dialogue reports it.
#[derive(Clone, Debug)]
pub struct Roll {
    pub total: i32,
    pub passed: bool,
    roll: Option<crate::d20::Roll>,
}

/// Rolls `skill` for `player` against `dc`, with the sheet's modifier and advantage for the "dialogue" tag.
pub fn skill_check(host: &mut dyn ServerHost, player: PlayerId, skill: &str, dc: i32, disadvantage: bool) -> Roll {
    let Some(p) = host.player(player) else { return Roll { total: 0, passed: false, roll: None } };
    let roll = match Skill::by_id(skill) {
        Some(s) => checks::skill(host, p, s, dc, &["dialogue"]),
        None => checks::flat(p, dc),
    }
    .disadvantage_if(disadvantage)
    .roll(host);
    crate::d20::log(roll.log_line(&crate::quest::host::name(host, player)));
    Roll { total: roll.total(), passed: roll.succeeded(), roll: Some(roll) }
}

/// Plays the roll on the d20 HUD with `detail` under it (Java `D20.show`).
pub fn show(host: &mut dyn ServerHost, player: PlayerId, roll: &Roll, detail: Label) {
    if let (Some(p), Some(r)) = (host.player(player), &roll.roll) {
        crate::d20::hud::show(host, p, r, detail);
    }
}
