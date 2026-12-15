//! Race traits (work package `classes`): Java `Race/RaceStats`, `RaceSize`, `RacePassives`,
//! `RaceTraits` and `BreathWeapon`.
//!
//! - Stats and body size: attribute modifiers on top of the class (speed, max health, knockback
//!   resistance, attack reach, and `minecraft:scale` for the body).
//! - Resistances: Tiefling fire x0.5, Gnome magic x0.7, Dragonborn ancestry element x0.5.
//! - Dwarven Resilience: poison lasts half as long and ticks for 0.5; a Frost Dragonborn's Freeze
//!   lasts half as long too.
//! - Half-Orc: Savage Attacks (critical hits x2.5 instead of x2) and Relentless Endurance (a killing
//!   blow leaves 1 HP, once every 10 minutes).
//! - Tiefling: Hellish Rebuke (a melee attacker burns, 20 s cooldown).
//! - Halfling: Lucky (natural 1s rerolled), for the d20 package to read.
//! - Dragonborn: Breath Weapon on the racial key (B).

pub mod breath;
pub mod passives;

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{AttributeOperation, Compound, EntityRef, LivingRef, PlayerRef, ServerHost, Tag};

use crate::classes::common::{self, Snapshot};
use crate::classes::fx;
use crate::core::{DndClass, DndRace};

pub const DARKVISION_STRENGTH: f32 = 0.15;
pub const HELLISH_RESISTANCE: f32 = 0.5;
pub const DRACONIC_RESISTANCE: f32 = 0.5;
pub const GNOME_CUNNING: f32 = 0.7;
pub const DWARF_EFFECT_DURATION: f32 = 0.5;
pub const DWARF_POISON_TICK: f32 = 0.5;
pub const CRIT_MULTIPLIER: f32 = 2.0;
pub const SAVAGE_CRIT_MULTIPLIER: f32 = 2.5;
pub const RELENTLESS_COOLDOWN_TICKS: i64 = 10 * 60 * 20;
pub const RELENTLESS_RESISTANCE_TICKS: i32 = 2 * 20;
pub const RELENTLESS_RESISTANCE_AMPLIFIER: i32 = 1;
pub const REBUKE_COOLDOWN_TICKS: i64 = 20 * 20;
pub const REBUKE_FIRE_TICKS: i32 = 4 * 20;
pub const REBUKE_DAMAGE: f32 = 2.0;
pub const REBUKE_DAMAGE_TYPE: &str = "dndclasses:hellish_rebuke";
/// The persistent compound key cooldowns live under (Java `BreathWeapon.DATA_KEY`).
pub const DATA_KEY: &str = "dndRace";
pub const RELENTLESS_READY_AT_KEY: &str = "relentlessReadyAt";
pub const REBUKE_READY_AT_KEY: &str = "rebukeReadyAt";
const RELENTLESS_NOTIFY_KEY: &str = "relentlessNotify";
const REBUKE_NOTIFY_KEY: &str = "rebukeNotify";

/// Java `DragonAncestry`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragonAncestry {
    #[default]
    None,
    Ember,
    Frost,
    Storm,
}

/// The player's draconic ancestry.
// TODO(merge): systems — the race picker stores the ancestry (Java keeps it next to the race); core's
// `Character` has no field for it yet, so every Dragonborn counts as Ember until then.
pub fn ancestry_of(host: &mut dyn ServerHost, player: u128) -> DragonAncestry {
    if common::race_of(host, player) == DndRace::Dragonborn {
        DragonAncestry::Ember
    } else {
        DragonAncestry::None
    }
}

/// A race's body and stat modifiers (`race_info.json`): scale, speed fraction, max health,
/// knockback resistance, attack reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaceStats {
    pub scale: f64,
    pub speed: f64,
    pub max_health: f64,
    pub knockback_resistance: f64,
    pub attack_range: f64,
}

pub fn stats(race: DndRace) -> RaceStats {
    let base = RaceStats {
        scale: 1.0,
        speed: 0.0,
        max_health: 0.0,
        knockback_resistance: 0.0,
        attack_range: 0.0,
    };
    match race {
        DndRace::Elf => RaceStats {
            speed: 0.05,
            ..base
        },
        DndRace::Dwarf => RaceStats {
            scale: 0.85,
            speed: -0.08,
            max_health: 2.0,
            knockback_resistance: 0.2,
            ..base
        },
        DndRace::Halfling | DndRace::Gnome => RaceStats {
            scale: 0.65,
            attack_range: -0.5,
            ..base
        },
        DndRace::Dragonborn => RaceStats {
            scale: 1.05,
            ..base
        },
        _ => base,
    }
}

