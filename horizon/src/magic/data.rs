//! The magic state of one stack (Java `MagicData`), kept in the custom-data sub-compound
//! `dndclasses_magic` under the Java's field names. Every field is optional; a stack without the
//! compound is identified, uncursed and +0.
//!
//! - `tier`: overrides the registered tier (and gives vanilla +N gear one)
//! - `identified`: false for random loot; the item shows "Unidentified <type>" and its magic is off
//! - `curse`, `curseKnown`: the curse id and whether the holder knows
//! - `uuid`: this item's bond id; `attunedTo`, `attunedName`: the bonded player
//! - `plus`: the +1/+2/+3 of generic magic gear; `forgeBlessing`: +1 until the next long rest
//! - `charges`, `dawnDay`, and item-specific cooldown keys holding the world time it's ready again

use std::sync::OnceLock;

use mod_api::{Compound, ItemKey, ItemStack};

use super::tier::MagicTier;
use crate::items::stack::{
    self, get_bool, get_int, get_long, get_string, get_uuid, put_bool, put_int, put_long,
    put_string, put_uuid,
};

pub const KEY: &str = "dndclasses_magic";
const DAWN_DAY: &str = "dawnDay";
/// Java `MagicGear.MAX_PLUS`.
pub const MAX_PLUS: i32 = 3;

/// Items with a built-in +N (Java `MagicGear.FixedPlus`: the Vorpal Sword's +3), filled at
/// registration.
pub static FIXED_PLUS: OnceLock<Vec<(ItemKey, i32)>> = OnceLock::new();

pub fn get(stack: &ItemStack) -> Option<Compound> {
    stack::sub_data(stack, KEY)
}

pub fn has(stack: &ItemStack) -> bool {
    get(stack).is_some()
}

pub fn edit(stack: &mut ItemStack, f: impl FnOnce(&mut Compound)) {
    stack::edit_sub_data(stack, KEY, f);
}

fn read<T>(stack: &ItemStack, f: impl FnOnce(&Compound) -> Option<T>) -> Option<T> {
    get(stack).as_ref().and_then(f)
}

// --- tier ---

pub fn stored_tier(stack: &ItemStack) -> Option<MagicTier> {
    read(stack, |c| get_string(c, "tier")).and_then(|t| MagicTier::by_id(&t))
}

pub fn set_tier(stack: &mut ItemStack, tier: MagicTier) {
    edit(stack, |c| put_string(c, "tier", tier.id()));
}

// --- identification ---

pub fn is_identified(stack: &ItemStack) -> bool {
    read(stack, |c| get_bool(c, "identified")).unwrap_or(true)
}

pub fn set_identified(stack: &mut ItemStack, identified: bool) {
    edit(stack, |c| put_bool(c, "identified", identified));
}

// --- curses ---

/// The curse id, or "" for none.
pub fn curse(stack: &ItemStack) -> String {
    read(stack, |c| get_string(c, "curse")).unwrap_or_default()
}

pub fn set_curse(stack: &mut ItemStack, curse: &str) {
    edit(stack, |c| put_string(c, "curse", curse));
}

pub fn is_curse_known(stack: &ItemStack) -> bool {
    read(stack, |c| get_bool(c, "curseKnown")).unwrap_or(false)
}

pub fn set_curse_known(stack: &mut ItemStack, known: bool) {
    edit(stack, |c| put_bool(c, "curseKnown", known));
}

// --- bonds ---

pub fn uuid(stack: &ItemStack) -> Option<u128> {
    read(stack, |c| get_uuid(c, "uuid"))
}

/// This item's bond id, created the first time it's asked for.
pub fn ensure_uuid(stack: &mut ItemStack, fresh: impl FnOnce() -> u128) -> u128 {
    if let Some(id) = uuid(stack) {
        return id;
    }
    let id = fresh();
    edit(stack, |c| put_uuid(c, "uuid", id));
    id
}

pub fn attuned_to(stack: &ItemStack) -> Option<u128> {
    read(stack, |c| get_uuid(c, "attunedTo"))
}

