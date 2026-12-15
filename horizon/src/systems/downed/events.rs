//! Wires the Downed state into the game (Java `DownedEvents`, `DownedCombat`):
//!
//! - Death, in order: a held totem wins (the game pops it before the death hook); bypass damage
//!   (the void, `/kill`) and massive damage kill; `dnd_death_saves 0` kills; a PvP blow with
//!   `dnd_pvp_downed false` kills; then Downed if an ally is near, else a Last Stand.
//! - Hits on a Downed player are cancelled and become death save fails.
//! - Downed players can't attack, use or break anything, or fire specials; mobs drop them as a
//!   target.
//! - Logging out unstable kills; stable stands you up. A server stop keeps the state.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    Flow, HostSide, LivingDeathEvent, LivingIncomingDamageEvent, PlayerRef, ServerHost,
    SoundSource, Text,
};

use super::{
    DOWNED, HAZARD_COOLDOWN, MELEE_COOLDOWN, add_fails, bleed_out, bleeding_out, down, edit,
    forget, in_grace, is_downed_now, revive, saves, state,
};
use crate::systems::party::{self, player_by_entity};
use crate::systems::rest::rules;
use crate::systems::{log, specials, util};

/// Damage that kills outright, even with death saves on (Java tag
/// `dndclasses:bypasses_death_saves`: the void; `/kill` used the void damage type in 1.19.4).
pub const BYPASSES: [&str; 2] = ["minecraft:out_of_world", "minecraft:generic_kill"];
/// Fire, burning and lava share one hazard timer (vanilla `#is_fire`).
const FIRE_TYPES: [&str; 7] = [
    "minecraft:in_fire",
    "minecraft:on_fire",
    "minecraft:lava",
    "minecraft:campfire",
    "minecraft:hot_floor",
    "minecraft:fireball",
    "minecraft:unattributed_fireball",
];
const MELEE_TYPES: [&str; 3] = [
    "minecraft:mob_attack",
    "minecraft:player_attack",
    "minecraft:mob_attack_no_aggro",
];
/// Allies (party members, or anyone in mode 2) this close keep you Downed rather than dying.
pub const ALLY_RANGE: f64 = 64.0;
/// How often mobs still targeting a Downed player are made to let go.
pub const SWEEP_TICKS: u64 = 10;

/// Other allies who keep a dying player Downed rather than in a Last Stand (hirelings).
pub type ExtraAlly = fn(&mut dyn ServerHost, PlayerRef) -> bool;
static EXTRA_ALLY: std::sync::RwLock<Vec<ExtraAlly>> = std::sync::RwLock::new(Vec::new());

pub fn add_extra_ally(f: ExtraAlly) {
    EXTRA_ALLY
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(f);
}

/// True if the hit kills outright, ignoring death saves.
pub fn bypasses(damage_type: &str, amount: f32) -> bool {
    BYPASSES.contains(&damage_type) || amount >= f32::MAX / 2.0
}

// ---- Last hits (the damage hooks have no host) ----

#[derive(Clone, Debug, Default)]
struct LastHit {
    damage_type: String,
    amount: f32,
    /// What was left of the hit after 0 HP (Java `getLastDamageOverflow`).
    overflow: f32,
}

/// Player UUID -> health at the end of the last tick.
static HEALTH: Mutex<Option<HashMap<u128, f32>>> = Mutex::new(None);
static LAST_HIT: Mutex<Option<HashMap<u128, LastHit>>> = Mutex::new(None);
/// Hits on Downed players, resolved on the server tick: (victim, damage type, causing entity id).
static HITS: Mutex<Vec<(u128, String, u32)>> = Mutex::new(Vec::new());
static STOPPING: Mutex<bool> = Mutex::new(false);

