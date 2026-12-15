//! Checks and saves that use the player's character sheet (Java `SkillCheck`): the modifier is the ability
//! modifier plus proficiency plus flat bonuses, and the sheet's advantage sources apply. Add per-roll extras on
//! the builder before rolling:
//!
//! ```ignore
//! let roll = d20::checks::skill(host, player, Skill::Athletics, 15, &["obstacle"])
//!     .bonus("obstacle.dndclasses.assist", 2)
//!     .advantage_if(inspired)
//!     .roll(host);
//! d20::hud::show(host, player, &roll, Label::tr("obstacle.dndclasses.portcullis.success"));
//! ```

use mod_api::{Host, PlayerRef, ServerHost};

use crate::core::Ability;

use super::Creature;
use super::dice::{Display, RollBuilder, RollKind};
use super::scores::{RollQuery, Skill, save_translation_key};
use super::sheet;

/// A skill check: d20 + the sheet's bonus for the skill, with the sheet's advantage for these tags.
pub fn skill(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    skill: Skill,
    dc: i32,
    tags: &[&str],
) -> RollBuilder {
    let s = sheet::sheet(host, player);
    let mode = s.advantage(Some(&*host as &dyn Host), &RollQuery::check(skill, tags));
    RollBuilder::new(Creature::player(player))
        .label(skill.translation_key())
        .ability(Some(skill.ability()))
        .kind(RollKind::Check)
        .modifier(s.check(skill))
        .dc(dc)
        .reroll_natural_ones(s.reroll_natural_ones)
        .mode(mode)
}

/// A plain ability check (no skill), e.g. a STR check to force a door.
pub fn ability_check(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    ability: Ability,
    dc: i32,
    tags: &[&str],
) -> RollBuilder {
    let s = sheet::sheet(host, player);
    let mode = s.advantage(
        Some(&*host as &dyn Host),
        &RollQuery::ability_check(ability, tags),
    );
    RollBuilder::new(Creature::player(player))
        .label(ability.translation_key())
        .ability(Some(ability))
        .kind(RollKind::Check)
        .modifier(s.ability_check(ability))
        .dc(dc)
        .reroll_natural_ones(s.reroll_natural_ones)
        .mode(mode)
}

/// A bare saving throw: d20 + the sheet's save bonus, on the save lane. Monster and trap saves go through
/// `d20::saves` (exposure cache, half damage, hooks); this is the roll underneath.
pub fn save(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    ability: Ability,
    dc: i32,
    tags: &[&str],
) -> RollBuilder {
    let s = sheet::sheet(host, player);
    let mode = s.advantage(Some(&*host as &dyn Host), &RollQuery::save(ability, tags));
    RollBuilder::new(Creature::player(player))
        .label(save_translation_key(ability))
        .ability(Some(ability))
        .kind(RollKind::Save)
        .modifier(s.save(ability))
        .dc(dc)
        .reroll_natural_ones(s.reroll_natural_ones)
        .mode(mode)
        .display(Display::SaveLane)
}

/// A plain d20 with no sheet bonus (DM "flat" rolls; death saves pass kind Death).
pub fn flat(player: PlayerRef, dc: i32) -> RollBuilder {
    RollBuilder::new(Creature::player(player))
        .label("skill.dndclasses.flat")
        .kind(RollKind::Flat)
        .dc(dc)
}

/// `d20::roll_d20`: a raw d20 for a player with a given advantage, no modifier, shown nowhere.
pub fn roll_d20(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    advantage: super::dice::Advantage,
) -> super::dice::Roll {
    RollBuilder::new(Creature::player(player))
        .kind(RollKind::Flat)
        .mode(advantage)
        .display(Display::Silent)
        .roll(host)
}

/// Whether a class may attempt a class-gated check (obstacles). It only gates the attempt and orders the classes
/// named in hints; the modifier always comes from the character sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Eligibility {
    /// The class the check is built for (named first in hints).
    Primary,
    /// A class that can also do it.
    Secondary,
    /// Anyone may try (not named in hints).
    Untrained,
    /// Not allowed to try at all.
    None,
}

impl Eligibility {
    pub fn can_try(self) -> bool {
        self != Eligibility::None
    }
}
