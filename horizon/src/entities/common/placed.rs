//! The attachments the world package writes into a structure mob's saved NBT (`world::layout::place`):
//! `dndclasses:home` `{pos: [x, y, z], range}` (Java `setHome` / `setPositionTarget`),
//! `dndclasses:camp_center` `{pos}` (goblin camps) and `dndclasses:guard_pos` `{pos}` (a camp's warlord).
//! The mobs read them when they load, and write them when the code places a mob itself.

use mod_api::{AttachmentCodec, AttachmentType, Compound, EntityRef, Holder, ServerHost, Tag};

pub type Pos = [i32; 3];

pub fn get_pos(c: &Compound, key: &str) -> Option<Pos> {
    match c.get(&key.into()) {
        Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
        Some(Tag::List(v)) if v.len() == 3 => {
            let mut out = [0; 3];
            for (o, t) in out.iter_mut().zip(v) {
                *o = match t {
                    Tag::Int(i) => *i,
                    _ => return None,
                };
            }
            Some(out)
        }
        _ => None,
    }
}

pub fn put_pos(c: &mut Compound, key: &str, p: Pos) {
    c.insert(key.into(), Tag::IntArray(p.to_vec()));
}

fn int(c: &Compound, key: &str) -> Option<i32> {
    match c.get(&key.into()) {
        Some(Tag::Int(i)) => Some(*i),
        Some(Tag::Short(i)) => Some(*i as i32),
        Some(Tag::Byte(i)) => Some(*i as i32),
        _ => None,
    }
}

/// A home and how far the mob roams from it (None: no range given, the mob's own default).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Home {
    pub pos: Option<Pos>,
    pub range: Option<i32>,
}

pub static HOME: AttachmentType<Home> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "home",
    default: Home::default,
    codec: Some(AttachmentCodec {
        encode: |h| {
            let mut c = Compound::new();
            if let Some(p) = h.pos {
                put_pos(&mut c, "pos", p);
            }
            if let Some(r) = h.range {
                c.insert("range".into(), Tag::Int(r));
            }
            Ok(c)
        },
        decode: |c| {
            Ok(Home {
                pos: get_pos(c, "pos"),
                range: int(c, "range"),
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

macro_rules! pos_attachment {
    ($name:ident, $id:literal) => {
        pub static $name: AttachmentType<Option<Pos>> = AttachmentType {
            namespace: crate::core::MOD_ID,
            name: $id,
            default: || None,
            codec: Some(AttachmentCodec {
                encode: |p| {
                    let mut c = Compound::new();
                    if let Some(p) = p {
                        put_pos(&mut c, "pos", *p);
                    }
                    Ok(c)
                },
                decode: |c| Ok(get_pos(c, "pos")),
            }),
            copy_on_death: false,
            sync: false,
        };
    };
}

pos_attachment!(CAMP_CENTER, "camp_center");
pos_attachment!(GUARD_POS, "guard_pos");

pub fn home(host: &mut dyn ServerHost, e: EntityRef) -> Home {
    HOME.get(host, Holder::Entity(e.id())).unwrap_or_default()
}

pub fn set_home(host: &mut dyn ServerHost, e: EntityRef, pos: Pos, range: Option<i32>) {
    let _ = HOME.set(
        host,
        Holder::Entity(e.id()),
        Home {
            pos: Some(pos),
            range,
        },
    );
}

pub fn camp_center(host: &mut dyn ServerHost, e: EntityRef) -> Option<Pos> {
    CAMP_CENTER.get(host, Holder::Entity(e.id())).ok().flatten()
}

pub fn guard_pos(host: &mut dyn ServerHost, e: EntityRef) -> Option<Pos> {
    GUARD_POS.get(host, Holder::Entity(e.id())).ok().flatten()
}

/// Restricts the mob's wandering to `range` round `pos` (`setPositionTarget`).
pub fn restrict(host: &mut dyn ServerHost, e: EntityRef, pos: Pos, range: i32) {
    if let Some(mob) = host.mob(e) {
        mob.restrict_to(host, pos, range);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_world_packages_int_array_pos() {
        let mut c = Compound::new();
        c.insert("pos".into(), Tag::IntArray(vec![4, -20, 9]));
        c.insert("range".into(), Tag::Int(12));
        let h = (HOME.codec.as_ref().unwrap().decode)(&c).unwrap();
        assert_eq!(
            h,
            Home {
                pos: Some([4, -20, 9]),
                range: Some(12)
            }
        );
        let back = (HOME.codec.as_ref().unwrap().encode)(&h).unwrap();
        assert_eq!(back, c);
    }
}
