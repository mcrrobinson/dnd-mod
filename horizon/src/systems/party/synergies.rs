//! Role synergies (Java `PartySynergies`): passive bonuses between members of the same party,
//! keyed on each member's primary [`PartyRole`]. Solo players, and players with no party nearby,
//! get none. Dungeon Masters and Downed members neither give nor get them.
//!
//! - Bodyguard (Tank): a hostile mob that hurts a member within 12 blocks of a party Tank turns
//!   on the Tank 30% of the time.
//! - Triage (Healer): a Healer's heals on another member heal +25% (Regeneration lasts 25%
//!   longer); holding a Downed member stabilises them 3x as fast.
//! - Opportunist (Damage): +15% damage to a mob whose target is a party Tank.
//! - Inspire (Support): members within 8 blocks of a party Support roll obstacle checks with
//!   advantage.
//! - Scout (Utility): obstacle hints from 12 blocks within 16 blocks of a Utility (client side).
//! - Balanced party: 3 / 4 / 5 roles among the class-XP sharers give +10 / 15 / 20% class XP.
//! - Assist: members within 6 blocks who could attempt the obstacle add +2 (at most +2).
//!
//! Hirelings (campaign package) count with their role through [`add_side_roles`].

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, RwLock};

use mod_api::{EntityRef, MobCategory, PlayerRef, ServerHost, Text};

use super::{PlayerInfo, SHARE_RADIUS, nearby_members, player_by_entity, same_party, with_loaded};
use crate::core::{CHARACTER, DndClass};
use crate::systems::class_info::{self, PartyRole};
use crate::systems::{downed, log, util};

pub const BODYGUARD_RADIUS: f64 = 12.0;
pub const BODYGUARD_CHANCE: f32 = 0.30;
pub const TRIAGE_MULTIPLIER: f32 = 1.25;
/// Hold ticks a Healer adds per tick when stabilising a Downed member (60 ticks becomes 20).
pub const TRIAGE_STABILISE_RATE: i32 = 3;
pub const OPPORTUNIST_MULTIPLIER: f32 = 1.15;
pub const INSPIRE_RADIUS: f64 = 8.0;
pub const SCOUT_RADIUS: f64 = 16.0;
pub const SCOUT_HINT_RANGE: f64 = 12.0;
pub const ASSIST_RADIUS: f64 = 6.0;
pub const ASSIST_BONUS: i32 = 2;
pub const ASSIST_MAX: i32 = 2;
/// Class XP bonus by the number of distinct primary roles: index 3, 4 and 5.
const BALANCED_BONUS: [f64; 6] = [0.0, 0.0, 0.0, 0.10, 0.15, 0.20];
/// HUD label of the assist bonus ("+2 assist").
pub const ASSIST_LABEL: &str = "obstacle.dndclasses.assist";

// ---- Extension points ----

/// Someone who brings a role to the party: a player or a hireling.
#[derive(Clone, Debug, PartialEq)]
pub struct RoleHolder {
    pub name: String,
    pub role: PartyRole,
    pub entity: EntityRef,
    /// A hireling, not a player.
    pub hireling: bool,
}

/// The active hirelings serving the player's side within a radius (Java
/// `HirelingAbilities.sideHirelings`).
pub type SideRoles = fn(&mut dyn ServerHost, PlayerRef, f64) -> Vec<RoleHolder>;
/// Whether a player sits out of synergies and the party HUD (a Dungeon Master).
pub type Excluded = fn(&mut dyn ServerHost, u128) -> bool;

static SIDE_ROLES: RwLock<Vec<SideRoles>> = RwLock::new(Vec::new());
static EXCLUDED: RwLock<Vec<Excluded>> = RwLock::new(Vec::new());

