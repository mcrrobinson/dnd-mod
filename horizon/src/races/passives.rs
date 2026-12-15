//! The always-on racial traits not covered in `races` itself (Java `RacePassives`):
//!
//! - Keen Senses (Elf): while sneaking, monsters within 12 blocks get an outline only you see.
//! - Trance (Elf): the time-since-rest statistic is reset every second, so no phantoms come.
//! - Second Breakfast (Halfling): food restores 1 extra hunger point.
//! - Stonecunning (Dwarf): x1.2 break speed on `#dndclasses:stonecunning`, on both sides.
//! - Tinker (Gnome): crafting an item in `#dndclasses:tinker_crafts` has a 25% chance to make one extra.
//! - Ambitious (Human): +10% class XP, with the tenths carried over. Diplomat: +2 on Persuasion,
//!   Deception and Intimidation, for the d20 sheet to read.
//! - Fey Ancestry (Elf): immune to magical sleep.

use std::sync::{Mutex, OnceLock};

use mod_api::{ClientHost, Holder, HostSide, ItemStack, PlayerRef, ServerHost, StatType, Tag};

use super::{data, save_data};
use crate::classes::common;
use crate::classes::skills;
use crate::core::{CHARACTER, DndRace};

pub const KEEN_SENSES_RANGE: f64 = 12.0;
/// Keen Senses' outline colour (white, vanilla's glow without a team).
pub const KEEN_SENSES_COLOUR: u32 = 0xFF_FF_FF;
pub const SECOND_BREAKFAST: i32 = 1;
pub const STONECUNNING_SPEED: f32 = 1.2;
pub const STONECUNNING_BLOCKS: &str = "dndclasses:stonecunning";
pub const TINKER_CHANCE: f32 = 0.25;
pub const TINKER_CRAFTS: &str = "dndclasses:tinker_crafts";
pub const AMBITIOUS_PERCENT: i32 = 10;
pub const DIPLOMAT_BONUS: i32 = 2;
/// Skills Diplomat adds to (the d20 sheet's skill ids).
pub const DIPLOMAT_SKILLS: [&str; 3] = ["persuasion", "deception", "intimidation"];
const AMBITIOUS_CARRY_KEY: &str = "ambitiousCarry";
const TIME_SINCE_REST: &str = "minecraft:time_since_rest";

// ---- Trance ----

/// From the race player tick, once a second: an Elf never goes without rest.
pub fn trance(host: &mut dyn ServerHost, p: PlayerRef, race: DndRace) {
    if race == DndRace::Elf && !p.is_spectator(host).unwrap_or(false) {
        let _ = p.reset_stat(host, StatType::Custom, TIME_SINCE_REST);
    }
}

// ---- The character sheet: ability bonuses, Lucky, Diplomat and advantages ----

/// Save tags (`d20::saves` keywords) the racial advantages look for.
pub const MAGIC_TAG: &str = "magic";
pub const POISON_TAG: &str = "poison";
pub const CHARM_TAG: &str = "charm";
pub const MAGICAL_SLEEP_TAG: &str = "magical_sleep";

