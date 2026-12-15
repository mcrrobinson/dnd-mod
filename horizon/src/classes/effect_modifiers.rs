//! The attribute modifiers of the mod's own effects (Java `StatusEffect.addAttributeModifier`):
//! Arcane Armor's `armor_buff`, the drow's `drow_poison` and `frightened`. The pinned SDK refuses
//! `attribute_modifiers` in mob effect declarations, so the effects carry none of their own
//! (`data/dndclasses/effect_modifiers.json` lists them) and they are kept here instead: added
//! when the effect starts, rescaled when its amplifier changes, and taken away the tick it ends
//! (expiry, milk, `/effect clear`, death). They are transient: an entity loaded with the effect
//! gets them again when it joins.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{AttributeOperation, LevelRef, LivingRef, ServerHost};

use super::common;

/// One modifier an effect gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectModifier {
    pub attribute: &'static str,
    /// The modifier id's path under `dndclasses:`.
    pub id: &'static str,
    pub amount: f64,
    pub operation: AttributeOperation,
}

/// An effect and its modifiers.
pub struct EffectModifiers {
    pub effect: &'static str,
    pub modifiers: &'static [EffectModifier],
    /// Vanilla scales a modifier by `amplifier + 1`; Drow Poison keeps its numbers at any level
    /// (Java `adjustModifierAmount` returns the value as it is).
    pub scales: bool,
}

pub const EFFECTS: &[EffectModifiers] = &[
    EffectModifiers {
        effect: super::artificer::ARMOR_BUFF,
        modifiers: &[
            EffectModifier {
                attribute: "minecraft:armor",
                id: "effect.armor_buff.armor",
                amount: 8.0,
                operation: AttributeOperation::AddValue,
            },
            EffectModifier {
                attribute: "minecraft:armor_toughness",
                id: "effect.armor_buff.armor_toughness",
                amount: 4.0,
                operation: AttributeOperation::AddValue,
            },
        ],
        scales: true,
    },
    EffectModifiers {
        effect: "dndclasses:drow_poison",
        modifiers: &[
            EffectModifier {
                attribute: "minecraft:movement_speed",
                id: "effect.drow_poison.movement_speed",
                amount: -0.3,
                operation: AttributeOperation::AddMultipliedTotal,
            },
            EffectModifier {
                attribute: "minecraft:attack_damage",
                id: "effect.drow_poison.attack_damage",
                amount: -4.0,
                operation: AttributeOperation::AddValue,
            },
        ],
        scales: false,
    },
    EffectModifiers {
        effect: "dndclasses:frightened",
        modifiers: &[EffectModifier {
            attribute: "minecraft:attack_damage",
            id: "effect.frightened.attack_damage",
            amount: -0.5,
            operation: AttributeOperation::AddMultipliedTotal,
        }],
        scales: true,
    },
];

/// A modifier's amount at `amplifier`.
pub fn amount(effect: &EffectModifiers, modifier: &EffectModifier, amplifier: i32) -> f64 {
    if effect.scales {
        modifier.amount * f64::from(amplifier.max(0) + 1)
    } else {
        modifier.amount
    }
}

/// An entity with (or lately with) one of the effects: the amplifier each effect's modifiers were
/// last applied at, `None` for none.
#[derive(Clone, Copy, Debug)]
struct Tracked {
    level: LevelRef,
    applied: [Option<i32>; EFFECTS.len()],
}

fn tracked() -> &'static Mutex<HashMap<u32, Tracked>> {
    static T: OnceLock<Mutex<HashMap<u32, Tracked>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

fn is_tracked_effect(effect: &str) -> bool {
    EFFECTS.iter().any(|e| e.effect == effect)
}

