//! Curses on magic items (Java `Curse`, design section 3.6). A cursed item binds to whoever
//! equips it (armor) or holds it for 3 s (anything else): it takes an attunement slot, can't be
//! unattuned or released, and its drawback applies while the bond lasts, wherever the item is.
//! Only Remove Curse breaks the bond; the item stays cursed.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use mod_api::{
    ActiveEffect, AttributeModifier, AttributeOperation, Compound, Holder, Identifier, ItemStack,
    MobCategory, ModifierLifetime, PlayerRef, ServerHost, Tag, Text,
};

use super::attunement::{self, Bond};
use super::{data, fresh_uuid, inv, registry};
use crate::items::colored;
use crate::items::stack::{get_long, put_long};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Curse {
    /// Every 60 s without a hostile kill, take 1 magic damage.
    Bloodthirst,
    /// -4 max health.
    Frailty,
    /// Natural 1s and 2s fumble; disadvantage on saving throws.
    IllOmen,
    /// Hostile mobs come for you from twice as far.
    Beacon,
    /// Weakness I in daylight while outdoors.
    SunSick,
    /// Hunger drains 50% faster.
    Gluttony,
    /// The Burglar's Ring's own curse, never rolled: -2 max health per in-game day bound (up to
    /// -10), and at night hostiles within 48 blocks are drawn to you.
    RingsCall,
}

pub const HOLD_SECONDS: i32 = 3;
pub const BLOODTHIRST_SECONDS: i32 = 60;
pub const BLOODTHIRST_DAMAGE: f32 = 1.0;
pub const FRAILTY_HEALTH: f64 = -4.0;
pub const GLUTTONY_EXHAUSTION: f32 = 1.5;
pub const BEACON_RANGE_MULTIPLIER: f64 = 2.0;
pub const ILL_OMEN_FUMBLE: i32 = 2;
pub const RINGS_CALL_HEALTH_PER_DAY: f64 = 2.0;
pub const RINGS_CALL_MAX_HEALTH_LOSS: f64 = 10.0;
pub const RINGS_CALL_RANGE: f64 = 48.0;
/// Beacon: twice the usual follow range of 16-35 blocks, capped.
const BEACON_REACH: f64 = 48.0;
/// The vanilla follow range most hostiles have; the API can't read a mob's own (see GAPS.md).
const DEFAULT_FOLLOW_RANGE: f64 = 16.0;

const RANDOM_POOL: [Curse; 6] = [
    Curse::Bloodthirst,
    Curse::Frailty,
    Curse::IllOmen,
    Curse::Beacon,
    Curse::SunSick,
    Curse::Gluttony,
];
const ALL: [Curse; 7] = [
    Curse::Bloodthirst,
    Curse::Frailty,
    Curse::IllOmen,
    Curse::Beacon,
    Curse::SunSick,
    Curse::Gluttony,
    Curse::RingsCall,
];

impl Curse {
    pub fn id(self) -> &'static str {
        match self {
            Curse::Bloodthirst => "bloodthirst",
            Curse::Frailty => "frailty",
            Curse::IllOmen => "ill_omen",
            Curse::Beacon => "beacon",
            Curse::SunSick => "sun_sick",
            Curse::Gluttony => "gluttony",
            Curse::RingsCall => "rings_call",
        }
    }

    /// Loose parse: "ill_omen", "ILL-OMEN", "illomen".
    pub fn by_id(id: &str) -> Option<Self> {
        if id.is_empty() {
            return None;
        }
        let key = id.to_ascii_lowercase().replace('-', "_");
        ALL.into_iter()
            .find(|c| c.id() == key || c.id().replace('_', "") == key)
    }

    /// One of the curses random loot rolls, from a roll in `0..1`.
    pub fn random(roll: f64) -> Self {
        RANDOM_POOL[((roll * RANDOM_POOL.len() as f64) as usize).min(RANDOM_POOL.len() - 1)]
    }

    pub fn display_name(self) -> Text {
        Text::translate(format!("magic.dndclasses.curse.{}", self.id()), vec![])
    }

    pub fn description(self) -> Text {
        Text::translate(format!("magic.dndclasses.curse.{}.desc", self.id()), vec![])
    }
}

