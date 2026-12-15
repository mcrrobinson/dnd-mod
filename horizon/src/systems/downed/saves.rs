//! Death saving throws (Java `DeathSaves`, `DeathSaveModifier`): a flat d20 plus any modifier
//! bonuses (capped at +5) against DC 10.
//!
//! - natural 20: back up with 1 HP
//! - natural 1: two fails
//! - pass / fail otherwise; three passes stabilise, three fails kill
//!
//! [`last_stand`]: a solo player's one roll against DC 15, once per 10 minutes.

use std::sync::RwLock;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, PlayerRef, ServerHost, Text,
};

use super::{add_fails, add_pass, revive, stand_up_effects, state};
use crate::core::nbt;
use crate::systems::rest::rules;
use crate::systems::{log, util};

pub const DC: i32 = 10;
pub const LAST_STAND_DC: i32 = 15;
/// World ticks between Last Stands (10 minutes).
pub const LAST_STAND_COOLDOWN: u64 = 12000;
pub const MAX_BONUS: i32 = 5;
pub const LABEL: &str = "skill.dndclasses.death_save";
pub const LAST_STAND_LABEL: &str = "skill.dndclasses.last_stand";

/// Advantage on a roll; different sources' advantage and disadvantage cancel, as in 5e.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Advantage {
    #[default]
    Normal,
    Advantage,
    Disadvantage,
}

impl Advantage {
    pub fn resolve(advantages: usize, disadvantages: usize) -> Self {
        match (advantages > 0, disadvantages > 0) {
            (true, false) => Advantage::Advantage,
            (false, true) => Advantage::Disadvantage,
            _ => Advantage::Normal,
        }
    }
}

/// Bonuses, advantage and rerolls on death saves and Last Stands (Java `DeathSaveModifier`):
/// auras (Paladin), racial traits, magic items, Indomitable.
pub struct DeathSaveModifier {
    /// A flat bonus (or penalty).
    pub bonus: fn(&mut dyn ServerHost, PlayerRef) -> i32,
    pub mode: fn(&mut dyn ServerHost, PlayerRef) -> Advantage,
    /// Called when a death save fails: true rerolls it (the first listener that says so uses up
    /// its reroll; the second roll stands).
    pub reroll_failure: fn(&mut dyn ServerHost, PlayerRef) -> bool,
}

impl DeathSaveModifier {
    pub fn no_bonus(_: &mut dyn ServerHost, _: PlayerRef) -> i32 {
        0
    }
    pub fn normal(_: &mut dyn ServerHost, _: PlayerRef) -> Advantage {
        Advantage::Normal
    }
    pub fn no_reroll(_: &mut dyn ServerHost, _: PlayerRef) -> bool {
        false
    }
}

static MODIFIERS: RwLock<Vec<&'static DeathSaveModifier>> = RwLock::new(Vec::new());

pub fn add_modifier(modifier: &'static DeathSaveModifier) {
    MODIFIERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(modifier);
}

fn modifiers() -> Vec<&'static DeathSaveModifier> {
    MODIFIERS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Every modifier's bonus, summed and capped at +-5.
pub fn bonus(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    modifiers()
        .into_iter()
        .map(|m| (m.bonus)(host, player))
        .sum::<i32>()
        .clamp(-MAX_BONUS, MAX_BONUS)
}

pub fn mode(host: &mut dyn ServerHost, player: PlayerRef) -> Advantage {
    let modes: Vec<Advantage> = modifiers()
        .into_iter()
        .map(|m| (m.mode)(host, player))
        .collect();
    Advantage::resolve(
        modes.iter().filter(|m| **m == Advantage::Advantage).count(),
        modes
            .iter()
            .filter(|m| **m == Advantage::Disadvantage)
            .count(),
    )
}

fn reroll_failure(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    modifiers()
        .into_iter()
        .any(|m| (m.reroll_failure)(host, player))
}

