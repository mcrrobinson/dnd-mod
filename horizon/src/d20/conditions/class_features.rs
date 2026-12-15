//! Class and race features that interact with conditions (Java `ClassConditionFeatures`). The classes package
//! supplies membership (Conquest Paladin's aura, Berserker subclass, poison immunity) through the setters below
//! and calls `on_rage`, `aura_of_courage_tick`, `cure_one`, `countercharm` and `stunning_strike_dc` where they act.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, RwLock};

use mod_api::{EntityRef, PlayerRef, ServerHost};

use crate::core::{Ability, DndClass};

use super::super::dice::Roll;
use super::super::label::Label;
use super::super::scores::RollFilter;
use super::super::{Creature, class_features as save_features, log, saves, sheet};
use super::{Condition, EndReason, Instance, has, register_apply_hook, register_immunity};

pub const AURA_OF_COURAGE_RADIUS: f64 = 8.0;
pub const STILLNESS_OF_MIND_LEVEL: i32 = 7;
/// Stillness of Mind: Frightened and Charmed on the Monk last this fraction as long.
pub const STILLNESS_OF_MIND_DURATION: f32 = 0.5;
pub const STUNNING_STRIKE_STUN_TICKS: i32 = 40;
pub const COUNTERCHARM_RADIUS: f64 = 8.0;
/// As long as the Bard's instrument cooldown.
pub const COUNTERCHARM_TICKS: i64 = 10 * 20;
/// Cure Wounds ends the first of these it finds on each creature it heals.
pub const CURE_WOUNDS_ORDER: [Condition; 5] = [
    Condition::Petrified,
    Condition::Paralyzed,
    Condition::Blinded,
    Condition::Poisoned,
    Condition::Frightened,
];

pub const AURA_OF_COURAGE_IMMUNE: &str = "condition.dndclasses.immune.aura_of_courage";
pub const MINDLESS_RAGE_IMMUNE: &str = "condition.dndclasses.immune.mindless_rage";
pub const POISON_IMMUNE: &str = "condition.dndclasses.immune.poison";
pub const DIAMOND_SOUL_KEY: &str = "feature.dndclasses.diamond_soul";

/// The standing Conquest Paladin (uuid, name) whose Aura of Courage covers this player, themselves included.
pub type CourageSource = fn(&mut dyn ServerHost, PlayerRef) -> Option<(u128, String)>;
/// Whether a Barbarian has the Berserker subclass.
pub type BerserkerCheck = fn(&mut dyn ServerHost, u128) -> bool;
/// Whether a player is immune to poison (Rogue, Purity of Spirit, Iron Stomach, a potion of immunity).
pub type PoisonImmunity = fn(&mut dyn ServerHost, PlayerRef) -> bool;

// TODO(merge): classes — `set_courage_source`, `set_berserker_check`, `register_poison_immunity`.
static COURAGE: RwLock<Option<CourageSource>> = RwLock::new(None);
static BERSERKER: RwLock<Option<BerserkerCheck>> = RwLock::new(None);
static POISON: RwLock<Vec<PoisonImmunity>> = RwLock::new(Vec::new());

pub fn set_courage_source(f: CourageSource) {
    if let Ok(mut c) = COURAGE.write() {
        *c = Some(f);
    }
}

pub fn set_berserker_check(f: BerserkerCheck) {
    if let Ok(mut c) = BERSERKER.write() {
        *c = Some(f);
    }
}

pub fn register_poison_immunity(f: PoisonImmunity) {
    if let Ok(mut v) = POISON.write() {
        v.push(f);
    }
}

/// Bard UUID to the game time their Countercharm ends.
static COUNTERCHARM_UNTIL: Mutex<Option<HashMap<u128, i64>>> = Mutex::new(None);
/// Condition instances whose one Diamond Soul reroll is spent.
static DIAMOND_SOUL_USED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub(crate) fn register() {
    register_immunity(immunity);
    register_apply_hook(stillness_of_mind);
    saves::register_reroll(diamond_soul);
    super::on_ended(|_, target, inst, _| {
        if let Ok(mut s) = DIAMOND_SOUL_USED.lock()
            && let Some(s) = s.as_mut()
        {
            s.remove(&instance_id(target, inst));
        }
    });
    sheet::register("dndclasses:conditions/class", false, |host, player, c| {
        if has_stillness_of_mind(host, player.uuid()) {
            c.advantage(
                fear_and_charm_repeat_saves(),
                "repeat saves against Frightened and Charmed",
                "Stillness of Mind",
            );
            c.feature(
                "Frightened and Charmed last half as long",
                "Stillness of Mind",
            );
        }
        if save_features::has_diamond_soul(host, player.uuid()) {
            c.feature(
                "reroll the first failed repeat save against each condition",
                "Diamond Soul",
            );
        }
    });
    sheet::register(
        "dndclasses:conditions/class_live",
        true,
        |host, player, c| {
            if let Some((paladin, name)) = aura_of_courage(host, player) {
                let source = if paladin == player.uuid() {
                    "Aura of Courage".to_string()
                } else {
                    format!("Aura of Courage ({name})")
                };
                c.feature("can't be Frightened", &source);
            }
            if has_mindless_rage(host, player.uuid()) {
                c.feature("can't be Frightened or Charmed", "Mindless Rage");
            }
            if countercharmed(host, player) {
                c.advantage(
                    fear_and_charm_repeat_saves(),
                    "repeat saves against Frightened and Charmed",
                    "Countercharm",
                );
            }
        },
    );
}

