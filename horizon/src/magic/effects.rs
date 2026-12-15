//! What magic items do while active for their holder (Java `MagicEffects`, `MagicEffect`, and the
//! effects `Magic`, `WondrousItems` and `BossItems` register). An item counts when it's in place
//! (weapons in the main hand, armor worn, anything else anywhere in the inventory) and
//! [`attunement::is_active`].
//!
//! The active set is worked out once a second and cached per entity id, so the damage hooks (which
//! only get a `LevelRandomHost`) can read it.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use mod_api::{
    ActiveEffect, AttributeModifier, AttributeOperation, EffectApplicable, Identifier,
    ModifierLifetime, PlayerRef, ServerHost, Text,
};

use super::attunement;
use super::registry;
use super::tier::MagicKind;
use super::{fresh_uuid, inv};
use crate::items::colored;

pub const CLOAK_OF_PROTECTION: &str = "dndclasses:cloak_of_protection";
pub const RING_OF_PROTECTION: &str = "dndclasses:ring_of_protection";
pub const AMULET_OF_HEALTH: &str = "dndclasses:amulet_of_health";
pub const PERIAPT_OF_WOUND_CLOSURE: &str = "dndclasses:periapt_of_wound_closure";
pub const HEART_OF_THE_FURNACE: &str = "dndclasses:heart_of_the_furnace";
pub const STORM_CHASER_BOOTS: &str = "dndclasses:storm_chaser_boots";
pub const WYVERN_SCALE_CLOAK: &str = "dndclasses:wyvern_scale_cloak";
pub const BELT_OF_OWLBEAR_MIGHT: &str = "dndclasses:belt_of_owlbear_might";
pub const MACE_OF_DISRUPTION: &str = "dndclasses:mace_of_disruption";
pub const FROSTBRAND: &str = "dndclasses:frostbrand";
pub const PHYLACTERY_LOCKET: &str = "dndclasses:phylactery_locket";
pub const EYE_OF_THE_TYRANT: &str = "dndclasses:eye_of_the_tyrant";
pub const GORGONS_GAZE: &str = "dndclasses:gorgons_gaze";
pub const BURGLARS_RING: &str = "dndclasses:burglars_ring";
pub const RED_DRAGON_SCALE_MAIL: &str = super::wondrous::scale_mail::SCALE_MAIL;
pub const VORPAL_SWORD: &str = super::wondrous::vorpal::VORPAL_SWORD;

/// Saving throw bonuses for the d20 package: Cloak of Protection and Ring of Protection, +1 each.
pub const CLOAK_SAVE_BONUS: i32 = 1;
pub const RING_SAVE_BONUS: i32 = 1;
/// Ability floors for the d20 package: Amulet of Health CON 19, Belt of Owlbear Might STR 21.
pub const AMULET_CON: i32 = 19;
pub const BELT_STR: i32 = 21;
pub const PIWAFWI: &str = "dndclasses:piwafwi";
pub const PIWAFWI_STEALTH: i32 = 2;
pub const PERIAPT_REGEN_SECONDS: i32 = 4;
pub const HEART_IGNITE_SECONDS: i32 = 3;
pub const HEART_WET_INTERVAL_SECONDS: i32 = 2;
pub const HEART_WET_DAMAGE: f32 = 1.0;
pub const HEART_WET_MIN_HEALTH: f32 = 2.0;
pub const CLOAK_FALL_MULTIPLIER: f32 = 0.5;
pub const MACE_UNDEAD_BONUS: f32 = 8.0;
pub const MACE_DISRUPT_HEALTH: f32 = 25.0;
pub const MACE_SAVE_DC: i32 = 15;
pub const MACE_SAVE_BONUS: i32 = 2;
pub const FROSTBRAND_SLOW_TICKS: i32 = 60;
pub const FROSTBRAND_SLOW_AMPLIFIER: i32 = 1;
pub const FROSTBRAND_FREEZE_CHANCE: f32 = 0.15;
pub const FROSTBRAND_FREEZE_TICKS: i32 = 40;
pub const RING_NOTICE_RANGE: f64 = 4.0;
const RING_FORGET_SCAN: f64 = 32.0;