/// Hirelings: the campaign package adds its `sideHirelings` here.
pub fn add_side_roles(f: SideRoles) {
    SIDE_ROLES
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

/// Dungeon Masters: the campaign package adds its `isDm` here.
pub fn add_excluded(f: Excluded) {
    EXCLUDED.write().unwrap_or_else(|e| e.into_inner()).push(f);
}

/// Whether the player is excluded (a Dungeon Master).
pub fn is_excluded(host: &mut dyn ServerHost, player: u128) -> bool {
    let checks = EXCLUDED.read().unwrap_or_else(|e| e.into_inner()).clone();
    checks.into_iter().any(|f| f(host, player))
}

fn side_roles(host: &mut dyn ServerHost, player: PlayerRef, radius: f64) -> Vec<RoleHolder> {
    let sources = SIDE_ROLES.read().unwrap_or_else(|e| e.into_inner()).clone();
    sources
        .into_iter()
        .flat_map(|f| f(host, player, radius))
        .collect()
}

// ---- Roles ----

/// A class's primary role, `None` with no class.
pub fn class_role(class: DndClass) -> Option<PartyRole> {
    if class == DndClass::None {
        return None;
    }
    class_info::class(class).map(|i| i.role)
}

/// A player's primary role, `None` with no class.
pub fn role_of(host: &mut dyn ServerHost, player: u128) -> Option<PartyRole> {
    class_role(
        CHARACTER
            .get(host, mod_api::Holder::Player(player))
            .unwrap_or_default()
            .class,
    )
}

/// Whether a member can give or take synergies: not a DM, not Downed.
pub fn active(host: &mut dyn ServerHost, player: u128) -> bool {
    !is_excluded(host, player) && !downed::is_downed(host, player)
}

/// Party members within `radius` who can take part (excluding the player).
pub fn members(host: &mut dyn ServerHost, player: PlayerRef, radius: f64) -> Vec<PlayerRef> {
    nearby_members(host, player, radius)
        .into_iter()
        .filter(|m| active(host, m.uuid()))
        .collect()
}

/// The roles around the player within `radius`: their own, their active party members' and the
/// hirelings of their side.
pub fn roles_near(host: &mut dyn ServerHost, player: PlayerRef, radius: f64) -> Vec<RoleHolder> {
    let mut roles = Vec::new();
    if !active(host, player.uuid()) {
        return roles;
    }
    for p in std::iter::once(player).chain(members(host, player, radius)) {
        if let Some(role) = role_of(host, p.uuid()) {
            roles.push(RoleHolder {
                name: util::name(host, p),
                role,
                entity: p.entity(),
                hireling: false,
            });
        }
    }
    roles.extend(side_roles(host, player, radius));
    roles
}

// ---- Bodyguard ----

/// Hits by mobs on players, recorded in the damage hook and resolved on the next server tick
/// (the damage hooks can't retarget a mob).
static HITS: Mutex<Vec<(u128, EntityRef)>> = Mutex::new(Vec::new());

/// A mob hurt a player: it may turn on a nearby party Tank.
pub fn record_hit(victim: u128, mob: EntityRef) {
    HITS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((victim, mob));
}

pub fn server_tick(host: &mut dyn ServerHost) {
    let hits = std::mem::take(&mut *HITS.lock().unwrap_or_else(|e| e.into_inner()));
    for (victim, mob) in hits {
        if let Some(victim) = host.player(victim) {
            bodyguard(host, victim, mob);
        }
    }
}

/// With a party Tank (not the victim) within 12 blocks of the mob, the mob may switch its target
/// to the nearest such Tank.
pub fn bodyguard(host: &mut dyn ServerHost, victim: PlayerRef, mob_entity: EntityRef) {
    let Some(mob) = host.mob(mob_entity) else {
        return;
    };
    let Some(mob_living) = host.living(mob_entity) else {
        return;
    };
    if mob_entity.classification(host) != Some(MobCategory::Monster)
        || !mob_living.alive(host).unwrap_or(false)
        || !active(host, victim.uuid())
    {
        return;
    }
    let tank_hirelings = side_roles(host, victim, SHARE_RADIUS);
    if let Some(current) = mob.target(host) {
        let current = current.entity();
        let on_party_tank = player_by_entity(current.id()).is_some_and(|p| {
            p.uuid != victim.uuid()
                && p.role == Some(PartyRole::Tank)
                && same_party(host, p.uuid, victim.uuid())
        });
        let on_tank_hireling = tank_hirelings
            .iter()
            .any(|h| h.role == PartyRole::Tank && h.entity == current);
        if on_party_tank || on_tank_hireling {
            return; // already on a Tank
        }
    }
    let Some(mob_pos) = mob_entity.position(host) else {
        return;
    };
    let dist = |host: &dyn ServerHost, e: EntityRef| {
        e.position(host)
            .map(|p| (0..3).map(|i| (p[i] - mob_pos[i]).powi(2)).sum::<f64>())
            .unwrap_or(f64::MAX)
    };
    let mut best = BODYGUARD_RADIUS * BODYGUARD_RADIUS;
    let mut tank: Option<(EntityRef, String, Option<PlayerRef>)> = None;
    for member in nearby_members(host, victim, SHARE_RADIUS) {
        let d = dist(host, member.entity());
        if active(host, member.uuid())
            && role_of(host, member.uuid()) == Some(PartyRole::Tank)
            && d <= best
        {
            tank = Some((member.entity(), util::name(host, member), Some(member)));
            best = d;
        }
    }
    for h in tank_hirelings
        .into_iter()
        .filter(|h| h.role == PartyRole::Tank)
    {
        let d = dist(host, h.entity);
        if d <= best {
            tank = Some((h.entity, h.name, None));
            best = d;
        }
    }
    let Some((tank_entity, tank_name, tank_player)) = tank else {
        return;
    };
    let roll = util::random_float();
    let switched = roll < BODYGUARD_CHANCE;
    let mob_name = mob_entity.name(host).unwrap_or_default();
    let victim_name = util::name(host, victim);
    log::info!(
        "[Party] Bodyguard: {mob_name} hit {victim_name}, {tank_name} is {:.1} blocks away, roll {roll:.2} vs {BODYGUARD_CHANCE} -> {}",
        best.sqrt(),
        if switched { "retarget" } else { "stays" }
    );
    if !switched {
        return;
    }
    let Some(tank_living) = host.living(tank_entity) else {
        return;
    };
    let _ = mob.set_target(host, Some(tank_living));
    match tank_player {
        Some(p) => util::action_bar(
            host,
            p,
            Text::translate(
                "party.dndclasses.bodyguard",
                vec![Text::literal(mob_name), Text::literal(victim_name)],
            ),
        ),
        None => {
            let first = tank_name.trim_end_matches(" (hireling)").to_owned();
            util::action_bar(
                host,
                victim,
                Text::translate(
                    "party.dndclasses.bodyguard.hireling",
                    vec![Text::literal(first), Text::literal(mob_name)],
                ),
            )
        }
    }
}

// ---- Triage ----

fn triages(host: &mut dyn ServerHost, healer: PlayerRef, target: u128) -> bool {
    target != healer.uuid()
        && active(host, healer.uuid())
        && !is_excluded(host, target)
        && role_of(host, healer.uuid()) == Some(PartyRole::Healer)
        && same_party(host, healer.uuid(), target)
}

/// A Healer's heal on `target` (a player): +25% on another party member.
pub fn triage(host: &mut dyn ServerHost, healer: PlayerRef, target: u128, amount: f32) -> f32 {
    if !triages(host, healer, target) {
        return amount;
    }
    let boosted = amount * TRIAGE_MULTIPLIER;
    log::info!(
        "[Party] Triage: {} heals {} for {boosted} instead of {amount}",
        util::name(host, healer),
        target_name(host, target)
    );
    boosted
}

/// A Healer's Regeneration on `target`: lasts 25% longer on another party member.
pub fn triage_ticks(host: &mut dyn ServerHost, healer: PlayerRef, target: u128, ticks: i32) -> i32 {
    if !triages(host, healer, target) {
        return ticks;
    }
    let boosted = (ticks as f32 * TRIAGE_MULTIPLIER).round() as i32;
    log::info!(
        "[Party] Triage: {} gives {} {boosted} ticks of Regeneration instead of {ticks}",
        util::name(host, healer),
        target_name(host, target)
    );
    boosted
}

/// Hold ticks per tick when `helper` stabilises `target`: faster for a party Healer.
pub fn stabilise_rate(host: &mut dyn ServerHost, helper: PlayerRef, target: u128) -> i32 {
    if triages(host, helper, target) {
        TRIAGE_STABILISE_RATE
    } else {
        1
    }
}

fn target_name(host: &mut dyn ServerHost, uuid: u128) -> String {
    host.player(uuid)
        .map(|p| util::name(host, p))
        .unwrap_or_else(|| super::short_uuid(uuid))
}

// ---- Opportunist ----

/// Mob entity id -> its target's entity id, from `living_change_target`.
static TARGETS: Mutex<Option<HashMap<u32, u32>>> = Mutex::new(None);
/// Entity ids of active Tank hirelings, refreshed by the campaign package's side roles each tick.
static TANK_HIRELINGS: Mutex<Vec<(u32, u128)>> = Mutex::new(Vec::new());

/// Every (mob, target) entity id pair seen by `living_change_target`.
pub fn targets() -> Vec<(u32, u32)> {
    TARGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|m| m.iter().map(|(a, b)| (*a, *b)).collect())
        .unwrap_or_default()
}

