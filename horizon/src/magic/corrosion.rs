//! Rust (Java `magic/Corrosion`): what a Rust Monster does to metal gear. A stack in
//! `#dndclasses:corrodible` carries a corrosion level (`dndCorrosion`, 0-3). Each level costs
//! armour -1 armor in its slot, and weapons and tools -1 attack damage in the main hand. Every step
//! also eats 15% of the item's max durability, and a step past 3 crumbles it.
//!
//! +N gear loses its +N first, one per step. Attuned items are immune. Repairing or combining on
//! an anvil clears it (`anvil_update`); a grindstone doesn't.

use mod_api::{
    AttributeModifier, AttributeOperation, EntityRef, EquipmentSlot, EquipmentSlotGroup, Host,
    Identifier, ItemAttributeModifiers, ItemStack, LivingRef, ServerHost, SoundSource, Text,
};

use super::data;
use crate::items::colored;
use crate::items::stack::{custom_data, get_int, set_custom_data};

pub const KEY: &str = "dndCorrosion";
pub const MAX_LEVEL: i32 = 3;
pub const DURABILITY_SHARE: f32 = 0.15;
/// Gear that rusts: iron, chain and gold, and the mod's metal sets.
pub const CORRODIBLE: &str = "dndclasses:corrodible";
/// What a rust monster eats off the floor: corrodible gear plus ingots, nuggets and raw ore.
pub const RUST_MONSTER_FOOD: &str = "dndclasses:rust_monster_food";

/// What one corrosion step did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Immune,
    PlusLost,
    Corroded,
    Crumbled,
}

pub fn level(stack: &ItemStack) -> i32 {
    get_int(&custom_data(stack), KEY)
        .unwrap_or(0)
        .clamp(0, MAX_LEVEL)
}

pub fn set_level(stack: &mut ItemStack, level: i32) {
    let mut c = custom_data(stack);
    if level <= 0 {
        c.remove(&KEY.into());
    } else {
        c.insert(KEY.into(), mod_api::Tag::Int(level.min(MAX_LEVEL)));
    }
    set_custom_data(stack, c);
}

/// Removes the rust (an anvil repair).
pub fn clear(stack: &mut ItemStack) {
    if level(stack) > 0 {
        set_level(stack, 0);
    }
}

pub fn in_tag(host: &dyn Host, stack: &ItemStack, tag: &str) -> bool {
    let Ok(id) = Identifier::parse(tag) else {
        return false;
    };
    let tags = host.tags();
    tags.key(&id)
        .and_then(|key| tags.is_in_tag(stack.item(), key))
        .unwrap_or(false)
}

/// Whether the stack is metal a Rust Monster can corrode: in the tag and not attuned.
pub fn can_corrode(host: &dyn Host, stack: Option<&ItemStack>) -> bool {
    stack.is_some_and(|s| in_tag(host, s, CORRODIBLE) && data::attuned_to(s).is_none())
}

/// The durability one step costs: 15% of the max, at least 1.
pub fn durability_cost(max_damage: u32) -> u32 {
    ((max_damage as f32 * DURABILITY_SHARE).round() as u32).max(1)
}

fn tell(host: &mut dyn ServerHost, holder: EntityRef, text: Text) {
    if let Some(player) = holder.known_uuid(host).and_then(|u| host.player(u)) {
        let _ = player.action_bar(host, colored(text, "gold"));
    }
}

fn grind(host: &mut dyn ServerHost, holder: EntityRef, pitch: f32) {
    if let (Some(level), Some(at)) = (holder.level(host), holder.position(host)) {
        level.play_sound(
            host,
            "minecraft:block.grindstone.use",
            at,
            SoundSource::Hostile,
            0.6,
            pitch,
        );
    }
}