/// `living_incoming_damage` for players: grace immunity, and hits on Downed players become fails.
/// True cancels the hit.
pub fn incoming_damage(event: &LivingIncomingDamageEvent<'_>) -> bool {
    let Some(victim) = player_by_entity(event.entity as u32) else {
        return false;
    };
    let damage_type = event.source.damage_type;
    let amount = event.container.new_damage();
    let bypass = bypasses(damage_type, amount);
    if in_grace(victim.uuid) && !bypass {
        return true;
    }
    if !is_downed_now(victim.uuid) || bypass {
        return false;
    }
    let causing = event.source.causing.max(0) as u32;
    HITS.lock().unwrap_or_else(|e| e.into_inner()).push((
        victim.uuid,
        damage_type.to_owned(),
        causing,
    ));
    true
}

/// `living_damage_post` for players: remembers the hit for the death hook.
pub fn damage_post(entity: i32, damage_type: &str, health_damage: f32, original: f32) {
    let Some(victim) = player_by_entity(entity as u32) else {
        return;
    };
    let before = HEALTH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|h| h.get(&victim.uuid).copied())
        .unwrap_or(0.0);
    let hit = LastHit {
        damage_type: damage_type.to_owned(),
        amount: original,
        overflow: (health_damage - before).max(0.0),
    };
    LAST_HIT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(victim.uuid, hit);
}

