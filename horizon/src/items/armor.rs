//! Armor set bonuses: the 14 class sets and 5 racial sets (Java `Items/*ArmorItem`,
//! `Items/racial/*ArmorItem`, `Items/lib/SetBonusArmor`, `FAArmorEffectHandler`, `RacialGear`).
//!
//! The pieces themselves (armor, toughness, knockback resistance, speed, luck, durability,
//! repair item) are item components in the assets agent's declarations. Here: the full-set
//! effects, refreshed each player tick; the class and race boosts; the racial bonuses that aren't
//! effects (Draconic Scale's element immunity, Infernal Regalia's rebuke cooldown); and the
//! "Made for ..." tooltip line.

use mod_api::{
    ActiveEffect, EquipmentSlot, Holder, ItemPart, PlayerRef, ServerHost, Text, TooltipEvent,
};

use super::gear::{self, Ancestry, GearState};
use super::stack;
use crate::core::{CHARACTER, DndClass, DndRace};

/// A status effect a set grants (Java `StatusEffectInstance`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eff {
    pub effect: &'static str,
    pub duration: i32,
    pub amplifier: i32,
    /// Particles show (Java `showParticles`); the icon follows it, as in the 5-argument constructor.
    pub visible: bool,
}

const fn eff(effect: &'static str, duration: i32) -> Eff {
    Eff {
        effect,
        duration,
        amplifier: 0,
        visible: true,
    }
}

const JUMP: Eff = eff("minecraft:jump_boost", 239);

/// A full-set condition (Java `getFullSetEffects(PlayerEntity)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Condition {
    Always,
    /// Health below this fraction of max health (Orcish Warplate's `BLOODIED`).
    BelowHealth(f32),
}

#[derive(Debug, PartialEq)]
pub struct ArmorSet {
    /// Item id prefix: `dndclasses:<id>_helmet` and so on.
    pub id: &'static str,
    pub full_set: &'static [Eff],
    pub condition: Condition,
    pub classes: &'static [DndClass],
    pub class_effects: &'static [Eff],
    pub races: &'static [DndRace],
    pub race_effects: &'static [Eff],
}

const fn class_set(
    id: &'static str,
    classes: &'static [DndClass],
    class_effects: &'static [Eff],
) -> ArmorSet {
    ArmorSet {
        id,
        full_set: &[JUMP],
        condition: Condition::Always,
        classes,
        class_effects,
        races: &[],
        race_effects: &[],
    }
}

const fn racial_set(
    id: &'static str,
    full_set: &'static [Eff],
    race: &'static [DndRace],
    race_effects: &'static [Eff],
) -> ArmorSet {
    ArmorSet {
        id,
        full_set,
        condition: Condition::Always,
        classes: &[],
        class_effects: &[],
        races: race,
        race_effects,
    }
}

use DndClass as C;

pub static SETS: &[ArmorSet] = &[
    // The Thief set's items are named rogue_*.
    class_set("rogue", &[C::Rogue], &[eff("minecraft:speed", 239)]),
    class_set(
        "assassin",
        &[C::Ranger],
        &[eff("minecraft:night_vision", 239)],
    ),
    class_set(
        "wizard",
        &[C::Wizard],
        &[eff("minecraft:fire_resistance", 239)],
    ),
    class_set("cleric", &[C::Cleric], &[eff("minecraft:resistance", 239)]),
    class_set(
        "blood_hunter",
        &[C::BloodHunter],
        &[eff("minecraft:strength", 239)],
    ),
    class_set(
        "golden_horns",
        &[C::Barbarian, C::Bard],
        &[eff("minecraft:strength", 239)],
    ),
    class_set(
        "holy_armor",
        &[C::Paladin],
        &[eff("minecraft:fire_resistance", 239)],
    ),
    class_set("knight", &[C::Fighter], &[eff("minecraft:resistance", 239)]),
    class_set(
        "warrior",
        &[C::Barbarian, C::Fighter],
        &[eff("minecraft:haste", 239)],
    ),
    ArmorSet {
        id: "prismarine",
        full_set: &[Eff {
            effect: "minecraft:water_breathing",
            duration: 200,
            amplifier: 0,
            visible: false,
        }],
        condition: Condition::Always,
        classes: &[C::Druid],
        class_effects: &[eff("minecraft:dolphins_grace", 239)],
        races: &[],
        race_effects: &[],
    },
    class_set("wooden", &[C::Druid], &[eff("minecraft:haste", 239)]),
    class_set(
        "robe",
        &[C::Monk, C::Alchemist],
        &[eff("minecraft:speed", 239)],
    ),
    class_set("steampunk", &[C::Artificer], &[eff("minecraft:haste", 239)]),
    class_set(
        "wither",
        &[C::Warlock, C::Necromancer],
        &[eff("minecraft:strength", 239)],
    ),
    racial_set(
        "elven_chain",
        &[eff("minecraft:speed", 239)],
        &[DndRace::Elf],
        &[],
    ),
    racial_set(
        "dwarven_plate",
        &[eff("minecraft:resistance", 239)],
        &[DndRace::Dwarf],
        &[eff("minecraft:haste", 239)],
    ),
    ArmorSet {
        id: "orcish_warplate",
        // BLOODIED_TICKS 60: wears off about 3 s after the wearer heals above half.
        full_set: &[eff("minecraft:strength", 60)],
        condition: Condition::BelowHealth(0.5),
        classes: &[],
        class_effects: &[],
        races: &[DndRace::HalfOrc],
        race_effects: &[eff("minecraft:resistance", 239)],
    },
    racial_set(
        "draconic_scale",
        &[eff("minecraft:fire_resistance", 239)],
        &[DndRace::Dragonborn],
        &[],
    ),
    racial_set(
        "infernal_regalia",
        &[eff("minecraft:fire_resistance", 239)],
        &[DndRace::Tiefling],
        &[],
    ),
];