/// An attribute bonus held while the item is active (Java `MagicEffect.Bonus`).
struct Bonus {
    item: &'static str,
    attribute: &'static str,
    id: &'static str,
    amount: f64,
}

const BONUSES: &[Bonus] = &[
    Bonus {
        item: CLOAK_OF_PROTECTION,
        attribute: "minecraft:armor",
        id: "cloak_of_protection_armor",
        amount: 1.0,
    },
    Bonus {
        item: CLOAK_OF_PROTECTION,
        attribute: "minecraft:armor_toughness",
        id: "cloak_of_protection_toughness",
        amount: 1.0,
    },
    Bonus {
        item: RING_OF_PROTECTION,
        attribute: "minecraft:armor",
        id: "ring_of_protection_armor",
        amount: 2.0,
    },
    Bonus {
        item: AMULET_OF_HEALTH,
        attribute: "minecraft:max_health",
        id: "amulet_of_health",
        amount: 6.0,
    },
    Bonus {
        item: BELT_OF_OWLBEAR_MIGHT,
        attribute: "minecraft:attack_damage",
        id: "owlbear_belt_damage",
        amount: 2.0,
    },
    Bonus {
        item: BELT_OF_OWLBEAR_MIGHT,
        attribute: "minecraft:knockback_resistance",
        id: "owlbear_belt_knockback",
        amount: 0.3,
    },
];

/// Items with a registered effect (Java `MagicEffects.register`); only these count as active.
const EFFECT_ITEMS: &[&str] = &[
    CLOAK_OF_PROTECTION,
    RING_OF_PROTECTION,
    AMULET_OF_HEALTH,
    PERIAPT_OF_WOUND_CLOSURE,
    HEART_OF_THE_FURNACE,
    STORM_CHASER_BOOTS,
    WYVERN_SCALE_CLOAK,
    BELT_OF_OWLBEAR_MIGHT,
    MACE_OF_DISRUPTION,
    FROSTBRAND,
    PHYLACTERY_LOCKET,
    EYE_OF_THE_TYRANT,
    GORGONS_GAZE,
    BURGLARS_RING,
    RED_DRAGON_SCALE_MAIL,
    VORPAL_SWORD,
    PIWAFWI,
];

