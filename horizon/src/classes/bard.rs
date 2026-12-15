//! Bard (Java `ActiveTargetGoalMixin`, `StatusEffectMixin`, `BardSkills.animalFriends`,
//! `Misc/BardCompanions`). Attributes are the systems package's `ClassStats`.
//!
//! - Hostile mobs don't pick a Bard as a target ([`super::on_change_target`]).
//! - Poison heals: each poison tick gives 1 health back instead of hurting.
//! - Animal Friends: unlocked animals nearby become companions (tagged with their Bard) and go
//!   after the nearest hostile mob.

use mod_api::{EntityRef, GoalSpec, LivingRef, ServerHost, Text};

use super::common::{self, per_rank};
use crate::core::DndClass;

/// Animal Friends: radius and companion cap per rank.
pub const ANIMAL_FRIENDS_RADIUS: [f64; 4] = [10.0, 12.0, 14.0, 16.0];
pub const ANIMAL_FRIENDS_CAP: [usize; 4] = [3, 4, 5, 6];

/// Every new Bard has this animal unlocked.
pub const STARTER_ANIMAL: &str = "minecraft:wolf";
/// Animals within this many blocks of a Bard's song are learned.
pub const CHARM_RADIUS: f64 = 8.0;
/// The companion's owner is a command tag `dnd_bard_companion:<uuid>`, as in the Java.
pub const TAG_PREFIX: &str = "dnd_bard_companion:";

/// The Animal Friends rank an animal needs to be unlocked; others can't be learned.
pub fn tier(entity_type: &str) -> Option<u8> {
    Some(match entity_type.strip_prefix("minecraft:")? {
        "wolf" | "cat" | "fox" | "parrot" | "cow" | "pig" | "sheep" | "chicken" | "rabbit"
        | "mooshroom" | "horse" | "donkey" | "mule" => 1,
        "goat" | "llama" | "trader_llama" | "bee" => 2,
        "polar_bear" | "panda" => 3,
        "iron_golem" | "hoglin" => 4,
        _ => return None,
    })
}

/// Farm animals follow but can't fight; rabbits are the exception (`BardCompanions.canFight`).
pub fn can_fight(entity_type: &str) -> bool {
    !matches!(
        entity_type
            .strip_prefix("minecraft:")
            .unwrap_or(entity_type),
        "parrot"
            | "cow"
            | "pig"
            | "sheep"
            | "chicken"
            | "mooshroom"
            | "horse"
            | "donkey"
            | "mule"
            | "llama"
            | "trader_llama"
    )
}

/// Animals the Bard has unlocked in the bestiary.
pub fn bestiary(host: &mut dyn ServerHost, player: u128) -> Vec<String> {
    let mut unlocked = crate::systems::progression::get(host, player, DndClass::Bard).bestiary;
    if !unlocked.iter().any(|e| e == STARTER_ANIMAL) {
        unlocked.push(STARTER_ANIMAL.to_owned());
    }
    unlocked
}

fn tag_for(player: u128) -> String {
    format!("{TAG_PREFIX}{}", uuid_string(player))
}

