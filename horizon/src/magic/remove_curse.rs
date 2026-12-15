//! Remove Curse (Java `RemoveCurse`): a Cleric (6 mana, WIS check +5 against the item's DC, 60 s
//! before retrying a failure) or a Scroll of Remove Curse (sure up to Rare, else a WIS check +3)
//! breaks a cursed bond. The item stays cursed.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{PlayerRef, ServerHost, Text};

use super::attunement::{self, Bond};
use super::tier::MagicTier;
use super::fresh_uuid;
use crate::core::{CHARACTER, DndClass, mana};
use crate::items::colored;

pub const MANA_COST: i32 = 6;
pub const CLERIC_BONUS: i32 = 5;
pub const SCROLL_BONUS: i32 = 3;
pub const RETRY_SECONDS: i64 = 60;

/// Java `RemoveCurse.dc`.
pub fn dc(tier: MagicTier) -> i32 {
    match tier {
        MagicTier::Common | MagicTier::Uncommon => 10,
        MagicTier::Rare => 13,
        MagicTier::VeryRare => 16,
        MagicTier::Legendary => 19,
    }
}

fn tier_of(bond: &Bond) -> MagicTier {
    MagicTier::by_id(&bond.tier).unwrap_or(MagicTier::Uncommon)
}

static RETRY_AT: Mutex<Option<HashMap<u128, i64>>> = Mutex::new(None);

fn retry_at<R>(f: impl FnOnce(&mut HashMap<u128, i64>) -> R) -> R {
    let mut guard = RETRY_AT.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

fn now(host: &mut dyn ServerHost) -> i64 {
    host.level("minecraft:overworld").and_then(|l| l.game_time(host)).unwrap_or(0)
}

/// A Wisdom check: d20 + `bonus` against `dc`. TODO(merge): d20 — Java
/// `D20.roll(player).label(REMOVE_CURSE).ability(WIS).kind(CHECK).modifier(bonus).dc(dc)`, with
/// the player's WIS modifier, advantage sources and the roll HUD (`D20.show`).
fn wisdom_check(_host: &mut dyn ServerHost, _player: PlayerRef, bonus: i32, dc: i32) -> bool {
    let d20 = (fresh_uuid() % 20) as i32 + 1;
    d20 + bonus >= dc
}

fn free(host: &mut dyn ServerHost, target: PlayerRef, bond: &Bond) {
    attunement::break_curse(host, target, bond.uuid);
    let line = Text::translate("magic.dndclasses.remove_curse.freed", vec![attunement::bond_name(bond)]);
    let _ = target.tell(host, colored(line, "aqua"));
    attunement::play(host, target, "minecraft:block.beacon.deactivate", 1.0, 1.2);
    let entity = target.entity();
    if let (Some(level), Some(pos), Some(key)) = (entity.level(host), entity.position(host), super::END_ROD.get()) {
        let at = [pos[0], pos[1] + 1.0, pos[2]];
        level.send_particles(host, &mod_api::ParticleOptions::simple(*key), None, at, [0.4, 0.6, 0.4], 0.05, 20);
    }
}

fn player_name(host: &mut dyn ServerHost, player: PlayerRef) -> Text {
    Text::literal(player.name(host).unwrap_or_default())
}

/// A Cleric casts Remove Curse on `target` (themselves when sneaking with an empty hand). Whether
/// the caster is a Cleric (and the interaction was handled). For the `classes` package's Cleric
/// key/interaction. Other packages' curses (Java `RemoveCurse.registerLifter`) aren't lifted here.
pub fn cleric(host: &mut dyn ServerHost, caster: PlayerRef, target: PlayerRef) -> bool {
    let class = CHARACTER.get(host, mod_api::Holder::Player(caster.uuid())).map(|c| c.class).unwrap_or_default();
    if class != DndClass::Cleric {
        return false;
    }
    let same = caster.uuid() == target.uuid();
    let Some(bond) = attunement::cursed_bond(host, target) else {
        let line = if same {
            Text::translate("magic.dndclasses.remove_curse.none_self", vec![])
        } else {
            Text::translate("magic.dndclasses.remove_curse.none", vec![player_name(host, target)])
        };
        let _ = caster.action_bar(host, colored(line, "gray"));
        return true;
    };
    let now = now(host);
    if let Some(at) = retry_at(|r| r.get(&caster.uuid()).copied())
        && now < at
    {
        let secs = (at - now + 19) / 20;
        let line = Text::translate("magic.dndclasses.remove_curse.retry", vec![Text::literal(secs.to_string())]);
        let _ = caster.action_bar(host, colored(line, "red"));
        return true;
    }
    let creative = caster.is_creative(host).unwrap_or(false);
    if !creative && !mana::try_spend(host, caster.uuid(), MANA_COST) {
        let line = Text::translate("magic.dndclasses.remove_curse.mana", vec![Text::literal(MANA_COST.to_string())]);
        let _ = caster.action_bar(host, colored(line, "red"));
        return true;
    }
    let success = wisdom_check(host, caster, CLERIC_BONUS, dc(tier_of(&bond)));
    if success {
        retry_at(|r| r.remove(&caster.uuid()));
        free(host, target, &bond);
        if !same {
            let line = Text::translate(
                "magic.dndclasses.remove_curse.freed_other",
                vec![player_name(host, target), attunement::bond_name(&bond)],
            );
            let _ = caster.tell(host, colored(line, "aqua"));
        }
    } else {
        retry_at(|r| r.insert(caster.uuid(), now + RETRY_SECONDS * 20));
        let line =
            Text::translate("magic.dndclasses.remove_curse.failed", vec![Text::literal(RETRY_SECONDS.to_string())]);
        let _ = caster.tell(host, colored(line, "red"));
    }
    true
}

/// Reading a Scroll of Remove Curse on yourself. Whether the scroll is used up.
pub fn scroll(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let Some(bond) = attunement::cursed_bond(host, player) else {
        let line = Text::translate("magic.dndclasses.remove_curse.none_self", vec![]);
        let _ = player.action_bar(host, colored(line, "gray"));
        return false;
    };
    let tier = tier_of(&bond);
    let success = tier <= MagicTier::Rare || wisdom_check(host, player, SCROLL_BONUS, dc(tier));
    if success {
        free(host, player, &bond);
    } else {
        let line = Text::translate("magic.dndclasses.remove_curse.scroll_failed", vec![]);
        let _ = player.tell(host, colored(line, "red"));
    }
    true
}

/// Reading the scroll on another player: only other packages' curses (Java lifters) can be lifted
/// that way, and none are wired yet. TODO(merge): classes (Warlock hex etc. lifters).
pub fn scroll_on(host: &mut dyn ServerHost, reader: PlayerRef, target: PlayerRef) -> bool {
    let line = Text::translate("magic.dndclasses.remove_curse.none", vec![player_name(host, target)]);
    let _ = reader.action_bar(host, colored(line, "gray"));
    false
}

/// Spent retry timers are dropped when a player leaves (Java's disconnect handler).
pub fn prune(host: &mut dyn ServerHost) {
    let now = now(host);
    retry_at(|r| r.retain(|_, at| *at > now));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dcs_by_tier() {
        let dcs: Vec<i32> = MagicTier::ALL.into_iter().map(dc).collect();
        assert_eq!(dcs, [10, 10, 13, 16, 19]);
    }
}
