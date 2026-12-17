//! The Dragonborn shrines (Java `TempleShrine`): the three breath altars in a temple's sanctum.
//!
//! * Blessing of the Ancestors: a Dragonborn who uses the altar of their own ancestry (once per in-game day)
//!   is blessed for 20 minutes: Breath Weapon cooldown halved and +2 breath damage (`modify_breath`).
//! * Rite of Rebirth: using another ancestry's altar while holding 10 diamonds consumes them and changes the
//!   player's ancestry to the altar's.
//! * Other races get "the altar stays cold to you".
//!
//! Stored in the `shrine` player attachment (Java persistent data `DndShrineDay` / `DndShrineBlessedUntil`).

use mod_api::{
    AttachmentCodec, AttachmentType, BlockClick, Compound, Hand, Holder, LevelRef, PlayerRef,
    ServerHost, SoundSource, Tag, Text,
};

use super::Ancestry;
use super::sanctum::altar_of;
use crate::core::DndRace;
use crate::items::colored;
use crate::systems::class_info::DragonAncestry;
use crate::systems::lifecycle;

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

static SHRINE: AttachmentType<ShrineState> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "shrine",
    default: ShrineState::default,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let mut c = Compound::new();
            if let Some(day) = v.day {
                c.insert("DndShrineDay".into(), Tag::Long(day));
            }
            c.insert("DndShrineBlessedUntil".into(), Tag::Long(v.blessed_until));
            Ok(c)
        },
        decode: |c| {
            let long = |k: &str| match c.get(&k.into()) {
                Some(Tag::Long(v)) => Some(*v),
                _ => None,
            };
            Ok(ShrineState {
                day: long("DndShrineDay"),
                blessed_until: long("DndShrineBlessedUntil").unwrap_or(0),
            })
        },
    }),
    copy_on_death: true,
    sync: false,
};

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

// ---------------------------------------------------------------- the live side

fn ancestry_of_altar(a: Ancestry) -> DragonAncestry {
    DragonAncestry::from_value(a as i32).unwrap_or_default()
}

fn altar_of_ancestry(a: DragonAncestry) -> Option<Ancestry> {
    (a != DragonAncestry::None).then(|| Ancestry::from_value(a.value()))
}

/// The overworld clock (Java `TempleShrine.now`).
fn now(host: &dyn ServerHost) -> i64 {
    host.level("minecraft:overworld")
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

fn block_id(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    let state = level.block_state(host, pos)?;
    let text = host.block_state_string(state)?;
    Some(text.split('[').next().unwrap_or(&text).to_owned())
}

/// The altar a clicked block is part of (Java `SanctumPiece.altarOf`).
fn altar_at(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<Ancestry> {
    altar_of(&block_id(host, level, pos)?)
}

/// Whether `pos` is in a Dragon Temple's sanctum, where the altars are (Java `atAltar`).
/// TODO(horizon-api): `structures_at` names no piece, so the sanctum (`Visit.pieceAt(pos, SANCTUM)`) can't be
/// asked; a temple's piece holding a whole altar (a plinth with its fire or rod on top, the same ancestry)
/// stands in (GAPS.md).
fn at_altar(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], altar: Ancestry) -> bool {
    let in_temple = level.structures_at(host, pos).is_some_and(|at| {
        at.iter()
            .any(|s| s.in_piece && s.structure == "dndclasses:dragon_temple")
    });
    if !in_temple {
        return false;
    }
    let is_top = |id: &str| {
        matches!(
            id,
            "minecraft:campfire" | "minecraft:soul_campfire" | "minecraft:lightning_rod"
        )
    };
    let here = block_id(host, level, pos).unwrap_or_default();
    let (plinth, top) = if is_top(&here) {
        ([pos[0], pos[1] - 1, pos[2]], pos)
    } else {
        (pos, [pos[0], pos[1] + 1, pos[2]])
    };
    let plinth_id = block_id(host, level, plinth).unwrap_or_default();
    let top_id = block_id(host, level, top).unwrap_or_default();
    is_top(&top_id)
        && !is_top(&plinth_id)
        && altar_of(&plinth_id) == Some(altar)
        && altar_of(&top_id) == Some(altar)
}

fn hint(host: &mut dyn ServerHost, player: PlayerRef, text: Text) {
    crate::blocks::action_bar(host, player.uuid(), colored(text, "gray"));
}

fn particle(a: Ancestry) -> &'static str {
    match a {
        Ancestry::Frost => "minecraft:snowflake",
        Ancestry::Storm => "minecraft:electric_spark",
        Ancestry::Ember => "minecraft:flame",
    }
}

