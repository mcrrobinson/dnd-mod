//! Hirelings (Java `Hirelings`, `HirelingEntity`, `HirelingAbilities`, `HirelingRoster`, `HirelingCommand`,
//! `HirelingHud`): adventurers for hire at inns who follow, fight for and get paid by a player, count for party
//! synergies, and keep a Downed owner from a Last Stand. See `docs/systems/hirelings.md`.
//!
//! - `model`: roles, races, names and wages.
//! - `state`: the per-hireling state (an entity attachment) and the server-wide registry.
//! - `entity`: the mob's part, goals and tick; loyalty, wages, knock-outs.
//! - `abilities`: Taunt, Cure Wounds, Revivify, Hunter's Mark, Rallying Song, Scout, Torchbearer.
//! - `roster`: the innkeeper's daily candidates.
//! - `command`: `/hireling`.
//! - `hud`: the owner's hireling rows under the party HUD.
//!
//! This module holds the hooks, friendly fire and the queries other systems use.

pub mod abilities;
pub mod command;
pub mod entity;
pub mod hud;
pub mod model;
pub mod roster;
pub mod state;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use mod_api::{
    EntityRef, Flow, Hand, InteractionResult, ItemStack, LivingIncomingDamageEvent, PlayerRef,
    ServerHost,
};

use self::model::Role;
use self::state::{Hireling, Record};
use crate::quest::host as qh;
use crate::quest::util::{self, Color, TextExt, tr};
use crate::systems::party::synergies::RoleHolder;

pub const MAX_PER_PLAYER: usize = 2;
pub const MAX_PER_PARTY: usize = 4;
/// `/hireling hire` reaches candidates this close.
pub const HIRE_RANGE: f64 = 8.0;
/// A conscious follower this close keeps its Downed owner (or party member) Downed instead of a Last Stand.
pub const ALLY_RANGE: f64 = crate::systems::downed::events::ALLY_RANGE;
/// A hireling's hit counts towards a kill for this long.
const ASSIST_TICKS: u64 = 20 * 30;

/// What a knocked-out hireling can be woken with (Java `isFood()`, which has no host equivalent).
pub const FOODS: &[&str] = &[
    "minecraft:apple",
    "minecraft:golden_apple",
    "minecraft:enchanted_golden_apple",
    "minecraft:bread",
    "minecraft:cookie",
    "minecraft:melon_slice",
    "minecraft:sweet_berries",
    "minecraft:glow_berries",
    "minecraft:carrot",
    "minecraft:golden_carrot",
    "minecraft:potato",
    "minecraft:baked_potato",
    "minecraft:beetroot",
    "minecraft:dried_kelp",
    "minecraft:pumpkin_pie",
    "minecraft:cake",
    "minecraft:honey_bottle",
    "minecraft:beef",
    "minecraft:cooked_beef",
    "minecraft:porkchop",
    "minecraft:cooked_porkchop",
    "minecraft:mutton",
    "minecraft:cooked_mutton",
    "minecraft:chicken",
    "minecraft:cooked_chicken",
    "minecraft:rabbit",
    "minecraft:cooked_rabbit",
    "minecraft:cod",
    "minecraft:cooked_cod",
    "minecraft:salmon",
    "minecraft:cooked_salmon",
    "minecraft:tropical_fish",
    "minecraft:chorus_fruit",
    "minecraft:rotten_flesh",
    "minecraft:spider_eye",
    "minecraft:poisonous_potato",
    "minecraft:pufferfish",
];

/// Merchants and settlement folk a hireling never fights (Java `MerchantEntity`, `SettlementNpcEntity`).
pub const NEVER_TARGET: &[&str] = &[
    "minecraft:villager",
    "minecraft:wandering_trader",
    "minecraft:iron_golem",
    "dndclasses:innkeeper",
    "dndclasses:hobbit",
    "dndclasses:wood_elf",
    "dndclasses:elf_fletcher",
    "dndclasses:elf_speaker",
    "dndclasses:elf_warden",
    "dndclasses:dragonborn_elder",
    "dndclasses:dragonborn_templar",
    "dndclasses:tiefling_exile",
    "dndclasses:tiefling_pactbroker",
    "dndclasses:gnome_tinker",
    "dndclasses:duergar_arbalester",
    "dndclasses:duergar_factor",
    "dndclasses:duergar_soldier",
    "dndclasses:duergar_taskmaster",
];

// ---- Runtime tables ----

/// Server ticks, for the damage hook (which has no host).
static NOW: AtomicU64 = AtomicU64::new(0);

/// Who's on whose side, rebuilt every tick for friendly fire in the damage hook.
#[derive(Default)]
struct Sides {
    /// Player entity id -> UUID.
    players: HashMap<u32, u128>,
    /// Hired hireling entity id -> owner.
    hirelings: HashMap<u32, u128>,
    /// Player -> the members of their party (themselves included), if in one.
    parties: HashMap<u128, Vec<u128>>,
}

#[derive(Default)]
struct Runtime {
    sides: Sides,
    /// Owner -> the entity they last hit.
    owner_targets: HashMap<u128, u32>,
    /// Loyalty changes from the damage hook, applied on the hireling's next tick.
    loyalty: Vec<(u32, i32, &'static str)>,
    /// Victim -> hirelings that hurt it, and when.
    assists: HashMap<u32, HashMap<u32, u64>>,
    /// Hunter's Mark glows to apply: (mob, hireling).
    glows: Vec<(u32, u32)>,
}

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);