pub(crate) fn server_stopped() {
    if let Ok(mut m) = COUNTERCHARM_UNTIL.lock() {
        *m = None;
    }
    if let Ok(mut s) = DIAMOND_SOUL_USED.lock() {
        *s = None;
    }
}

fn immunity(
    host: &mut dyn ServerHost,
    target: Creature,
    c: Condition,
    _: Option<EntityRef>,
) -> Option<String> {
    let player = target.player_ref(host)?;
    if c == Condition::Frightened && aura_of_courage(host, player).is_some() {
        return Some(AURA_OF_COURAGE_IMMUNE.into());
    }
    if matches!(c, Condition::Frightened | Condition::Charmed)
        && has_mindless_rage(host, player.uuid())
    {
        return Some(MINDLESS_RAGE_IMMUNE.into());
    }
    if c == Condition::Poisoned {
        let checks = POISON.read().map(|v| v.clone()).unwrap_or_default();
        if checks.iter().any(|f| f(host, player)) {
            return Some(POISON_IMMUNE.into());
        }
    }
    None
}

/// Stillness of Mind: halves Frightened and Charmed on a level 7+ Monk (indefinite stays indefinite).
fn stillness_of_mind(
    host: &mut dyn ServerHost,
    target: Creature,
    c: Condition,
    _: Option<EntityRef>,
    ticks: i32,
) -> i32 {
    if ticks <= 0 || !matches!(c, Condition::Frightened | Condition::Charmed) {
        return ticks;
    }
    match target.player {
        Some(uuid) if has_stillness_of_mind(host, uuid) => halved(ticks),
        _ => ticks,
    }
}

fn halved(ticks: i32) -> i32 {
    ((ticks as f32 * STILLNESS_OF_MIND_DURATION).round() as i32).max(1)
}

/// Diamond Soul: a Monk's first failed repeat save of each condition instance is rolled again.
fn diamond_soul(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    _: Ability,
    _: &Roll,
) -> Option<Label> {
    let rolling = super::ticker::rolling_repeat_save()?;
    if !save_features::has_diamond_soul(host, player.uuid()) {
        return None;
    }
    let id = instance_id(Creature::player(player), &rolling);
    let fresh = DIAMOND_SOUL_USED
        .lock()
        .ok()
        .is_some_and(|mut s| s.get_or_insert_with(HashSet::new).insert(id));
    fresh.then(|| Label::tr(DIAMOND_SOUL_KEY))
}

/// One instance, across the copies the ticker makes as its next save time moves on.
fn instance_id(target: Creature, inst: &Instance) -> String {
    let who = target.player.unwrap_or(u128::from(target.entity.id()));
    format!(
        "{who}|{}|{:?}|{}|{}",
        inst.condition.id(),
        inst.source,
        inst.key,
        inst.applied_at
    )
}

// ---------------------------------------------------------------- feature checks

pub fn aura_of_courage(host: &mut dyn ServerHost, player: PlayerRef) -> Option<(u128, String)> {
    let f = COURAGE.read().ok().and_then(|c| *c)?;
    f(host, player)
}

/// A Berserker Barbarian with Rage on.
pub fn has_mindless_rage(host: &mut dyn ServerHost, player: u128) -> bool {
    let berserker = BERSERKER
        .read()
        .ok()
        .and_then(|b| *b)
        .is_some_and(|f| f(host, player));
    berserker && save_features::is_raging(host, player)
}

pub fn has_stillness_of_mind(host: &mut dyn ServerHost, player: u128) -> bool {
    sheet::has_feature(host, player, STILLNESS_OF_MIND_LEVEL, &[DndClass::Monk])
}

fn distance_sqr(host: &mut dyn ServerHost, a: EntityRef, b: EntityRef) -> Option<f64> {
    let pa = a.position(host)?;
    b.distance_to_sqr(host, pa)
}