/// Hellish Rebuke's cooldown for a Tiefling in the full Infernal Regalia.
pub const REBUKE_COOLDOWN_MULTIPLIER: f32 = 0.5;

pub const PIECES: [(&str, EquipmentSlot); 4] = [
    ("helmet", EquipmentSlot::Head),
    ("chestplate", EquipmentSlot::Chest),
    ("leggings", EquipmentSlot::Legs),
    ("boots", EquipmentSlot::Feet),
];

/// The set an item id belongs to, `dndclasses:wizard_boots` -> the Wizard set.
pub fn set_of(item_id: &str) -> Option<&'static ArmorSet> {
    let path = item_id.strip_prefix("dndclasses:")?;
    let (prefix, piece) = path.rsplit_once('_')?;
    if !PIECES.iter().any(|(p, _)| *p == piece) {
        return None;
    }
    SETS.iter().find(|s| s.id == prefix)
}

/// The set of which all four pieces are worn (Java `FAArmorEffectHandler.getFullSet`).
pub fn full_set(ids: [&str; 4]) -> Option<&'static ArmorSet> {
    let set = set_of(ids[0])?;
    ids.iter()
        .zip(PIECES)
        .all(|(id, (piece, _))| *id == format!("dndclasses:{}_{piece}", set.id))
        .then_some(set)
}

/// The effects to give a wearer, each with its final amplifier (Java `applyFullSetEffects`).
pub fn effects_for(
    set: &ArmorSet,
    class: DndClass,
    race: DndRace,
    health: f32,
    max_health: f32,
) -> Vec<Eff> {
    let class_match = set.classes.contains(&class);
    let boost = i32::from(class_match);
    let mut out = Vec::new();
    let condition = match set.condition {
        Condition::Always => true,
        Condition::BelowHealth(fraction) => health < max_health * fraction,
    };
    if condition {
        out.extend(set.full_set.iter().map(|e| Eff {
            amplifier: e.amplifier + boost,
            ..*e
        }));
    }
    if class_match {
        out.extend_from_slice(set.class_effects);
    }
    if !set.races.is_empty() && set.races.contains(&race) {
        out.extend_from_slice(set.race_effects);
    }
    out
}

/// Java `FAArmorEffectHandler.apply`: refresh once the effect has run 18 ticks, or replace a
/// weaker one.
pub fn needs_refresh(existing: Option<(i32, i32)>, e: &Eff) -> bool {
    match existing {
        None => true,
        Some((duration, amplifier)) => duration < e.duration - 18 || amplifier < e.amplifier,
    }
}

/// The wearer's race for racial gear (Java `RaceLifecycle.activeRaceOf`, which honours the
/// `dndRaces` game rule).
fn active_race(host: &mut dyn ServerHost, player: PlayerRef) -> DndRace {
    crate::systems::lifecycle::active_race_of(host, player)
}

/// The Dragonborn's ancestry (Java `RaceLifecycle.ancestryOf`).
fn ancestry(host: &mut dyn ServerHost, player: PlayerRef) -> Ancestry {
    use crate::systems::class_info::DragonAncestry as D;
    match crate::systems::lifecycle::ancestry_of(host, player.uuid()) {
        D::Ember => Ancestry::Ember,
        D::Frost => Ancestry::Frost,
        D::Storm => Ancestry::Storm,
        D::None => Ancestry::None,
    }
}