fn rt<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    let mut guard = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Runtime::default))
}

pub fn owner_attacking(owner: u128) -> Option<u32> {
    rt(|r| r.owner_targets.get(&owner).copied())
}

pub fn take_loyalty_events(id: u32) -> Vec<(i32, &'static str)> {
    rt(|r| {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut r.loyalty)
            .into_iter()
            .partition(|(h, _, _)| *h == id);
        r.loyalty = rest;
        mine.into_iter().map(|(_, d, why)| (d, why)).collect()
    })
}

pub fn take_glows(hireling: u32) -> Vec<u32> {
    rt(|r| {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut r.glows)
            .into_iter()
            .partition(|(_, h)| *h == hireling);
        r.glows = rest;
        mine.into_iter().map(|(m, _)| m).collect()
    })
}

fn same_party_in(sides: &Sides, a: u128, b: u128) -> bool {
    a != b && sides.parties.get(&a).is_some_and(|m| m.contains(&b))
}

/// Java `isFriend`: the owner, a party member or any hireling.
///
/// TODO(horizon-api): pets and Bard companions of the side aren't known to the damage hook, which has no host
/// to read an entity's owner; they can still be hurt by a hireling's stray blow.
fn is_friend_in(sides: &Sides, owner: u128, entity: u32) -> bool {
    if sides.hirelings.contains_key(&entity) {
        return true;
    }
    sides
        .players
        .get(&entity)
        .is_some_and(|p| *p == owner || same_party_in(sides, owner, *p))
}

/// Java `Hirelings.sameParty` (false for the same player).
pub fn same_party(host: &mut dyn ServerHost, a: u128, b: u128) -> bool {
    a != b && crate::systems::party::same_party(host, a, b)
}

/// The player is the hireling's owner or in its owner's party (Java `alliedWith`).
pub fn allied_with(host: &mut dyn ServerHost, s: &Hireling, player: u128) -> bool {
    s.owner
        .is_some_and(|o| o == player || same_party(host, o, player))
}

/// Two hirelings serve the same side.
pub fn same_side(host: &mut dyn ServerHost, a: &Hireling, b: &Hireling) -> bool {
    match (a.owner, b.owner) {
        (Some(x), Some(y)) => x == y || same_party(host, x, y),
        _ => false,
    }
}

/// Entity ids of a side: its players and their hirelings (for the guard target goal).
pub fn ally_entity_ids(host: &mut dyn ServerHost, owner: Option<u128>) -> HashSet<u32> {
    let mut out = HashSet::new();
    let Some(owner) = owner else { return out };
    let mut people = crate::systems::party::members(host, owner);
    if people.is_empty() {
        people.push(owner);
    }
    for p in &people {
        if let Some(player) = host.player(*p) {
            out.insert(player.entity().id());
        }
    }
    for (id, h, _) in entity::all() {
        if h.is_active() && h.owner.is_some_and(|o| people.contains(&o)) {
            out.insert(id);
        }
    }
    out
}

/// The loaded hireling with this UUID.
pub fn by_uuid(host: &dyn ServerHost, uuid: u128) -> Option<EntityRef> {
    crate::dungeon::access::by_uuid(host, uuid).filter(|e| entity::get(e.id()).is_some())
}

/// The player's hirelings that are loaded now (Java `hirelingsOf`).
pub fn hirelings_of(host: &dyn ServerHost, player: u128) -> Vec<EntityRef> {
    let records = state::with_registry(|r| r.of(player).to_vec());
    records
        .iter()
        .filter_map(|r| by_uuid(host, r.uuid))
        .filter(|e| entity::get(e.id()).is_some_and(|s| s.is_hired() && s.owner == Some(player)))
        .collect()
}

pub fn count(player: u128) -> usize {
    state::with_registry(|r| r.of(player).len())
}

/// Hirelings of the player's whole party, the player included.
pub fn party_count(host: &mut dyn ServerHost, player: u128) -> usize {
    let members = crate::systems::party::members(host, player);
    if members.is_empty() {
        count(player)
    } else {
        members.iter().map(|m| count(*m)).sum()
    }
}

