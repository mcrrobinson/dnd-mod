//! Alchemist (Java `BrewingStandBlockEntityMixin`, `EnchantingTableMixin`, `AnvilScreenHandlerMixin`,
//! `AlchemistSkills.transmute`).
//!
//! - A brew started by a non-Alchemist (with no Alchemist watching) explodes when it finishes:
//!   power 10, terrain kept, and the stand breaks.
//! - Alchemists can't enchant: no enchanting table offers, no enchanted books on an anvil.
//! - Transmute: throws the held potion (or an unstable brew) as a lingering flask whose cloud gives
//!   allies its buffs and mobs its harms, one to two levels stronger.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use mod_api::item::menu::AnvilUpdate;
use mod_api::{
    Compound, EffectCategory, EntityRef, ExplosionInteraction, ExplosionSettings, Hand, Identifier,
    ItemStack, LevelRef, LivingRef, ServerHost, Tag,
};

use super::common::{self, per_rank, ticks};
use super::fx;
use crate::core::DndClass;

pub const BREW_EXPLOSION_POWER: f32 = 10.0;
/// Damage type of the brewing explosion (declared by the assets package).
pub const BREW_EXPLOSION_DAMAGE_TYPE: &str = "dndclasses:brewing_stand";
pub const BREWING_MENU: &str = "minecraft:brewing_stand";
pub const ENCHANTING_MENU: &str = "minecraft:enchantment";

pub const TRANSMUTE_RADIUS: [f64; 4] = [3.0, 4.0, 5.0, 6.0];
pub const TRANSMUTE_CLOUD_SECONDS: [f64; 4] = [6.0, 8.0, 10.0, 12.0];
pub const TRANSMUTE_EXTRA_LEVELS: [i32; 4] = [1, 1, 2, 2];
pub const TRANSMUTE_MAX_AMPLIFIER: i32 = 4;
pub const TRANSMUTE_MAX_INSTANT_AMPLIFIER: i32 = 1;
pub const TRANSMUTE_EFFECT_TICKS: i32 = 10 * 20;
pub const TRANSMUTE_PULSE_TICKS: u64 = 20;
pub const TRANSMUTE_CLOUD_HEIGHT: f64 = 2.5;
pub const FLASK_MAX_AGE: u64 = 200;
pub const FLASK_SPEED: f32 = 0.6;
pub const FLASK_PITCH_OFFSET: f32 = -20.0;
pub const UNSTABLE_BUFFS: [&str; 6] = [
    "minecraft:speed",
    "minecraft:strength",
    "minecraft:regeneration",
    "minecraft:resistance",
    "minecraft:haste",
    "minecraft:jump_boost",
];
pub const UNSTABLE_HARMS: [&str; 5] = [
    "minecraft:slowness",
    "minecraft:weakness",
    "minecraft:poison",
    "minecraft:wither",
    "minecraft:glowing",
];

// ---- Who is looking at which stand ----

/// Who has which station (menu kind, block position) open.
type Viewers = Mutex<HashMap<u128, (String, [i32; 3])>>;

fn viewers() -> &'static Viewers {
    static V: OnceLock<Viewers> = OnceLock::new();
    V.get_or_init(Default::default)
}

/// `container_opened` (any class): remember who has which station open.
pub fn on_container_opened(
    host: &mut dyn ServerHost,
    player: u128,
    kind: &str,
    pos: Option<[i32; 3]>,
) {
    if let Ok(mut v) = viewers().lock() {
        // Menus with no block (villagers, mounts) are remembered too, for the Paladin's crafting ban.
        v.insert(player, (kind.to_owned(), pos.unwrap_or([i32::MIN; 3])));
    }
    if kind == ENCHANTING_MENU
        && common::class_of(host, player) == DndClass::Alchemist
        && let Some(p) = host.player(player)
    {
        let text = common::msg(
            "alchemist.cannot_enchant",
            "Alchemists cannot enchant items.",
            "red",
        );
        common::action_bar(host, p, text);
    }
}

/// The menu type the player has open, None for their own inventory.
pub fn open_menu(player: u128) -> Option<String> {
    viewers().lock().ok()?.get(&player).map(|(k, _)| k.clone())
}

pub fn on_container_closed(player: u128) {
    if let Ok(mut v) = viewers().lock() {
        v.remove(&player);
    }
}

