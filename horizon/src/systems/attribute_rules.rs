//! Class rules that keep a temporary attribute modifier in step with the player's class (Java
//! `ClassAttributeRules`): Monk armour penalty, Artificer damage, Paladin Nether weakness. Each
//! rule is idempotent: it adds its modifier when it should apply and removes it otherwise.
//!
//! Rules run on a class change, join, respawn and dimension change, and every
//! [`INTERVAL_TICKS`] ticks for everyone; a rule with an `every_tick` filter also runs every tick
//! for the players it picks. The skill-tree attribute bonuses (Java `AttributeBonus`) are kept up
//! to date here too.

use std::sync::RwLock;

use mod_api::{AttributeModifier, Identifier, ModifierLifetime, PlayerRef, ServerHost};

use super::{progression, specials, util};

/// How often every rule is re-checked for every player.
pub const INTERVAL_TICKS: u64 = 20;

pub type Rule = fn(&mut dyn ServerHost, PlayerRef);
pub type EveryTick = fn(&mut dyn ServerHost, PlayerRef) -> bool;

static RULES: RwLock<Vec<(Rule, Option<EveryTick>)>> = RwLock::new(Vec::new());

/// Adds a rule that runs on class change, join, respawn, dimension change and every second.
pub fn add(rule: Rule) {
    RULES
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push((rule, None));
}

/// As [`add`], and also every tick for the players `every_tick` picks.
pub fn add_every_tick(rule: Rule, every_tick: EveryTick) {
    RULES
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push((rule, Some(every_tick)));
}

fn rules() -> Vec<(Rule, Option<EveryTick>)> {
    RULES.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Brings every rule's modifiers up to date for the player.
pub fn apply(host: &mut dyn ServerHost, player: PlayerRef) {
    for (rule, _) in rules() {
        rule(host, player);
    }
    apply_skill_bonuses(host, player);
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let sweep = tick.is_multiple_of(INTERVAL_TICKS);
    let rules = rules();
    for player in util::players(host) {
        for (rule, every_tick) in &rules {
            if sweep || every_tick.is_some_and(|f| f(host, player)) {
                rule(host, player);
            }
        }
        if sweep {
            apply_skill_bonuses(host, player);
        }
    }
}

/// Passives that are just an attribute bonus: on while the passive is equipped (or, for a
/// subclass id, while that subclass is chosen) in the current class, off otherwise, for every
/// class's bonuses so a class change removes the old ones.
pub fn apply_skill_bonuses(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(living) = util::living(host, player) else {
        return;
    };
    let progress = progression::current(host, player.uuid());
    for special in specials::all() {
        for bonus in special.attribute_bonuses() {
            let on = special.class() == progress.class
                && (progress.has_passive(&bonus.skill) || progress.has_subclass(&bonus.skill));
            let Ok(id) = Identifier::parse(&bonus.modifier_id()) else {
                continue;
            };
            let present = living
                .attribute_modifiers(host, &bonus.attribute)
                .is_some_and(|mods| mods.iter().any(|m| m.id == id));
            if on && !present {
                let modifier = AttributeModifier::new(id, bonus.amount, bonus.operation);
                living.add_attribute_modifier(
                    host,
                    &bonus.attribute,
                    modifier,
                    ModifierLifetime::Transient,
                );
            } else if !on && present {
                living.remove_attribute_modifier(host, &bonus.attribute, &id);
            }
        }
    }
}