/// `living_death`: a player about to die may go Downed instead. `Flow::Cancel` keeps them alive.
pub fn living_death(host: &mut dyn ServerHost, event: &LivingDeathEvent<'_>) -> Flow {
    let Some(info) = player_by_entity(event.entity) else {
        return Flow::Continue;
    };
    let Some(player) = host.player(info.uuid) else {
        return Flow::Continue;
    };
    if bleeding_out(info.uuid) || is_downed_now(info.uuid) {
        return Flow::Continue;
    }
    if player.is_creative(host) == Some(true) || player.is_spectator(host) == Some(true) {
        return Flow::Continue;
    }
    let damage_type = event.source.damage_type;
    let hit = LAST_HIT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|h| h.remove(&info.uuid))
        .unwrap_or_default();
    let amount = if hit.damage_type == damage_type {
        hit.amount
    } else {
        0.0
    };
    if bypasses(damage_type, amount) {
        return Flow::Continue;
    }
    let max = util::living(host, player)
        .and_then(|l| l.max_health(host))
        .unwrap_or(20.0);
    // Massive damage (5e): what's left of the hit after 0 HP is at least your max health.
    if hit.damage_type == damage_type && hit.overflow >= max {
        log::info!(
            "[Downed] {} killed outright by massive damage ({} past 0 HP)",
            util::name(host, player),
            hit.overflow
        );
        return Flow::Continue;
    }
    let mode = rules::death_saves(host, player);
    if mode <= 0 {
        return Flow::Continue;
    }
    let attacker = responsible(host, event.source.causing);
    let pvp = attacker.is_some_and(|a| a != player.uuid() && host.player(a).is_some());
    if pvp && !rules::pvp_downed(host, player) {
        return Flow::Continue;
    }
    if has_ally(host, player, mode, attacker) {
        down(host, player, damage_type, attacker);
        return Flow::Cancel;
    }
    if saves::last_stand(host, player) {
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// The UUID of whoever is responsible for the causing entity: a tamed mob's owner, else itself.
fn responsible(host: &mut dyn ServerHost, causing: i32) -> Option<u128> {
    if causing <= 0 {
        return None;
    }
    let entity = host.entity(causing as u32)?;
    if let Some(owner) = host.living(entity).and_then(|l| l.owner(host)) {
        return Some(owner);
    }
    entity.uuid(host)
}

/// Someone who could come and help: online, alive, not Downed, same dimension, within 64 blocks;
/// or an extra ally (a hireling following them).
pub fn has_ally(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    mode: i32,
    attacker: Option<u128>,
) -> bool {
    let extra = EXTRA_ALLY.read().unwrap_or_else(|e| e.into_inner()).clone();
    if extra.into_iter().any(|f| f(host, player)) {
        return true;
    }
    if mode >= 2 {
        let range = ALLY_RANGE * ALLY_RANGE;
        return util::players(host).into_iter().any(|other| {
            other.uuid() != player.uuid()
                && Some(other.uuid()) != attacker
                && util::living(host, other).and_then(|l| l.alive(host)) == Some(true)
                && other.is_spectator(host) != Some(true)
                && !is_downed_now(other.uuid())
                && party::distance_sq(host, other, player).is_some_and(|d| d <= range)
        });
    }
    party::nearby_members(host, player, ALLY_RANGE)
        .into_iter()
        .any(|m| !is_downed_now(m.uuid()))
}

/// Resolves the hits on Downed players: a melee hit on a helpless target is an automatic
/// critical (two fails, once per attacker per 10 ticks); other damage costs one fail, once per
/// type per 30 ticks.
fn resolve_hits(host: &mut dyn ServerHost) {
    let hits = std::mem::take(&mut *HITS.lock().unwrap_or_else(|e| e.into_inner()));
    for (victim, damage_type, causing) in hits {
        let Some(player) = host.player(victim) else {
            continue;
        };
        let melee = causing > 0 && MELEE_TYPES.contains(&damage_type.as_str());
        let key = if FIRE_TYPES.contains(&damage_type.as_str()) {
            "fire".to_owned()
        } else {
            damage_type.clone()
        };
        let fails = edit(victim, |st| {
            if melee {
                if st.melee_cooldown.contains_key(&causing) {
                    return 0;
                }
                st.melee_cooldown.insert(causing, MELEE_COOLDOWN);
                2
            } else {
                if st.hazard_cooldown.contains_key(&key) {
                    return 0;
                }
                st.hazard_cooldown.insert(key.clone(), HAZARD_COOLDOWN);
                1
            }
        })
        .unwrap_or(0);
        if fails == 0 {
            continue;
        }
        if let (Some(level), Some(pos)) = (player.level(host), player.entity().position(host)) {
            let _ = level.play_sound(
                host,
                "minecraft:entity.player.hurt",
                pos,
                SoundSource::Players,
                1.0,
                0.8,
            );
        }
        let plural = if fails == 1 { "" } else { "s" };
        util::action_bar(
            host,
            player,
            util::colored(
                format!("Hit while Downed: {fails} failed death save{plural}"),
                "red",
            ),
        );
        log::info!(
            "[Downed] {} hit while Downed by {damage_type}: +{fails} fails",
            util::name(host, player)
        );
        before_fails(host, player, causing, &damage_type, fails);
        add_fails(host, player, fails);
    }
}

/// PvP finishers: a player whose hit costs the last fail gets the kill credit, unless another
/// online player downed you.
fn before_fails(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    causing: u32,
    damage_type: &str,
    fails: i32,
) {
    let Some(finisher) = player_by_entity(causing) else {
        return;
    };
    let Some(st) = state(player.uuid()) else {
        return;
    };
    if finisher.uuid == player.uuid() || st.fails + fails < super::FAILS_TO_DIE {
        return;
    }
    if let Some(a) = st.attacker
        && a != finisher.uuid
        && host.player(a).is_some()
    {
        return; // another player downed you: they keep the kill
    }
    edit(player.uuid(), |st| {
        st.attacker = Some(finisher.uuid);
        st.damage_type = damage_type.to_owned();
    });
    log::info!(
        "[Downed] {} finished off by a player",
        util::name(host, player)
    );
}

/// Mobs drop Downed players as targets (Java `DownedTargetMixin`). `living_change_target`.
pub fn block_target(target_entity: u32, by_player: bool) -> bool {
    !by_player && player_by_entity(target_entity).is_some_and(|p| is_downed_now(p.uuid))
}

/// Every server tick.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let health = util::players(host)
        .into_iter()
        .map(|p| {
            (
                p.uuid(),
                util::living(host, p)
                    .and_then(|l| l.health(host))
                    .unwrap_or(0.0),
            )
        })
        .collect();
    *HEALTH.lock().unwrap_or_else(|e| e.into_inner()) = Some(health);
    resolve_hits(host);
    super::revives::server_tick(host);
    super::tick(host);
    super::stabilise::tick(host);
    if tick.is_multiple_of(SWEEP_TICKS) {
        sweep_targets(host);
    }
}