/// Active hirelings within `radius` of the player that serve them or their party (Java `sideHirelings`).
pub fn side_hirelings(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    radius: f64,
) -> Vec<(EntityRef, Hireling)> {
    let Some(at) = player.entity().position(host) else {
        return Vec::new();
    };
    let level = player.entity().level(host);
    let mut out = Vec::new();
    for (id, h, pos) in entity::all() {
        if !h.is_active()
            || dist_sq(pos, at) > radius * radius
            || !allied_with(host, &h, player.uuid())
        {
            continue;
        }
        let Some(e) = host.entity(id) else { continue };
        if e.level(host) == level {
            out.push((e, h));
        }
    }
    out
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// `PartySynergies.rolesNear`: the hirelings that count for the player's synergies.
fn side_roles(host: &mut dyn ServerHost, player: PlayerRef, radius: f64) -> Vec<RoleHolder> {
    side_hirelings(host, player, radius)
        .into_iter()
        .map(|(e, h)| RoleHolder {
            name: h.first_name().to_owned(),
            role: h.role.party_role(),
            entity: e,
            hireling: true,
        })
        .collect()
}

/// `DownedEvents.EXTRA_ALLY`: a conscious follower within 64 blocks of the dying player keeps them Downed.
fn keeps_downed(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let Some(at) = player.entity().position(host) else {
        return false;
    };
    let level = player.entity().level(host);
    for (id, h, pos) in entity::all() {
        if !h.is_active()
            || h.waiting
            || dist_sq(pos, at) > ALLY_RANGE * ALLY_RANGE
            || !allied_with(host, &h, player.uuid())
        {
            continue;
        }
        if host.entity(id).is_some_and(|e| e.level(host) == level) {
            log::info!(
                "[Hireling] {} keeps {} from a Last Stand",
                h.first_name(),
                qh::name(host, player.uuid())
            );
            return true;
        }
    }
    false
}

/// Moves the hireling to a free spot 2-3 blocks from the player, or onto them if there's none.
pub fn teleport_near(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) {
    let Some(level) = player.entity().level(host) else {
        return;
    };
    let Some(base) = player.entity().block_position(host) else {
        return;
    };
    let mut spot = None;
    for _ in 0..12 {
        let dx = util::random_int(7) - 3;
        let dz = util::random_int(7) - 3;
        if dx.abs() < 2 && dz.abs() < 2 {
            continue;
        }
        for dy in -1..=1 {
            let pos = [base[0] + dx, base[1] + dy, base[2] + dz];
            if can_stand(host, level, pos) {
                spot = Some(pos);
                break;
            }
        }
        if spot.is_some() {
            break;
        }
    }
    let spot = spot.unwrap_or(base);
    let _ = me.teleport_to(
        host,
        [
            f64::from(spot[0]) + 0.5,
            f64::from(spot[1]),
            f64::from(spot[2]) + 0.5,
        ],
        None,
    );
    if let Some(mob) = host.mob(me) {
        let _ = mob.stop(host);
    }
}

/// Solid floor, two free blocks above it, no fluid (Java `canStand`; air stands in for an empty collision
/// shape).
pub fn can_stand(host: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3]) -> bool {
    use mod_api::{BlockFace, SupportType};
    level
        .block_face_sturdy(
            host,
            [pos[0], pos[1] - 1, pos[2]],
            BlockFace::Up,
            SupportType::Full,
        )
        .unwrap_or(false)
        && crate::dungeon::access::is_air(host, level, pos)
        && crate::dungeon::access::is_air(host, level, [pos[0], pos[1] + 1, pos[2]])
}

// ---- Registration ----

#[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
pub fn register(r: &mut dyn mod_api::Registrar) {
    // Entity Parts are native-only (as the other mobs' parts).
    #[cfg(not(target_arch = "wasm32"))]
    {
        r.entity_part(entity::ID, entity::HirelingPart);
        r.entity_part(roster::INNKEEPER, roster::InnkeeperPart);
    }
    crate::systems::party::synergies::add_side_roles(side_roles);
    crate::systems::downed::events::add_extra_ally(keeps_downed);
    hud::register();
}

// ---- Hooks ----

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    NOW.store(tick, Ordering::Relaxed);
    rebuild_sides(host);
    abilities::hold_taunts(host);
    if tick.is_multiple_of(10) {
        hud::sync(host);
    }
    if tick.is_multiple_of(200) {
        rt(|r| {
            for helpers in r.assists.values_mut() {
                helpers.retain(|_, t| tick.saturating_sub(*t) <= ASSIST_TICKS && *t <= tick);
            }
            r.assists.retain(|_, h| !h.is_empty());
        });
    }
}

fn rebuild_sides(host: &mut dyn ServerHost) {
    let mut sides = Sides::default();
    for p in qh::online(host) {
        sides.players.insert(p.entity().id(), p.uuid());
        let members = crate::systems::party::members(host, p.uuid());
        if !members.is_empty() {
            sides.parties.insert(p.uuid(), members);
        }
    }
    for (id, h, _) in entity::all() {
        if let (true, Some(owner)) = (h.is_hired(), h.owner) {
            sides.hirelings.insert(id, owner);
        }
    }
    rt(|r| r.sides = sides);
}

pub fn overworld_tick(host: &mut dyn ServerHost) {
    state::overworld_tick(host);
}