#[derive(Default)]
struct State {
    /// Active effect items by entity id.
    active: HashMap<i32, HashSet<&'static str>>,
    periapt: HashMap<u128, i32>,
    heart_wet: HashMap<u128, i32>,
    ring_still: HashMap<u128, [f64; 3]>,
    /// Hidden by the Burglar's Ring: whether the ring added the invisibility.
    ring_hidden: HashMap<u128, bool>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Java `MagicEffects.inPlace`.
pub fn in_place(slot: u32, selected: u32, kind: MagicKind) -> bool {
    match kind {
        MagicKind::Weapon | MagicKind::Staff => slot == selected,
        MagicKind::Armor => (inv::MAIN_SIZE..inv::MAIN_SIZE + 4).contains(&slot),
        _ => true,
    }
}

/// The sheet contributors and Downed listener (Java `Magic`, `WondrousItems`, `BossItems`,
/// `RedDragonScaleMailItem` and `DrowItems` registrations). Dynamic: they follow the active cache.
pub fn register_hooks() {
    use crate::d20::scores::{RollFilter, Skill};
    use crate::d20::sheet;
    fn active(player: PlayerRef, item: &str) -> bool {
        has(player.entity().id() as i32, item)
    }
    sheet::register("dndclasses:magic/cloak_of_protection", true, |_, p, c| {
        if active(p, CLOAK_OF_PROTECTION) {
            c.save_bonus(None, CLOAK_SAVE_BONUS, "Cloak of Protection");
        }
    });
    sheet::register("dndclasses:magic/wondrous_items", true, |_, p, c| {
        if active(p, RING_OF_PROTECTION) {
            c.save_bonus(None, RING_SAVE_BONUS, "Ring of Protection");
        }
        if active(p, AMULET_OF_HEALTH) {
            c.set_at_least(crate::core::Ability::Con, AMULET_CON, "Amulet of Health");
        }
    });
    sheet::register("dndclasses:magic/boss_items", true, |_, p, c| {
        if active(p, BELT_OF_OWLBEAR_MIGHT) {
            c.set_at_least(crate::core::Ability::Str, BELT_STR, "Belt of Owlbear Might");
        }
    });
    sheet::register("dndclasses:magic/dragon_scale_mail", true, |_, p, c| {
        if active(p, RED_DRAGON_SCALE_MAIL) {
            c.advantage(
                RollFilter::tag("dragon"),
                "saves against dragons",
                "Red Dragon Scale Mail",
            );
        }
    });
    sheet::register("dndclasses:magic/piwafwi", true, |_, p, c| {
        if active(p, PIWAFWI) {
            c.skill_bonus(Skill::Stealth, PIWAFWI_STEALTH, "Piwafwi");
        }
    });
    crate::systems::downed::add_after_downed(periapt_stabilise);
}

/// Periapt of Wound Closure: you stabilise at once when Downed.
fn periapt_stabilise(host: &mut dyn ServerHost, player: PlayerRef, _source: &str) {
    if has(player.entity().id() as i32, PERIAPT_OF_WOUND_CLOSURE) {
        let line = Text::translate("item.dndclasses.periapt_of_wound_closure.stabilise", vec![]);
        let _ = player.tell(host, crate::items::colored(line, "light_purple"));
        crate::systems::downed::stabilise(host, player);
    }
}

/// Whether one of the entity's items `item` was active and in place at the last check (Java
/// `WondrousItems.has`). Cheap: reads the cache.
pub fn has(entity: i32, item: &str) -> bool {
    with(|s| s.active.get(&entity).is_some_and(|set| set.contains(item)))
}

/// Works out the player's active effect items now.
fn compute_active(host: &mut dyn ServerHost, player: PlayerRef) -> HashSet<&'static str> {
    let selected = inv::selected(host, player);
    let mut set = HashSet::new();
    for (slot, stack) in inv::slots(host, player) {
        let id = crate::items::stack::item_id(host, &stack);
        let Some(item) = EFFECT_ITEMS.iter().copied().find(|i| *i == id) else {
            continue;
        };
        let Some(info) = registry::info_of(&id, &stack) else {
            continue;
        };
        if in_place(slot, selected, info.kind) && attunement::is_active(host, player.uuid(), &stack)
        {
            set.insert(item);
        }
    }
    set
}

fn modifier_id(path: &str) -> Identifier {
    Identifier::from_parts("dndclasses", path).expect("valid modifier id")
}

/// Java `MagicEffects.updateAttributes`: adds the bonuses of active items, removes the rest.
fn update_attributes(host: &mut dyn ServerHost, player: PlayerRef, active: &HashSet<&'static str>) {
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    for b in BONUSES {
        let id = modifier_id(b.id);
        if active.contains(b.item) {
            let m = AttributeModifier::new(id, b.amount, AttributeOperation::AddValue);
            living.replace_attribute_modifier(host, b.attribute, m, ModifierLifetime::Transient);
        } else {
            living.remove_attribute_modifier(host, b.attribute, &id);
        }
    }
    if let (Some(h), Some(max)) = (living.health(host), living.max_health(host))
        && h > max
    {
        living.set_health(host, max);
    }
}

fn effect(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    id: &str,
    duration: i32,
    amplifier: i32,
    visible: bool,
) {
    let (Some(living), Some(key)) = (host.living(player.entity()), host.effect_key(id)) else {
        return;
    };
    living.add_effect(
        host,
        &ActiveEffect::new(key, duration, amplifier, true, visible, true),
    );
}