/// From `right_click_block` (Java `UseBlockCallback`): a player using a temple altar. True when the shrine
/// took the click (everything but "not kin", which passes through).
pub fn on_use(host: &mut dyn ServerHost, click: &BlockClick<'_>) -> bool {
    let Some(player) = host.player(click.player) else {
        return false;
    };
    if player.is_spectator(host).unwrap_or(false) {
        return false;
    }
    let Some(level) = player.level(host) else {
        return false;
    };
    let pos = click.pos;
    let Some(altar) = altar_at(host, level, pos) else {
        return false;
    };
    if !at_altar(host, level, pos, altar) || click.hand != Hand::Main {
        // The main hand already had its turn at this altar.
        return false;
    }
    let own = (lifecycle::active_race_of(host, player) == DndRace::Dragonborn)
        .then(|| altar_of_ancestry(lifecycle::ancestry_of(host, player.uuid())))
        .flatten();
    let held = click
        .stack
        .filter(|s| crate::items::stack::is(host, s, "minecraft:diamond"));
    let diamonds = held.map_or(0, |s| s.count() as i32);
    let mut state = SHRINE
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or_default();
    let today = crate::quest::host::day(host);
    let result = use_altar(&mut state, altar, own, diamonds, today, now(host));
    let name = player.name(host).unwrap_or_default();
    let centre = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]),
        f64::from(pos[2]) + 0.5,
    ];
    match result {
        AltarUse::NotKin => {
            hint(
                host,
                player,
                Text::translate("message.dndclasses.shrine.not_kin", vec![]),
            );
            return false;
        }
        AltarUse::BlessedToday => {
            hint(
                host,
                player,
                Text::translate("message.dndclasses.shrine.blessed_today", vec![]),
            );
        }
        AltarUse::RebirthCost => {
            let altar_name = Text::literal(ancestry_of_altar(altar).display_name());
            hint(
                host,
                player,
                Text::translate(
                    "message.dndclasses.shrine.rebirth_cost",
                    vec![Text::literal(REBIRTH_DIAMONDS.to_string()), altar_name],
                ),
            );
        }
        AltarUse::Blessed => {
            let _ = SHRINE.set(host, Holder::Player(player.uuid()), state);
            level.play_sound(
                host,
                "minecraft:block.beacon.power_select",
                centre,
                SoundSource::Blocks,
                1.0,
                1.2,
            );
            crate::classes::fx::particles_in(
                host,
                level,
                particle(altar),
                [centre[0], centre[1] + 1.2, centre[2]],
                30,
                [0.4, 0.6, 0.4],
                0.02,
            );
            let line = Text::translate(
                "message.dndclasses.shrine.blessed",
                vec![Text::literal((BLESSING_TICKS / 1200).to_string())],
            );
            let _ = player.tell(host, colored(line, "gold"));
            crate::races::breath::sync_view(host, player, DndRace::Dragonborn);
            log::info!(
                "[DragonTemple] {name} received the Blessing of the Ancestors ({}) at {pos:?}",
                ancestry_of_altar(altar).id()
            );
        }
        AltarUse::Reborn(new) => {
            if let (Some(stack), false) = (held, crate::blocks::is_creative(host, player))
                && let Some(living) = host.living(player.entity())
            {
                let rest = stack.clone().shrink(REBIRTH_DIAMONDS as u32);
                let _ = living.set_hand_item(host, Hand::Main, rest);
            }
            let old = lifecycle::ancestry_of(host, player.uuid());
            let _ = SHRINE.set(host, Holder::Player(player.uuid()), state);
            let new = ancestry_of_altar(new);
            lifecycle::change_race(host, player, DndRace::Dragonborn, new, false);
            level.play_sound(
                host,
                "minecraft:entity.ender_dragon.growl",
                centre,
                SoundSource::Blocks,
                0.6,
                1.4,
            );
            let at = player.entity().position(host).unwrap_or(centre);
            let body = player
                .entity()
                .bounding_box(host)
                .map_or(at[1] + 0.9, |b| (b[0][1] + b[1][1]) * 0.5);
            crate::classes::fx::particles_in(
                host,
                level,
                particle(altar),
                [at[0], body, at[2]],
                60,
                [0.5, 1.0, 0.5],
                0.05,
            );
            let line = Text::translate(
                "message.dndclasses.shrine.reborn",
                vec![Text::literal(new.display_name())],
            );
            let _ = player.tell(host, colored(line, "gold"));
            log::info!(
                "[DragonTemple] {name} underwent the Rite of Rebirth: {} -> {} at {pos:?}",
                old.id(),
                new.id()
            );
        }
    }
    true
}

/// Whether `player` carries the Blessing of the Ancestors now (Java `isBlessed`).
pub fn is_blessed(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let state = SHRINE
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or_default();
    blessing_ticks_left(&state, now(host)) > 0
}

/// The breath weapon's damage and cooldown for `player` (Java `BreathWeapon.MODIFY`, the shrine's listener).
pub fn modify_breath(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    damage: f32,
    cooldown_ticks: i32,
) -> (f32, i32) {
    if !is_blessed(host, player) {
        return (damage, cooldown_ticks);
    }
    let blessed = blessed_breath(damage, cooldown_ticks);
    log::info!(
        "[DragonTemple] Blessing on {}'s breath: damage {damage} -> {}, cooldown {cooldown_ticks} -> {} ticks",
        player.name(host).unwrap_or_default(),
        blessed.0,
        blessed.1
    );
    blessed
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