pub fn server_stopped() {
    state::server_stopped();
    entity::clear();
    abilities::clear();
    *RUNTIME.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The owner joined: today's wages start now.
pub fn on_login(host: &mut dyn ServerHost, player: u128) {
    let day = qh::day(host);
    state::with_registry(|r| r.set_join_day(player, day));
}

pub fn on_logout(player: u128) {
    rt(|r| {
        r.owner_targets.remove(&player);
    });
    hud::forget(player);
}

/// A hireling entered a level: stale copies (dismissed, an older generation, or left behind by a departure)
/// are discarded; the rest set up their goals.
pub fn entity_joined(host: &mut dyn ServerHost, id: u32) {
    let Some(me) = host.entity(id) else { return };
    if me.kind(host).map(|k| k.id(host)).as_deref() != Some(entity::ID) {
        return;
    }
    entity::on_join(host, me);
    let Some(s) = entity::get(id) else { return };
    if s.for_hire {
        return;
    }
    let stale = if s.departing || s.owner.is_none() {
        true
    } else {
        let uuid = me.uuid(host);
        let owner = s.owner.unwrap_or_default();
        !uuid.is_some_and(|u| {
            state::with_registry(|r| {
                r.find(owner, u)
                    .is_some_and(|rec| rec.generation == s.generation)
            })
        })
    };
    if stale {
        log::info!("[Hireling] discarding a stale copy of {}", s.name);
        entity::forget(id);
        me.discard(host);
    }
    // TODO(horizon-api): Java stashes a follower whose owner is offline (the snapshot comes back beside them when
    // they log in) and follows them through portals. There's no way to take an entity's full NBT or to spawn
    // one from it, so followers stay where they were left; a follower far from a returning owner catches up by
    // teleporting once they're in the same level.
}

pub fn entity_left(host: &dyn ServerHost, id: u32) {
    if let Some(me) = host.entity(id) {
        entity::refresh_record(host, me);
    }
    entity::forget(id);
}

/// A mob died: kill credit for the hirelings that hurt it; an owner who kills a hobbit or a villager loses
/// their hirelings' trust.
pub fn mob_died(host: &mut dyn ServerHost, entity_id: u32, kind: &str, killer: u32) {
    let helpers = rt(|r| r.assists.remove(&entity_id));
    if let Some(helpers) = helpers.filter(|_| killer != 0) {
        for id in helpers.keys() {
            if let Some(h) = host
                .entity(*id)
                .filter(|_| entity::get(*id).is_some_and(|s| s.is_hired()))
            {
                entity::credit_kill(host, h, kind);
            }
        }
    }
    if kind == "dndclasses:hobbit" || kind == "minecraft:villager" {
        let Some(player) = host
            .entity(killer)
            .and_then(|k| crate::entities::common::as_player(host, k))
        else {
            return;
        };
        for h in hirelings_of(host, player.uuid()) {
            entity::change_loyalty(host, h, entity::LOYALTY_KIN_KILLED, "owner killed kin");
        }
    }
    // A hireling that dies for good leaves its owner's list.
    if kind == entity::ID
        && let Some(s) = entity::get(entity_id).filter(|s| s.is_hired())
    {
        if let Some(o) = s.owner.filter(|o| host.player(*o).is_some()) {
            qh::tell(
                host,
                o,
                tr("hireling.dndclasses.died", vec![util::lit(s.first_name())])
                    .color(Color::DarkRed),
            );
        }
        log::info!("[Hireling] {} died", s.first_name());
        if let (Some(owner), Some(uuid)) =
            (s.owner, host.entity(entity_id).and_then(|e| e.uuid(host)))
        {
            state::with_registry(|r| r.remove(owner, uuid));
        }
    }
}

/// `ALLOW_DEATH`: a hired hireling is knocked out instead, unless the blow bypasses death saves.
pub fn living_death(host: &mut dyn ServerHost, entity_id: u32, damage_type: &str) -> Flow {
    let Some(s) = entity::get(entity_id).filter(|s| s.is_hired()) else {
        return Flow::Continue;
    };
    if crate::systems::downed::events::bypasses(damage_type, 0.0) {
        return Flow::Continue;
    }
    let _ = s;
    if let Some(me) = host.entity(entity_id) {
        entity::knock_out(host, me);
    }
    Flow::Cancel
}

/// The owner swung at something: their hirelings go for it.
pub fn attack_entity(host: &mut dyn ServerHost, target: u32) {
    if let Some(p) = host.players().acting_player() {
        rt(|r| {
            r.owner_targets.insert(p.uuid(), target);
        });
    }
}

/// `ALLOW_DAMAGE` and the hireling's `damage`/`tryAttack`: friendly fire, the knocked-out, the Shieldbearer's
/// block, a Devoted hireling's harder blows, Hunter's Mark and hireling Opportunist.
pub fn incoming_damage(event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
    if event.entity <= 0 {
        return Flow::Continue;
    }
    let victim = event.entity as u32;
    let attacker = event.source.causing.max(0) as u32;
    let victim_state = entity::read(victim, |b| b.state.clone()).filter(|s| s.is_hired());
    if let Some(s) = &victim_state {
        if s.knocked_out
            && !crate::systems::downed::events::bypasses(
                event.source.damage_type,
                event.container.new_damage(),
            )
        {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if attacker != 0 {
            let owner = s.owner.unwrap_or_default();
            let blocked = rt(|r| {
                if r.sides.players.get(&attacker) == Some(&owner) {
                    // Its owner's blows do no harm, but they hurt its pride.
                    r.loyalty
                        .push((victim, entity::LOYALTY_HIT_BY_OWNER, "hit by owner"));
                    return true;
                }
                is_friend_in(&r.sides, owner, attacker)
            });
            if blocked {
                event.cancelled = true;
                return Flow::Cancel;
            }
            // The Shieldbearer takes half from melee blows in front of it.
            if s.role == Role::Tank
                && event.source.direct == event.source.causing
                && is_melee(event.source.damage_type)
            {
                let from = event.source.position.unwrap_or(event.victim.position);
                if facing(event.victim.position, event.victim.view, from) {
                    let d = event.container.new_damage();
                    event.container.set_new_damage(d * 0.5);
                    log::info!(
                        "[Hireling] {} blocks with the shield ({d} -> {})",
                        s.first_name(),
                        d * 0.5
                    );
                }
            }
        }
    }
    if attacker == 0 {
        return Flow::Continue;
    }
    let Some(h) = entity::read(attacker, |b| (b.state.clone(), b.side_tanks.clone()))
        .filter(|(s, _)| s.is_hired())
    else {
        return Flow::Continue;
    };
    let (s, side_tanks) = h;
    let owner = s.owner.unwrap_or_default();
    let friend = rt(|r| {
        is_friend_in(&r.sides, owner, victim) || r.sides.players.get(&victim) == Some(&owner)
    });
    if friend {
        event.cancelled = true;
        return Flow::Cancel;
    }
    let now = NOW.load(Ordering::Relaxed);
    rt(|r| {
        r.assists.entry(victim).or_default().insert(attacker, now);
    });
    let mut amount = event.container.new_damage();
    if amount <= 0.0 {
        return Flow::Continue;
    }
    if is_melee(event.source.damage_type) {
        amount *= s.devoted_bonus();
    }
    if s.role == Role::Damage && s.is_active() {
        let mob_target = crate::systems::party::synergies::targets()
            .into_iter()
            .find(|(m, _)| *m == victim)
            .map(|(_, t)| t);
        if let Some(t) = mob_target.filter(|t| *t != attacker)
            && s.ability_cooldown <= 0
        {
            let bonus = abilities::MARK_DAMAGE * s.devoted_bonus();
            amount += bonus;
            entity::edit(attacker, |t| t.ability_cooldown = abilities::MARK_COOLDOWN);
            rt(|r| r.glows.push((victim, attacker)));
            log::info!(
                "[Hireling] {} Hunter's Mark -> {victim} (+{bonus}, it was on {t})",
                s.first_name()
            );
        }
        if mob_target.is_some_and(|t| side_tanks.contains(&t)) {
            let boosted = amount * crate::systems::party::synergies::OPPORTUNIST_MULTIPLIER;
            log::info!(
                "[Party] Opportunist: {} (hireling) hits {victim} for {boosted} instead of {amount}",
                s.first_name()
            );
            amount = boosted;
        }
    }
    event.container.set_new_damage(amount);
    Flow::Continue
}

fn is_melee(damage_type: &str) -> bool {
    matches!(
        damage_type,
        "minecraft:mob_attack" | "minecraft:player_attack" | "minecraft:mob_attack_no_aggro"
    )
}

/// Whether `from` is in front of a creature at `at` looking along `view` (flat).
pub fn facing(at: [f64; 3], view: [f64; 3], from: [f64; 3]) -> bool {
    let to = [from[0] - at[0], from[2] - at[2]];
    let look = [view[0], view[2]];
    let (lt, ll) = (
        (to[0] * to[0] + to[1] * to[1]).sqrt(),
        (look[0] * look[0] + look[1] * look[1]).sqrt(),
    );
    if lt < 1.0e-6 || ll < 1.0e-6 {
        return false;
    }
    (to[0] * look[0] + to[1] * look[1]) / (lt * ll) > 0.0
}

/// Right-click on a hireling (Java `interactMob`): the hire card, the status card, paying by hand, torches,
/// sneak to toggle waiting, and food or a Potion of Healing to wake a knocked-out one.
pub fn entity_interact(
    host: &mut dyn ServerHost,
    hand: Hand,
    entity_id: i32,
    stack: Option<&ItemStack>,
) -> Option<InteractionResult> {
    if hand != Hand::Main {
        return None;
    }
    let id = u32::try_from(entity_id).ok()?;
    let s = entity::get(id)?;
    let me = host.entity(id)?;
    let player = host.players().acting_player()?;
    let held = stack.filter(|s| s.count() > 0);
    let held_id = held.map(|h| qh::item_id(host, h)).unwrap_or_default();
    if let (Some(at), Some(mob)) = (player.entity().eye_position(host), host.mob(me)) {
        let _ = mob.look_at(host, at);
    }
    if s.for_hire {
        if held.is_none() {
            send_hire_card(host, player, me, &s);
            return Some(InteractionResult::Success);
        }
        return None;
    }
    if !s.is_hired() {
        return None;
    }
    let uuid = player.uuid();
    let friend = allied_with(host, &s, uuid);
    if s.knocked_out && friend && held.is_some() && wakes(&held_id, held) {
        if !state::is_creative(host, player)
            && let (Some(h), Some(living)) = (held, host.living(player.entity()))
        {
            let _ = living.set_hand_item(host, Hand::Main, h.clone().shrink(1));
            if held_id == "minecraft:potion" {
                qh::give(host, uuid, "minecraft:glass_bottle", 1);
            }
        }
        log::info!(
            "[Hireling] {} woken by {}",
            s.first_name(),
            qh::name(host, uuid)
        );
        entity::wake_up(host, me);
        me.play_sound(host, "minecraft:entity.generic.eat", 0.8, 1.0);
        return Some(InteractionResult::Success);
    }
    if s.owner == Some(uuid) {
        if held.is_none() && player.entity().is_crouching(host).unwrap_or(false) {
            entity::set_waiting(host, me, !s.waiting);
            let key = if s.waiting {
                "hireling.dndclasses.follows"
            } else {
                "hireling.dndclasses.waits"
            };
            qh::action_bar(
                host,
                uuid,
                tr(key, vec![util::lit(s.first_name())]).color(Color::Yellow),
            );
            return Some(InteractionResult::Success);
        }
        if let Some(h) = held.filter(|_| model::value_of(&held_id) > 0) {
            pay_from_hand(host, player, me, h, &held_id);
            return Some(InteractionResult::Success);
        }
        if let Some(h) = held
            && abilities::refill_torches(host, player, me, h, &held_id)
        {
            return Some(InteractionResult::Success);
        }
        if held.is_none() {
            send_status_card(host, player, me);
            return Some(InteractionResult::Success);
        }
        return None;
    }
    if held.is_none() {
        let owner = s
            .owner
            .map(|o| qh::name(host, o))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "someone".into());
        qh::tell(
            host,
            uuid,
            tr(
                "hireling.dndclasses.serves",
                vec![s.display_name(), util::lit(owner)],
            )
            .color(Color::Gray),
        );
        return Some(InteractionResult::Success);
    }
    None
}

fn wakes(id: &str, held: Option<&ItemStack>) -> bool {
    if id == "minecraft:potion" {
        return held
            .and_then(crate::magic::registry::potion_id)
            .is_some_and(|p| p == "minecraft:healing" || p == "minecraft:strong_healing");
    }
    FOODS.contains(&id) || id.ends_with("_stew") || id.ends_with("_soup")
}

// ---- Hiring and paying ----

/// The candidate's hiring fee: three days' wages.
pub fn fee(host: &mut dyn ServerHost, role: Role, player: u128) -> i32 {
    entity::wage_for(host, role, player) * model::FEE_DAYS
}

/// Hires the candidate for the player if they can: range, standing, limits and gold (Java `hire`).
pub fn hire(host: &mut dyn ServerHost, player: PlayerRef, candidate: EntityRef) -> bool {
    let uuid = player.uuid();
    let Some(s) = entity::get(candidate.id()).filter(|s| s.for_hire && !s.departing) else {
        qh::tell(
            host,
            uuid,
            tr("hireling.dndclasses.not_for_hire", vec![]).color(Color::Red),
        );
        return false;
    };
    let close = candidate.level(host) == player.entity().level(host)
        && matches!((candidate.position(host), player.entity().position(host)), (Some(a), Some(b)) if dist_sq(a, b) <= HIRE_RANGE * HIRE_RANGE);
    if !close {
        qh::tell(
            host,
            uuid,
            tr(
                "hireling.dndclasses.too_far",
                vec![util::lit(s.first_name())],
            )
            .color(Color::Red),
        );
        return false;
    }
    if entity::hobbit_tier(host, uuid) == crate::faction::ReputationTier::Hostile {
        qh::tell(
            host,
            uuid,
            tr("hireling.dndclasses.refuse.hostile", vec![]).color(Color::Red),
        );
        return false;
    }
    if count(uuid) >= MAX_PER_PLAYER {
        qh::tell(
            host,
            uuid,
            tr(
                "hireling.dndclasses.refuse.limit",
                vec![util::lit(MAX_PER_PLAYER.to_string())],
            )
            .color(Color::Red),
        );
        return false;
    }
    if party_count(host, uuid) >= MAX_PER_PARTY {
        qh::tell(
            host,
            uuid,
            tr(
                "hireling.dndclasses.refuse.party_limit",
                vec![util::lit(MAX_PER_PARTY.to_string())],
            )
            .color(Color::Red),
        );
        return false;
    }
    let fee = fee(host, s.role, uuid);
    if !state::take_gold(host, player, fee) {
        qh::tell(
            host,
            uuid,
            tr(
                "hireling.dndclasses.refuse.gold",
                vec![util::lit(model::describe(fee))],
            )
            .color(Color::Red),
        );
        return false;
    }
    entity::hire_by(host, candidate, uuid, fee);
    add_record(host, candidate, uuid);
    let hired = entity::get(candidate.id()).unwrap_or(s);
    qh::tell(
        host,
        uuid,
        tr(
            "hireling.dndclasses.hired",
            vec![hired.display_name(), util::lit(model::describe(fee))],
        )
        .color(Color::Green),
    );
    candidate.play_sound(host, "minecraft:entity.villager.yes", 1.0, 1.0);
    log::info!(
        "[Hireling] {} hired {} ({}) for {fee} nuggets",
        qh::name(host, uuid),
        hired.name,
        hired.role.id()
    );
    true
}

fn add_record(host: &mut dyn ServerHost, me: EntityRef, owner: u128) {
    if let Some(record) = entity::get(me.id()).and_then(|s| entity::record_of(host, me, &s)) {
        state::with_registry(|r| r.add(owner, record));
    }
}

/// Admin spawn: a hired hireling with a three-day purse, no gold taken, next to the owner (Java `spawnHired`).
pub fn spawn_hired(
    host: &mut dyn ServerHost,
    owner: PlayerRef,
    role: Role,
    race: model::Race,
    first: Option<&str>,
) -> Option<EntityRef> {
    let level = owner.entity().level(host)?;
    let at = owner.entity().position(host)?;
    let dim = crate::dungeon::dim_of(host, level);
    let me = host
        .summon(&dim, entity::ID, at, mod_api::Compound::new())
        .and_then(|id| host.entity(id))?;
    let name = match first.filter(|f| !f.trim().is_empty()) {
        Some(f) => format!("{f} {}", model::surname(race, util::random_int)),
        None => model::pick_name(race, util::random_int),
    };
    entity::setup(host, me, role, race, util::random_int(race.skins()), &name);
    let fee = fee(host, role, owner.uuid());
    entity::hire_by(host, me, owner.uuid(), fee);
    add_record(host, me, owner.uuid());
    entity::save_now(host, me);
    let s = entity::get(me.id())?;
    log::info!(
        "[Hireling] spawned {} ({}, {}) for {}",
        s.name,
        role.id(),
        race.id(),
        qh::name(host, owner.uuid())
    );
    Some(me)
}

/// Pays `days` days' wages into the purse from the player's gold, up to seven days (Java `payDays`).
pub fn pay_days(host: &mut dyn ServerHost, player: PlayerRef, me: EntityRef, days: i32) -> bool {
    let Some(s) = entity::get(me.id()) else {
        return false;
    };
    let uuid = player.uuid();
    let wage = entity::wage_for(host, s.role, uuid);
    let room = wage * model::MAX_PURSE_DAYS - s.purse;
    let amount = (wage * days).min(room);
    if amount <= 0 {
        qh::tell(
            host,
            uuid,
            tr(
                "hireling.dndclasses.purse_full",
                vec![util::lit(s.first_name())],
            )
            .color(Color::Yellow),
        );
        return false;
    }
    if !state::take_gold(host, player, amount) {
        qh::tell(
            host,
            uuid,
            tr(
                "hireling.dndclasses.refuse.gold",
                vec![util::lit(model::describe(amount))],
            )
            .color(Color::Red),
        );
        return false;
    }
    add_to_purse(host, player, me, amount, "");
    true
}

fn add_to_purse(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    me: EntityRef,
    amount: i32,
    how: &str,
) {
    entity::edit(me.id(), |t| t.purse += amount);
    entity::refresh_record(host, me);
    let Some(s) = entity::get(me.id()) else {
        return;
    };
    let days = entity::days_paid(host, &s);
    qh::tell(
        host,
        player.uuid(),
        tr(
            "hireling.dndclasses.paid",
            vec![
                util::lit(s.first_name()),
                util::lit(model::describe(amount)),
                util::lit(days.to_string()),
            ],
        )
        .color(Color::Green),
    );
    log::info!(
        "[Hireling] {} paid {} {amount} nuggets{how} (purse {})",
        qh::name(host, player.uuid()),
        s.first_name(),
        s.purse
    );
}

/// Right-click with gold: the whole stack goes in, as far as the purse's cap allows.
fn pay_from_hand(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    me: EntityRef,
    held: &ItemStack,
    id: &str,
) {
    let Some(s) = entity::get(me.id()) else {
        return;
    };
    let value = model::value_of(id).max(1);
    let wage = entity::wage_for(host, s.role, player.uuid());
    let room = wage * model::MAX_PURSE_DAYS - s.purse;
    let items = (held.count() as i32).min(room / value);
    if items <= 0 {
        qh::tell(
            host,
            player.uuid(),
            tr(
                "hireling.dndclasses.purse_full",
                vec![util::lit(s.first_name())],
            )
            .color(Color::Yellow),
        );
        return;
    }
    if !state::is_creative(host, player)
        && let Some(living) = host.living(player.entity())
    {
        let _ = living.set_hand_item(host, Hand::Main, held.clone().shrink(items as u32));
    }
    add_to_purse(host, player, me, items * value, " by hand");
}

// ---- Chat cards ----

fn button(
    label: mod_api::Text,
    color: Color,
    command: String,
    hover: Option<mod_api::Text>,
) -> mod_api::Text {
    let b = util::lit("[")
        .append(label)
        .append(util::lit("]"))
        .color(color)
        .on_click_run(command);
    match hover {
        Some(h) => b.hover(h),
        None => b,
    }
}

fn health_of(host: &dyn ServerHost, me: EntityRef, s: &Hireling) -> String {
    let living = host.living(me);
    let hp = living.and_then(|l| l.health(host)).unwrap_or(0.0);
    let max = living
        .and_then(|l| l.max_health(host))
        .unwrap_or(s.role.health());
    format!("{}/{} health", hp.ceil() as i32, max as i32)
}

/// The candidate's card: who, what, the wage and a [Hire] button.
pub fn send_hire_card(host: &mut dyn ServerHost, player: PlayerRef, me: EntityRef, s: &Hireling) {
    let uuid = player.uuid();
    let wage = entity::wage_for(host, s.role, uuid);
    let fee = wage * model::FEE_DAYS;
    qh::tell(host, uuid, s.display_name().color(Color::Gold));
    let role_text = tr(s.role.party_role().translation_key(), vec![]);
    let line = util::empty()
        .append(tr(s.race.text_key(), vec![]))
        .append(util::lit(" "))
        .append(role_text)
        .append(util::lit(format!(" · {}", health_of(host, me, s))).color(Color::Gray));
    qh::tell(host, uuid, line);
    qh::tell(
        host,
        uuid,
        tr(s.role.blurb_key(), vec![]).color(Color::Gray),
    );
    qh::tell(
        host,
        uuid,
        tr(
            "hireling.dndclasses.card.wage",
            vec![
                util::lit(model::describe(wage)),
                util::lit(model::FEE_DAYS.to_string()),
            ],
        )
        .color(Color::Yellow),
    );
    let id = me.uuid(host).map(util::uuid_string).unwrap_or_default();
    qh::tell(
        host,
        uuid,
        button(
            tr(
                "hireling.dndclasses.card.hire",
                vec![util::lit(fee.to_string())],
            ),
            Color::Green,
            format!("/hireling hire {id}"),
            Some(tr(
                "hireling.dndclasses.card.hire_hover",
                vec![util::lit(model::describe(fee))],
            )),
        ),
    );
    log::info!(
        "[Hireling] {} reads the hire card of {} ({}, fee {fee})",
        qh::name(host, uuid),
        s.name,
        s.role.id()
    );
}

/// The owner's card: health, loyalty, purse, mode, and [Pay 1 day] [Wait]/[Follow] [Dismiss].
pub fn send_status_card(host: &mut dyn ServerHost, player: PlayerRef, me: EntityRef) {
    let Some(s) = entity::get(me.id()) else {
        return;
    };
    let uuid = player.uuid();
    let race = tr(s.race.text_key(), vec![]);
    qh::tell(
        host,
        uuid,
        s.display_name().color(Color::Gold).append(
            util::lit(" (")
                .append(race)
                .append(util::lit(")"))
                .color(Color::Gray),
        ),
    );
    let mut loyalty = tr(
        "hireling.dndclasses.card.loyalty",
        vec![util::lit(s.loyalty.to_string())],
    )
    .color(if s.is_devoted() {
        Color::Gold
    } else {
        Color::White
    });
    if s.is_devoted() {
        loyalty = loyalty.append(tr("hireling.dndclasses.card.devoted", vec![]).color(Color::Gold));
    }
    let health = health_of(host, me, &s);
    qh::tell(
        host,
        uuid,
        util::lit(format!("{health} · "))
            .color(Color::Gray)
            .append(loyalty),
    );
    let days = entity::days_paid(host, &s);
    let mode = if s.knocked_out {
        "hireling.dndclasses.mode.knocked_out"
    } else if s.waiting {
        "hireling.dndclasses.mode.waiting"
    } else {
        "hireling.dndclasses.mode.following"
    };
    qh::tell(
        host,
        uuid,
        tr(
            "hireling.dndclasses.card.purse",
            vec![
                util::lit(model::describe(s.purse)),
                util::lit(days.to_string()),
            ],
        )
        .color(Color::Yellow)
        .append(util::lit(" · ").color(Color::Gray))
        .append(tr(mode, vec![]).color(Color::Aqua)),
    );
    let id = me.uuid(host).map(util::uuid_string).unwrap_or_default();
    let wage = entity::wage_for(host, s.role, uuid);
    let toggle = if s.waiting {
        button(
            tr("hireling.dndclasses.card.follow", vec![]),
            Color::Aqua,
            format!("/hireling follow {id}"),
            None,
        )
    } else {
        button(
            tr("hireling.dndclasses.card.wait", vec![]),
            Color::Aqua,
            format!("/hireling wait {id}"),
            None,
        )
    };
    let buttons = util::empty()
        .append(button(
            tr("hireling.dndclasses.card.pay", vec![]),
            Color::Green,
            format!("/hireling pay {id} 1"),
            Some(tr(
                "hireling.dndclasses.card.pay_hover",
                vec![util::lit(model::describe(wage))],
            )),
        ))
        .append(util::lit(" "))
        .append(toggle)
        .append(util::lit(" "))
        .append(button(
            tr("hireling.dndclasses.card.dismiss", vec![]),
            Color::Red,
            format!("/hireling dismiss {id}"),
            Some(tr("hireling.dndclasses.card.dismiss_hover", vec![])),
        ));
    qh::tell(host, uuid, buttons);
}

/// For `/hireling hire nearest`: the closest candidate within reach.
pub fn nearest_candidate(host: &dyn ServerHost, player: PlayerRef) -> Option<EntityRef> {
    let at = player.entity().position(host)?;
    let level = player.entity().level(host);
    let mut best: Option<(f64, u32)> = None;
    for (id, h, pos) in entity::all() {
        let d = dist_sq(pos, at);
        if h.for_hire && d <= HIRE_RANGE * HIRE_RANGE && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, id));
        }
    }
    best.and_then(|(_, id)| host.entity(id))
        .filter(|e| e.level(host) == level)
}