/// Once a second (from `magic::second_tick`): refresh the active set, the attribute bonuses and
/// the per-second effects.
pub fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let active = compute_active(host, player);
    with(|s| s.active.insert(player.entity().id() as i32, active.clone()));
    update_attributes(host, player, &active);
    if active.contains(PERIAPT_OF_WOUND_CLOSURE) {
        periapt_regen(host, player);
    }
    if active.contains(HEART_OF_THE_FURNACE) {
        effect(host, player, "minecraft:fire_resistance", 40, 0, false);
        heart_wet(host, player);
    } else {
        with(|s| s.heart_wet.remove(&player.uuid()));
    }
    if active.contains(STORM_CHASER_BOOTS) {
        storm_boots(host, player);
    }
    if active.contains(RED_DRAGON_SCALE_MAIL) {
        super::wondrous::scale_mail::dragon_sense(host, player);
    }
    if active.contains(BURGLARS_RING) {
        ring_stillness(host, player);
    } else {
        reveal(host, player);
    }
}

/// Every tick: the Wyvern-Scale Cloak's glide while sneaking in a fall, and the Burglar's Ring
/// letting go of whoever stops sneaking (Java `BossItems.tick`).
pub fn tick(host: &mut dyn ServerHost, player: PlayerRef, game_time: i64) {
    let entity = player.entity();
    let sneaking = entity.is_shift_key_down(host).unwrap_or(false);
    let id = entity.id() as i32;
    if sneaking && has(id, WYVERN_SCALE_CLOAK) {
        let falling = entity.velocity(host).is_some_and(|v| v[1] < -0.1);
        let flying = player.abilities(host).is_some_and(|a| a.flying);
        let living = host.living(entity);
        let gliding = living.and_then(|l| l.is_gliding(host)).unwrap_or(false);
        let slow = host.effect_key("minecraft:slow_falling");
        let has_slow = living
            .zip(slow)
            .is_some_and(|(l, k)| l.effect(host, k).is_some());
        if !entity.on_ground(host).unwrap_or(true)
            && falling
            && !flying
            && !gliding
            && !entity.is_in_water(host).unwrap_or(false)
            && !has_slow
            && let (Some(l), Some(k)) = (living, slow)
        {
            l.add_effect(host, &ActiveEffect::new(k, 10, 0, true, false, false));
        }
    }
    if with(|s| s.ring_hidden.contains_key(&player.uuid())) {
        let alive = host
            .living(entity)
            .is_some_and(|l| l.alive(host).unwrap_or(false));
        if !sneaking || !alive || player.is_spectator(host).unwrap_or(false) {
            reveal(host, player);
        } else if game_time % 5 == 0 {
            lose_track(host, player);
        }
    }
}

fn periapt_regen(host: &mut dyn ServerHost, player: PlayerRef) {
    let due = with(|s| {
        let n = s.periapt.entry(player.uuid()).or_insert(0);
        *n += 1;
        let due = *n >= PERIAPT_REGEN_SECONDS;
        if due {
            *n = 0;
        }
        due
    });
    if !due {
        return;
    }
    // TODO(horizon-api): the naturalRegeneration game rule isn't readable.
    if crate::systems::downed::is_downed(host, player.uuid()) {
        return;
    }
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    let full =
        matches!((living.health(host), living.max_health(host)), (Some(h), Some(m)) if h >= m);
    let fed = player.food(host).is_some_and(|f| f.level >= 18);
    if !living.alive(host).unwrap_or(false) || full || !fed {
        return;
    }
    living.heal(host, 1.0);
    player.add_exhaustion(host, 6.0);
}