/// A roll's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Critical,
    Fumble,
    Success,
    Failure,
}

impl Outcome {
    pub fn succeeded(self) -> bool {
        matches!(self, Outcome::Critical | Outcome::Success)
    }

    /// The outcome of a natural roll plus bonus against a DC.
    pub fn of(natural: i32, bonus: i32, dc: i32) -> Self {
        match natural {
            20 => Outcome::Critical,
            1 => Outcome::Fumble,
            n if n + bonus >= dc => Outcome::Success,
            _ => Outcome::Failure,
        }
    }
}

/// A rolled death save.
#[derive(Clone, Copy, Debug)]
pub struct Roll {
    pub natural: i32,
    pub bonus: i32,
    pub dc: i32,
    pub outcome: Outcome,
}

/// The d20 for a mode: the better (or worse) of two with advantage (or disadvantage).
pub fn d20(mode: Advantage, mut roll: impl FnMut() -> i32) -> i32 {
    match mode {
        Advantage::Normal => roll(),
        Advantage::Advantage => roll().max(roll()),
        Advantage::Disadvantage => roll().min(roll()),
    }
}

/// Rolls (and logs) a death save or Last Stand.
///
/// TODO(merge): d20 — Java rolls through `D20` (kind DEATH: Halfling Lucky rerolls 1s, sheet
/// advantage filters) and shows it on the d20 HUD; this rolls locally and shows the action bar.
pub fn roll(host: &mut dyn ServerHost, player: PlayerRef, dc: i32, mode: Advantage) -> Roll {
    let bonus = bonus(host, player);
    let natural = d20(mode, || util::roll(20));
    Roll {
        natural,
        bonus,
        dc,
        outcome: Outcome::of(natural, bonus, dc),
    }
}

/// Shows a roll on the action bar (the d20 HUD stands in, TODO(merge): d20 `D20.show`).
pub fn show(host: &mut dyn ServerHost, player: PlayerRef, label: &str, roll: Roll, detail: Text) {
    let total = roll.natural + roll.bonus;
    let line = Text::translate(label, vec![])
        .append(Text::literal(format!(": {total} vs DC {}: ", roll.dc)))
        .append(detail);
    util::action_bar(host, player, line);
}

/// The 6-second save of a Downed, unstable player.
pub fn roll_save(host: &mut dyn ServerHost, player: PlayerRef) {
    let m = mode(host, player);
    let mut r = roll(host, player, DC, m);
    if !r.outcome.succeeded() && reroll_failure(host, player) {
        log::info!(
            "[Downed] {} rerolls a failed death save",
            util::name(host, player)
        );
        r = roll(host, player, DC, m);
    }
    let tally = |host: &mut dyn ServerHost, key: &str| {
        let (p, f) = super::saves(host, player.uuid());
        Text::translate(
            key,
            vec![Text::literal(p.to_string()), Text::literal(f.to_string())],
        )
    };
    match r.outcome {
        Outcome::Critical => {
            show(
                host,
                player,
                LABEL,
                r,
                Text::translate("skill.dndclasses.death_save.critical", vec![]),
            );
            revive(host, player, 1.0);
        }
        Outcome::Fumble => {
            add_fails(host, player, 2);
            let t = tally(host, "skill.dndclasses.death_save.fumble");
            show(host, player, LABEL, r, t);
        }
        Outcome::Success => {
            add_pass(host, player);
            let stable = state(player.uuid()).is_none_or(|s| s.stable);
            let t = if stable {
                Text::translate("skill.dndclasses.death_save.stable", vec![])
            } else {
                tally(host, "skill.dndclasses.death_save.success")
            };
            show(host, player, LABEL, r, t);
        }
        Outcome::Failure => {
            add_fails(host, player, 1);
            let t = tally(host, "skill.dndclasses.death_save.failure");
            show(host, player, LABEL, r, t);
        }
    }
    let (p, f) = super::saves(host, player.uuid());
    log::info!(
        "[Downed] {} death save {:?}: {p} passes, {f} fails",
        util::name(host, player),
        r.outcome
    );
}