/// Adds the active race to every character sheet (Java `RaceAbilityBonuses`, `RaceTraits` Lucky and
/// `RacePassives`' contributor). Called from `classes::specials::register`.
pub fn register_sheet() {
    use crate::core::Ability;
    use crate::d20::scores::{RollFilter, Skill};
    crate::d20::sheet::register("dndclasses:race", false, |host, player, c| {
        let race = common::race_of(host, player.uuid());
        let Some(info) = crate::systems::class_info::race(race) else {
            return;
        };
        for (key, n) in &info.ability_bonuses {
            if let Some(a) = Ability::ALL.iter().find(|a| a.short_key() == key) {
                c.add(*a, *n, &info.name);
            }
        }
        match race {
            DndRace::Halfling => {
                c.reroll_natural_ones("Halfling (Lucky)");
            }
            DndRace::Human => {
                for skill in [Skill::Persuasion, Skill::Deception, Skill::Intimidation] {
                    c.skill_bonus(skill, DIPLOMAT_BONUS, "Human (Diplomat)");
                }
            }
            DndRace::Dwarf => {
                c.advantage(
                    RollFilter::all_saves().and(RollFilter::tag(POISON_TAG)),
                    "saves against poison",
                    "Dwarf (Dwarven Resilience)",
                );
                c.advantage(
                    RollFilter::tag(crate::systems::rest::camp::TAG_WATCH)
                        .and(RollFilter::tag(crate::systems::rest::camp::TAG_UNDERGROUND)),
                    "camp watches underground",
                    "Dwarf (Stonecunning)",
                );
            }
            DndRace::Elf => {
                let charm = RollFilter::tag(CHARM_TAG).or(RollFilter::tag(
                    crate::d20::conditions::Condition::Charmed.id(),
                ));
                c.advantage(
                    RollFilter::all_saves().and(charm),
                    "saves against being charmed",
                    "Elf (Fey Ancestry)",
                );
            }
            DndRace::Gnome => {
                let mental = RollFilter::Save(Ability::Int)
                    .or(RollFilter::Save(Ability::Wis))
                    .or(RollFilter::Save(Ability::Cha));
                c.advantage(
                    mental.and(RollFilter::tag(MAGIC_TAG)),
                    "INT, WIS and CHA saves against magic",
                    "Gnome (Gnome Cunning)",
                );
            }
            _ => {}
        }
    });
}

/// Fey Ancestry: an Elf can't be put to sleep by magic. Whatever puts players to sleep by magic
/// (drow poison) checks this first.
pub fn immune_to_magical_sleep(race: DndRace) -> bool {
    race == DndRace::Elf
}

/// Diplomat: the bonus a race adds to the d20 skill `skill` (the sheet contributor adds it).
pub fn skill_bonus(race: DndRace, skill: &str) -> i32 {
    if race == DndRace::Human && DIPLOMAT_SKILLS.contains(&skill) {
        DIPLOMAT_BONUS
    } else {
        0
    }
}

// ---- Ambitious ----

/// Class XP after Ambitious: +10% for a Human, the tenths carried over in the race compound.
pub fn ambitious_xp(host: &mut dyn ServerHost, player: u128, amount: i32) -> i32 {
    if amount <= 0 || common::race_of(host, player) != DndRace::Human {
        return amount;
    }
    let Some(p) = host.player(player) else {
        return amount;
    };
    let mut d = data(host, p);
    let carry = match d.get(&AMBITIOUS_CARRY_KEY.into()) {
        Some(Tag::Int(v)) => *v,
        _ => 0,
    };
    let (total, carry) = ambitious(amount, carry);
    d.insert(AMBITIOUS_CARRY_KEY.into(), Tag::Int(carry));
    save_data(host, p, d);
    total
}

/// `(amount after Ambitious, tenths still owed)`. 10% of `amount` in tenths of a point is `amount`.
pub fn ambitious(amount: i32, carry: i32) -> (i32, i32) {
    let tenths = carry + amount * AMBITIOUS_PERCENT / 10;
    (amount + tenths / 10, tenths % 10)
}

// ---- Second Breakfast ----

/// `living_entity_use_item_finish`: a Halfling who eats gets an extra hunger point.
pub fn second_breakfast(host: &mut dyn ServerHost, player: u128, stack: &ItemStack) {
    if common::race_of(host, player) != DndRace::Halfling || !is_food(host, stack) {
        return;
    }
    if let Some(p) = host.player(player) {
        let _ = p.feed(host, SECOND_BREAKFAST, 0.0);
    }
}

/// Whether the stack is food: its own `minecraft:food` component, or its item's default one.
fn is_food(host: &mut dyn ServerHost, stack: &ItemStack) -> bool {
    let own = stack
        .components()
        .and_then(|c| c.as_nbt().get(&"minecraft:food".into()).cloned());
    own.is_some()
        || host
            .item_default_component(stack.item(), "minecraft:food")
            .is_some()
}

// ---- Tinker ----

/// `item_crafted`: a Gnome crafting a tinker item may get one extra.
pub fn tinker(host: &mut dyn ServerHost, player: u128, crafted: &ItemStack) {
    if crafted.count() == 0
        || common::race_of(host, player) != DndRace::Gnome
        || !common::in_item_tag(host, crafted, TINKER_CRAFTS)
        || !skills::chance(TINKER_CHANCE)
    {
        return;
    }
    let Some(p) = host.player(player) else {
        return;
    };
    let mut extra = crafted.clone();
    let _ = extra.set_count(1);
    let _ = p.give_stack(host, extra);
}

