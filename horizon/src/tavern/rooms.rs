//! Rented rooms (Java `TavernRooms` and `RoomKeyItem`): a Room Key bought from the innkeeper opens any
//! bed inside its inn for that day. A long rest there (200 ticks asleep, by day too) leaves the player
//! Well Rested for 10 minutes with Absorption I and one temporary charge, and uses the key up. One
//! rental a day.
//!
//! The rest itself belongs to the systems package (Java `BedRest`, `Rests`, `RestEvents`): its bed rules ask
//! [`rest_rule`] whether a bed is a rented room, and [`after_rest`] runs when a tavern long rest finishes.

use mod_api::{Compound, ItemStack, ServerHost, Tag};

use super::{ROOM_KEY, item_data, long, put_long, set_item_data};
use crate::core::nbt;
use crate::quest::host as qh;
use crate::quest::util::{Color, PlayerId, TextExt, tr};

pub const ASLEEP_TICKS: i32 = 200;
pub const PRICE: i32 = 3;
/// Well Rested's length (Java `WellRestedEffect.DURATION`): 10 minutes.
pub const WELL_RESTED_TICKS: i32 = 20 * 60 * 10;
const RENTED_DAY: &str = "dndRoomKeyDay";

const INN: &str = "Inn";
const BOX: &str = "InnBox";
const DAY: &str = "Day";

/// An inn's block box, min and max corners inclusive (Java `BlockBox`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InnBox {
    pub min: [i32; 3],
    pub max: [i32; 3],
}

impl InnBox {
    pub fn contains(&self, pos: [i32; 3]) -> bool {
        (0..3).all(|i| self.min[i] <= pos[i] && pos[i] <= self.max[i])
    }
}

/// Stamps a key with its inn, the inn's box and the day it is good for (the innkeeper does this as
/// it sells one).
pub fn stamp(
    host: &dyn mod_api::Host,
    stack: &mut ItemStack,
    inn: &str,
    inn_box: InnBox,
    day: i64,
) {
    let mut data = item_data(stack);
    nbt::put_string(&mut data, INN, inn);
    data.insert(
        BOX.into(),
        Tag::IntArray(vec![
            inn_box.min[0],
            inn_box.min[1],
            inn_box.min[2],
            inn_box.max[0],
            inn_box.max[1],
            inn_box.max[2],
        ]),
    );
    put_long(&mut data, DAY, day);
    set_item_data(stack, data);
    // TODO(horizon-api): no dynamic tooltip; the lore says it opens a room today, and turns stale
    // with the day only when the key is next stamped.
    let name = tr(
        "item.dndclasses.room_key.named",
        vec![crate::quest::util::lit(inn)],
    )
    .not_italic();
    let lore = [
        tr("item.dndclasses.room_key.valid", vec![])
            .color(Color::Green)
            .not_italic(),
        tr("item.dndclasses.room_key.how", vec![])
            .color(Color::Gray)
            .not_italic(),
    ];
    let _ = stack.set_display(host, Some(&name), &lore);
}

/// The key's data as (box, day), from its stack data.
pub fn key_box(data: &Compound) -> Option<InnBox> {
    match data.get(&BOX.into()) {
        Some(Tag::IntArray(b)) if b.len() == 6 => Some(InnBox {
            min: [b[0], b[1], b[2]],
            max: [b[3], b[4], b[5]],
        }),
        _ => None,
    }
}

pub fn key_day(data: &Compound) -> i64 {
    long(data, DAY).unwrap_or(-1)
}

/// Whether a key's data opens `bed` today.
pub fn opens(data: &Compound, bed: [i32; 3], today: i64) -> bool {
    key_box(data).is_some_and(|b| key_day(data) == today && b.contains(bed))
}

pub fn is_valid(data: &Compound, today: i64) -> bool {
    key_box(data).is_some() && key_day(data) == today
}

