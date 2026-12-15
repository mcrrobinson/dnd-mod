//! The Dragonborn shrines (Java `TempleShrine`): the three breath altars in a temple's sanctum. The rules are
//! here as pure functions; the block-use hook, the race/ancestry state and the breath weapon belong to other
//! packages.
//!
//! * Blessing of the Ancestors: a Dragonborn who uses the altar of their own ancestry (once per in-game day)
//!   is blessed for 20 minutes: Breath Weapon cooldown halved and +2 breath damage.
//! * Rite of Rebirth: using another ancestry's altar while holding 10 diamonds consumes them and changes the
//!   player's ancestry to the altar's.
//! * Other races get "the altar stays cold to you".
//!
// TODO(merge): systems/classes — wire `use_altar` to `use_item_on_block` (main hand, server, not spectator),
// with the sanctum check from racial homes (`RacialHomes.visitOf(..).pieceAt(pos, SANCTUM)`), store `day` and
// `blessed_until` in a player attachment (Java persistent data `DndShrineDay` / `DndShrineBlessedUntil`),
// apply `blessed_breath` in the breath weapon's stats, and play the sounds/particles the Java does.

use super::Ancestry;

pub const BLESSING_TICKS: i64 = 20 * 60 * 20;
pub const BLESSING_DAMAGE: f32 = 2.0;
pub const REBIRTH_DIAMONDS: i32 = 10;

/// A player's shrine state (Java persistent data).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShrineState {
    /// The in-game day of the last blessing.
    pub day: Option<i64>,
    /// Overworld time the blessing ends.
    pub blessed_until: i64,
}

/// What using an altar does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltarUse {
    /// Not a Dragonborn: hint `message.dndclasses.shrine.not_kin`; the use passes through.
    NotKin,
    /// Already blessed today: hint `message.dndclasses.shrine.blessed_today`.
    BlessedToday,
    /// Blessed: message `message.dndclasses.shrine.blessed` with minutes `BLESSING_TICKS / 1200`.
    Blessed,
    /// Not enough diamonds: hint `message.dndclasses.shrine.rebirth_cost` (count, the altar's name).
    RebirthCost,
    /// Reborn as the altar's ancestry: take `REBIRTH_DIAMONDS` (not in creative), message
    /// `message.dndclasses.shrine.reborn`.
    Reborn(Ancestry),
}

/// Uses the `altar` altar; `own` is the player's ancestry if they're a Dragonborn. Updates `state`.
pub fn use_altar(
    state: &mut ShrineState,
    altar: Ancestry,
    own: Option<Ancestry>,
    diamonds_in_hand: i32,
    today: i64,
    now: i64,
) -> AltarUse {
    let Some(own) = own else {
        return AltarUse::NotKin;
    };
    if altar == own {
        if state.day == Some(today) {
            return AltarUse::BlessedToday;
        }
        state.day = Some(today);
        state.blessed_until = now + BLESSING_TICKS;
        return AltarUse::Blessed;
    }
    if diamonds_in_hand < REBIRTH_DIAMONDS {
        return AltarUse::RebirthCost;
    }
    // The blessing was the old ancestors'.
    state.blessed_until = 0;
    AltarUse::Reborn(altar)
}

/// Ticks of blessing left, 0 if none (longer than a blessing can be means the clock went back).
pub fn blessing_ticks_left(state: &ShrineState, now: i64) -> i64 {
    let left = state.blessed_until - now;
    if left <= 0 || left > BLESSING_TICKS {
        0
    } else {
        left
    }
}

/// The breath weapon's damage and cooldown under the blessing.
pub fn blessed_breath(damage: f32, cooldown_ticks: i32) -> (f32, i32) {
    (damage + BLESSING_DAMAGE, cooldown_ticks / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blessing_once_a_day_and_rebirth_costs_diamonds() {
        let mut s = ShrineState::default();
        assert_eq!(
            use_altar(&mut s, Ancestry::Ember, None, 64, 1, 100),
            AltarUse::NotKin
        );
        assert_eq!(
            use_altar(&mut s, Ancestry::Ember, Some(Ancestry::Ember), 0, 1, 100),
            AltarUse::Blessed
        );
        assert_eq!(blessing_ticks_left(&s, 100), BLESSING_TICKS);
        assert_eq!(
            use_altar(&mut s, Ancestry::Ember, Some(Ancestry::Ember), 0, 1, 200),
            AltarUse::BlessedToday
        );
        assert_eq!(
            use_altar(&mut s, Ancestry::Frost, Some(Ancestry::Ember), 9, 1, 300),
            AltarUse::RebirthCost
        );
        assert_eq!(
            use_altar(&mut s, Ancestry::Frost, Some(Ancestry::Ember), 10, 1, 300),
            AltarUse::Reborn(Ancestry::Frost)
        );
        assert_eq!(blessing_ticks_left(&s, 300), 0);
        assert_eq!(blessed_breath(6.0, 1200), (8.0, 600));
    }
}