// ---- Stonecunning ----

/// `player_break_speed`, on both sides so the client's mining prediction matches the server.
pub fn stonecunning(host: HostSide, player: u32, pos: [i32; 3], speed: &mut f32) {
    let host: &mut dyn mod_api::Host = match host {
        HostSide::Server(h) => h,
        HostSide::Client(h) => h,
    };
    let Some(e) = host.entity(player) else {
        return;
    };
    let Some(uuid) = e.known_uuid(host) else {
        return;
    };
    let race = CHARACTER
        .get(host, Holder::Player(uuid))
        .map(|c| c.race)
        .unwrap_or_default();
    if race != DndRace::Dwarf {
        return;
    }
    let Some(state) = e.level(host).and_then(|l| l.block_state(host, pos)) else {
        return;
    };
    if skills::block_in_tag(host, state, STONECUNNING_BLOCKS) {
        *speed *= STONECUNNING_SPEED;
    }
}

// ---- Keen Senses (client) ----

#[derive(Clone, Copy, Default)]
struct Viewer {
    entity: u32,
    keen: bool,
    pos: [f64; 3],
}

fn viewer() -> &'static Mutex<Viewer> {
    static V: OnceLock<Mutex<Viewer>> = OnceLock::new();
    V.get_or_init(Default::default)
}

/// `client_tick_post`: remember whether the local player is a sneaking Elf, and where they are.
pub fn client_tick(host: &mut dyn ClientHost) {
    let mut v = Viewer::default();
    if let Some(p) = host.local_player() {
        let e = p.entity();
        let race = CHARACTER
            .get(host, Holder::Player(p.uuid()))
            .map(|c| c.race)
            .unwrap_or_default();
        v.entity = e.id();
        v.keen = race == DndRace::Elf && e.is_crouching(host).unwrap_or(false);
        v.pos = e.position(host).unwrap_or_default();
    }
    if let Ok(mut lock) = viewer().lock() {
        *lock = v;
    }
}

/// `entity_outline`: a sneaking Elf sees monsters within 12 blocks outlined, through walls.
pub fn keen_senses(host: &dyn ClientHost, entity_id: u32, kind: &str, outline: &mut Option<u32>) {
    let Some(v) = viewer().lock().ok().map(|v| *v) else {
        return;
    };
    if !v.keen || entity_id == v.entity || !host.entity_type_is_enemy(kind) {
        return;
    }
    let Some(e) = host.entity(entity_id) else {
        return;
    };
    let alive = host
        .living(e)
        .and_then(|l| l.health(host))
        .is_some_and(|h| h > 0.0);
    let Some(pos) = e.position(host) else {
        return;
    };
    if alive && within_range(v.pos, pos, KEEN_SENSES_RANGE) && outline.is_none() {
        *outline = Some(KEEN_SENSES_COLOUR);
    }
}

pub fn within_range(a: [f64; 3], b: [f64; 3], range: f64) -> bool {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) <= range * range
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambitious_carries_tenths() {
        assert_eq!(ambitious(10, 0), (11, 0));
        assert_eq!(ambitious(3, 0), (3, 3));
        assert_eq!(ambitious(3, 3), (3, 6));
        assert_eq!(ambitious(3, 6), (3, 9));
        assert_eq!(ambitious(3, 9), (4, 2));
        assert_eq!(ambitious(25, 5), (28, 0));
    }

    #[test]
    fn diplomat_and_fey_ancestry() {
        assert_eq!(skill_bonus(DndRace::Human, "persuasion"), 2);
        assert_eq!(skill_bonus(DndRace::Human, "athletics"), 0);
        assert_eq!(skill_bonus(DndRace::Elf, "deception"), 0);
        assert!(immune_to_magical_sleep(DndRace::Elf));
        assert!(!immune_to_magical_sleep(DndRace::Dwarf));
    }

    #[test]
    fn keen_senses_range() {
        assert!(within_range([0.0; 3], [12.0, 0.0, 0.0], KEEN_SENSES_RANGE));
        assert!(!within_range([0.0; 3], [9.0, 9.0, 0.0], KEEN_SENSES_RANGE));
    }
}