/// The server player tick: applies the worn set's effects and refreshes the gear cache.
pub fn tick_player(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    let mut ids: [String; 4] = Default::default();
    for (i, (_, slot)) in PIECES.iter().enumerate() {
        if let Some(stack) = living.equipment(host, *slot) {
            ids[i] = stack::item_id(host, &stack);
        }
    }
    let feet = living.equipment(host, EquipmentSlot::Feet);
    let featherfall = feet.as_ref().map_or(0, |s| {
        stack::enchantment_level(s, crate::enchantments::FEATHERFALL).min(3)
    });
    let invulnerable = host
        .effect_key(crate::enchantments::INVULNERABILITY_EFFECT)
        .is_some_and(|key| living.effect(host, key).is_some());

    let set = full_set([&ids[0], &ids[1], &ids[2], &ids[3]]);
    let class = CHARACTER
        .get(host, Holder::Player(player.uuid()))
        .map(|c| c.class)
        .unwrap_or_default();
    let race = active_race(host, player);
    let kin = set.is_some_and(|s| s.races.contains(&race));
    gear::update(
        player.entity().id() as i32,
        GearState {
            uuid: player.uuid(),
            full_set: set,
            kin,
            ancestry: if kin {
                ancestry(host, player)
            } else {
                Ancestry::None
            },
            featherfall,
            invulnerable,
        },
    );

    let Some(set) = set else { return };
    if !super::config::apply_armor_effects(host) {
        return;
    }
    let health = living.health(host).unwrap_or(0.0);
    let max_health = living.max_health(host).unwrap_or(20.0);
    for e in effects_for(set, class, race, health, max_health) {
        let Some(key) = host.effect_key(e.effect) else {
            continue;
        };
        let existing = living.effect(host, key).map(|a| (a.duration, a.amplifier));
        if needs_refresh(existing, &e) {
            living.add_effect(
                host,
                &ActiveEffect::new(key, e.duration, e.amplifier, false, e.visible, e.visible),
            );
        }
    }
}

/// Vanilla's `#minecraft:is_fire`, `#is_freezing` and `#is_lightning` damage types, with the
/// mod's additions from `data/minecraft/tags/damage_type`.
// TODO(horizon-api): no damage-type tag query on LevelRandomHost; these lists mirror the tags.
const IS_FIRE: &[&str] = &[
    "minecraft:in_fire",
    "minecraft:campfire",
    "minecraft:on_fire",
    "minecraft:lava",
    "minecraft:hot_floor",
    "minecraft:unattributed_fireball",
    "minecraft:fireball",
    "dndclasses:dragonborn_fire",
    "dndclasses:hellish_rebuke",
    "dndclasses:ancient_fire_breath",
];
/// Whether `damage_type` is in `#minecraft:is_fire` (see the list above).
pub fn is_fire(damage_type: &str) -> bool {
    IS_FIRE.contains(&damage_type)
}

const IS_FREEZING: &[&str] = &["minecraft:freeze", "dndclasses:frost_breath"];
const IS_LIGHTNING: &[&str] = &[
    "minecraft:lightning_bolt",
    "dndclasses:dragonborn_lightning",
];

/// Draconic Scale: whether a Dragonborn wearer of the full set is immune to `damage_type`
/// (Java `RacialGear.immuneTo`).
pub fn immune_to(state: &GearState, damage_type: &str) -> bool {
    if !state.kin || state.full_set.is_none_or(|s| s.id != "draconic_scale") {
        return false;
    }
    match state.ancestry {
        Ancestry::Ember => IS_FIRE.contains(&damage_type),
        Ancestry::Frost => IS_FREEZING.contains(&damage_type),
        Ancestry::Storm => IS_LIGHTNING.contains(&damage_type),
        Ancestry::None => false,
    }
}

/// Draconic Scale: a Frost Dragonborn in the full set can't be given the Freeze effect (Java
/// `RacialGear.blocksEffect`).
pub fn blocks_freeze(entity: i32) -> bool {
    gear::get(entity).is_some_and(|s| {
        s.kin
            && s.ancestry == Ancestry::Frost
            && s.full_set.is_some_and(|set| set.id == "draconic_scale")
    })
}

/// The gold "Made for Elves" tooltip line of racial gear (Java `ArmorTooltips.appendRaces`).
pub fn made_for_line(races: &[DndRace]) -> Option<Text> {
    let mut list: Option<Text> = None;
    for race in races {
        let name = Text::translate(
            format!("tooltip.dndclasses.racial_gear.race.{}", race.id()),
            vec![],
        );
        list = Some(match list {
            None => name,
            Some(prev) => prev
                .append(Text::translate(
                    "tooltip.dndclasses.racial_gear.and",
                    vec![],
                ))
                .append(name),
        });
    }
    Some(super::colored(
        Text::translate("tooltip.dndclasses.racial_gear.made_for", vec![list?]),
        "gold",
    ))
}

/// The sets drawn by GeckoLib (Java `FAArmorItem`), whose tooltips have no description.
const GECKO_SETS: &[&str] = &[
    "rogue",
    "wizard",
    "cleric",
    "knight",
    "golden_horns",
    "assassin",
    "blood_hunter",
];