fn heart_wet(host: &mut dyn ServerHost, player: PlayerRef) {
    let entity = player.entity();
    let pos = entity.position(host).map(|p| p.map(|c| c.floor() as i32));
    let rain = entity.level(host).zip(pos).is_some_and(|(l, p)| {
        l.is_raining_at(host, p).unwrap_or(false)
            || l.is_raining_at(host, [p[0], p[1] + 1, p[2]])
                .unwrap_or(false)
    });
    let wet = entity.is_in_water(host).unwrap_or(false) || rain;
    if crate::systems::lifecycle::class_of(host, player.uuid()) == crate::core::DndClass::Warlock {
        return;
    }
    if !wet
        || player.is_creative(host).unwrap_or(false)
        || player.is_spectator(host).unwrap_or(false)
    {
        with(|s| s.heart_wet.remove(&player.uuid()));
        return;
    }
    let due = with(|s| {
        let n = s.heart_wet.entry(player.uuid()).or_insert(0);
        *n += 1;
        let due = *n >= HEART_WET_INTERVAL_SECONDS;
        if due {
            *n = 0;
        }
        due
    });
    let health = host
        .living(entity)
        .and_then(|l| l.health(host))
        .unwrap_or(0.0);
    if due && health > HEART_WET_MIN_HEALTH {
        // Java's warlock wet damage source.
        entity.hurt(
            host,
            "dndclasses:warlock_wet",
            HEART_WET_DAMAGE.min(health - HEART_WET_MIN_HEALTH),
            None,
            None,
        );
    }
}

fn storm_boots(host: &mut dyn ServerHost, player: PlayerRef) {
    let level = player.entity().level(host);
    let storm = level.is_some_and(|l| {
        l.is_raining(host).unwrap_or(false) || l.is_thundering(host).unwrap_or(false)
    });
    let amplifier = i32::from(storm);
    let (Some(living), Some(key)) = (
        host.living(player.entity()),
        host.effect_key("minecraft:speed"),
    ) else {
        return;
    };
    // Don't trample a stronger or longer Speed from elsewhere (a potion, the Warhorn).
    let ours = match living.effect(host, key) {
        None => true,
        Some(e) => (e.ambient && e.duration <= 40) || e.amplifier < amplifier,
    };
    if ours {
        living.add_effect(
            host,
            &ActiveEffect::new(key, 40, amplifier, true, false, true),
        );
    }
}

fn ring_stillness(host: &mut dyn ServerHost, player: PlayerRef) {
    let entity = player.entity();
    let sneaking = entity.is_shift_key_down(host).unwrap_or(false);
    if !sneaking || with(|s| s.ring_hidden.contains_key(&player.uuid())) {
        with(|s| s.ring_still.remove(&player.uuid()));
        return;
    }
    let Some(pos) = entity.position(host) else {
        return;
    };
    let last = with(|s| s.ring_still.insert(player.uuid(), pos));
    if last.is_some_and(|l| (0..3).map(|i| (l[i] - pos[i]).powi(2)).sum::<f64>() < 0.01) {
        hide(host, player);
    }
}

fn hide(host: &mut dyn ServerHost, player: PlayerRef) {
    with(|s| s.ring_still.remove(&player.uuid()));
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    let Some(key) = host.effect_key("minecraft:invisibility") else {
        return;
    };
    let added = living.effect(host, key).is_none();
    if added {
        living.add_effect(host, &ActiveEffect::new(key, -1, 0, false, false, true));
    }
    with(|s| s.ring_hidden.insert(player.uuid(), added));
    let line = colored(
        Text::translate("item.dndclasses.burglars_ring.hidden", vec![]),
        "dark_gray",
    );
    let _ = player.action_bar(host, line);
    lose_track(host, player);
}

/// Ends the Burglar's Ring's invisibility (on attacking, standing up, or the ring going inactive).
pub fn reveal(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(added) = with(|s| s.ring_hidden.remove(&player.uuid())) else {
        return;
    };
    if added
        && let (Some(living), Some(key)) = (
            host.living(player.entity()),
            host.effect_key("minecraft:invisibility"),
        )
    {
        living.remove_effect(host, key);
    }
    let line = colored(
        Text::translate("item.dndclasses.burglars_ring.revealed", vec![]),
        "gray",
    );
    let _ = player.action_bar(host, line);
}

