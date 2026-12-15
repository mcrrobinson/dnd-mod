//! Disarming traps (Java `TrapDisarm`): a Rogue (or an Artificer) sneak-uses a trap tile with an empty hand and
//! rolls Thieves' Tools against the trap's DC, shown as "Disarm". Success disarms it, gives up its parts and class
//! XP by tier (once per reset); failure sets it off on them; a natural 1 also re-arms the nearest spent trap.
//! The trap blocks live in the world package and implement `Trap`.

use std::sync::RwLock;

use mod_api::{EntityRef, ItemStack, PlayerRef, ServerHost};

use crate::core::DndClass;

use super::checks::Eligibility;
use super::dice::{DISARM, Outcome, Roll};
use super::label::Label;
use super::scores::Skill;
use super::{Creature, checks, hud, log, sheet};

/// Arrows a disarmed dart trap gives up.
pub const DART_DROPS: u32 = 2;
/// Class XP by tier 1-4: the obstacle tiers' 5 / 10 / 15 / 25.
pub const TIER_XP: [i32; 4] = [5, 10, 15, 25];

/// A dungeon trap (Java `TrapTriggerBlockEntity`), implemented by the world package.
pub trait Trap {
    fn dc(&self) -> i32;
    fn tier(&self) -> i32;
    /// The trap kind's translation key, for messages.
    fn name_key(&self) -> String;
    fn is_dart(&self) -> bool;
    fn is_armed(&self, host: &mut dyn ServerHost) -> bool;
    fn is_disarmed(&self, host: &mut dyn ServerHost) -> bool;
    fn spotted_by(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool;
    fn disarm(&self, host: &mut dyn ServerHost);
    /// Sets it off on `victim`.
    fn trigger(&self, host: &mut dyn ServerHost, victim: Option<EntityRef>);
    /// True the first time since the dungeon reset.
    fn claim_disarm_reward(&self, host: &mut dyn ServerHost) -> bool;
    /// Re-arms the nearest spent or disarmed trap within 16 blocks; true if there was one.
    fn rearm_nearest_spent(&self, host: &mut dyn ServerHost, reason: &str) -> bool;
    fn pos(&self) -> [i32; 3];
}

/// Class XP for the systems package (Java `Progression.addXp`).
pub type XpSink = fn(&mut dyn ServerHost, PlayerRef, i32);
// TODO(merge): systems — `d20::traps::set_xp_sink(progression::add_xp)`.
static XP_SINK: RwLock<Option<XpSink>> = RwLock::new(None);

pub fn set_xp_sink(f: XpSink) {
    if let Ok(mut x) = XP_SINK.write() {
        *x = Some(f);
    }
}

pub fn add_xp(host: &mut dyn ServerHost, player: PlayerRef, xp: i32) {
    if let Some(f) = XP_SINK.read().ok().and_then(|x| *x) {
        f(host, player, xp);
    }
}

/// Rogues disarm traps; Artificers can too, as a secondary.
pub fn eligibility(class: DndClass) -> Eligibility {
    match class {
        DndClass::Rogue => Eligibility::Primary,
        DndClass::Artificer => Eligibility::Secondary,
        _ => Eligibility::None,
    }
}

/// Class XP for disarming a trap of this tier (1-4).
pub fn xp(tier: i32) -> i32 {
    TIER_XP[(tier - 1).clamp(0, 3) as usize]
}

/// Sneak-use with an empty main hand on one of a trap's tiles. True when it handled the use.
pub fn on_use(host: &mut dyn ServerHost, player: PlayerRef, trap: &dyn Trap) -> bool {
    if !eligibility(sheet::class_of(host, player.uuid())).can_try() {
        if trap.is_armed(host) && trap.spotted_by(host, player) {
            let _ = player.action_bar(host, Label::tr("trap.dndclasses.rogue_only").to_text());
            return true;
        }
        return false;
    }
    if !trap.is_armed(host) {
        let key = if trap.is_disarmed(host) {
            "trap.dndclasses.already_disarmed"
        } else {
            "trap.dndclasses.already_spent"
        };
        let _ = player.action_bar(host, Label::tr(key).to_text());
        return true;
    }
    attempt(host, player, trap);
    true
}

/// The Thieves' Tools roll against the trap.
pub fn attempt(host: &mut dyn ServerHost, player: PlayerRef, trap: &dyn Trap) -> Roll {
    let roll = checks::skill(host, player, Skill::ThievesTools, trap.dc(), &["trap"])
        .label(DISARM)
        .roll(host);
    let name = Label::tr(trap.name_key());
    let level = player.entity().level(host);
    let at = trap.pos();
    let centre = [
        f64::from(at[0]) + 0.5,
        f64::from(at[1]) + 0.5,
        f64::from(at[2]) + 0.5,
    ];
    if roll.succeeded() {
        let key = if roll.outcome == Outcome::Critical {
            "skill.dndclasses.disarm.critical"
        } else {
            "skill.dndclasses.disarm.success"
        };
        hud::show(host, player, &roll, Label::tr_args(key, vec![name]));
        trap.disarm(host);
        if let Some(l) = level {
            l.play_sound(
                host,
                "minecraft:block.tripwire.detach",
                centre,
                mod_api::SoundSource::Blocks,
                1.0,
                1.2,
            );
        }
        let parts = if trap.is_dart() {
            ("minecraft:arrow", DART_DROPS)
        } else {
            ("minecraft:redstone", 1)
        };
        give(host, player, parts.0, parts.1);
        let xp = if !player.is_creative(host).unwrap_or(false) && trap.claim_disarm_reward(host) {
            xp(trap.tier())
        } else {
            0
        };
        if xp > 0 {
            add_xp(host, player, xp);
        }
        log(format!(
            "[Trap] {} disarmed the trap at {at:?}: +{xp} class XP",
            Creature::player(player).name(host)
        ));
        return roll;
    }
    let fumble = roll.outcome == Outcome::Fumble;
    trap.trigger(host, Some(player.entity()));
    let rearmed = fumble && trap.rearm_nearest_spent(host, &format!("fumbled disarm at {at:?}"));
    let key = if rearmed {
        "skill.dndclasses.disarm.fumble"
    } else {
        "skill.dndclasses.disarm.failure"
    };
    hud::show(host, player, &roll, Label::tr_args(key, vec![name]));
    roll
}

fn give(host: &mut dyn ServerHost, player: PlayerRef, item: &str, count: u32) {
    let Ok(id) = mod_api::Identifier::parse(item) else {
        return;
    };
    let Some(key) = host.item_key(&id) else {
        return;
    };
    let Some(stack) = ItemStack::new(key, count) else {
        return;
    };
    // TODO(horizon-api): `give_stack` refuses when the inventory is full; Java dropped the rest at the player's feet.
    let _ = player.give_stack(host, stack);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xp_by_tier_clamps() {
        assert_eq!(xp(0), 5);
        assert_eq!(xp(1), 5);
        assert_eq!(xp(4), 25);
        assert_eq!(xp(9), 25);
        assert_eq!(eligibility(DndClass::Artificer), Eligibility::Secondary);
        assert!(!eligibility(DndClass::Fighter).can_try());
    }
}
