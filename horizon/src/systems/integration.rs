//! Systems' side of the package contracts: plugs progression, rests, Downed and the party into the
//! setters the d20, obstacles and entities packages expose. Called once from [`super::register`],
//! after `d20::register` (so the ASI contributor replaces d20's placeholder).

use mod_api::{PlayerRef, ServerHost, Text};

use super::party::synergies;
use super::progression::{self, actions};
use super::rest::{self, RestKind, RestSource};
use super::{downed, log, util};
use crate::core::{Ability, DndClass};
use crate::d20::checks::Eligibility;
use crate::d20::conditions::{self, Condition, EndReason};
use crate::d20::dice::RollBuilder;
use crate::d20::feats::{self, Feat};
use crate::d20::label::Label;
use crate::d20::scores::Skill;
use crate::d20::{Creature, sheet};
use crate::obstacles::ObstacleType;

/// Source text of the ability score improvement lines in the sheet's breakdown (Java
/// `AbilityIncreases.SOURCE`).
pub const ASI_SOURCE: &str = "Ability Score Improvement";

pub fn register() {
    // d20: class level, XP, feats, the rests rule, Downed, bosses.
    sheet::set_level_source(level);
    sheet::register(sheet::ASI, false, |host, player, c| {
        if progression::class_of(host, player.uuid()) == DndClass::None {
            return;
        }
        let progress = progression::current(host, player.uuid());
        for a in Ability::ALL {
            let n = progress.increase(a);
            if n > 0 {
                c.add(a, n, ASI_SOURCE);
            }
        }
    });
    crate::d20::traps::set_xp_sink(progression::add_xp);
    feats::set_feats_source(feats_of);
    feats::set_choose_feat(choose_feat);
    feats::set_rests_on(rests_on);
    rest::add_after_rest(after_rest);
    conditions::ticker::set_downed_source(downed::is_downed);
    downed::add_after_downed(end_conditions_on_downed);
    conditions::immunities::set_boss_check(is_boss);

    // Rests: Hit Dice and the camp watch read the sheet.
    rest::hit_dice::set_con_modifier(|host, player| sheet::modifier(host, player, Ability::Con));
    rest::camp::set_perception(|host, player, _tags| {
        sheet::check_bonus(host, player, Skill::Perception)
    });

    // Obstacles: Inspire and Assist.
    crate::obstacles::interactions::set_party(obstacle_roll, obstacle_assisters);

    // Power-up (Java `PowerUpRequests`): no specials while unable to act; a Beholder's anti-magic
    // fizzles the power after the mana check, keeping the mana.
    super::specials::add_gate(|_host, player| !conditions::can_act(Creature::player(player)));
    super::specials::add_late_gate(crate::entities::beholder::anti_magic_blocks);

    // Entities: boss fights stop rests; minions give no class XP.
    rest::add_danger(boss_danger);
    progression::events::add_no_xp(|host, entity| {
        crate::entities::boss::minions::gives_nothing(&*host, entity)
    });
}

/// The class level for the sheet's proficiency bonus.
pub fn level(host: &mut dyn ServerHost, player: u128) -> i32 {
    progression::current(host, player).level()
}

/// The feats of the player's current class, as d20 feats (unknown ids are skipped).
pub fn feats_of(host: &mut dyn ServerHost, player: u128) -> Vec<feats::FeatChoice> {
    progression::current(host, player)
        .feats
        .iter()
        .filter_map(|c| {
            Some(feats::FeatChoice {
                feat: Feat::by_id(&c.feat)?,
                ability: c.ability,
                source: match c.source {
                    progression::FeatSource::Free => feats::FeatSource::Free,
                    progression::FeatSource::Asi => feats::FeatSource::Asi,
                },
            })
        })
        .collect()
}

/// The level-up picker chose a feat: taken at the Attunement Table, paid as usual.
fn choose_feat(host: &mut dyn ServerHost, player: PlayerRef, feat: Feat, ability: Option<Ability>) {
    actions::choose_feat(host, player, feat, ability, false);
}

/// The `dnd_rests` rule, read from the first player's level (the rule is per world); on with nobody
/// online, its default.
fn rests_on(host: &mut dyn ServerHost) -> bool {
    util::players(host)
        .first()
        .is_none_or(|p| rest::rules::rests(host, *p))
}

fn after_rest(host: &mut dyn ServerHost, player: PlayerRef, kind: RestKind, _source: RestSource) {
    if kind == RestKind::Long {
        feats::after_long_rest(host, player);
    }
}

/// Going Downed ends every condition but Petrified.
fn end_conditions_on_downed(host: &mut dyn ServerHost, player: PlayerRef, _damage_type: &str) {
    conditions::end_matching(
        host,
        Creature::player(player),
        |i| i.condition != Condition::Petrified,
        EndReason::Downed,
        None,
    );
}

fn is_boss(_host: &mut dyn ServerHost, creature: Creature) -> bool {
    creature.player.is_none() && crate::entities::boss::is_boss(creature.entity.id())
}

fn boss_danger(host: &mut dyn ServerHost, player: PlayerRef) -> Option<Text> {
    crate::entities::boss::in_any_fight(host, player)
        .then(|| Text::literal("you're in a boss fight"))
}

/// Whether a class can attempt the obstacle well enough to assist (primary or secondary solver).
fn assists(eligibility: Eligibility) -> bool {
    matches!(eligibility, Eligibility::Primary | Eligibility::Secondary)
}

fn assisters(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    kind: &dyn ObstacleType,
) -> Vec<PlayerRef> {
    synergies::assisters(host, player, |class| assists(kind.eligibility(class)))
}

/// Inspire's advantage and the assist bonus on an obstacle roll (Java `PartySynergies.obstacleRoll`).
fn obstacle_roll(
    host: &mut dyn ServerHost,
    mut roll: RollBuilder,
    player: PlayerRef,
    kind: &dyn ObstacleType,
) -> RollBuilder {
    if let Some(inspirer) = synergies::inspirer(host, player) {
        roll = roll.advantage();
        log::info!(
            "[Party] Inspire: {} rolls {} with advantage ({})",
            util::name(host, player),
            kind.id(),
            inspirer.name
        );
    }
    let helpers = assisters(host, player, kind);
    if !helpers.is_empty() {
        let bonus = synergies::assist_bonus(helpers.len());
        roll = roll.bonus(Label::tr(synergies::ASSIST_LABEL), bonus);
        let names: Vec<String> = helpers.iter().map(|h| util::name(host, *h)).collect();
        log::info!(
            "[Party] Assist: {} gets +{bonus} on {} from {names:?}",
            util::name(host, player),
            kind.id()
        );
    }
    roll
}

fn obstacle_assisters(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    kind: &dyn ObstacleType,
) -> Vec<u128> {
    assisters(host, player, kind)
        .into_iter()
        .map(|p| p.uuid())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_trained_classes_assist() {
        assert!(assists(Eligibility::Primary));
        assert!(assists(Eligibility::Secondary));
        assert!(!assists(Eligibility::Untrained));
        assert!(!assists(Eligibility::None));
    }
}