/// `living_change_target`: remembers who each mob is after.
pub fn on_change_target(mob: u32, target: Option<u32>) {
    let mut targets = TARGETS.lock().unwrap_or_else(|e| e.into_inner());
    let map = targets.get_or_insert_with(HashMap::new);
    match target {
        Some(t) => map.insert(mob, t),
        None => map.remove(&mob),
    };
}

/// Records the Tank hirelings around each player, for Opportunist in the damage hook.
pub fn refresh_tank_hirelings(host: &mut dyn ServerHost) {
    let mut tanks = Vec::new();
    if !SIDE_ROLES
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty()
    {
        for p in util::players(host) {
            for h in side_roles(host, p, SHARE_RADIUS) {
                if h.role == PartyRole::Tank {
                    tanks.push((h.entity.id(), p.uuid()));
                }
            }
        }
    }
    *TANK_HIRELINGS.lock().unwrap_or_else(|e| e.into_inner()) = tanks;
}

/// The multiplier on a hit by `attacker` on mob `target` (entity ids): +15% for a party Damage
/// dealer when the mob is on a party Tank or a Tank hireling of their side.
pub fn opportunist_multiplier(attacker: u32, target: u32) -> f32 {
    let Some(player) = player_by_entity(attacker) else {
        return 1.0;
    };
    if player.role != Some(PartyRole::Damage) || !player.active {
        return 1.0;
    }
    let Some(mob_target) = TARGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&target).copied())
    else {
        return 1.0;
    };
    let on_tank = player_by_entity(mob_target).is_some_and(|tank: PlayerInfo| {
        tank.uuid != player.uuid
            && tank.role == Some(PartyRole::Tank)
            && tank.active
            && with_loaded(|m| m.party(player.uuid).is_some_and(|p| p.contains(tank.uuid)))
                .unwrap_or(false)
    });
    let on_hireling = TANK_HIRELINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|(id, owner)| {
            *id == mob_target
                && (*owner == player.uuid
                    || with_loaded(|m| m.party(player.uuid).is_some_and(|p| p.contains(*owner)))
                        .unwrap_or(false))
        });
    if on_tank || on_hireling {
        log::info!(
            "[Party] Opportunist: hit on {target} (on {mob_target}) x{OPPORTUNIST_MULTIPLIER}"
        );
        OPPORTUNIST_MULTIPLIER
    } else {
        1.0
    }
}

