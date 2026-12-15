//! Item stack helpers shared by the items, enchantments and magic modules: item ids, enchantment
//! levels and the mod's custom-data sub-compound (1.19.4 kept these in the stack NBT; 26.3 keeps
//! them in components).

use mod_api::{Compound, Host, ItemStack, Tag};

/// The stack's item id, `dndclasses:rogue_helmet`.
pub fn item_id(host: &dyn Host, stack: &ItemStack) -> String {
    stack.item().id(host)
}

/// Whether the stack is the item `id`.
pub fn is(host: &dyn Host, stack: &ItemStack, id: &str) -> bool {
    item_id(host, stack) == id
}

pub fn component<'a>(stack: &'a ItemStack, id: &str) -> Option<&'a Tag> {
    stack.components()?.as_nbt().get(&id.into())
}

/// The level of enchantment `id` (`dndclasses:lunge`) in the stack's own `minecraft:enchantments`
/// component, 0 when it has none. Accepts both the flat 26.3 form (`{"<id>": lvl}`) and the older
/// `{levels: {...}}` wrapper.
pub fn enchantment_level(stack: &ItemStack, id: &str) -> u32 {
    let Some(Tag::Compound(map)) = component(stack, "minecraft:enchantments") else {
        return 0;
    };
    let map = match map.get(&"levels".into()) {
        Some(Tag::Compound(levels)) => levels,
        _ => map,
    };
    match map.get(&id.into()) {
        Some(tag) => tag_int(tag).map_or(0, |v| v.max(0) as u32),
        None => 0,
    }
}

/// An integer of any width.
pub fn tag_int(tag: &Tag) -> Option<i32> {
    match tag {
        Tag::Byte(v) => Some(i32::from(*v)),
        Tag::Short(v) => Some(i32::from(*v)),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

/// The stack's `minecraft:custom_data` compound, empty when it has none.
pub fn custom_data(stack: &ItemStack) -> Compound {
    match component(stack, "minecraft:custom_data") {
        Some(Tag::Compound(c)) => c.clone(),
        _ => Compound::new(),
    }
}

/// Replaces the stack's `minecraft:custom_data`; an empty compound removes it.
pub fn set_custom_data(stack: &mut ItemStack, data: Compound) {
    let mut patch = Compound::new();
    if data.is_empty() {
        patch.insert(
            "!minecraft:custom_data".into(),
            Tag::Compound(Compound::new()),
        );
    } else {
        patch.insert("minecraft:custom_data".into(), Tag::Compound(data));
    }
    let _ = stack.apply_components(&patch);
}

/// The sub-compound `key` of the stack's custom data, if present.
pub fn sub_data(stack: &ItemStack, key: &str) -> Option<Compound> {
    match custom_data(stack).get(&key.into()) {
        Some(Tag::Compound(c)) => Some(c.clone()),
        _ => None,
    }
}

/// Rewrites the sub-compound `key` of the stack's custom data with `edit`.
pub fn edit_sub_data(stack: &mut ItemStack, key: &str, edit: impl FnOnce(&mut Compound)) {
    let mut data = custom_data(stack);
    let mut sub = match data.get(&key.into()) {
        Some(Tag::Compound(c)) => c.clone(),
        _ => Compound::new(),
    };
    edit(&mut sub);
    if sub.is_empty() {
        data.remove(&key.into());
    } else {
        data.insert(key.into(), Tag::Compound(sub));
    }
    set_custom_data(stack, data);
}

/// Reads a boolean the way Java's `NbtCompound.getBoolean` does (a non-zero byte).
pub fn get_bool(data: &Compound, key: &str) -> Option<bool> {
    data.get(&key.into()).and_then(tag_int).map(|v| v != 0)
}

pub fn put_bool(data: &mut Compound, key: &str, value: bool) {
    data.insert(key.into(), Tag::Byte(i8::from(value)));
}

pub fn get_long(data: &Compound, key: &str) -> Option<i64> {
    match data.get(&key.into()) {
        Some(Tag::Long(v)) => Some(*v),
        Some(other) => tag_int(other).map(i64::from),
        None => None,
    }
}

pub fn put_long(data: &mut Compound, key: &str, value: i64) {
    data.insert(key.into(), Tag::Long(value));
}

pub fn get_int(data: &Compound, key: &str) -> Option<i32> {
    data.get(&key.into()).and_then(tag_int)
}

pub fn put_int(data: &mut Compound, key: &str, value: i32) {
    data.insert(key.into(), Tag::Int(value));
}

pub fn get_string(data: &Compound, key: &str) -> Option<String> {
    match data.get(&key.into()) {
        Some(Tag::String(s)) => Some(s.to_string_lossy()),
        _ => None,
    }
}

pub fn put_string(data: &mut Compound, key: &str, value: &str) {
    data.insert(key.into(), Tag::String(value.into()));
}

/// A UUID as Java's `NbtCompound.putUuid` stores it: an int array of four.
pub fn get_uuid(data: &Compound, key: &str) -> Option<u128> {
    match data.get(&key.into()) {
        Some(Tag::IntArray(v)) if v.len() == 4 => Some(
            v.iter()
                .fold(0u128, |acc, part| (acc << 32) | u128::from(*part as u32)),
        ),
        _ => None,
    }
}

pub fn put_uuid(data: &mut Compound, key: &str, value: u128) {
    let parts = (0..4)
        .rev()
        .map(|i| (value >> (32 * i)) as u32 as i32)
        .collect();
    data.insert(key.into(), Tag::IntArray(parts));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_round_trips_as_four_ints() {
        let mut data = Compound::new();
        let id = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210u128;
        put_uuid(&mut data, "u", id);
        assert_eq!(get_uuid(&data, "u"), Some(id));
        match data.get(&"u".into()) {
            Some(Tag::IntArray(v)) => assert_eq!(v[0], 0x0123_4567),
            _ => panic!("not an int array"),
        }
    }
}