/// A UUID as the hyphenated string Java's `getUuidAsString` writes.
pub fn uuid_string(uuid: u128) -> String {
    let h = format!("{uuid:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

pub fn companion_owner(host: &dyn mod_api::Host, entity: EntityRef) -> Option<String> {
    entity
        .tags(host)?
        .into_iter()
        .find_map(|t| t.strip_prefix(TAG_PREFIX).map(str::to_owned))
}

pub fn is_companion_of(host: &dyn mod_api::Host, entity: EntityRef, player: u128) -> bool {
    companion_owner(host, entity).is_some_and(|o| o == uuid_string(player))
}

/// The Bard's companions loaded in the player's level (the cap counts these).
fn companions(host: &mut dyn ServerHost, player: u128) -> Vec<EntityRef> {
    let Some(level) = host.player(player).and_then(|p| p.level(host)) else {
        return Vec::new();
    };
    let tag = tag_for(player);
    level
        .all_entities(host)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.tags(host).is_some_and(|t| t.contains(&tag)))
        .filter(|e| host.living(*e).is_some_and(|l| common::is_alive(host, l)))
        .collect()
}

/// Makes `mob` (of entity type `kind`) a companion of `player` (Java `BardCompanions.adopt`): tamed,
/// tagged for the player, persistent, calmed, and given a melee goal if it can fight. Also used for the
/// owlbear an obstacle's critical success wins. There is no timed adoption: a companion stays one.
pub fn adopt(host: &mut dyn ServerHost, mob: LivingRef, player: u128, kind: &str) {
    let entity = mob.entity();
    if mob.is_tamed(host) == Some(false) {
        // TODO(horizon-api): `TameableEntity.setOwner` — the tamed flag is settable but not the owner.
        mob.set_tamed(host, true);
    }
    // TODO(horizon-api): fox trust (`FoxEntity.addTrustedUuid`), iron golem `setPlayerCreated`, hoglin
    // `setImmuneToZombification` have no API.
    entity.add_tag(host, &tag_for(player));
    if let Some(m) = host.mob(entity) {
        m.set_persistence_required(host);
        m.set_target(host, None);
        m.set_brain_target(host, None);
        if can_fight(kind) {
            m.add_goal(
                host,
                2,
                &GoalSpec::MeleeAttack {
                    speed: 1.2,
                    follow_unseen: true,
                },
            );
        }
        // TODO(horizon-api): no "follow a player" goal spec (`BardCompanions` follow/teleport goal), nor a
        // defend-owner target goal; companions fight what they're pointed at but don't trail the Bard.
    }
}

/// Played an instrument (Java `BardSkills.charmAnimals`): every tiered animal within [`CHARM_RADIUS`] that's
/// alive, not tamed and not a companion is learned.
pub fn charm_animals(host: &mut dyn ServerHost, player: u128) {
    if common::class_of(host, player) != DndClass::Bard {
        return;
    }
    let Some(p) = host.player(player) else {
        return;
    };
    let Some(center) = p.entity().position(host) else {
        return;
    };
    let learned = crate::systems::progression::current(host, player).learned;
    let animals: Vec<(LivingRef, String)> =
        common::living_within(host, p.entity(), center, CHARM_RADIUS)
            .into_iter()
            .filter(|l| {
                common::is_alive(host, *l)
                    && companion_owner(host, l.entity()).is_none()
                    && l.owner(host).is_none()
                    && l.entity()
                        .distance_to_sqr(host, center)
                        .is_some_and(|d| d <= CHARM_RADIUS * CHARM_RADIUS)
            })
            .filter_map(|l| {
                let kind = common::entity_type(host, l.entity())?;
                tier(&kind).map(|_| (l, kind))
            })
            .collect();
    let mut charmed: Vec<String> = Vec::new();
    for (animal, kind) in animals {
        if learned.contains(&kind) || charmed.contains(&kind) {
            continue;
        }
        if crate::systems::progression::actions::learn(host, p, &kind) {
            super::fx::particles(host, animal.entity(), "minecraft:heart", 5, 0.4);
            charmed.push(kind);
        }
    }
    if charmed.is_empty() {
        return;
    }
    // Replaces `learn`'s "Learned ..." line with one for the whole song.
    let one = charmed.len() == 1;
    let mut line = Text::literal(if one { "Charmed a " } else { "Charmed " });
    for (i, kind) in charmed.iter().enumerate() {
        if i > 0 {
            line = line.append(Text::literal(", "));
        }
        line = line.append(crate::systems::progression::actions::entity_name(kind));
    }
    let line = line.append(Text::literal(format!(
        ": unlock {} at an Attunement Table.",
        if one { "it" } else { "them" }
    )));
    common::action_bar(
        host,
        p,
        crate::systems::util::style(line, |s| s.color = Some("dark_green".into())),
    );
}

/// Animal Friends.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let radius = per_rank(&ANIMAL_FRIENDS_RADIUS, rank);
    let cap = per_rank(&ANIMAL_FRIENDS_CAP, rank);
    let unlocked = bestiary(host, player);
    let mut count = companions(host, player).len();
    let Some(center) = p.entity().position(host) else {
        return false;
    };
    let mut nearby: Vec<(f64, LivingRef, String)> =
        common::living_within(host, p.entity(), center, radius)
            .into_iter()
            .filter(|l| {
                common::is_alive(host, *l)
                    && host.mob(l.entity()).is_some()
                    && !crate::entities::boss::is_boss(l.entity().id())
            })
            .filter_map(|l| {
                let kind = common::entity_type(host, l.entity())?;
                unlocked.contains(&kind).then(|| {
                    (
                        l.entity().distance_to_sqr(host, center).unwrap_or(0.0),
                        l,
                        kind,
                    )
                })
            })
            .collect();
    nearby.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut adopted = 0;
    for (_, mob, kind) in &nearby {
        if companion_owner(host, mob.entity()).is_some() {
            continue;
        }
        if mob.owner(host).is_some_and(|o| o != player) {
            continue; // Someone else's pet stays theirs
        }
        if count >= cap {
            let text = common::msg_args(
                "bard.companion_cap",
                "You can't lead more than %s companions.",
                "yellow",
                vec![Text::literal(cap.to_string())],
            );
            common::action_bar(host, p, text);
            break;
        }
        adopt(host, *mob, player, kind);
        if let Some(bard) = host.player(player) {
            crate::magic::wondrous::lute::empower_companion(host, *mob, bard);
        }
        super::fx::particles(host, mob.entity(), "minecraft:heart", 4, 0.3);
        count += 1;
        adopted += 1;
    }

    // Point every companion in range that can fight at the nearest hostile mob (not creepers or bosses).
    let hostiles: Vec<LivingRef> = common::living_within(host, p.entity(), center, radius)
        .into_iter()
        .filter(|h| {
            common::is_alive(host, *h)
                && common::is_monster(host, h.entity())
                && common::entity_type(host, h.entity()).is_some_and(|k| k != "minecraft:creeper")
                && !crate::entities::boss::is_boss(h.entity().id())
                && companion_owner(host, h.entity()).is_none()
        })
        .collect();
    for companion in companions(host, player) {
        let Some(kind) = common::entity_type(host, companion) else {
            continue;
        };
        if !can_fight(&kind)
            || companion
                .distance_to_sqr(host, center)
                .is_none_or(|d| d > radius * radius)
        {
            continue;
        }
        let Some(at) = companion.position(host) else {
            continue;
        };
        let nearest = hostiles
            .iter()
            .filter_map(|h| h.entity().distance_to_sqr(host, at).map(|d| (d, *h)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let (Some(m), Some((_, target))) = (host.mob(companion), nearest) {
            m.set_target(host, Some(target));
        }
    }
    if adopted == 0 && count < cap && nearby.is_empty() {
        let text = common::msg(
            "bard.no_animals_nearby",
            "None of your unlocked animals are nearby.",
            "gray",
        );
        common::action_bar(host, p, text);
    }
    super::fx::sound(host, p.entity(), "minecraft:entity.parrot.ambient");
    super::fx::particles(host, p.entity(), "minecraft:note", 20, 0.5);
    true
}

/// A companion never targets its Bard, the Bard's other companions (`BardCompanions.blocksTarget`).
pub fn blocks_target(
    host: &dyn mod_api::Host,
    mob: EntityRef,
    target: EntityRef,
    target_uuid: Option<u128>,
) -> bool {
    let Some(owner) = mob.tags(host).and_then(|t| {
        t.into_iter()
            .find_map(|t| t.strip_prefix(TAG_PREFIX).map(str::to_owned))
    }) else {
        return false;
    };
    if target_uuid.is_some_and(|u| uuid_string(u) == owner) {
        return true;
    }
    // The Bard's party members are friends too.
    if let Some(t) = target_uuid
        && common::cached_party(t)
            .iter()
            .any(|m| uuid_string(*m) == owner)
    {
        return true;
    }
    target.tags(host).is_some_and(|t| {
        t.iter()
            .any(|t| t.strip_prefix(TAG_PREFIX) == Some(owner.as_str()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers() {
        assert_eq!(tier("minecraft:wolf"), Some(1));
        assert_eq!(tier("minecraft:bee"), Some(2));
        assert_eq!(tier("minecraft:iron_golem"), Some(4));
        assert_eq!(tier("minecraft:turtle"), None);
        assert!(can_fight("minecraft:rabbit"));
        assert!(!can_fight("minecraft:cow"));
    }

    #[test]
    fn uuid_format() {
        assert_eq!(
            uuid_string(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
    }
}