/// Each `DndArmorItem` piece (Java `DndArmorItem.appendTooltip`): the "Made for" line of racial gear, then the
/// description when the config shows them.
pub struct ArmorTooltipPart {
    pub races: &'static [DndRace],
    /// `item.dndclasses.<set>_<piece>`.
    pub translation_key: String,
}

#[mod_api::horizon_part]
impl ItemPart for ArmorTooltipPart {
    fn tooltip(&self, host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if let Some(line) = made_for_line(self.races) {
            event.lines.push((line, u32::MAX));
        }
        super::config::append_description(host, &self.translation_key, event.lines);
    }
}

/// Attaches the armor tooltips.
pub fn register(r: &mut dyn mod_api::Registrar) {
    for set in SETS.iter().filter(|s| !GECKO_SETS.contains(&s.id)) {
        for (piece, _) in PIECES {
            let key = r.item_key(&format!("dndclasses:{}_{piece}", set.id));
            r.item_part(
                key,
                ArmorTooltipPart {
                    races: set.races,
                    translation_key: format!("item.dndclasses.{}_{piece}", set.id),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wizard() -> [&'static str; 4] {
        [
            "dndclasses:wizard_helmet",
            "dndclasses:wizard_chestplate",
            "dndclasses:wizard_leggings",
            "dndclasses:wizard_boots",
        ]
    }

    #[test]
    fn full_set_needs_all_four_pieces_of_one_set() {
        assert_eq!(full_set(wizard()).map(|s| s.id), Some("wizard"));
        let mut mixed = wizard();
        mixed[3] = "dndclasses:cleric_boots";
        assert!(full_set(mixed).is_none());
        let mut bare = wizard();
        bare[0] = "";
        assert!(full_set(bare).is_none());
        assert_eq!(
            set_of("dndclasses:blood_hunter_leggings").map(|s| s.id),
            Some("blood_hunter")
        );
        assert!(set_of("dndclasses:wizard_staff").is_none());
    }

    #[test]
    fn matching_class_boosts_the_set_effect_and_adds_its_own() {
        let set = full_set(wizard()).unwrap();
        let anyone = effects_for(set, DndClass::Fighter, DndRace::Human, 20.0, 20.0);
        assert_eq!(
            anyone,
            vec![Eff {
                effect: "minecraft:jump_boost",
                duration: 239,
                amplifier: 0,
                visible: true
            }]
        );
        let wizard = effects_for(set, DndClass::Wizard, DndRace::Human, 20.0, 20.0);
        assert_eq!(wizard.len(), 2);
        assert_eq!(wizard[0].amplifier, 1);
        assert_eq!(wizard[1].effect, "minecraft:fire_resistance");
    }

    #[test]
    fn race_adds_its_bonus_without_raising_the_set_effect() {
        let plate = SETS.iter().find(|s| s.id == "dwarven_plate").unwrap();
        let dwarf = effects_for(plate, DndClass::Fighter, DndRace::Dwarf, 20.0, 20.0);
        assert_eq!(
            dwarf
                .iter()
                .map(|e| (e.effect, e.amplifier))
                .collect::<Vec<_>>(),
            vec![("minecraft:resistance", 0), ("minecraft:haste", 0)]
        );
    }

    #[test]
    fn warplate_strength_only_when_bloodied() {
        let plate = SETS.iter().find(|s| s.id == "orcish_warplate").unwrap();
        assert!(effects_for(plate, DndClass::None, DndRace::Human, 10.0, 20.0).is_empty());
        let low = effects_for(plate, DndClass::None, DndRace::Human, 9.5, 20.0);
        assert_eq!(low[0].effect, "minecraft:strength");
        assert_eq!(low[0].duration, 60);
    }

    #[test]
    fn effect_refreshes_after_eighteen_ticks_or_when_stronger() {
        let e = eff("minecraft:jump_boost", 239);
        assert!(needs_refresh(None, &e));
        assert!(!needs_refresh(Some((221, 0)), &e));
        assert!(needs_refresh(Some((220, 0)), &e));
        assert!(needs_refresh(Some((239, 0)), &Eff { amplifier: 1, ..e }));
    }

    #[test]
    fn draconic_scale_immunity_follows_ancestry() {
        let set = SETS.iter().find(|s| s.id == "draconic_scale").unwrap();
        let state = GearState {
            full_set: Some(set),
            kin: true,
            ancestry: Ancestry::Frost,
            ..Default::default()
        };
        assert!(immune_to(&state, "minecraft:freeze"));
        assert!(!immune_to(&state, "minecraft:lava"));
        let not_kin = GearState {
            kin: false,
            ..state
        };
        assert!(!immune_to(&not_kin, "minecraft:freeze"));
    }
}
