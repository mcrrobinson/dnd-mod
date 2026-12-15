//! Player attack rolls (Java `AttackRolls`): every full-strength melee swing at a living mob rolls a d20. A
//! natural 20 (19-20 for a Fighter) is a critical hit doing double damage (x2.5 for a Half-Orc, Savage Attacks);
//! Halfling Lucky rerolls a natural 1 once; a natural 1 is a fumble and the swing misses. The modifier is the
//! sheet's attack bonus (+ a magic weapon's), for display only.
//!
//! `attack_entity` rolls (it has a server host); the damage hook, which has none, reads the swing back by the
//! attacker's entity id within the same tick.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{EntityRef, ItemStack, PlayerRef, ServerHost, SoundSource};

use crate::core::{CHARACTER, DndRace};

use super::dice::{ATTACK, Advantage, Outcome, Roll, RollBuilder, RollKind};
use super::label::Label;
use super::{Creature, conditions, hud, log, sheet};

pub const CRIT_MULTIPLIER: f32 = 2.0;
pub const SAVAGE_CRIT_MULTIPLIER: f32 = 2.5;
/// Only swings charged at least this far roll, so spam-clicking can't fish for crits.
pub const FULL_STRENGTH: f32 = 0.9;

/// A guaranteed critical (the Assassin's first hit out of Vanish): the reason shown, or None. Claiming uses it up.
pub type AutoCrit = fn(&mut dyn ServerHost, PlayerRef, EntityRef) -> Option<String>;
/// Advantage or disadvantage on a player's attack roll against a target.
pub type Mode = fn(&mut dyn ServerHost, PlayerRef, EntityRef) -> Advantage;
/// A magic weapon's attack bonus (the items package's `MagicGear.attackBonus`).
pub type WeaponBonus = fn(&mut dyn ServerHost, &ItemStack) -> i32;
/// Runs after a swing lands (Great Weapon Master's Cleave): player, target, critical, full strength.
pub type AfterAttack = fn(&mut dyn ServerHost, PlayerRef, EntityRef, bool, bool);

static AUTO_CRITS: RwLock<Vec<AutoCrit>> = RwLock::new(Vec::new());
static MODES: RwLock<Vec<Mode>> = RwLock::new(Vec::new());
static WEAPON_BONUS: RwLock<Option<WeaponBonus>> = RwLock::new(None);
static AFTER: RwLock<Vec<AfterAttack>> = RwLock::new(Vec::new());
/// Flat damage added to a full-strength swing, decided when it rolls (Power Attack's +5).
pub type DamageBonus = fn(&mut dyn ServerHost, PlayerRef, EntityRef) -> f32;
static DAMAGE_BONUS: RwLock<Vec<DamageBonus>> = RwLock::new(Vec::new());

pub fn register_damage_bonus(f: DamageBonus) {
    if let Ok(mut v) = DAMAGE_BONUS.write() {
        v.push(f);
    }
}

pub fn register_auto_crit(f: AutoCrit) {
    if let Ok(mut v) = AUTO_CRITS.write() {
        v.push(f);
    }
}

pub fn register_mode(f: Mode) {
    if let Ok(mut v) = MODES.write() {
        v.push(f);
    }
}

pub fn set_weapon_bonus(f: WeaponBonus) {
    if let Ok(mut w) = WEAPON_BONUS.write() {
        *w = Some(f);
    }
}

pub fn on_after_attack(f: AfterAttack) {
    if let Ok(mut v) = AFTER.write() {
        v.push(f);
    }
}

#[derive(Clone)]
struct Swing {
    target: u32,
    tick: u64,
    natural: i32,
    critical: bool,
    multiplier: f32,
    bonus: f32,
    roll: Roll,
    player: u128,
}

/// Attacker entity id to the swing it is making this tick.
static SWINGS: Mutex<Option<HashMap<u32, Swing>>> = Mutex::new(None);