fn viewers_of(kind: &str, pos: [i32; 3]) -> Vec<u128> {
    viewers()
        .lock()
        .map(|v| {
            v.iter()
                .filter(|(_, (k, p))| k == kind && *p == pos)
                .map(|(u, _)| *u)
                .collect()
        })
        .unwrap_or_default()
}

/// Brews armed to explode, by stand position.
fn armed() -> &'static Mutex<HashSet<[i32; 3]>> {
    static A: OnceLock<Mutex<HashSet<[i32; 3]>>> = OnceLock::new();
    A.get_or_init(Default::default)
}

/// Whether a brew watched by these classes is armed: a non-Alchemist with a class has it open and no
/// Alchemist does. Brews nobody watches (hoppers) never explode.
pub fn arms_brew(classes: &[DndClass]) -> bool {
    !classes.contains(&DndClass::Alchemist) && classes.iter().any(|c| *c != DndClass::None)
}

/// `brewing_start`.
pub fn on_brewing_start(host: &mut dyn ServerHost, pos: [i32; 3]) {
    let classes: Vec<DndClass> = viewers_of(BREWING_MENU, pos)
        .into_iter()
        .map(|u| common::class_of(host, u))
        .collect();
    if let Ok(mut a) = armed().lock() {
        if arms_brew(&classes) {
            a.insert(pos);
        } else {
            a.remove(&pos);
        }
    }
}

/// `brewing_complete`: an armed brew blows up and the stand breaks, dropping itself and its contents.
pub fn on_brewing_complete(host: &mut dyn ServerHost, pos: [i32; 3]) {
    if !armed().lock().is_ok_and(|mut a| a.remove(&pos)) {
        return;
    }
    // TODO(horizon-api): `brewing_complete` fires after the potions are brewed and doesn't say which level
    // the stand is in; Java explodes before the brew finishes, so the ingredients are lost. This uses the
    // level of a player watching the stand, or of any player near it.
    let Some(level) = level_near(host, pos) else {
        return;
    };
    let center = [
        pos[0] as f64 + 0.5,
        pos[1] as f64 + 0.5,
        pos[2] as f64 + 0.5,
    ];
    let settings = ExplosionSettings {
        damage_type: Some(BREW_EXPLOSION_DAMAGE_TYPE.to_owned()),
        ..Default::default()
    };
    let _ = level.explode(
        host,
        None,
        center,
        BREW_EXPLOSION_POWER,
        false,
        ExplosionInteraction::None,
        settings,
    );
    let _ = level.destroy_block(host, pos, true, None, false);
}