/// Every record of the player, loaded or not.
pub fn records_of(player: u128) -> Vec<Record> {
    state::with_registry(|r| r.of(player).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friends_are_the_owner_the_party_and_hirelings() {
        let mut sides = Sides::default();
        sides.players.insert(1, 100);
        sides.players.insert(2, 200);
        sides.players.insert(3, 300);
        sides.hirelings.insert(9, 300);
        sides.parties.insert(100, vec![100, 200]);
        assert!(is_friend_in(&sides, 100, 1));
        assert!(is_friend_in(&sides, 100, 2));
        assert!(!is_friend_in(&sides, 100, 3));
        assert!(is_friend_in(&sides, 100, 9));
        assert!(!is_friend_in(&sides, 100, 42));
    }

    #[test]
    fn the_shield_faces_forward() {
        assert!(facing([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.5]));
        assert!(!facing([0.0; 3], [1.0, 0.0, 0.0], [-2.0, 0.0, 0.5]));
        assert!(!facing([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]));
    }

    #[test]
    fn waking_needs_food_or_healing() {
        assert!(wakes("minecraft:bread", None));
        assert!(wakes("minecraft:mushroom_stew", None));
        assert!(!wakes("minecraft:stick", None));
        assert!(!wakes("minecraft:potion", None));
    }
}