/// One step of rust on what `holder` wears or holds in `slot`: +N first, then a corrosion
/// level, then it crumbles (Java `Corrosion.corrode`).
pub fn corrode(host: &mut dyn ServerHost, holder: EntityRef, slot: EquipmentSlot) -> Outcome {
    let living = LivingRef::new(holder);
    let Some(mut stack) = living.equipment(host, slot) else {
        return Outcome::Immune;
    };
    if !can_corrode(host, Some(&stack)) {
        return Outcome::Immune;
    }
    let name = stack.display_name_plain(host).unwrap_or_default();
    let who = holder.name(host).unwrap_or_default();
    let plus = data::plus(&stack);
    if plus > 0 {
        data::set_plus(&mut stack, plus - 1);
        let _ = living.set_equipment(host, slot, Some(stack));
        log::info!("[Rust] eats the +{plus} on {name} ({who})");
        tell(
            host,
            holder,
            Text::translate("rust.dndclasses.plus_lost", vec![Text::literal(name)]),
        );
        grind(host, holder, 1.4);
        return Outcome::PlusLost;
    }
    let level = level(&stack);
    let max = host.max_damage(stack.item()).unwrap_or(0);
    let worn_through = max > 0 && stack.damage() + durability_cost(max) >= max;
    if level >= MAX_LEVEL || worn_through {
        log::info!("[Rust] {name} crumbles ({who})");
        tell(
            host,
            holder,
            Text::translate("rust.dndclasses.crumbles", vec![Text::literal(name)]),
        );
        // TODO(horizon-api): no `sendEquipmentBreakStatus`; the grindstone and item-break sounds
        // stand in for the break particles.
        if let (Some(lvl), Some(at)) = (holder.level(host), holder.position(host)) {
            lvl.play_sound(
                host,
                "minecraft:entity.item.break",
                at,
                SoundSource::Players,
                0.8,
                0.8,
            );
        }
        let _ = living.set_equipment(host, slot, stack.shrink(1));
        return Outcome::Crumbled;
    }
    set_level(&mut stack, level + 1);
    if max > 0 {
        let damage = stack.damage() + durability_cost(max);
        stack.set_damage(damage);
    }
    let _ = living.set_equipment(host, slot, Some(stack));
    log::info!("[Rust] corrodes {name} ({}/{MAX_LEVEL})", level + 1);
    let args = vec![
        Text::literal(name),
        Text::literal((level + 1).to_string()),
        Text::literal(MAX_LEVEL.to_string()),
    ];
    tell(
        host,
        holder,
        Text::translate("rust.dndclasses.corrodes", args),
    );
    grind(host, holder, 0.7);
    Outcome::Corroded
}

/// The gold "Corroded (2/3): -2 armor" tooltip line, or None for clean gear.
pub fn tooltip_line(stack: &ItemStack, armor: bool, weapon: bool) -> Option<Text> {
    let level = level(stack);
    if level <= 0 {
        return None;
    }
    let key = if armor {
        "tooltip.dndclasses.corroded.armor"
    } else if weapon {
        "tooltip.dndclasses.corroded.damage"
    } else {
        "tooltip.dndclasses.corroded"
    };
    let args = vec![
        Text::literal(level.to_string()),
        Text::literal(MAX_LEVEL.to_string()),
    ];
    Some(colored(Text::translate(key, args), "gold"))
}

/// `item_attribute_modifier`: -level armor in an armour piece's slot, or -level attack damage
/// for a main-hand weapon or tool (inferred from the stack's own modifiers, as for the +N).
pub fn item_attribute_modifier(stack: &ItemStack, modifiers: &mut ItemAttributeModifiers) {
    let level = level(stack);
    if level <= 0 {
        return;
    }
    let id = |path: &str| Identifier::from_parts("dndclasses", path).expect("valid modifier id");
    let attr = |text: &str| Identifier::parse(text).expect("valid attribute id");
    if let Some(slot) = super::gear::armor_slot(modifiers) {
        let name = super::gear::slot_name(slot);
        let m = AttributeModifier::new(
            id(&format!("corrosion_{name}")),
            -f64::from(level),
            AttributeOperation::AddValue,
        );
        modifiers.replace(attr("minecraft:armor"), m, slot);
    } else if super::gear::is_melee(modifiers) {
        let m = AttributeModifier::new(
            id("corrosion_weapon"),
            -f64::from(level),
            AttributeOperation::AddValue,
        );
        modifiers.replace(
            attr("minecraft:attack_damage"),
            m,
            EquipmentSlotGroup::MainHand,
        );
    }
}

/// Repairing or combining corroded gear on an anvil scrapes the rust off; a rename alone doesn't
/// (Java `AnvilScreenHandlerMixin.clearCorrosion`). TODO(horizon-api): no `Item.canRepair`, so a
/// repair is a non-book right input that lowers the damage.
pub fn anvil_update(host: &dyn Host, update: &mut mod_api::item::menu::AnvilUpdate) {
    let (Some(output), Some(right)) = (update.output.as_mut(), update.right.as_ref()) else {
        return;
    };
    let output: &mut ItemStack = output;
    if level(output) <= 0 {
        return;
    }
    let same = right.item() == update.left.item();
    let book = crate::items::stack::is(host, right, "minecraft:enchanted_book");
    if same || (!book && output.damage() < update.left.damage()) {
        clear(output);
    }
}

/// `item_tooltip`: the corrosion line, after the name.
pub fn item_tooltip(host: &dyn Host, stack: &ItemStack, lines: &mut Vec<(Text, u32)>) {
    if level(stack) <= 0 {
        return;
    }
    let id = crate::items::stack::item_id(host, stack);
    let armor = ["_helmet", "_chestplate", "_leggings", "_boots"]
        .iter()
        .any(|t| id.ends_with(t));
    let weapon = ["_sword", "_axe", "_pickaxe", "_shovel", "_hoe"]
        .iter()
        .any(|t| id.ends_with(t));
    if let Some(line) = tooltip_line(stack, armor, weapon) {
        let at = lines.len().min(1);
        lines.insert(at, (line, u32::MAX));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_eats_fifteen_percent() {
        assert_eq!(durability_cost(250), 38);
        assert_eq!(durability_cost(3), 1);
        assert_eq!(durability_cost(0), 1);
    }
}
