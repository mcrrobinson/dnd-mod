//! Cleric (Java `ClericRules`, `ClericSkills.SANCTUARY`, `MobEntityMixin`, `BackgroundRendererMixin`).
//!
//! - Permanent Haste III (IV with Deep Delver) and Night Vision, topped up before Night Vision flickers.
//! - Fog from 16 to 48 blocks ([`super::client`]).
//! - Sanctuary: `dndclasses:mob_repel` for a while; mobs can't target a repelling player and those
//!   already chasing them within 32 blocks give up every half second. From rank II party members in
//!   reach share it and get Regeneration.

use mod_api::{LivingRef, PlayerRef, ServerHost};

use super::common::{self, per_rank, ticks};

/// Night Vision starts flickering under 200 ticks, so refresh below this.
pub const REFRESH_BELOW: i32 = 220;
pub const EFFECT_DURATION: i32 = 400;
/// Mobs within this many blocks that chase a repelling player give up.
pub const CHASE_CANCEL_RADIUS: f64 = 32.0;
/// Ring radius while Sanctuary only covers the Cleric (rank I).
pub const SOLO_RING_RADIUS: f64 = 2.0;
pub const BASE_HASTE: i32 = 2;
pub const DEEP_DELVER_HASTE: i32 = 3;
/// Ticks between Deep Delver checks while Haste is still running.
pub const HASTE_RECHECK: u64 = 20;
pub const RING_PHASES: usize = 3;
pub const FOG_START: f32 = 16.0;
pub const FOG_END: f32 = 48.0;

pub const MOB_REPEL: &str = "dndclasses:mob_repel";

/// Sanctuary per rank: duration, party reach (0 = only the Cleric), party Regeneration amplifier
/// (-1 none) and its seconds.
pub const SANCTUARY_SECONDS: [f64; 4] = [6.0, 9.0, 12.0, 15.0];
pub const SANCTUARY_PARTY_REACH: [f64; 4] = [0.0, 8.0, 12.0, 16.0];
pub const SANCTUARY_PARTY_REGEN: [i32; 4] = [-1, 0, 0, 1];
pub const SANCTUARY_PARTY_REGEN_SECONDS: [f64; 4] = [0.0, 5.0, 8.0, 10.0];
pub const LIFE_DOMAIN: &str = "cleric.life";
/// Disciple of Life: Sanctuary's party Regeneration lasts 25% longer.
pub const DISCIPLE_OF_LIFE_MULTIPLIER: f64 = 1.25;

/// Keeps one of the Cleric's own effects up, replacing it when the level changed (Deep Delver).
fn refresh_effect(host: &mut dyn ServerHost, living: LivingRef, effect: &str, amplifier: i32) {
    let mut existing = common::effect(host, living, effect);
    if let Some(e) = &existing
        && e.amplifier != amplifier
        && !e.ambient
        && !e.visible
    {
        common::remove_effect(host, living, effect);
        existing = None;
    }
    if existing.is_none_or(|e| e.duration < REFRESH_BELOW) {
        common::add_effect_flags(
            host,
            living,
            effect,
            EFFECT_DURATION,
            amplifier,
            false,
            false,
            true,
        );
    }
}

pub fn party_reach(rank: u8) -> f64 {
    per_rank(&SANCTUARY_PARTY_REACH, rank)
}

/// Every tick, for each living Cleric.
pub fn tick(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    living: LivingRef,
    game_time: i64,
    server_tick: u64,
) {
    let uuid = p.uuid();
    let haste = common::effect(host, living, "minecraft:haste");
    if haste.is_none_or(|h| h.duration < REFRESH_BELOW)
        || (game_time as u64).is_multiple_of(HASTE_RECHECK)
    {
        let level = if common::has_passive(host, uuid, "cleric.deep_delver") {
            DEEP_DELVER_HASTE
        } else {
            BASE_HASTE
        };
        refresh_effect(host, living, "minecraft:haste", level);
    }
    refresh_effect(host, living, "minecraft:night_vision", 0);
    if common::has_effect(host, living, MOB_REPEL) {
        let rank = common::rank(host, uuid, crate::core::DndClass::Cleric);
        let reach = party_reach(rank);
        if let Some(pos) = p.entity().position(host) {
            let (radius, points) = if reach > 0.0 {
                (reach, 100)
            } else {
                (SOLO_RING_RADIUS, 20)
            };
            super::fx::ring(
                host,
                p.entity(),
                pos,
                radius,
                points,
                RING_PHASES,
                server_tick,
            );
        }
        clear_targets(host, p, game_time);
    }
}

/// A party member sharing a Cleric's circle (any class but Cleric) also sheds its chasers.
pub fn tick_repelled(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef, game_time: i64) {
    if common::has_effect(host, living, MOB_REPEL) {
        clear_targets(host, p, game_time);
    }
}

/// Mobs already chasing the player lose interest, every 10 ticks.
fn clear_targets(host: &mut dyn ServerHost, p: PlayerRef, game_time: i64) {
    if game_time % 10 != 0 {
        return;
    }
    let me = p.entity();
    let (Some(level), Some([x, y, z])) = (me.level(host), me.position(host)) else {
        return;
    };
    let r = CHASE_CANCEL_RADIUS;
    for e in level
        .entities_in(host, [x - r, y - r, z - r], [x + r, y + r, z + r])
        .unwrap_or_default()
    {
        if let Some(mob) = host.mob(e)
            && mob.target(host).is_some_and(|t| t.entity() == me)
        {
            mob.set_target(host, None);
        }
    }
}

/// Sanctuary.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(living) = common::player_living(host, player) else {
        return false;
    };
    let duration = ticks(per_rank(&SANCTUARY_SECONDS, rank));
    common::add_effect(host, living, MOB_REPEL, duration, 0);
    let reach = party_reach(rank);
    if reach > 0.0 {
        let regen = per_rank(&SANCTUARY_PARTY_REGEN, rank);
        let mut regen_seconds = per_rank(&SANCTUARY_PARTY_REGEN_SECONDS, rank);
        if common::has_subclass(host, player, LIFE_DOMAIN) {
            regen_seconds *= DISCIPLE_OF_LIFE_MULTIPLIER;
        }
        for member in common::nearby_party_members(host, player, reach) {
            let Some(m) = common::player_living(host, member) else {
                continue;
            };
            common::add_effect(host, m, MOB_REPEL, duration, 0);
            if regen >= 0 {
                let base = ticks(regen_seconds);
                let length = match host.player(player) {
                    Some(healer) => {
                        crate::systems::party::synergies::triage_ticks(host, healer, member, base)
                    }
                    None => base,
                };
                common::add_effect(host, m, "minecraft:regeneration", length, regen);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanctuary_ranks() {
        assert_eq!(ticks(per_rank(&SANCTUARY_SECONDS, 1)), 120);
        assert_eq!(party_reach(1), 0.0);
        assert_eq!(party_reach(4), 16.0);
        assert_eq!(
            ticks(per_rank(&SANCTUARY_PARTY_REGEN_SECONDS, 2) * DISCIPLE_OF_LIFE_MULTIPLIER),
            125
        );
    }
}