/// Curse chance for random loot, by tier (design section 3.1).
pub fn default_chance(tier: super::tier::MagicTier) -> f32 {
    use super::tier::MagicTier as T;
    match tier {
        T::Uncommon | T::Rare => 0.10,
        T::VeryRare => 0.08,
        _ => 0.0,
    }
}

/// Worn or held gear and wondrous items can carry a curse, not potions, scrolls or consumables.
pub fn can_curse(host: &dyn mod_api::Host, stack: &ItemStack) -> bool {
    use super::tier::MagicKind as K;
    registry::info(host, stack)
        .is_some_and(|i| !matches!(i.kind, K::Potion | K::Scroll | K::Consumable))
}

// --- per-player state ---

#[derive(Default)]
struct PlayerState {
    active: HashSet<Curse>,
    thirst: i32,
    /// What's been in the main hand and offhand, for how many seconds (bind-on-hold).
    held: Option<(Option<u128>, i32, Option<u128>, i32)>,
    /// Gluttony: the exhaustion read a second ago.
    exhaustion: Option<f32>,
}

static STATE: Mutex<Option<HashMap<u128, PlayerState>>> = Mutex::new(None);

fn state<R>(player: u128, f: impl FnOnce(&mut PlayerState) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard
        .get_or_insert_with(HashMap::new)
        .entry(player)
        .or_default())
}

pub fn forget(player: u128) {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        map.remove(&player);
    }
}

/// The curses binding this player, as last read from their bonds.
pub fn active(player: u128) -> HashSet<Curse> {
    state(player, |s| s.active.clone())
}

/// Whether `player` is bound by `curse`: the contract for the `d20` package (Ill Omen's fumble
/// range and save disadvantage) and the mobs' follow range (Beacon).
pub fn has(player: u128, curse: Curse) -> bool {
    state(player, |s| s.active.contains(&curse))
}

/// Ill Omen: naturals up to this fumble (Java `D20.registerFumbleRange`). For the d20 package.
pub fn fumble_range(player: u128) -> i32 {
    if has(player, Curse::IllOmen) {
        ILL_OMEN_FUMBLE
    } else {
        1
    }
}

/// Beacon: a chasing mob's follow range against this player (Java `modifyFollowRange`).
pub fn modify_follow_range(player: u128, range: f64) -> f64 {
    if has(player, Curse::Beacon) {
        range * BEACON_RANGE_MULTIPLIER
    } else {
        range
    }
}

fn read_curses(bonds: &[Bond]) -> HashSet<Curse> {
    bonds
        .iter()
        .filter(|b| b.cursed)
        .filter_map(|b| Curse::by_id(&b.curse))
        .collect()
}

fn modifier_id(path: &str) -> Identifier {
    Identifier::from_parts("dndclasses", path).expect("valid modifier id")
}

fn clamp_health(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Some(living) = host.living(player.entity())
        && let (Some(h), Some(max)) = (living.health(host), living.max_health(host))
        && h > max
    {
        living.set_health(host, max);
    }
}

/// Puts or removes a max-health modifier of `amount` (0 removes).
fn set_health_modifier(host: &mut dyn ServerHost, player: PlayerRef, path: &str, amount: f64) {
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    let id = modifier_id(path);
    if amount == 0.0 {
        living.remove_attribute_modifier(host, "minecraft:max_health", &id);
        return;
    }
    let modifier = AttributeModifier::new(id, amount, AttributeOperation::AddValue);
    living.replace_attribute_modifier(
        host,
        "minecraft:max_health",
        modifier,
        ModifierLifetime::Transient,
    );
    clamp_health(host, player);
}