/// Mobs chasing a hidden player from beyond 4 blocks lose them.
fn lose_track(host: &mut dyn ServerHost, player: PlayerRef) {
    let entity = player.entity();
    let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) else {
        return;
    };
    let r = RING_FORGET_SCAN;
    let near = level.entities_in(
        host,
        [pos[0] - r, pos[1] - r, pos[2] - r],
        [pos[0] + r, pos[1] + r, pos[2] + r],
    );
    for e in near.unwrap_or_default() {
        let Some(mob) = host.mob(e) else { continue };
        let targets_me = mob
            .target(host)
            .is_some_and(|t| t.entity().id() == entity.id());
        let Some(at) = e.position(host) else { continue };
        let d2: f64 = (0..3).map(|i| (at[i] - pos[i]).powi(2)).sum();
        if targets_me && d2 > RING_NOTICE_RANGE * RING_NOTICE_RANGE {
            mob.set_target(host, None);
            mob.stop(host);
        }
    }
}

/// The undead's Wisdom save against the Mace (Java `disrupt`), shown on the wielder's roll HUD.
fn mace_save(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    undead: mod_api::EntityRef,
    name: Text,
) -> bool {
    use crate::d20::{Label, RollBuilder, RollKind};
    let roll = RollBuilder::new(crate::d20::Creature::of(host, undead))
        .label(Label::tr("item.dndclasses.mace_of_disruption.save"))
        .ability(Some(crate::core::Ability::Wis))
        .kind(RollKind::Save)
        .modifier(MACE_SAVE_BONUS)
        .dc(MACE_SAVE_DC)
        .roll(host);
    let crumbles = !roll.succeeded();
    let key = if crumbles { "crumbles" } else { "resists" };
    let detail = Label::tr_args(
        format!("item.dndclasses.mace_of_disruption.{key}"),
        vec![Label::literal(name.plain())],
    );
    crate::d20::hud::show(host, player, &roll, detail);
    !crumbles
}

fn roll() -> f32 {
    (fresh_uuid() % 1_000_000) as f32 / 1_000_000.0
}

/// A player's melee blow on `target` (from `attack_entity`): the Heart's ignition, Frostbrand's
/// chill and the Mace's bonus against undead (Java `modifyDealtDamage`). Returns flat damage to
/// add to the hit.
pub fn melee_blow(host: &mut dyn ServerHost, player: PlayerRef, target: i32) -> f32 {
    let me = player.entity().id() as i32;
    let Some(target_ref) = host.entity(target as u32) else {
        return 0.0;
    };
    let Some(living) = host.living(target_ref) else {
        return 0.0;
    };
    let mut bonus = 0.0;
    if has(me, HEART_OF_THE_FURNACE) {
        target_ref.set_remaining_fire_ticks(host, HEART_IGNITE_SECONDS * 20);
    }
    if has(me, MACE_OF_DISRUPTION)
        && let Some(kind) = target_ref.kind(host).map(|k| k.id(host))
        && host.entity_type_in_tag(&kind, "minecraft:undead")
    {
        bonus += MACE_UNDEAD_BONUS;
        let health = living.health(host).unwrap_or(0.0);
        if health <= MACE_DISRUPT_HEALTH {
            let name = Text::literal(target_ref.name(host).unwrap_or_default());
            let crumbles = !mace_save(host, player, target_ref, name);
            if crumbles {
                let absorption = living.absorption(host).unwrap_or(0.0);
                bonus = bonus.max((health + absorption) * 10.0 + 100.0);
                attunement::play(
                    host,
                    player,
                    "minecraft:entity.zombie_villager.cure",
                    0.8,
                    1.6,
                );
            }
        }
    }
    if has(me, FROSTBRAND) {
        if let Some(slow) = host.effect_key("minecraft:slowness") {
            living.add_effect(
                host,
                &ActiveEffect::new(
                    slow,
                    FROSTBRAND_SLOW_TICKS,
                    FROSTBRAND_SLOW_AMPLIFIER,
                    false,
                    true,
                    true,
                ),
            );
        }
        if roll() < FROSTBRAND_FREEZE_CHANCE
            && let Some(freeze) = host.effect_key("dndclasses:freeze")
        {
            living.add_effect(
                host,
                &ActiveEffect::new(freeze, FROSTBRAND_FREEZE_TICKS, 0, false, true, true),
            );
            if let (Some(level), Some(at)) = (target_ref.level(host), target_ref.position(host)) {
                level.play_sound(
                    host,
                    "minecraft:block.glass.break",
                    at,
                    mod_api::SoundSource::Players,
                    0.8,
                    1.6,
                );
            }
        }
    }
    bonus
}