/// The inventory slot of a key that opens `bed` today.
pub fn key_for(host: &dyn ServerHost, player: PlayerId, bed: [i32; 3]) -> Option<(u32, ItemStack)> {
    let today = qh::day(host);
    let p = qh::player(host, player)?;
    p.inventory_slots(host)
        .unwrap_or_default()
        .into_iter()
        .find(|(_, s)| super::is_item(host, s, ROOM_KEY) && opens(&item_data(s), bed, today))
}

/// The rest rule for a bed (Java `BedRest.RULE`): a rented room rests in [`ASLEEP_TICKS`].
pub fn rest_rule(host: &dyn ServerHost, player: PlayerId, bed: [i32; 3]) -> Option<i32> {
    key_for(host, player, bed).map(|_| ASLEEP_TICKS)
}

/// A long tavern rest finished: the key is used up, then Well Rested, Absorption I and one temporary
/// charge.
pub fn after_rest(host: &mut dyn ServerHost, player: PlayerId, bed: [i32; 3]) {
    if let Some((slot, key)) = key_for(host, player, bed)
        && let Some(p) = qh::player(host, player)
    {
        let _ = p.set_inventory_slot(host, slot, key.shrink(1));
    }
    let name = qh::name(host, player);
    let seconds = WELL_RESTED_TICKS / 20;
    // The effect first: re-adding it to a player who still has it clears the old temporary charge.
    host.commands().run_command(&format!(
        "effect give {name} dndclasses:well_rested {seconds} 0"
    ));
    host.commands().run_command(&format!(
        "effect give {name} minecraft:absorption {seconds} 0"
    ));
    grant_temp_charge(host, player);
    qh::tell(
        host,
        player,
        tr("tavern.dndclasses.room.well_rested", vec![]).color(Color::Gold),
    );
}

/// At least one temporary charge (Java `state.tempCharges = Math.max(state.tempCharges, 1)`).
fn grant_temp_charge(host: &mut dyn ServerHost, player: PlayerId) {
    let Some(p) = host.player(player) else { return };
    let temp = crate::systems::rest::state(host, p).temp_charges;
    if temp < 1 {
        crate::systems::rest::charges::add_temp(host, p, 1 - temp);
    }
}

/// Java `TavernRooms.register`: the rented-room bed rule and the tavern rest's end.
pub fn register_rests() {
    use crate::systems::rest::{self, RestKind, RestSource, bed};
    bed::add_rule(|host, player, pos| {
        rest_rule(host, player.uuid(), pos).map(|asleep_ticks| bed::Rule { source: RestSource::Tavern, asleep_ticks })
    });
    rest::add_after_rest(|host, player, kind, source| {
        if kind == RestKind::Long && source == RestSource::Tavern {
            // TODO(horizon-api): no sleeping-position read; the player's block stands in for the bed.
            let at = player.entity().position(host).map_or([0; 3], |p| [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32]);
            after_rest(host, player.uuid(), at);
        }
    });
}

pub fn rented_today(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    let today = qh::day(host);
    long(&super::player_data(host, player), RENTED_DAY) == Some(today)
}

pub fn mark_rented(host: &mut dyn ServerHost, player: PlayerId) {
    let today = qh::day(host);
    let mut data = super::player_data(host, player);
    put_long(&mut data, RENTED_DAY, today);
    super::set_player_data(host, player, data);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(day: i64) -> Compound {
        let mut c = Compound::new();
        c.insert(BOX.into(), Tag::IntArray(vec![0, 60, 0, 10, 70, 10]));
        put_long(&mut c, DAY, day);
        c
    }

    #[test]
    fn a_key_opens_beds_in_its_inn_on_its_day() {
        assert!(opens(&key(3), [5, 64, 5], 3));
        assert!(opens(&key(3), [10, 70, 10], 3), "the box is inclusive");
        assert!(!opens(&key(3), [11, 64, 5], 3));
        assert!(!opens(&key(3), [5, 64, 5], 4), "yesterday's key");
        assert!(is_valid(&key(3), 3) && !is_valid(&key(2), 3));
        assert!(!opens(&Compound::new(), [5, 64, 5], 0), "a blank key");
        assert_eq!(key_day(&Compound::new()), -1);
    }
}
