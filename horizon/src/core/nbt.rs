//! Small helpers for reading and writing attachment compounds.

use mod_api::{Compound, Tag};

pub fn int(data: &Compound, key: &str) -> Option<i32> {
    match data.get(&key.into()) {
        Some(Tag::Int(v)) => Some(*v),
        Some(Tag::Byte(v)) => Some(i32::from(*v)),
        Some(Tag::Short(v)) => Some(i32::from(*v)),
        _ => None,
    }
}

pub fn int_or(data: &Compound, key: &str, default: i32) -> i32 {
    int(data, key).unwrap_or(default)
}

pub fn put_int(data: &mut Compound, key: &str, value: i32) {
    data.insert(key.into(), Tag::Int(value));
}

pub fn string(data: &Compound, key: &str) -> Option<String> {
    match data.get(&key.into()) {
        Some(Tag::String(s)) => Some(s.to_string_lossy()),
        _ => None,
    }
}

pub fn put_string(data: &mut Compound, key: &str, value: &str) {
    data.insert(key.into(), Tag::String(value.into()));
}
