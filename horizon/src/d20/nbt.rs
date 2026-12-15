//! Compound helpers the d20 attachments need beyond `core::nbt` (longs, int arrays, string lists, nested
//! compounds). Kept here so `core/` stays untouched.

use mod_api::{Compound, Tag};

pub use crate::core::nbt::{int, int_or, put_int, put_string, string};

pub fn long(data: &Compound, key: &str) -> Option<i64> {
    match data.get(&key.into()) {
        Some(Tag::Long(v)) => Some(*v),
        Some(Tag::Int(v)) => Some(i64::from(*v)),
        _ => None,
    }
}

pub fn put_long(data: &mut Compound, key: &str, value: i64) {
    data.insert(key.into(), Tag::Long(value));
}

pub fn bool_or(data: &Compound, key: &str, default: bool) -> bool {
    int(data, key).map_or(default, |v| v != 0)
}

pub fn put_bool(data: &mut Compound, key: &str, value: bool) {
    data.insert(key.into(), Tag::Byte(i8::from(value)));
}

pub fn ints(data: &Compound, key: &str) -> Vec<i32> {
    match data.get(&key.into()) {
        Some(Tag::IntArray(v)) => v.clone(),
        _ => Vec::new(),
    }
}

pub fn put_ints(data: &mut Compound, key: &str, value: &[i32]) {
    data.insert(key.into(), Tag::IntArray(value.to_vec()));
}

pub fn strings(data: &Compound, key: &str) -> Vec<String> {
    match data.get(&key.into()) {
        Some(Tag::List(v)) => v
            .iter()
            .filter_map(|t| match t {
                Tag::String(s) => Some(s.to_string_lossy()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn put_strings(data: &mut Compound, key: &str, value: &[String]) {
    data.insert(
        key.into(),
        Tag::List(
            value
                .iter()
                .map(|s| Tag::String(s.as_str().into()))
                .collect(),
        ),
    );
}

pub fn compound<'a>(data: &'a Compound, key: &str) -> Option<&'a Compound> {
    match data.get(&key.into()) {
        Some(Tag::Compound(c)) => Some(c),
        _ => None,
    }
}

pub fn put_compound(data: &mut Compound, key: &str, value: Compound) {
    data.insert(key.into(), Tag::Compound(value));
}

pub fn compounds(data: &Compound, key: &str) -> Vec<Compound> {
    match data.get(&key.into()) {
        Some(Tag::List(v)) => v
            .iter()
            .filter_map(|t| match t {
                Tag::Compound(c) => Some(c.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn put_compounds(data: &mut Compound, key: &str, value: Vec<Compound>) {
    data.insert(
        key.into(),
        Tag::List(value.into_iter().map(Tag::Compound).collect()),
    );
}

/// A UUID as two longs (most, least), as `NbtHelper` would store it as an int array.
pub fn put_uuid(data: &mut Compound, key: &str, uuid: u128) {
    let words = [
        (uuid >> 96) as i32,
        (uuid >> 64) as i32,
        (uuid >> 32) as i32,
        uuid as i32,
    ];
    put_ints(data, key, &words);
}

pub fn uuid(data: &Compound, key: &str) -> Option<u128> {
    let w = ints(data, key);
    if w.len() != 4 {
        return None;
    }
    Some(
        w.iter()
            .fold(0u128, |acc, x| (acc << 32) | u128::from(*x as u32)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_round_trips() {
        let mut c = Compound::new();
        let id = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210u128;
        put_uuid(&mut c, "u", id);
        assert_eq!(uuid(&c, "u"), Some(id));
    }
}