/// Mobs still targeting a Downed player let go of them.
///
/// TODO(horizon-api): brain `ATTACK_TARGET` memories can't be read or cleared.
fn sweep_targets(host: &mut dyn ServerHost) {
    for (mob, target) in party::synergies::targets() {
        let Some(p) = player_by_entity(target) else {
            continue;
        };
        if !is_downed_now(p.uuid) {
            continue;
        }
        if let Some(mob) = host.entity(mob).and_then(|e| host.mob(e)) {
            let _ = mob.set_target(host, None);
            log::info!("[Downed] a mob stops targeting a Downed player");
        }
    }
}

// ---- Restrictions ----

/// Whether the acting player (server) or the local player (client) is Downed and must not act.
pub fn blocked(host: &HostSide<'_>) -> bool {
    match host {
        HostSide::Server(h) => h
            .players()
            .acting_player()
            .is_some_and(|p| is_downed_now(p.uuid())),
        HostSide::Client(_) => crate::client::state::get().downed.downed(),
    }
}

/// Whether the acting player on the server is Downed.
pub fn blocked_server(host: &dyn ServerHost) -> bool {
    host.players()
        .acting_player()
        .is_some_and(|p| is_downed_now(p.uuid()))
}

fn gate(_: &mut dyn ServerHost, player: PlayerRef) -> bool {
    is_downed_now(player.uuid())
}

pub fn register() {
    // Downed players don't fire specials: the power-up key gives up instead (client side).
    specials::add_gate(gate);
}

// ---- Joining and leaving ----

pub fn on_join(host: &mut dyn ServerHost, player: PlayerRef) {
    super::resume(host, player);
}

/// A player is leaving: unstable dies, stable stands up, and a server stop keeps the state for
/// the next join.
///
/// TODO(horizon-api): Java also keeps the state when the singleplayer/LAN host leaves; there is
/// no host-player check, so only a server stop does.
pub fn on_logout(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(st) = state(player.uuid()) else {
        return;
    };
    if *STOPPING.lock().unwrap_or_else(|e| e.into_inner()) {
        super::with_states(|s| s.remove(&player.uuid()));
    } else if st.stable {
        revive(host, player, 1.0);
    } else {
        log::info!(
            "[Downed] {} logged out while dying",
            util::name(host, player)
        );
        bleed_out(host, player);
    }
}

/// Respawned after death: start fresh.
pub fn on_respawned(host: &mut dyn ServerHost, player: PlayerRef) {
    forget(host, player);
}

/// Death of a player some other way (the void while Downed...).
pub fn on_died(host: &mut dyn ServerHost, player: PlayerRef) {
    if is_downed_now(player.uuid()) {
        forget(host, player);
    }
    let _ = DOWNED.set(
        host,
        mod_api::Holder::Player(player.uuid()),
        super::Snapshot::default(),
    );
}

pub fn on_server_stopping() {
    *STOPPING.lock().unwrap_or_else(|e| e.into_inner()) = true;
}

pub fn reset() {
    *STOPPING.lock().unwrap_or_else(|e| e.into_inner()) = false;
    *HEALTH.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *LAST_HIT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    HITS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    super::reset();
}

/// A chat line for refusing to rest while Downed (rests call this).
pub fn rest_refusal(host: &mut dyn ServerHost, player: PlayerRef) -> Option<Text> {
    if is_downed_now(player.uuid()) {
        return Some(Text::literal("You can't rest while Downed."));
    }
    for member in party::nearby_members(host, player, 32.0) {
        if is_downed_now(member.uuid()) {
            let name = util::name(host, member);
            return Some(Text::literal(format!(
                "You can't rest while {name} is Downed."
            )));
        }
    }
    if crate::entities::boss::in_any_fight(host, player) {
        return Some(Text::literal("You can't rest during a boss fight."));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_rules() {
        assert!(bypasses("minecraft:out_of_world", 1.0));
        assert!(bypasses("minecraft:generic", f32::MAX));
        assert!(!bypasses("minecraft:lava", 100.0));
    }
}