/// Persistent player data: the world time of day when the Ring's Call took hold.
pub static RINGS_CALL_SINCE: mod_api::AttachmentType<Option<i64>> = mod_api::AttachmentType {
    namespace: "dndclasses",
    name: "rings_call_since",
    default: || None,
    codec: Some(mod_api::AttachmentCodec {
        encode: encode_since,
        decode: decode_since,
    }),
    copy_on_death: true,
    sync: false,
};

fn encode_since(v: &Option<i64>) -> Result<Compound, mod_api::AttachmentError> {
    let mut c = Compound::new();
    if let Some(t) = v {
        put_long(&mut c, "since", *t);
    }
    Ok(c)
}

fn decode_since(c: &Compound) -> Result<Option<i64>, mod_api::AttachmentError> {
    Ok(get_long(c, "since"))
}

fn day_time(host: &mut dyn ServerHost, player: PlayerRef) -> i64 {
    player
        .entity()
        .level(host)
        .and_then(|l| l.day_time(host))
        .unwrap_or(0)
}

/// The Ring's Call's max health loss after `days` whole days bound.
pub fn rings_call_loss(days: i64) -> f64 {
    (days.max(0) as f64 * RINGS_CALL_HEALTH_PER_DAY).min(RINGS_CALL_MAX_HEALTH_LOSS)
}

/// Whole in-game days the Ring's Call has held this player (0 if it doesn't).
pub fn rings_call_days(host: &mut dyn ServerHost, player: PlayerRef) -> i64 {
    let since = RINGS_CALL_SINCE
        .get(host, Holder::Player(player.uuid()))
        .ok()
        .flatten();
    since.map_or(0, |s| data::day(day_time(host, player) - s).max(0))
}

fn update_rings_call(host: &mut dyn ServerHost, player: PlayerRef, wanted: bool) {
    let holder = Holder::Player(player.uuid());
    if !wanted {
        if RINGS_CALL_SINCE.get(host, holder).ok().flatten().is_some() {
            let _ = RINGS_CALL_SINCE.set(host, holder, None);
        }
        set_health_modifier(host, player, "curse_rings_call", 0.0);
        return;
    }
    if RINGS_CALL_SINCE.get(host, holder).ok().flatten().is_none() {
        let now = day_time(host, player);
        let _ = RINGS_CALL_SINCE.set(host, holder, Some(now));
    }
    let loss = rings_call_loss(rings_call_days(host, player));
    set_health_modifier(host, player, "curse_rings_call", -loss);
}

fn refresh(host: &mut dyn ServerHost, player: PlayerRef) -> HashSet<Curse> {
    let now = read_curses(&attunement::bonds(host, player.uuid()));
    state(player.uuid(), |s| s.active = now.clone());
    set_health_modifier(
        host,
        player,
        "curse_frailty",
        if now.contains(&Curse::Frailty) {
            FRAILTY_HEALTH
        } else {
            0.0
        },
    );
    update_rings_call(host, player, now.contains(&Curse::RingsCall));
    now
}

/// Whenever the player's bonds change (and on login): refreshes the cache, Frailty and the Ring's
/// Call, and rebuilds the sheet (Ill Omen).
pub fn on_bonds_changed(host: &mut dyn ServerHost, player: PlayerRef) {
    let before = has(player.uuid(), Curse::IllOmen);
    refresh(host, player);
    if has(player.uuid(), Curse::IllOmen) != before {
        crate::d20::sheet::invalidate(host, player);
    }
}

/// Ill Omen's d20 hooks (Java `Curse.register`): disadvantage on saves and a 1-2 fumble range.
pub fn register_hooks() {
    crate::d20::sheet::register("dndclasses:curse/ill_omen", false, |_, p, c| {
        if has(p.uuid(), Curse::IllOmen) {
            c.disadvantage(
                crate::d20::RollFilter::all_saves(),
                "Ill Omen: disadvantage on saving throws",
                "Curse: Ill Omen",
            );
        }
    });
    crate::d20::dice::register_fumble_range(|host, roller, _| {
        roller.uuid(host).map_or(1, fumble_range)
    });
}

