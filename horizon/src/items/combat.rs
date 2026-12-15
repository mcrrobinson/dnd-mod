//! Damage plumbing for gear: the parts of a hit that depend on what the attacker holds or the
//! victim wears.
//!
//! `living_incoming_damage` and `living_damage_post` only get a `LevelRandomHost`, which can't read
//! equipment or write entities. So: the attacker's side of a player's melee blow is worked out in
//! `attack_entity` (a `ServerHost`) and remembered for the hit; the victim's side comes from the
//! gear cache the player tick fills; heals are queued and applied at the end of the server tick.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use mod_api::{
    AttackEntityEvent, EquipmentSlot, Flow, LivingDamagePostEvent, LivingIncomingDamageEvent,
    ServerHost,
};

use super::{armor, gear, stack, staffs, weapons};
use crate::enchantments::{self, featherfall};

/// A player's melee blow as `attack_entity` saw it: the multiplier for the hit on `target`.
#[derive(Clone, Copy, Debug)]
struct Blow {
    target: i32,
    multiplier: f32,
    /// Flat damage added before the multiplier (magic items' on-hit bonuses).
    bonus: f32,
}

#[derive(Default)]
struct State {
    /// By attacker entity id; cleared each server tick.
    blows: HashMap<i32, Blow>,
    /// Vampiric hits in flight, by victim entity id: (attacker, fraction healed).
    vampiric: HashMap<i32, (i32, f32)>,
    /// Heals to apply at the end of the tick: (entity id, amount).
    heals: Vec<(i32, f32)>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

const MELEE: &[&str] = &[
    "minecraft:player_attack",
    "minecraft:mob_attack",
    "minecraft:mob_attack_no_aggro",
];
/// What still gets through the Invulnerability effect: the void and `/kill`.
const BYPASSES_INVULNERABILITY: &[&str] = &["minecraft:out_of_world", "minecraft:generic_kill"];

/// Returns false to cancel the blow (a non-Wizard swinging an elemental staff).
pub fn attack_entity(host: &mut dyn ServerHost, event: &AttackEntityEvent<'_>) -> bool {
    let Some(player) = host.players().acting_player() else {
        return true;
    };
    let Some(weapon) = host
        .living(player.entity())
        .and_then(|l| l.equipment(host, EquipmentSlot::MainHand))
    else {
        return true;
    };
    let held = stack::item_id(host, &weapon);
    if !staffs::attack_with(host, player, &held) {
        return false;
    }
    // Attacking breaks the Burglar's Ring's invisibility.
    crate::magic::effects::reveal(host, player);
    let multiplier = weapons::melee_multiplier(host, &weapon, event.kind);
    let bonus = crate::magic::effects::melee_blow(host, player, event.entity);
    if ((multiplier - 1.0).abs() > f32::EPSILON || bonus > 0.0)
        && let Ok(mut state) = STATE.lock()
    {
        state.blows.insert(
            player.entity().id() as i32,
            Blow {
                target: event.entity,
                multiplier,
                bonus,
            },
        );
    }
    true
}

/// Runs after the d20 attack roll (Java `modifyDealtDamage` for the Vorpal Sword): a natural 20 that
/// wasn't a Moon wish beheads or bites, and the extra dice join this blow's bonus.
pub fn after_attack_roll(host: &mut dyn ServerHost, event: &AttackEntityEvent<'_>) {
    let Some(player) = host.players().acting_player() else {
        return;
    };
    let (Ok(target_id), me) = (u32::try_from(event.entity), player.entity().id()) else {
        return;
    };
    if crate::d20::attacks::natural_of(me, target_id) != 20
        || crate::d20::dice::wished_this_tick(host, crate::d20::Creature::player(player))
    {
        return;
    }
    let Some(target) = host.entity(target_id) else {
        return;
    };
    if !host
        .living(target)
        .and_then(|l| l.alive(host))
        .unwrap_or(false)
    {
        return;
    }
    let extra = crate::magic::wondrous::vorpal::natural_twenty(host, player, target);
    if extra <= 0.0 {
        return;
    }
    if let Ok(mut state) = STATE.lock() {
        let blow = state.blows.entry(me as i32).or_insert(Blow {
            target: event.entity,
            multiplier: 1.0,
            bonus: 0.0,
        });
        if blow.target == event.entity {
            blow.bonus += extra;
        }
    }
}

pub fn living_incoming_damage(event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
    let damage_type = event.source.damage_type;
    if let Some(victim) = gear::get(event.entity) {
        if victim.invulnerable && !BYPASSES_INVULNERABILITY.contains(&damage_type) {
            return Flow::Cancel;
        }
        if armor::immune_to(&victim, damage_type) {
            return Flow::Cancel;
        }
        if damage_type == "minecraft:fall" && victim.featherfall > 0 {
            let reduced =
                featherfall::reduce_fall_damage(victim.featherfall, event.container.new_damage());
            event.container.set_new_damage(reduced);
        }
    }

    match crate::magic::effects::incoming(event.entity, damage_type) {
        None => return Flow::Cancel,
        Some(m) if (m - 1.0).abs() > f32::EPSILON => event
            .container
            .set_new_damage(event.container.new_damage() * m),
        Some(_) => {}
    }

    let melee = MELEE.contains(&damage_type)
        && event.source.causing != 0
        && event.source.causing == event.source.direct;
    if !melee {
        return Flow::Continue;
    }
    let Ok(mut state) = STATE.lock() else {
        return Flow::Continue;
    };
    if let Some(blow) = state.blows.get(&event.source.causing).copied()
        && blow.target == event.entity
    {
        event
            .container
            .set_new_damage((event.container.new_damage() + blow.bonus) * blow.multiplier);
    }
    if let Some(weapon) = event.weapon {
        let level = stack::enchantment_level(weapon, enchantments::VAMPIRIC);
        if level > 0 {
            state.vampiric.insert(
                event.entity,
                (
                    event.source.causing,
                    enchantments::vampiric_heal_fraction(level),
                ),
            );
        }
    }
    Flow::Continue
}

pub fn living_damage_post(event: &LivingDamagePostEvent<'_>) {
    let Ok(mut state) = STATE.lock() else { return };
    let Some((attacker, fraction)) = state.vampiric.remove(&event.entity) else {
        return;
    };
    // Java heals for the health and absorption the target actually lost.
    let lost = event.container.health_damage().max(0.0);
    if lost > 0.0 {
        state.heals.push((attacker, lost * fraction));
    }
}

pub fn server_tick_end(host: &mut dyn ServerHost) {
    let heals = {
        let Ok(mut state) = STATE.lock() else { return };
        state.blows.clear();
        state.vampiric.clear();
        std::mem::take(&mut state.heals)
    };
    for (id, amount) in heals {
        if let Some(living) = host.entity(id as u32).and_then(|e| host.living(e)) {
            living.heal(host, amount);
        }
    }
}