pub fn has_darkvision(race: DndRace) -> bool {
    matches!(
        race,
        DndRace::Elf | DndRace::Dwarf | DndRace::Gnome | DndRace::HalfOrc | DndRace::Tiefling
    )
}

/// Lucky: a natural 1 on a d20 is rerolled once.
// TODO(merge): systems — the d20 package's sheet reads this (`rerollNaturalOnes`).
pub fn rerolls_natural_ones(race: DndRace) -> bool {
    race == DndRace::Halfling
}

/// Savage Attacks: how much a critical hit multiplies the swing's damage.
pub fn crit_multiplier(race: DndRace) -> f32 {
    if race == DndRace::HalfOrc {
        SAVAGE_CRIT_MULTIPLIER
    } else {
        CRIT_MULTIPLIER
    }
}

/// Damage after the racial resistances.
pub fn resist(race: DndRace, ancestry: DragonAncestry, damage_type: &str, amount: f32) -> f32 {
    let tagged = |tag| common::damage_in_tag(damage_type, tag);
    let factor = match race {
        DndRace::Tiefling if tagged("minecraft:is_fire") => HELLISH_RESISTANCE,
        DndRace::Gnome if tagged("dndclasses:magic_damage") => GNOME_CUNNING,
        DndRace::Dragonborn => match ancestry {
            DragonAncestry::Ember if tagged("minecraft:is_fire") => DRACONIC_RESISTANCE,
            DragonAncestry::Frost if tagged("minecraft:is_freezing") => DRACONIC_RESISTANCE,
            DragonAncestry::Storm if tagged("minecraft:is_lightning") => DRACONIC_RESISTANCE,
            _ => 1.0,
        },
        _ => 1.0,
    };
    amount * factor
}

/// The effect durations a race halves (Dwarven Resilience; a Frost Dragonborn's Freeze).
pub fn shortened_effects(race: DndRace, ancestry: DragonAncestry) -> &'static [&'static str] {
    match (race, ancestry) {
        (DndRace::Dwarf, _) => &["minecraft:poison"],
        (DndRace::Dragonborn, DragonAncestry::Frost) => &["dndclasses:freeze"],
        _ => &[],
    }
}

pub fn halve_duration(duration: i32) -> i32 {
    ((duration as f32 * DWARF_EFFECT_DURATION).round() as i32).max(1)
}

/// Ticks until a cooldown that ends at `ready_at` is over, 0 when ready. A wait longer than twice
/// the cooldown means the clock went back (another save), so it doesn't lock the trait.
pub fn remaining(ready_at: i64, now: i64, max_ticks: i64) -> i64 {
    let left = ready_at - now;
    if left <= 0 || left > max_ticks * 2 {
        0
    } else {
        left
    }
}

// ---- Cooldown storage, in the player's persistent compound ----

fn data(host: &mut dyn ServerHost, p: PlayerRef) -> Compound {
    match p
        .persistent_data(host)
        .and_then(|d| d.get(&DATA_KEY.into()).cloned())
    {
        Some(Tag::Compound(c)) => c,
        _ => Compound::new(),
    }
}

fn save_data(host: &mut dyn ServerHost, p: PlayerRef, race_data: Compound) {
    let mut all = p.persistent_data(host).unwrap_or_default();
    all.insert(DATA_KEY.into(), Tag::Compound(race_data));
    let _ = p.set_persistent_data(host, all);
}

pub fn get_long(data: &Compound, key: &str) -> i64 {
    match data.get(&key.into()) {
        Some(Tag::Long(v)) => *v,
        Some(Tag::Int(v)) => i64::from(*v),
        _ => 0,
    }
}

fn get_bool(data: &Compound, key: &str) -> bool {
    matches!(data.get(&key.into()), Some(Tag::Byte(b)) if *b != 0)
}