/// The binding message (Java `Curse.bind`/`Attunement.attune`).
pub fn announce(host: &mut dyn ServerHost, player: PlayerRef, item: Text, curse: Curse) {
    let line = Text::translate(
        "magic.dndclasses.curse.binds",
        vec![item, colored(curse.display_name(), "red")],
    );
    let _ = player.tell(host, colored(line, "dark_red"));
    let mut desc = colored(curse.description(), "gray");
    desc.style.italic = Some(true);
    let _ = player.tell(host, desc);
}

// --- binding ---

fn is_armor_slot(slot: u32) -> bool {
    (inv::MAIN_SIZE..inv::MAIN_SIZE + 4).contains(&slot)
}

fn bindable(host: &mut dyn ServerHost, player: PlayerRef, stack: &ItemStack) -> bool {
    if Curse::by_id(&data::curse(stack)).is_none() {
        return false;
    }
    if data::attuned_to(stack).is_some_and(|o| o != player.uuid()) {
        return false; // someone else's bond (if it's stale, attunement clears it)
    }
    data::uuid(stack).is_none_or(|u| attunement::bond(host, player.uuid(), u).is_none())
}

/// The curse takes hold: the item binds to the player (even past their slots), identifies and
/// reveals itself. Writes the stack back to `slot`.
pub fn bind(host: &mut dyn ServerHost, player: PlayerRef, slot: u32, mut stack: ItemStack) {
    let Some(curse) = Curse::by_id(&data::curse(&stack)) else {
        return;
    };
    attunement::add_bond(host, player, &mut stack);
    let name = inv::name(host, &stack);
    inv::write(host, player, slot, stack);
    announce(host, player, name, curse);
    attunement::play(
        host,
        player,
        "minecraft:entity.elder_guardian.curse",
        0.6,
        1.2,
    );
}

/// Cursed armor binds as soon as it's worn; anything else once it's been in a hand for 3 s.
fn bind_on_equip(host: &mut dyn ServerHost, player: PlayerRef) {
    let slots = inv::slots(host, player);
    for (slot, stack) in slots.iter().filter(|(s, _)| is_armor_slot(*s)) {
        if bindable(host, player, stack) {
            bind(host, player, *slot, stack.clone());
        }
    }
    let selected = inv::selected(host, player);
    let hand = |host: &mut dyn ServerHost, slot: u32| -> Option<(u32, ItemStack, u128)> {
        let (_, mut stack) = slots.iter().find(|(s, _)| *s == slot)?.clone();
        if registry::gear_of(&crate::items::stack::item_id(host, &stack)) == registry::Gear::Armor
            || !bindable(host, player, &stack)
        {
            return None;
        }
        let had = data::uuid(&stack).is_some();
        let id = data::ensure_uuid(&mut stack, fresh_uuid);
        if !had {
            inv::write(host, player, slot, stack.clone());
        }
        Some((slot, stack, id))
    };
    let main = hand(host, selected);
    let off = hand(host, inv::OFF_HAND_SLOT);
    let held = state(player.uuid(), |s| s.held);
    let count = |now: &Option<(u32, ItemStack, u128)>, prev_id: Option<u128>, prev: i32| match now {
        None => 0,
        Some((_, _, id)) if Some(*id) == prev_id => prev + 1,
        Some(_) => 1,
    };
    let (pm, pms, po, pos) = held.unwrap_or((None, 0, None, 0));
    let mut main_s = count(&main, pm, pms);
    let mut off_s = count(&off, po, pos);
    let mut main_id = main.as_ref().map(|m| m.2);
    let mut off_id = off.as_ref().map(|o| o.2);
    if main_s >= HOLD_SECONDS
        && let Some((slot, stack, _)) = main
    {
        bind(host, player, slot, stack);
        main_id = None;
        main_s = 0;
    }
    if off_s >= HOLD_SECONDS
        && let Some((slot, stack, _)) = off
    {
        bind(host, player, slot, stack);
        off_id = None;
        off_s = 0;
    }
    let next = (main_id.is_some() || off_id.is_some()).then_some((main_id, main_s, off_id, off_s));
    state(player.uuid(), |s| s.held = next);
}