/// Brings `living`'s modifiers in line with its effects; whether it still has any of them.
fn reconcile(host: &mut dyn ServerHost, living: LivingRef, applied: &mut [Option<i32>]) -> bool {
    for (i, effect) in EFFECTS.iter().enumerate() {
        let now = common::effect(host, living, effect.effect).map(|e| e.amplifier);
        if now == applied[i] {
            continue;
        }
        for m in effect.modifiers {
            common::keep_modifier(
                host,
                living,
                m.attribute,
                m.id,
                amount(effect, m, now.unwrap_or(0)),
                m.operation,
                now.is_some(),
            );
        }
        applied[i] = now;
    }
    applied.iter().any(Option::is_some)
}

/// Checks the entity `id` now and keeps watching it while it has one of the effects.
fn check(host: &mut dyn ServerHost, id: u32) {
    let Some(entity) = host.entity(id) else {
        return;
    };
    let (Some(living), Some(level)) = (host.living(entity), entity.level(host)) else {
        return;
    };
    let mut entry = tracked()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .copied()
        .unwrap_or(Tracked {
            level,
            applied: [None; EFFECTS.len()],
        });
    entry.level = level;
    let keep = reconcile(host, living, &mut entry.applied);
    let mut map = tracked().lock().unwrap_or_else(|e| e.into_inner());
    if keep {
        map.insert(id, entry);
    } else {
        map.remove(&id);
    }
}

/// `mob_effect_added_detail`: one of the effects started or changed.
pub fn effect_added(host: &mut dyn ServerHost, effect: &str, entity: Option<i32>) {
    if !is_tracked_effect(effect) {
        return;
    }
    if let Some(id) = entity.and_then(|e| u32::try_from(e).ok()) {
        check(host, id);
    }
}

/// `entity_join_level`: an entity loaded with one of the effects gets its modifiers back.
pub fn entity_joined(host: &mut dyn ServerHost, id: u32) {
    check(host, id);
}

/// `level_tick_post`: the watched entities of `level` lose the modifiers of effects that ended.
/// Entities no longer loaded are let go (their transient modifiers went with them).
pub fn level_tick(host: &mut dyn ServerHost, level: LevelRef) {
    let ids: Vec<u32> = {
        let map = tracked().lock().unwrap_or_else(|e| e.into_inner());
        if map.is_empty() {
            return;
        }
        map.iter()
            .filter(|(_, t)| t.level == level)
            .map(|(id, _)| *id)
            .collect()
    };
    for id in ids {
        if host.entity(id).is_none() {
            tracked()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
            continue;
        }
        check(host, id);
    }
}

pub fn server_stopped() {
    tracked().lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table is `data/dndclasses/effect_modifiers.json`, word for word.
    #[test]
    fn table_matches_the_data_file() {
        let json = include_str!("../../data/dndclasses/effect_modifiers.json");
        let compact: String = json.chars().filter(|c| !c.is_whitespace()).collect();
        for effect in EFFECTS {
            assert!(compact.contains(&format!("\"{}\":[", effect.effect)));
            for m in effect.modifiers {
                let op = match m.operation {
                    AttributeOperation::AddValue => "add_value",
                    AttributeOperation::AddMultipliedBase => "add_multiplied_base",
                    AttributeOperation::AddMultipliedTotal => "add_multiplied_total",
                    _ => unreachable!(),
                };
                let entry = format!(
                    "{{\"attribute\":\"{}\",\"id\":\"dndclasses:{}\",\"amount\":{},\"operation\":\"{op}\"}}",
                    m.attribute, m.id, m.amount
                );
                assert!(compact.contains(&entry), "{entry}");
            }
        }
        assert_eq!(compact.matches("\"attribute\"").count(), 5);
    }

    #[test]
    fn amplifier_scales_all_but_drow_poison() {
        let armor = &EFFECTS[0];
        assert_eq!(amount(armor, &armor.modifiers[0], 0), 8.0);
        assert_eq!(amount(armor, &armor.modifiers[0], 1), 16.0);
        let poison = &EFFECTS[1];
        assert_eq!(amount(poison, &poison.modifiers[1], 2), -4.0);
    }
}