// ---- Last Stand ----

fn encode(t: &u64) -> Result<Compound, AttachmentError> {
    let mut d = Compound::new();
    d.insert("readyAt".into(), mod_api::Tag::Long(*t as i64));
    Ok(d)
}

fn decode(d: &Compound) -> Result<u64, AttachmentError> {
    Ok(match d.get(&"readyAt".into()) {
        Some(mod_api::Tag::Long(v)) => *v as u64,
        _ => nbt::int_or(d, "readyAt", 0) as u64,
    })
}

/// The server tick the player's next Last Stand is ready (Java `RestState.lastStandReadyAt`,
/// which used the overworld time).
pub static LAST_STAND_READY: AttachmentType<u64> = AttachmentType {
    namespace: "dndclasses",
    name: "last_stand_ready",
    default: || 0,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: false,
};

/// A solo player's Last Stand: one roll against DC 15. True if they're back up at 1 HP (the
/// caller cancels the death), false if they die. Off with `dnd_last_stand false`.
pub fn last_stand(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    if !rules::last_stand(host, player) {
        return false;
    }
    let now = crate::systems::party::now();
    let ready = LAST_STAND_READY
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or(0);
    if now < ready {
        log::info!(
            "[Downed] {} has no Last Stand for {} more s",
            util::name(host, player),
            (ready - now) / 20
        );
        return false;
    }
    let _ = LAST_STAND_READY.set(
        host,
        Holder::Player(player.uuid()),
        now + LAST_STAND_COOLDOWN,
    );
    let m = mode(host, player);
    let r = roll(host, player, LAST_STAND_DC, m);
    let stood = r.outcome.succeeded();
    let key = if stood {
        "skill.dndclasses.last_stand.success"
    } else {
        "skill.dndclasses.last_stand.failure"
    };
    show(
        host,
        player,
        LAST_STAND_LABEL,
        r,
        Text::translate(key, vec![]),
    );
    log::info!(
        "[Downed] {} Last Stand {}",
        util::name(host, player),
        if stood { "succeeded" } else { "failed" }
    );
    if !stood {
        return false;
    }
    if let Some(living) = util::living(host, player) {
        let _ = living.set_health(host, 1.0);
        let _ = player.entity().extinguish_fire(host);
        if let Some(key) = host.effect_key("minecraft:resistance") {
            let _ = living.add_effect(
                host,
                &mod_api::ActiveEffect::new(key, 60, 1, false, true, true),
            );
        }
    }
    stand_up_effects(host, player);
    util::tell(
        host,
        player,
        util::style(util::colored("You refuse to fall!", "gold"), |s| {
            s.bold = Some(true)
        }),
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes() {
        assert_eq!(Outcome::of(20, -5, 30), Outcome::Critical);
        assert_eq!(Outcome::of(1, 10, 2), Outcome::Fumble);
        assert_eq!(Outcome::of(10, 0, DC), Outcome::Success);
        assert_eq!(Outcome::of(9, 0, DC), Outcome::Failure);
        assert_eq!(Outcome::of(9, 1, DC), Outcome::Success);
    }

    #[test]
    fn advantage() {
        assert_eq!(Advantage::resolve(1, 1), Advantage::Normal);
        assert_eq!(Advantage::resolve(2, 0), Advantage::Advantage);
        assert_eq!(Advantage::resolve(0, 1), Advantage::Disadvantage);
        let mut rolls = [3, 17].into_iter();
        assert_eq!(d20(Advantage::Advantage, || rolls.next().unwrap()), 17);
        let mut rolls = [3, 17].into_iter();
        assert_eq!(d20(Advantage::Disadvantage, || rolls.next().unwrap()), 3);
    }
}