/// The enchantment id of vanilla's Curse of Binding.
const BINDING: &str = "minecraft:binding_curse";

/// Puts vanilla Curse of Binding on cursed armor once it binds, remembering it was ours.
pub fn add_binding(host: &dyn mod_api::Host, stack: &mut ItemStack) {
    let id = crate::items::stack::item_id(host, stack);
    if registry::gear_of(&id) != registry::Gear::Armor
        || crate::items::stack::enchantment_level(stack, BINDING) > 0
    {
        return;
    }
    let mut enchants = match crate::items::stack::component(stack, "minecraft:enchantments") {
        Some(Tag::Compound(c)) => c.clone(),
        _ => Compound::new(),
    };
    enchants.insert(BINDING.into(), Tag::Int(1));
    let mut patch = Compound::new();
    patch.insert("minecraft:enchantments".into(), Tag::Compound(enchants));
    let _ = stack.apply_components(&patch);
    data::edit(stack, |c| {
        crate::items::stack::put_bool(c, "addedBinding", true)
    });
}

/// Takes off the Curse of Binding `add_binding` put on.
pub fn remove_binding(_host: &dyn mod_api::Host, stack: &mut ItemStack) {
    let ours = data::get(stack)
        .and_then(|c| crate::items::stack::get_bool(&c, "addedBinding"))
        .unwrap_or(false);
    if !ours {
        return;
    }
    data::edit(stack, |c| {
        c.remove(&"addedBinding".into());
    });
    if let Some(Tag::Compound(mut enchants)) =
        crate::items::stack::component(stack, "minecraft:enchantments").cloned()
    {
        enchants.remove(&BINDING.into());
        let mut patch = Compound::new();
        patch.insert("minecraft:enchantments".into(), Tag::Compound(enchants));
        let _ = stack.apply_components(&patch);
    }
}

// --- drawbacks ---

fn is_day(day_time: i64) -> bool {
    // Vanilla's `isDay`: the sky has darkened less than 4 of 11 steps, about 23460 to 12542.
    let t = day_time.rem_euclid(24000);
    !(12542..23460).contains(&t)
}

/// Hostile mobs near the player with no target that pass `pick` set the player as their target
/// when they can see them, else walk towards them when `path` is set.
fn draw_hostiles(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    reach: f64,
    range_of: impl Fn(f64) -> f64,
    path: bool,
) {
    let entity = player.entity();
    let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) else {
        return;
    };
    let Some(me) = host.living(entity) else {
        return;
    };
    let min = [pos[0] - reach, pos[1] - reach, pos[2] - reach];
    let max = [pos[0] + reach, pos[1] + reach, pos[2] + reach];
    for e in level.entities_in(host, min, max).unwrap_or_default() {
        if e.classification(host) != Some(MobCategory::Monster) {
            continue;
        }
        let (Some(mob), Some(living)) = (host.mob(e), host.living(e)) else {
            continue;
        };
        if !living.alive(host).unwrap_or(false) || mob.target(host).is_some() {
            continue;
        }
        let Some(at) = e.position(host) else { continue };
        let d2: f64 = (0..3).map(|i| (at[i] - pos[i]).powi(2)).sum();
        let range = range_of(DEFAULT_FOLLOW_RANGE);
        if d2 > range * range {
            continue;
        }
        if living.has_line_of_sight(host, entity).unwrap_or(false) {
            mob.set_target(host, Some(me));
        } else if path {
            mob.move_to(host, pos, 1.0);
        }
    }
}