/// Bonds the stack to a player, remembering their name; `None` clears both.
pub fn set_attuned_to(stack: &mut ItemStack, player: Option<(u128, &str)>) {
    edit(stack, |c| match player {
        Some((id, name)) => {
            put_uuid(c, "attunedTo", id);
            put_string(c, "attunedName", name);
        }
        None => {
            c.remove(&"attunedTo".into());
            c.remove(&"attunedName".into());
        }
    });
}

pub fn attuned_name(stack: &ItemStack) -> String {
    read(stack, |c| get_string(c, "attunedName")).unwrap_or_default()
}

// --- Blessing of the Forge ---

pub fn is_forge_blessed(stack: &ItemStack) -> bool {
    read(stack, |c| get_bool(c, "forgeBlessing")).unwrap_or(false)
}

pub fn set_forge_blessed(stack: &mut ItemStack, blessed: bool) {
    edit(stack, |c| {
        if blessed {
            put_bool(c, "forgeBlessing", true);
        } else {
            c.remove(&"forgeBlessing".into());
        }
    });
}

// --- +N and charges ---

/// The stored +N, whether or not it's active; a built-in +N until the stack stores its own.
pub fn plus(stack: &ItemStack) -> i32 {
    // A built-in +N wins over the stack's own, as in the Java.
    if let Some(fixed) = FIXED_PLUS
        .get()
        .and_then(|v| v.iter().find(|(k, _)| *k == stack.item()).map(|(_, p)| *p))
    {
        return fixed;
    }
    read(stack, |c| get_int(c, "plus")).unwrap_or(0)
}

pub fn set_plus(stack: &mut ItemStack, plus: i32) {
    edit(stack, |c| put_int(c, "plus", plus));
}

/// The charges, or `full` for a stack that has never stored any (a fresh item starts full).
pub fn charges(stack: &ItemStack, full: i32) -> i32 {
    read(stack, |c| get_int(c, "charges")).unwrap_or(full)
}

pub fn set_charges(stack: &mut ItemStack, charges: i32) {
    edit(stack, |c| put_int(c, "charges", charges));
}

// --- cooldowns and dawn recharges ---

/// Ticks until the item is ready again: the world time stored under `key` minus `now`, 0 when
/// that has passed or none is stored.
pub fn ready_in(stack: &ItemStack, key: &str, now: i64) -> i64 {
    read(stack, |c| get_long(c, key)).map_or(0, |at| (at - now).max(0))
}

pub fn set_ready_at(stack: &mut ItemStack, key: &str, time: i64) {
    edit(stack, |c| put_long(c, key, time));
}

pub fn clear_ready_at(stack: &mut ItemStack, key: &str) {
    edit(stack, |c| {
        c.remove(&key.into());
    });
}

/// Dawn recharge: true once each time the day number moves forward since the last call (not
/// when `/time set` goes backwards). The first call only remembers today's day number.
pub fn new_dawn(stack: &mut ItemStack, day: i64) -> bool {
    let stored = read(stack, |c| get_long(c, DAWN_DAY));
    match stored {
        Some(s) if s == day => false,
        Some(s) => {
            edit(stack, |c| put_long(c, DAWN_DAY, day));
            day > s
        }
        None => {
            edit(stack, |c| put_long(c, DAWN_DAY, day));
            false
        }
    }
}

/// The day number on a level's clock (Java `GameTime.day`).
pub fn day(day_time: i64) -> i64 {
    day_time.div_euclid(24_000)
}

/// Whether the magic is asleep whoever holds it: while unidentified.
pub fn is_dormant(stack: &ItemStack) -> bool {
    !is_identified(stack)
}

/// The +N shown in the name: stored +N plus a Forge blessing's +1, at most +3.
pub fn display_plus(stack: &ItemStack) -> i32 {
    (plus(stack).max(0) + i32::from(is_forge_blessed(stack))).min(MAX_PLUS)
}

/// The +N that applies: `display_plus`, or 0 while dormant.
pub fn active_plus(stack: &ItemStack) -> i32 {
    if is_dormant(stack) {
        0
    } else {
        display_plus(stack)
    }
}