/// Victim-side immunities and reductions, for `living_incoming_damage` (Java
/// `BossItems.immune` and the Wyvern-Scale Cloak). None cancels the hit; Some is the multiplier.
pub fn incoming(entity: i32, damage_type: &str) -> Option<f32> {
    match damage_type {
        "minecraft:lightning_bolt" if has(entity, STORM_CHASER_BOOTS) => None,
        "dndclasses:frost_breath" if has(entity, FROSTBRAND) => None,
        "minecraft:fall" | "minecraft:stalagmite" if has(entity, WYVERN_SCALE_CLOAK) => {
            Some(CLOAK_FALL_MULTIPLIER)
        }
        t if crate::items::armor::is_fire(t) && has(entity, RED_DRAGON_SCALE_MAIL) => {
            Some(super::wondrous::scale_mail::FIRE_MULTIPLIER)
        }
        _ => Some(1.0),
    }
}

/// `mob_effect_applicable`: Frostbrand wards off Freeze, the Eye of the Tyrant Anti-Magic (Java
/// `BossItems.blocksEffect`).
pub fn effect_applicable(
    host: &mut dyn ServerHost,
    entity: mod_api::LivingRef,
    effect: mod_api::EffectKey,
) -> Option<EffectApplicable> {
    let id = entity.entity().id() as i32;
    let blocked = (has(id, FROSTBRAND) && host.effect_key("dndclasses:freeze") == Some(effect))
        || (has(id, EYE_OF_THE_TYRANT) && host.effect_key("dndclasses:anti_magic") == Some(effect));
    blocked.then_some(EffectApplicable::Deny)
}

pub fn forget(host: &mut dyn ServerHost, player: PlayerRef) {
    reveal(host, player);
    with(|s| {
        s.active.remove(&(player.entity().id() as i32));
        s.periapt.remove(&player.uuid());
        s.heart_wet.remove(&player.uuid());
        s.ring_still.remove(&player.uuid());
    });
    super::wondrous::scale_mail::forget(player.uuid());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_in_place_where_they_belong() {
        assert!(in_place(3, 3, MagicKind::Weapon));
        assert!(!in_place(4, 3, MagicKind::Weapon));
        assert!(in_place(37, 0, MagicKind::Armor));
        assert!(!in_place(40, 0, MagicKind::Armor));
        assert!(in_place(20, 0, MagicKind::Wondrous));
    }

    #[test]
    fn incoming_damage_rules() {
        with(|s| {
            s.active.insert(
                -7,
                [WYVERN_SCALE_CLOAK, STORM_CHASER_BOOTS]
                    .into_iter()
                    .collect(),
            )
        });
        assert_eq!(incoming(-7, "minecraft:lightning_bolt"), None);
        assert_eq!(incoming(-7, "minecraft:fall"), Some(0.5));
        assert_eq!(incoming(-8, "minecraft:fall"), Some(1.0));
        with(|s| s.active.remove(&-7));
    }
}