/// Once a second: bind-on-equip, then the drawbacks (Java `Curse.secondTick`).
pub fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let alive = host
        .living(player.entity())
        .is_some_and(|l| l.alive(host).unwrap_or(false));
    let spectator = player.is_spectator(host).unwrap_or(false);
    if alive && !spectator {
        bind_on_equip(host, player);
    }
    let curses = refresh(host, player);
    let creative = player.is_creative(host).unwrap_or(false);
    if curses.is_empty() || !alive || creative || spectator {
        state(player.uuid(), |s| {
            s.thirst = 0;
            s.exhaustion = None;
        });
        return;
    }
    if curses.contains(&Curse::Bloodthirst) {
        let hungry = state(player.uuid(), |s| {
            s.thirst += 1;
            let hungry = s.thirst >= BLOODTHIRST_SECONDS;
            if hungry {
                s.thirst = 0;
            }
            hungry
        });
        if hungry {
            let line = colored(
                Text::translate("magic.dndclasses.curse.bloodthirst.hunger", vec![]),
                "dark_red",
            );
            let _ = player.action_bar(host, line);
            player
                .entity()
                .hurt(host, "minecraft:magic", BLOODTHIRST_DAMAGE, None, None);
        }
    } else {
        state(player.uuid(), |s| s.thirst = 0);
    }
    if curses.contains(&Curse::SunSick) {
        let entity = player.entity();
        if let (Some(level), Some(eyes)) = (entity.level(host), entity.eye_position(host)) {
            let eyes = eyes.map(|c| c.floor() as i32);
            let day = is_day(level.day_time(host).unwrap_or(0));
            if day
                && level.can_see_sky(host, eyes).unwrap_or(false)
                && let (Some(living), Some(weakness)) =
                    (host.living(entity), host.effect_key("minecraft:weakness"))
            {
                living.add_effect(host, &ActiveEffect::new(weakness, 40, 0, true, true, true));
            }
        }
    }
    if curses.contains(&Curse::Gluttony) {
        gluttony(host, player);
    }
    if curses.contains(&Curse::Beacon) {
        draw_hostiles(
            host,
            player,
            BEACON_REACH,
            |r| r * BEACON_RANGE_MULTIPLIER,
            false,
        );
    }
    if curses.contains(&Curse::RingsCall) && !is_day(day_time(host, player)) {
        draw_hostiles(host, player, RINGS_CALL_RANGE, |_| RINGS_CALL_RANGE, true);
    }
}

/// Gluttony: exhaustion x1.5. Java scales each `addExhaustion`; with no exhaustion hook this adds
/// half of whatever the player built up over the last second. TODO(horizon-api): exhaustion hook.
fn gluttony(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(food) = player.food(host) else {
        return;
    };
    let last = state(player.uuid(), |s| s.exhaustion.replace(food.exhaustion));
    let Some(last) = last else { return };
    // Exhaustion wraps at 4 when it costs saturation or food.
    let gained = if food.exhaustion >= last {
        food.exhaustion - last
    } else {
        food.exhaustion + 4.0 - last
    };
    if gained > 0.0 {
        let extra = gained * (GLUTTONY_EXHAUSTION - 1.0);
        player.add_exhaustion(host, extra);
        state(player.uuid(), |s| {
            s.exhaustion = Some(food.exhaustion + extra)
        });
    }
}

/// A hostile kill quenches Bloodthirst (Java `Curse.onKill`), from `living_death_post`.
pub fn on_kill(host: &mut dyn ServerHost, killer: u128, killed: mod_api::EntityRef) {
    if killed.classification(host) == Some(MobCategory::Monster) {
        state(killer, |s| s.thirst = 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_parse_loosely() {
        assert_eq!(Curse::by_id("ILL-OMEN"), Some(Curse::IllOmen));
        assert_eq!(Curse::by_id("sunsick"), Some(Curse::SunSick));
        assert_eq!(Curse::by_id(""), None);
        assert_eq!(Curse::random(0.0), Curse::Bloodthirst);
        assert_eq!(Curse::random(0.999), Curse::Gluttony);
    }

    #[test]
    fn rings_call_caps_at_ten() {
        assert_eq!(rings_call_loss(0), 0.0);
        assert_eq!(rings_call_loss(2), 4.0);
        assert_eq!(rings_call_loss(9), 10.0);
    }

    #[test]
    fn day_follows_the_sky() {
        assert!(is_day(1000));
        assert!(!is_day(18000));
        assert!(is_day(23500));
    }
}