// ---- Obstacle checks: Inspire and Assist ----

/// Who inspires the player: a party Support or Support hireling within 8 blocks (not the player).
pub fn inspirer(host: &mut dyn ServerHost, player: PlayerRef) -> Option<RoleHolder> {
    roles_near(host, player, INSPIRE_RADIUS)
        .into_iter()
        .find(|h| h.role == PartyRole::Support && h.entity != player.entity())
}

/// Party members within 6 blocks who could attempt the obstacle themselves; `can_attempt` says
/// whether a class is a primary or secondary solver (d20's `ObstacleType.eligibility`).
pub fn assisters(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    can_attempt: impl Fn(DndClass) -> bool,
) -> Vec<PlayerRef> {
    if !active(host, player.uuid()) {
        return Vec::new();
    }
    members(host, player, ASSIST_RADIUS)
        .into_iter()
        .filter(|m| {
            can_attempt(
                CHARACTER
                    .get(host, mod_api::Holder::Player(m.uuid()))
                    .unwrap_or_default()
                    .class,
            )
        })
        .collect()
}

/// The assist bonus for that many helpers.
pub fn assist_bonus(helpers: usize) -> i32 {
    (ASSIST_BONUS * helpers as i32).min(ASSIST_MAX)
}

// ---- Balanced party ----

/// How many different primary roles there are among the sharers and the hirelings with them.
pub fn distinct_roles(
    host: &mut dyn ServerHost,
    sharers: &[PlayerRef],
    hirelings: &[RoleHolder],
) -> usize {
    let mut roles = BTreeSet::new();
    for m in sharers {
        if let Some(role) = role_of(host, m.uuid())
            && active(host, m.uuid())
        {
            roles.insert(role.id());
        }
    }
    roles.extend(hirelings.iter().map(|h| h.role.id()));
    roles.len()
}

/// The hirelings near the collector whose roles count for a Balanced party.
pub fn sharing_hirelings(
    host: &mut dyn ServerHost,
    collector: PlayerRef,
    radius: f64,
) -> Vec<RoleHolder> {
    side_roles(host, collector, radius)
}

/// The class XP multiplier for that many different roles: 1 + 10 / 15 / 20% for 3 / 4 / 5.
pub fn balanced_multiplier(distinct_roles: usize) -> f64 {
    1.0 + BALANCED_BONUS[distinct_roles.min(BALANCED_BONUS.len() - 1)]
}

pub fn reset() {
    *TARGETS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    TANK_HIRELINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    HITS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balanced_bonus() {
        assert_eq!(balanced_multiplier(0), 1.0);
        assert_eq!(balanced_multiplier(2), 1.0);
        assert!((balanced_multiplier(3) - 1.10).abs() < 1e-9);
        assert!((balanced_multiplier(4) - 1.15).abs() < 1e-9);
        assert!((balanced_multiplier(5) - 1.20).abs() < 1e-9);
        assert!((balanced_multiplier(9) - 1.20).abs() < 1e-9);
    }

    #[test]
    fn assist_caps() {
        assert_eq!(assist_bonus(0), 0);
        assert_eq!(assist_bonus(1), 2);
        assert_eq!(assist_bonus(3), 2);
    }
}
