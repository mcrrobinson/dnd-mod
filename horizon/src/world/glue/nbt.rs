//! `gen::canvas::Nbt` ↔ Horizon `Tag`, and piece `PieceData` ↔ saved `Compound`.

use crate::world::layout::canvas::Nbt;
use crate::world::layout::{Field, PieceData};
use mod_api::{Compound, Tag};

pub fn to_tag(nbt: &Nbt) -> Tag {
    match nbt {
        Nbt::Byte(v) => Tag::Byte(*v),
        Nbt::Int(v) => Tag::Int(*v),
        Nbt::Long(v) => Tag::Long(*v),
        Nbt::Float(v) => Tag::Float(v.to_bits()),
        Nbt::Double(v) => Tag::Double(v.to_bits()),
        Nbt::Str(s) => Tag::String(s.as_str().into()),
        Nbt::List(items) => Tag::List(items.iter().map(to_tag).collect()),
        Nbt::IntArray(v) => Tag::IntArray(v.clone()),
        Nbt::Compound(_) => Tag::Compound(to_compound(nbt)),
    }
}

pub fn to_compound(nbt: &Nbt) -> Compound {
    let mut out = Compound::new();
    if let Nbt::Compound(entries) = nbt {
        for (k, v) in entries {
            out.insert(k.as_str().into(), to_tag(v));
        }
    }
    out
}

pub fn write_fields(fields: &PieceData, tag: &mut Compound) {
    for (k, v) in &fields.0 {
        let value = match v {
            Field::Int(i) => Tag::Int(*i),
            Field::Long(l) => Tag::Long(*l),
            Field::Pos(p) => Tag::IntArray(p.to_vec()),
            Field::Str(s) => Tag::String(s.as_str().into()),
            Field::Ints(v) => Tag::IntArray(v.clone()),
            Field::PosList(list) => Tag::IntArray(list.iter().flat_map(|p| p.iter().copied()).collect()),
        };
        tag.insert(k.as_str().into(), value);
    }
}

/// Reads back every field a piece could have saved (ints, longs, positions and strings).
pub fn read_fields(tag: &Compound) -> PieceData {
    let mut fields = PieceData::default();
    for (k, v) in tag {
        let key = k.to_string_lossy();
        let field = match v {
            Tag::Byte(b) => Field::Int(i32::from(*b)),
            Tag::Short(s) => Field::Int(i32::from(*s)),
            Tag::Int(i) => Field::Int(*i),
            Tag::Long(l) => Field::Long(*l),
            Tag::IntArray(a) if a.len() == 3 => Field::Pos([a[0], a[1], a[2]]),
            Tag::IntArray(a) => Field::Ints(a.clone()),
            Tag::String(s) => Field::Str(s.to_string_lossy()),
            _ => continue,
        };
        fields.0.push((key, field));
    }
    fields
}

/// A boolean key of a structure JSON (`true` arrives as a byte).
pub fn config_flag(config: &Tag, key: &str) -> bool {
    match config {
        Tag::Compound(c) => matches!(
            c.get(&key.into()),
            Some(Tag::Byte(1)) | Some(Tag::Int(1))
        ),
        _ => false,
    }
}

/// A string key of a structure JSON.
pub fn config_text(config: &Tag, key: &str) -> Option<String> {
    match config {
        Tag::Compound(c) => match c.get(&key.into()) {
            Some(Tag::String(s)) => Some(s.to_string_lossy()),
            _ => None,
        },
        _ => None,
    }
}