fn level_near(host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<LevelRef> {
    let watchers = viewers_of(BREWING_MENU, pos);
    let players = host.players().server_players();
    let mut best: Option<(f64, LevelRef)> = None;
    for p in players {
        let (Some(level), Some(at)) = (p.level(host), p.entity().position(host)) else {
            continue;
        };
        if watchers.contains(&p.uuid()) {
            return Some(level);
        }
        let d = (at[0] - pos[0] as f64).powi(2)
            + (at[1] - pos[1] as f64).powi(2)
            + (at[2] - pos[2] as f64).powi(2);
        if best.as_ref().is_none_or(|(b, _)| d < *b) {
            best = Some((d, level));
        }
    }
    best.map(|(_, l)| l)
}

// ---- No enchanting ----

/// `enchantment_level_set`: an Alchemist at the table gets no offers.
pub fn on_enchantment_level_set(host: &mut dyn ServerHost, pos: [i32; 3], level: &mut i32) {
    let alchemist = viewers_of(ENCHANTING_MENU, pos)
        .into_iter()
        .any(|u| common::class_of(host, u) == DndClass::Alchemist);
    if alchemist {
        *level = 0;
    }
}

/// `anvil_update` for an Alchemist: no enchanted books. Returns true if the output was taken away.
pub fn block_anvil_book(update: &mut AnvilUpdate, right_is_book: bool) -> bool {
    if !right_is_book || update.output.is_none() {
        return false;
    }
    update.output = None;
    update.xp_cost = 0;
    true
}

// ---- Transmute ----

/// An effect a vanilla potion gives, and its amplifier.
pub fn potion_effects(potion: &str) -> Vec<(&'static str, i32)> {
    let name = potion.strip_prefix("minecraft:").unwrap_or(potion);
    let (strong, base) = match name.strip_prefix("strong_") {
        Some(b) => (true, b),
        None => (false, name.strip_prefix("long_").unwrap_or(name)),
    };
    let amp = i32::from(strong);
    match base {
        "night_vision" => vec![("minecraft:night_vision", 0)],
        "invisibility" => vec![("minecraft:invisibility", 0)],
        "leaping" => vec![("minecraft:jump_boost", amp)],
        "fire_resistance" => vec![("minecraft:fire_resistance", 0)],
        "swiftness" => vec![("minecraft:speed", amp)],
        "slowness" => vec![("minecraft:slowness", if strong { 3 } else { 0 })],
        "turtle_master" => {
            if strong {
                vec![("minecraft:slowness", 5), ("minecraft:resistance", 3)]
            } else {
                vec![("minecraft:slowness", 3), ("minecraft:resistance", 2)]
            }
        }
        "water_breathing" => vec![("minecraft:water_breathing", 0)],
        "healing" => vec![("minecraft:instant_health", amp)],
        "harming" => vec![("minecraft:instant_damage", amp)],
        "poison" => vec![("minecraft:poison", amp)],
        "regeneration" => vec![("minecraft:regeneration", amp)],
        "strength" => vec![("minecraft:strength", amp)],
        "weakness" => vec![("minecraft:weakness", 0)],
        "luck" => vec![("minecraft:luck", 0)],
        "slow_falling" => vec![("minecraft:slow_falling", 0)],
        "wind_charged" => vec![("minecraft:wind_charged", 0)],
        "weaving" => vec![("minecraft:weaving", 0)],
        "oozing" => vec![("minecraft:oozing", 0)],
        "infested" => vec![("minecraft:infested", 0)],
        _ => Vec::new(),
    }
}

pub fn is_instant(effect: &str) -> bool {
    matches!(
        effect,
        "minecraft:instant_health" | "minecraft:instant_damage" | "minecraft:saturation"
    )
}

/// The amplifier at its Transmute level (`AlchemistSkills.strengthen`).
pub fn strengthen(effect: &str, amplifier: i32, extra: i32) -> i32 {
    let cap = if is_instant(effect) {
        TRANSMUTE_MAX_INSTANT_AMPLIFIER
    } else {
        TRANSMUTE_MAX_AMPLIFIER
    };
    (amplifier + extra).min(cap.max(amplifier))
}

/// The potion id and custom effects of a potion stack's `minecraft:potion_contents`.
pub fn potion_contents(stack: &ItemStack) -> Vec<(String, i32)> {
    let Some(Tag::Compound(contents)) = stack
        .components()
        .and_then(|c| c.as_nbt().get(&"minecraft:potion_contents".into()).cloned())
    else {
        return Vec::new();
    };
    let mut effects: Vec<(String, i32)> = match contents.get(&"potion".into()) {
        Some(Tag::String(id)) => potion_effects(&id.to_string_lossy())
            .into_iter()
            .map(|(e, a)| (e.to_owned(), a))
            .collect(),
        _ => Vec::new(),
    };
    if let Some(Tag::List(custom)) = contents.get(&"custom_effects".into()) {
        for tag in custom.iter() {
            if let Tag::Compound(c) = tag
                && let Some(Tag::String(id)) = c.get(&"id".into())
            {
                let amp = match c.get(&"amplifier".into()) {
                    Some(Tag::Byte(b)) => i32::from(*b),
                    Some(Tag::Int(i)) => *i,
                    _ => 0,
                };
                effects.push((id.to_string_lossy(), amp));
            }
        }
    }
    effects
}

#[derive(Clone, Debug)]
struct Brew {
    owner: u128,
    buffs: Vec<(String, i32)>,
    harms: Vec<(String, i32)>,
    radius: f64,
    ticks: i32,
}

struct Flask {
    entity: EntityRef,
    brew: Brew,
    thrown: u64,
}

struct Cloud {
    level: LevelRef,
    center: [f64; 3],
    brew: Brew,
    ends: u64,
    born: u64,
    instant_done: HashSet<EntityRef>,
}

#[derive(Default)]
struct State {
    now: u64,
    flasks: Vec<Flask>,
    clouds: Vec<Cloud>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Transmute.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(living) = host.living(p.entity()) else {
        return false;
    };
    let extra = per_rank(&TRANSMUTE_EXTRA_LEVELS, rank);

    let mut held = None;
    for hand in [Hand::Main, Hand::Off] {
        if let Some(stack) = living.hand_item(host, hand)
            && [
                "minecraft:potion",
                "minecraft:splash_potion",
                "minecraft:lingering_potion",
            ]
            .contains(&common::item_id(host, &stack).as_str())
        {
            let effects = potion_contents(&stack);
            if !effects.is_empty() {
                held = Some((hand, stack, effects));
                break;
            }
        }
    }

    let mut buffs = Vec::new();
    let mut harms = Vec::new();
    match held {
        None => {
            let seed = (host.players().server_players().len() as u64)
                .wrapping_add(state().lock().map(|s| s.now).unwrap_or(0));
            let buff = UNSTABLE_BUFFS[(seed as usize) % UNSTABLE_BUFFS.len()];
            let harm =
                UNSTABLE_HARMS[(seed as usize / UNSTABLE_BUFFS.len()) % UNSTABLE_HARMS.len()];
            buffs.push((buff.to_owned(), strengthen(buff, 0, extra)));
            harms.push((harm.to_owned(), strengthen(harm, 0, extra)));
        }
        Some((hand, stack, effects)) => {
            for (effect, amp) in effects {
                let beneficial = host.effect_key(&effect).and_then(|k| k.category(host))
                    != Some(EffectCategory::Harmful);
                let entry = (effect.clone(), strengthen(&effect, amp, extra));
                if beneficial {
                    buffs.push(entry)
                } else {
                    harms.push(entry)
                }
            }
            if !p.is_creative(host).unwrap_or(false) {
                let rest = stack.shrink(1);
                let slot = match hand {
                    Hand::Main => mod_api::EquipmentSlot::MainHand,
                    Hand::Off => mod_api::EquipmentSlot::OffHand,
                };
                let _ = living.set_equipment(host, slot, rest);
            }
        }
    }

    let brew = Brew {
        owner: player,
        buffs,
        harms,
        radius: per_rank(&TRANSMUTE_RADIUS, rank),
        ticks: ticks(per_rank(&TRANSMUTE_CLOUD_SECONDS, rank)),
    };
    let flask_item = Identifier::parse("minecraft:lingering_potion")
        .ok()
        .and_then(|id| host.item_key(&id));
    let mut flask_stack = flask_item.map(ItemStack::of);
    if let Some(stack) = flask_stack.as_mut() {
        let mut contents = Compound::new();
        contents.insert("potion".into(), Tag::String("minecraft:awkward".into()));
        let mut patch = Compound::new();
        patch.insert("minecraft:potion_contents".into(), Tag::Compound(contents));
        let _ = stack.apply_components(&patch);
    }
    let id = Identifier::parse("minecraft:lingering_potion").ok();
    let projectile = match (id, flask_stack) {
        (Some(id), Some(stack)) => host.spawn_projectile_from_rotation(
            living,
            &id,
            &stack,
            FLASK_PITCH_OFFSET,
            FLASK_SPEED,
            1.0,
        ),
        _ => None,
    };
    let now = state().lock().map(|s| s.now).unwrap_or(0);
    match projectile {
        Some(projectile) => {
            if let Ok(mut s) = state().lock() {
                s.flasks.push(Flask {
                    entity: projectile.entity(),
                    brew,
                    thrown: now,
                });
            }
        }
        None => {
            // The host refused the throw: the cloud forms at the Alchemist's feet instead.
            let (Some(level), Some(at)) = (p.level(host), p.entity().position(host)) else {
                return false;
            };
            spawn_cloud(host, level, at, brew, p.entity());
        }
    }
    fx::sound(host, p.entity(), "minecraft:entity.lingering_potion.throw");
    fx::particles(host, p.entity(), "minecraft:witch", 20, 0.5);
    true
}

fn spawn_cloud(
    host: &mut dyn ServerHost,
    level: LevelRef,
    center: [f64; 3],
    brew: Brew,
    around: EntityRef,
) {
    let now = state().lock().map(|s| s.now).unwrap_or(0);
    let radius = brew.radius;
    let ends = now + brew.ticks.max(0) as u64;
    if let Ok(mut s) = state().lock() {
        s.clouds.push(Cloud {
            level,
            center,
            brew,
            ends,
            born: now,
            instant_done: HashSet::new(),
        });
    }
    fx::sound_pitched(host, around, "minecraft:block.brewing_stand.brew", 1.0, 1.2);
    fx::particles_at(
        host,
        around,
        "minecraft:witch",
        [center[0], center[1] + 0.5, center[2]],
        30,
        [radius / 2.0, 0.3, radius / 2.0],
        0.05,
    );
}

/// `projectile_impact`: a Transmute flask becomes a cloud where it shatters.
pub fn on_projectile_impact(host: &mut dyn ServerHost, projectile: u32, at: [f64; 3]) {
    let Some(entity) = host.entity(projectile) else {
        return;
    };
    let flask = state().lock().ok().and_then(|mut s| {
        let i = s.flasks.iter().position(|f| f.entity == entity)?;
        Some(s.flasks.remove(i))
    });
    if let Some(flask) = flask
        && let Some(level) = entity.level(host)
    {
        spawn_cloud(host, level, at, flask.brew, entity);
    }
}

/// Every server tick: clouds pulse once a second, and stray flasks time out.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let pulses: Vec<usize> = {
        let Ok(mut s) = state().lock() else {
            return;
        };
        s.now = tick;
        s.flasks.retain(|f| tick - f.thrown < FLASK_MAX_AGE);
        s.clouds.retain(|c| c.ends > tick);
        s.clouds
            .iter()
            .enumerate()
            .filter(|(_, c)| (tick - c.born).is_multiple_of(TRANSMUTE_PULSE_TICKS))
            .map(|(i, _)| i)
            .collect()
    };
    for i in pulses {
        pulse(host, i);
    }
}