pub fn now(host: &mut dyn ServerHost, p: PlayerRef) -> i64 {
    p.level(host).and_then(|l| l.game_time(host)).unwrap_or(0)
}

// ---- Hooks ----

/// Halved-effect bookkeeping: the duration each player's halved effect had after halving.
fn halved() -> &'static Mutex<HashMap<(u128, &'static str), i32>> {
    static H: OnceLock<Mutex<HashMap<(u128, &'static str), i32>>> = OnceLock::new();
    H.get_or_init(Default::default)
}

/// Every server tick for each player: stats, shortened effects, Rebuke and recharge messages.
pub fn player_tick(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    living: LivingRef,
    race: DndRace,
    tick: u64,
) {
    let uuid = p.uuid();
    if tick.is_multiple_of(20) {
        update_stats(host, living, race);
        notify_recharges(host, p);
        passives::trance(host, p, race);
    }
    let ancestry = ancestry_of(host, uuid);
    for effect in shortened_effects(race, ancestry) {
        shorten(host, uuid, living, effect);
    }
}

fn update_stats(host: &mut dyn ServerHost, living: LivingRef, race: DndRace) {
    let s = stats(race);
    let base = AttributeOperation::AddMultipliedBase;
    let add = AttributeOperation::AddValue;
    let rules: [(&str, &str, f64, AttributeOperation); 5] = [
        ("minecraft:scale", "race_scale", s.scale - 1.0, base),
        ("minecraft:movement_speed", "race_speed", s.speed, base),
        ("minecraft:max_health", "race_max_health", s.max_health, add),
        (
            "minecraft:knockback_resistance",
            "race_knockback_resistance",
            s.knockback_resistance,
            add,
        ),
        (
            "minecraft:entity_interaction_range",
            "race_attack_range",
            s.attack_range,
            add,
        ),
    ];
    // TODO(horizon-api): `minecraft:scale` scales the hitbox evenly; Java keeps a Dwarf's (and a
    // Dragonborn's) hitbox full width and widens a Half-Orc's model by 5%.
    let mut changed = false;
    for (attribute, id, amount, op) in rules {
        changed |= common::keep_modifier(host, living, attribute, id, amount, op, amount != 0.0);
    }
    if changed {
        common::cap_health(host, living);
    }
}

fn shorten(host: &mut dyn ServerHost, uuid: u128, living: LivingRef, effect: &'static str) {
    let Some(active) = common::effect(host, living, effect) else {
        if let Ok(mut h) = halved().lock() {
            h.remove(&(uuid, effect));
        }
        return;
    };
    if active.duration < 0 || active.duration <= 1 {
        return; // Infinite, or about to end
    }
    let last = halved()
        .lock()
        .ok()
        .and_then(|h| h.get(&(uuid, effect)).copied());
    // A new or topped-up effect lasts longer than the halved one did; anything else is it running down.
    if last.is_some_and(|l| active.duration <= l) {
        if let Ok(mut h) = halved().lock() {
            h.insert((uuid, effect), active.duration);
        }
        return;
    }
    let duration = halve_duration(active.duration);
    common::remove_effect(host, living, effect);
    common::add_effect_flags(
        host,
        living,
        effect,
        duration,
        active.amplifier,
        active.ambient,
        active.visible,
        active.show_icon,
    );
    if let Ok(mut h) = halved().lock() {
        h.insert((uuid, effect), duration);
    }
}

fn notify_recharges(host: &mut dyn ServerHost, p: PlayerRef) {
    let mut d = data(host, p);
    let t = now(host, p);
    let mut dirty = false;
    for (notify, ready, max, key, fallback) in [
        (
            RELENTLESS_NOTIFY_KEY,
            RELENTLESS_READY_AT_KEY,
            RELENTLESS_COOLDOWN_TICKS,
            "relentless.recharged",
            "Relentless Endurance is ready again",
        ),
        (
            REBUKE_NOTIFY_KEY,
            REBUKE_READY_AT_KEY,
            REBUKE_COOLDOWN_TICKS,
            "rebuke.recharged",
            "Hellish Rebuke is ready again",
        ),
    ] {
        if get_bool(&d, notify) && remaining(get_long(&d, ready), t, max) <= 0 {
            d.remove(&notify.into());
            dirty = true;
            common::action_bar(host, p, common::msg(key, fallback, "gold"));
        }
    }
    if dirty {
        save_data(host, p, d);
    }
}

/// `living_incoming_damage` for a player victim: resistances, the Dwarf's poison tick and Hellish Rebuke.
/// Returns the new damage.
pub fn incoming_damage(
    victim: &Snapshot,
    damage_type: &str,
    causing: i32,
    direct: i32,
    amount: f32,
) -> f32 {
    let mut damage = amount;
    // Dwarven Resilience: a poison tick (magic damage from nothing) deals 0.5. Bards heal instead.
    if victim.race == DndRace::Dwarf
        && victim.class != DndClass::Bard
        && victim.poisoned
        && damage_type == "minecraft:magic"
        && causing <= 0
        && direct <= 0
    {
        damage = damage.min(DWARF_POISON_TICK);
    }
    // TODO(merge): systems — the ancestry isn't stored yet (see `ancestry_of`).
    let ancestry = if victim.race == DndRace::Dragonborn {
        DragonAncestry::Ember
    } else {
        DragonAncestry::None
    };
    damage = resist(victim.race, ancestry, damage_type, damage);
    if victim.race == DndRace::Tiefling
        && causing > 0
        && causing == direct
        && matches!(
            damage_type,
            "minecraft:mob_attack" | "minecraft:mob_attack_no_aggro" | "minecraft:player_attack"
        )
        && let Ok(attacker) = u32::try_from(causing)
    {
        common::defer(victim.uuid, common::Deferred::Rebuke(attacker));
    }
    damage
}

/// Hellish Rebuke, run on the Tiefling's next tick.
pub fn hellish_rebuke(host: &mut dyn ServerHost, p: PlayerRef, attacker: EntityRef) {
    let Some(living) = host.living(attacker) else {
        return;
    };
    let me = p.entity();
    if attacker == me || !common::is_alive(host, living) || p.is_spectator(host).unwrap_or(false) {
        return;
    }
    // TODO(merge): systems — Downed players don't rebuke.
    let mut d = data(host, p);
    let t = now(host, p);
    if remaining(get_long(&d, REBUKE_READY_AT_KEY), t, REBUKE_COOLDOWN_TICKS) > 0 {
        return;
    }
    // TODO(merge): items — the full Infernal Regalia halves the cooldown (`RacialGear.rebukeCooldown`).
    let cooldown = REBUKE_COOLDOWN_TICKS;
    d.insert(REBUKE_READY_AT_KEY.into(), Tag::Long(t + cooldown));
    d.insert(REBUKE_NOTIFY_KEY.into(), Tag::Byte(1));
    save_data(host, p, d);
    attacker.set_remaining_fire_ticks(host, REBUKE_FIRE_TICKS);
    attacker.hurt(host, REBUKE_DAMAGE_TYPE, REBUKE_DAMAGE, Some(me), Some(me));
    fx::particles(host, attacker, "minecraft:flame", 16, 0.3);
    fx::sound_pitched(host, attacker, "minecraft:item.firecharge.use", 0.8, 0.9);
    let seconds = (cooldown + 19) / 20;
    let text = common::msg_args(
        "rebuke.used",
        "Hellish Rebuke! Ready again in %s s",
        "gold",
        vec![mod_api::Text::literal(seconds.to_string())],
    );
    common::action_bar(host, p, text);
}

/// `living_death` of a player: Relentless Endurance. True if the death is cancelled.
pub fn relentless_endurance(host: &mut dyn ServerHost, p: PlayerRef, damage_type: &str) -> bool {
    let uuid = p.uuid();
    if common::race_of(host, uuid) != DndRace::HalfOrc
        || common::is_creative_or_spectator(host, p)
        || common::bypasses_invulnerability(damage_type)
    {
        return false;
    }
    // TODO(merge): systems — not while Downed.
    let mut d = data(host, p);
    let t = now(host, p);
    if remaining(
        get_long(&d, RELENTLESS_READY_AT_KEY),
        t,
        RELENTLESS_COOLDOWN_TICKS,
    ) > 0
    {
        return false;
    }
    let Some(living) = host.living(p.entity()) else {
        return false;
    };
    living.set_health(host, 1.0);
    common::add_effect_flags(
        host,
        living,
        "minecraft:resistance",
        RELENTLESS_RESISTANCE_TICKS,
        RELENTLESS_RESISTANCE_AMPLIFIER,
        false,
        false,
        true,
    );
    d.insert(
        RELENTLESS_READY_AT_KEY.into(),
        Tag::Long(t + RELENTLESS_COOLDOWN_TICKS),
    );
    d.insert(RELENTLESS_NOTIFY_KEY.into(), Tag::Byte(1));
    save_data(host, p, d);
    fx::sound_pitched(host, p.entity(), "minecraft:entity.ravager.roar", 0.8, 1.2);
    let minutes = RELENTLESS_COOLDOWN_TICKS / 20 / 60;
    let text = common::msg_args(
        "relentless.used",
        "Relentless Endurance! You cling on at 1 HP (again in %s min)",
        "dark_red",
        vec![mod_api::Text::literal(minutes.to_string())],
    );
    common::action_bar(host, p, text);
    true
}

/// `critical_hit` by the acting player: Savage Attacks.
// TODO(merge): systems — Java's d20 attack rolls double a critical; vanilla's critical is x1.5, so a
// Half-Orc's is scaled by the same 2.5/2 here.
pub fn critical_hit(host: &mut dyn ServerHost, critical: bool, multiplier: &mut f32) {
    if !critical {
        return;
    }
    let Some(p) = host.players().acting_player() else {
        return;
    };
    let race = common::race_of(host, p.uuid());
    *multiplier *= crit_multiplier(race) / CRIT_MULTIPLIER;
}

// TODO(horizon-api): Darkvision brightens the client's lightmap (night vision at 0.15 strength); there
// is no lightmap hook. Keen Senses (outlines through walls), Trance (time-since-rest stat), Second
// Breakfast, Stonecunning, Tinker, Ambitious and Diplomat are not ported yet.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn race_stats() {
        assert_eq!(stats(DndRace::Dwarf).scale, 0.85);
        assert_eq!(stats(DndRace::Dwarf).max_health, 2.0);
        assert_eq!(stats(DndRace::Halfling).attack_range, -0.5);
        assert_eq!(stats(DndRace::Human), stats(DndRace::None));
    }

    #[test]
    fn resistances() {
        assert_eq!(
            resist(
                DndRace::Tiefling,
                DragonAncestry::None,
                "minecraft:lava",
                10.0
            ),
            5.0
        );
        assert_eq!(
            resist(
                DndRace::Gnome,
                DragonAncestry::None,
                "minecraft:magic",
                10.0
            ),
            7.0
        );
        assert_eq!(
            resist(
                DndRace::Dragonborn,
                DragonAncestry::Storm,
                "minecraft:lightning_bolt",
                10.0
            ),
            5.0
        );
        assert_eq!(
            resist(
                DndRace::Dragonborn,
                DragonAncestry::Storm,
                "minecraft:lava",
                10.0
            ),
            10.0
        );
        assert_eq!(
            resist(DndRace::Elf, DragonAncestry::None, "minecraft:lava", 10.0),
            10.0
        );
    }

    #[test]
    fn traits() {
        assert_eq!(crit_multiplier(DndRace::HalfOrc), 2.5);
        assert_eq!(crit_multiplier(DndRace::Elf), 2.0);
        assert!(rerolls_natural_ones(DndRace::Halfling));
        assert!(has_darkvision(DndRace::Tiefling) && !has_darkvision(DndRace::Human));
        assert_eq!(halve_duration(900), 450);
        assert_eq!(halve_duration(1), 1);
    }

    #[test]
    fn cooldowns() {
        assert_eq!(remaining(100, 50, 400), 50);
        assert_eq!(remaining(100, 150, 400), 0);
        assert_eq!(remaining(10_000, 0, 400), 0);
    }

    #[test]
    fn dwarf_poison_tick() {
        let dwarf = Snapshot {
            race: DndRace::Dwarf,
            poisoned: true,
            ..Default::default()
        };
        assert_eq!(incoming_damage(&dwarf, "minecraft:magic", -1, -1, 1.0), 0.5);
        let bard = Snapshot {
            class: DndClass::Bard,
            ..dwarf
        };
        assert_eq!(incoming_damage(&bard, "minecraft:magic", -1, -1, 1.0), 1.0);
    }
}