fn with_swings<R>(f: impl FnOnce(&mut HashMap<u32, Swing>) -> R) -> R {
    let mut g = SWINGS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

pub(crate) fn register() {
    register_mode(|host, player, target| {
        let t = Creature::of(host, target);
        conditions::effects::attack_mode(host, Creature::player(player), t)
    });
    register_auto_crit(|host, player, target| {
        let t = Creature::of(host, target);
        conditions::effects::auto_crit(host, Creature::player(player), t)
            .then(|| "Paralyzed".to_string())
    });
}

/// x2.5 for a Half-Orc (Savage Attacks), else x2.
pub fn crit_multiplier(host: &mut dyn ServerHost, player: u128) -> f32 {
    let race = CHARACTER
        .get(host, mod_api::Holder::Player(player))
        .map(|c| c.race)
        .unwrap_or_default();
    if race == DndRace::HalfOrc {
        SAVAGE_CRIT_MULTIPLIER
    } else {
        CRIT_MULTIPLIER
    }
}

/// The acting player's swing at `target`. True cancels it (a fumble).
pub fn on_attack(host: &mut dyn ServerHost, player: PlayerRef, target: EntityRef) -> bool {
    if player.is_spectator(host).unwrap_or(false) || host.living(target).is_none() {
        return false;
    }
    if target
        .kind(host)
        .is_some_and(|k| k.id(host) == "minecraft:armor_stand")
    {
        return false;
    }
    if player.attack_strength_scale(host, 0.5).unwrap_or(1.0) < FULL_STRENGTH {
        return false;
    }
    let s = sheet::sheet(host, player);
    let weapon = host
        .living(player.entity())
        .and_then(|l| l.hand_item(host, mod_api::Hand::Main));
    let bonus = match (WEAPON_BONUS.read().ok().and_then(|w| *w), weapon) {
        (Some(f), Some(stack)) => f(host, &stack),
        _ => 0,
    };
    let mut b = RollBuilder::new(Creature::player(player))
        .label(ATTACK)
        .kind(RollKind::Attack)
        .modifier(s.attack_bonus() + bonus)
        .crit_range(s.crit_range)
        .reroll_natural_ones(s.reroll_natural_ones);
    let modes = MODES.read().map(|v| v.clone()).unwrap_or_default();
    for m in modes {
        b = b.mode(m(host, player, target));
    }
    let roll = b.roll(host);
    let multiplier = crit_multiplier(host, player.uuid());
    let bonuses = DAMAGE_BONUS.read().map(|v| v.clone()).unwrap_or_default();
    let bonus: f32 = bonuses.iter().map(|f| f(host, player, target)).sum();
    let swing = |critical: bool| Swing {
        target: target.id(),
        tick: sheet::now_ticks(),
        natural: roll.natural,
        critical,
        multiplier,
        bonus,
        roll: roll.clone(),
        player: player.uuid(),
    };
    if roll.outcome != Outcome::Critical {
        let crits = AUTO_CRITS.read().map(|v| v.clone()).unwrap_or_default();
        for f in crits {
            if let Some(reason) = f(host, player, target) {
                // A guaranteed crit can't fumble either.
                log(format!(
                    "[D20] {} attack auto-critical ({reason}), rolled {}",
                    Creature::player(player).name(host),
                    roll.natural
                ));
                let detail = Label::tr_args(
                    "%s (%s)",
                    vec![
                        Label::tr("skill.dndclasses.attack.critical"),
                        Label::literal(reason),
                    ],
                );
                hud::show(host, player, &roll, detail);
                with_swings(|m| m.insert(player.entity().id(), swing(true)));
                return false;
            }
        }
    }
    if roll.outcome == Outcome::Fumble {
        hud::show(
            host,
            player,
            &roll,
            Label::tr("skill.dndclasses.attack.fumble"),
        );
        // TODO(horizon-api): no `resetLastAttackedTicks` route; the fumbled swing still empties the charge bar
        // only because the attack is cancelled before vanilla resets it.
        if let (Some(level), Some(pos)) =
            (player.entity().level(host), player.entity().position(host))
        {
            level.play_sound(
                host,
                "minecraft:entity.player.attack.nodamage",
                pos,
                SoundSource::Players,
                1.0,
                0.8,
            );
        }
        return true;
    }
    let critical = roll.outcome == Outcome::Critical;
    if critical {
        hud::show(
            host,
            player,
            &roll,
            Label::tr("skill.dndclasses.attack.critical"),
        );
    }
    with_swings(|m| m.insert(player.entity().id(), swing(critical)));
    false
}

fn swing(attacker: u32, target: u32) -> Option<Swing> {
    let now = sheet::now_ticks();
    with_swings(|m| {
        m.retain(|_, s| s.tick + 1 >= now);
        m.get(&attacker).filter(|s| s.target == target).cloned()
    })
}

/// The natural d20 of the swing landing on `target` now, or 0.
pub fn natural_of(attacker: u32, target: u32) -> i32 {
    swing(attacker, target).map_or(0, |s| s.natural)
}

/// The attack roll of the swing landing on `target` now.
pub fn roll_of(attacker: u32, target: u32) -> Option<Roll> {
    swing(attacker, target).map(|s| s.roll)
}

pub fn is_full_strength(attacker: u32, target: u32) -> bool {
    swing(attacker, target).is_some()
}

pub fn is_critical_swing(attacker: u32, target: u32) -> bool {
    swing(attacker, target).is_some_and(|s| s.critical)
}

/// Critical damage for the host-less damage hook; also ends the swing and queues its after-attack effects.
pub fn critical_damage(attacker: u32, target: u32, amount: f32) -> f32 {
    let Some(s) = swing(attacker, target) else {
        return amount;
    };
    with_swings(|m| m.remove(&attacker));
    if let Ok(mut q) = ENDED.lock() {
        q.push((s.player, target, s.critical));
    }
    let amount = amount + s.bonus;
    if s.critical {
        amount * s.multiplier
    } else {
        amount
    }
}

/// Swings that landed, for the after-attack hooks and crit effects on the next server tick (they need a host).
static ENDED: Mutex<Vec<(u128, u32, bool)>> = Mutex::new(Vec::new());

pub(crate) fn tick(host: &mut dyn ServerHost) {
    let ended: Vec<(u128, u32, bool)> = ENDED
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default();
    let hooks = AFTER.read().map(|v| v.clone()).unwrap_or_default();
    for (uuid, target, critical) in ended {
        let (Some(player), Some(t)) = (host.player(uuid), host.entity(target)) else {
            continue;
        };
        for f in &hooks {
            f(host, player, t, critical, true);
        }
        if critical && let (Some(level), Some(pos)) = (t.level(host), t.position(host)) {
            level.play_sound(
                host,
                "minecraft:entity.player.attack.crit",
                pos,
                SoundSource::Players,
                1.0,
                0.8,
            );
            // TODO(horizon-api): no `addCritParticles` route; vanilla's own crit particles show only for jump crits.
        }
    }
}

pub fn forget(player_entity: u32) {
    with_swings(|m| m.remove(&player_entity));
}