/// Whether a Bard's Countercharm covers this player now.
pub fn countercharmed(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let now = Creature::player(player).game_time(host);
    let bards: Vec<u128> = match COUNTERCHARM_UNTIL.lock() {
        Ok(mut m) => {
            let Some(m) = m.as_mut() else { return false };
            m.retain(|_, t| *t > now);
            m.keys().copied().collect()
        }
        Err(_) => return false,
    };
    bards.into_iter().any(|b| {
        host.player(b).is_some_and(|bard| {
            Creature::player(bard).alive(host)
                && distance_sqr(host, bard.entity(), player.entity())
                    .is_some_and(|d| d <= COUNTERCHARM_RADIUS * COUNTERCHARM_RADIUS)
        })
    })
}

/// Repeat saves against Frightened and Charmed, which Stillness of Mind and Countercharm favour.
pub fn fear_and_charm_repeat_saves() -> RollFilter {
    RollFilter::all_saves()
        .and(RollFilter::tag("condition"))
        .and(
            RollFilter::tag(Condition::Frightened.id())
                .or(RollFilter::tag(Condition::Charmed.id())),
        )
}

// ---------------------------------------------------------------- called from the class skills

/// Mindless Rage: starting Rage ends Frightened and Charmed on a Berserker. From the Barbarian's rage.
pub fn on_rage(host: &mut dyn ServerHost, player: PlayerRef) {
    if !BERSERKER
        .read()
        .ok()
        .and_then(|b| *b)
        .is_some_and(|f| f(host, player.uuid()))
    {
        return;
    }
    let me = Creature::player(player);
    let mut ended = super::remove(host, me, Condition::Frightened);
    ended |= super::remove(host, me, Condition::Charmed);
    if ended {
        log(format!(
            "[Conditions] {} Mindless Rage ends fear and charm",
            me.name(host)
        ));
    }
}

/// Aura of Courage: ends Frightened on the players it covers. From the Paladin's once-a-second tick.
pub fn aura_of_courage_tick(host: &mut dyn ServerHost, paladin: PlayerRef, covered: &[PlayerRef]) {
    for ally in covered {
        let c = Creature::player(*ally);
        if has(c, Condition::Frightened) && super::remove(host, c, Condition::Frightened) {
            let (a, p) = (c.name(host), Creature::player(paladin).name(host));
            log(format!(
                "[Conditions] {a} Aura of Courage ({p}) ends frightened"
            ));
        }
    }
}

/// Stunning Strike's save DC: 8 + proficiency + WIS modifier.
pub fn stunning_strike_dc(host: &mut dyn ServerHost, monk: PlayerRef) -> i32 {
    let s = sheet::sheet(host, monk);
    8 + s.proficiency_bonus + s.modifier(Ability::Wis)
}

/// Cure Wounds: ends the first condition of `CURE_WOUNDS_ORDER` on the target. Call before healing.
pub fn cure_one(
    host: &mut dyn ServerHost,
    cleric: PlayerRef,
    target: Creature,
) -> Option<Condition> {
    for c in CURE_WOUNDS_ORDER {
        if has(target, c) && super::remove(host, target, c) {
            let (t, by) = (target.name(host), Creature::player(cleric).name(host));
            log(format!(
                "[Conditions] {t} Cure Wounds ({by}) ends {}",
                c.id()
            ));
            if let Some(p) = target.player_ref(host) {
                let key = if c == Condition::Petrified {
                    "condition.dndclasses.cured.petrified"
                } else {
                    "condition.dndclasses.cured"
                };
                let _ = p.action_bar(
                    host,
                    Label::tr_args(key, vec![Label::tr(c.translation_key())]).to_text(),
                );
            }
            return Some(c);
        }
    }
    None
}

/// Countercharm: a Bard played the lute.
pub fn countercharm(host: &mut dyn ServerHost, bard: PlayerRef) {
    let now = Creature::player(bard).game_time(host);
    if let Ok(mut m) = COUNTERCHARM_UNTIL.lock() {
        m.get_or_insert_with(HashMap::new)
            .insert(bard.uuid(), now + COUNTERCHARM_TICKS);
    }
    log(format!(
        "[Conditions] {} Countercharm for {COUNTERCHARM_TICKS}t",
        Creature::player(bard).name(host)
    ));
    let listeners = host.players().server_players();
    for p in listeners {
        if distance_sqr(host, bard.entity(), p.entity())
            .is_some_and(|d| d <= COUNTERCHARM_RADIUS * COUNTERCHARM_RADIUS)
        {
            sheet::invalidate(host, p);
        }
    }
}

/// Ends conditions on a creature that the reason calls for (Downed ends all but Petrified).
pub fn end_for_downed(host: &mut dyn ServerHost, player: PlayerRef) {
    super::end_matching(
        host,
        Creature::player(player),
        |i| i.condition != Condition::Petrified,
        EndReason::Downed,
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stillness_halves_with_floor() {
        assert_eq!(halved(200), 100);
        assert_eq!(halved(1), 1);
        assert_eq!(halved(3), 2);
    }
}