fn pulse(host: &mut dyn ServerHost, index: usize) {
    let Some((level, center, brew, done)) = state().lock().ok().and_then(|s| {
        s.clouds
            .get(index)
            .map(|c| (c.level, c.center, c.brew.clone(), c.instant_done.clone()))
    }) else {
        return;
    };
    let r = brew.radius;
    let min = [
        center[0] - r,
        center[1] - TRANSMUTE_CLOUD_HEIGHT,
        center[2] - r,
    ];
    let max = [
        center[0] + r,
        center[1] + TRANSMUTE_CLOUD_HEIGHT,
        center[2] + r,
    ];
    let targets: Vec<LivingRef> = level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| host.living(e))
        .collect();
    let mut newly_done = Vec::new();
    for target in targets {
        let e = target.entity();
        let Some(pos) = e.position(host) else {
            continue;
        };
        let (dx, dz) = (pos[0] - center[0], pos[2] - center[2]);
        if !common::is_alive(host, target) || dx * dx + dz * dz > r * r {
            continue;
        }
        let effects = if common::is_player(host, e) || common::is_pet_of(host, target, brew.owner) {
            &brew.buffs
        } else if common::is_monster(host, e)
            || host
                .mob(e)
                .and_then(|m| m.target(host))
                .is_some_and(|t| common::is_player(host, t.entity()))
        {
            &brew.harms
        } else {
            continue;
        };
        for (effect, amp) in effects {
            if is_instant(effect) {
                if done.contains(&e) {
                    continue;
                }
                newly_done.push(e);
            }
            common::add_effect_flags(
                host,
                target,
                effect,
                TRANSMUTE_EFFECT_TICKS,
                *amp,
                false,
                true,
                true,
            );
        }
    }
    if let Ok(mut s) = state().lock()
        && let Some(c) = s.clouds.get_mut(index)
    {
        c.instant_done.extend(newly_done);
    }
    fx::particles_in(
        host,
        level,
        "minecraft:witch",
        center,
        10,
        [r / 2.0, 0.3, r / 2.0],
        0.02,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brews_arm_only_without_alchemists() {
        assert!(arms_brew(&[DndClass::Fighter]));
        assert!(!arms_brew(&[DndClass::Fighter, DndClass::Alchemist]));
        assert!(!arms_brew(&[DndClass::None]));
        assert!(!arms_brew(&[]));
    }

    #[test]
    fn potions() {
        assert_eq!(
            potion_effects("minecraft:strong_swiftness"),
            vec![("minecraft:speed", 1)]
        );
        assert_eq!(
            potion_effects("minecraft:long_poison"),
            vec![("minecraft:poison", 0)]
        );
        assert_eq!(
            potion_effects("minecraft:strong_slowness"),
            vec![("minecraft:slowness", 3)]
        );
        assert!(potion_effects("minecraft:awkward").is_empty());
    }

    #[test]
    fn strengthen_caps() {
        assert_eq!(strengthen("minecraft:speed", 0, 2), 2);
        assert_eq!(strengthen("minecraft:speed", 4, 2), 4);
        assert_eq!(strengthen("minecraft:slowness", 5, 1), 5);
        assert_eq!(strengthen("minecraft:instant_health", 1, 1), 1);
        assert_eq!(strengthen("minecraft:instant_health", 0, 2), 1);
    }
}
