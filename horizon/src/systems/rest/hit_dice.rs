//! Hit Dice (Java `Rest/HitDice`): a short rest spends up to half of them to heal; a long rest
//! gives half back.

use std::sync::RwLock;

use mod_api::{PlayerRef, ServerHost, Text};

use super::{RestState, save, state, sync};
use crate::core::DndClass;
use crate::systems::{progression, util};

/// The Constitution modifier added to each die (Java `HitDice.conModifier`).
pub type ConModifier = fn(&mut dyn ServerHost, PlayerRef) -> i32;

static CON_MODIFIER: RwLock<Option<ConModifier>> = RwLock::new(None);

/// The abilities package sets this to the CON modifier.
pub fn set_con_modifier(f: ConModifier) {
    *CON_MODIFIER.write().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

fn con_modifier(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    // TODO(merge): abilities — `AbilityScores.modifier(player, CON)`; 0 until it calls
    // `set_con_modifier`.
    let f = *CON_MODIFIER.read().unwrap_or_else(|e| e.into_inner());
    f.map_or(0, |f| f(host, player))
}

pub fn die_size(class: DndClass) -> i32 {
    match class {
        DndClass::Barbarian => 12,
        DndClass::Fighter | DndClass::Paladin | DndClass::Ranger | DndClass::BloodHunter => 10,
        DndClass::Wizard | DndClass::Necromancer => 6,
        _ => 8,
    }
}

/// One Hit Die per level; none with no class.
pub fn max(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    let class = progression::class_of(host, player.uuid());
    if class == DndClass::None {
        return 0;
    }
    progression::get(host, player.uuid(), class).level().max(1)
}

pub fn remaining(host: &mut dyn ServerHost, player: PlayerRef, s: &RestState) -> i32 {
    (max(host, player) - s.hit_dice_spent).max(0)
}

pub fn set_remaining(host: &mut dyn ServerHost, player: PlayerRef, n: i32) {
    let max = max(host, player);
    let mut s = state(host, player);
    s.hit_dice_spent = max - n.clamp(0, max);
    save(host, player, s);
    sync(host, player);
}

/// The summary line of a short rest's Hit Dice.
pub fn summary(rolls: &[i32], size: i32, con: i32, healed: i32) -> String {
    let sum = rolls
        .iter()
        .map(i32::to_string)
        .collect::<Vec<_>>()
        .join(" + ");
    let con_part = match con {
        0 => String::new(),
        c if c > 0 => format!(" + {}", c * rolls.len() as i32),
        c => format!(" - {}", c.abs() * rolls.len() as i32),
    };
    format!(
        "Short rest: spent {} Hit {} (d{size}): {sum}{con_part} = {healed} HP",
        rolls.len(),
        if rolls.len() == 1 { "Die" } else { "Dice" }
    )
}

/// Spends Hit Dice (up to half, rounded up) until healed (Java `HitDice.spendOnShortRest`).
pub fn spend_on_short_rest(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    s: &mut RestState,
) -> Option<Text> {
    let class = progression::class_of(host, player.uuid());
    let max = max(host, player);
    if max == 0 {
        return None;
    }
    let size = die_size(class);
    let limit = (max + 1) / 2;
    let con = con_modifier(host, player);
    let living = util::living(host, player)?;
    let health = living.health(host).unwrap_or(0.0);
    let max_health = living.max_health(host).unwrap_or(20.0);
    let mut rolls = Vec::new();
    let mut healed = 0;
    while (rolls.len() as i32) < limit
        && max - s.hit_dice_spent > 0
        && health + (healed as f32) < max_health
    {
        let roll = util::roll(size);
        rolls.push(roll);
        healed += (roll + con).max(1);
        s.hit_dice_spent += 1;
    }
    if rolls.is_empty() {
        let line = if max - s.hit_dice_spent > 0 {
            "Short rest: already at full health, no Hit Dice spent"
        } else {
            "Short rest: no Hit Dice left"
        };
        return Some(util::colored(line, "gray"));
    }
    living.heal(host, healed as f32);
    Some(util::colored(summary(&rolls, size, con, healed), "green"))
}

/// Gives back half the Hit Dice (at least one); returns how many (Java `restoreOnLongRest`).
pub fn restore_on_long_rest(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    s: &mut RestState,
) -> i32 {
    let before = s.hit_dice_spent;
    s.hit_dice_spent = (s.hit_dice_spent - (max(host, player) / 2).max(1)).max(0);
    before - s.hit_dice_spent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dice() {
        assert_eq!(die_size(DndClass::Barbarian), 12);
        assert_eq!(die_size(DndClass::BloodHunter), 10);
        assert_eq!(die_size(DndClass::Necromancer), 6);
        assert_eq!(die_size(DndClass::Cleric), 8);
    }

    #[test]
    fn summaries() {
        assert_eq!(
            summary(&[4], 8, 0, 4),
            "Short rest: spent 1 Hit Die (d8): 4 = 4 HP"
        );
        assert_eq!(
            summary(&[4, 6], 10, 2, 14),
            "Short rest: spent 2 Hit Dice (d10): 4 + 6 + 4 = 14 HP"
        );
        assert_eq!(
            summary(&[1, 2], 6, -1, 2),
            "Short rest: spent 2 Hit Dice (d6): 1 + 2 - 2 = 2 HP"
        );
    }
}
