//! Legendary Resistance (design 10, 5.7): `max` times between refills, a legendary creature's
//! fresh failed save becomes a success. Half-damage saves (breath and blasts) are left alone, so
//! the charges go on the saves that matter: Stunning Strike, the Eye of the Tyrant, a DM's
//! called save.
//!
//! The owner refills it ([`LegendaryResistance::refill`]) when a fight ends without a death and at
//! each dawn, and saves `left` with itself (Java NBT `LegendaryResistance`). The d20 package's save
//! roll calls [`overrule`] for every legendary creature.

use mod_api::{EntityRef, ServerHost, Text};

use crate::entities::common as c;

/// Players this close see the "shrugs it off" line.
pub const NOTICE_RANGE: f64 = 48.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LegendaryResistance {
    pub max: i32,
    pub left: i32,
}

impl LegendaryResistance {
    pub const fn new(max: i32) -> Self {
        Self { max, left: max }
    }

    pub fn refill(&mut self) {
        self.left = self.max;
    }

    /// Spends a charge if one is left.
    pub fn spend(&mut self) -> bool {
        if self.left <= 0 {
            return false;
        }
        self.left -= 1;
        true
    }

    /// Loads a saved count, clamped to `0..=max`.
    pub fn load(&mut self, left: i32) {
        self.left = left.clamp(0, self.max);
    }

    /// "◆◆◆" for three charges left, padded with "◇" for spent ones.
    pub fn diamonds(&self) -> String {
        "◆".repeat(self.left.max(0) as usize) + &"◇".repeat((self.max - self.left).max(0) as usize)
    }
}

/// The save result hook (Java `SavingThrow.registerResultHook`): returns true when `creature`
/// spends a charge to turn this fresh failed save into a success, and tells players nearby.
/// `resistance` is the creature's own counter (None: not a legendary creature).
///
/// TODO(merge): d20 — `d20::saves` should call this for every save result (with the overruled
/// result's reason `save.dndclasses.legendary_resistance`).
pub fn overrule(
    host: &mut dyn ServerHost,
    creature: EntityRef,
    resistance: Option<&mut LegendaryResistance>,
    fresh: bool,
    succeeded: bool,
    halves_damage: bool,
) -> bool {
    let Some(resistance) = resistance else {
        return false;
    };
    if !fresh || succeeded || halves_damage || !resistance.spend() {
        return false;
    }
    announce(host, creature, resistance.left);
    true
}

fn announce(host: &mut dyn ServerHost, creature: EntityRef, left: i32) {
    let name = creature.name(host).unwrap_or_default();
    log::info!("[LegendaryResistance] {name} turns a failed save into a success ({left} left)");
    c::log_action(
        host,
        creature,
        &format!("legendary_resistance ({left} left)"),
        None,
    );
    // TODO(horizon-api): `TextStyle` isn't exported, so the line can't be gold (Java `Formatting.GOLD`).
    let line = Text::translate(
        "boss.dndclasses.legendary_resistance",
        vec![Text::literal(name), Text::literal(left.to_string())],
    );
    let at = c::pos(host, creature);
    let players = creature
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default();
    for player in players {
        if c::dist_sq(c::pos(host, player.entity()), at) < NOTICE_RANGE * NOTICE_RANGE {
            let _ = player.action_bar(host, line.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spends_down_to_zero_and_refills() {
        let mut r = LegendaryResistance::new(3);
        assert_eq!(r.diamonds(), "◆◆◆");
        assert!(r.spend());
        assert_eq!(r.diamonds(), "◆◆◇");
        assert!(r.spend() && r.spend());
        assert!(!r.spend());
        assert_eq!(r.diamonds(), "◇◇◇");
        r.refill();
        assert_eq!(r.left, 3);
        r.load(9);
        assert_eq!(r.left, 3);
        r.load(-1);
        assert_eq!(r.left, 0);
    }
}
