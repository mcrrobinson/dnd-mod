//! What a geo mob's animation needs from the server, in the place of GeckoLib's tracked data and
//! `triggerAnim` packets: a synced entity attachment with the mob's state bits (charging,
//! hugging...) and the last one-shot animation the server triggered, counted so the same
//! animation can be triggered twice in a row. The client copies the synced values into a table
//! each tick, which the renderers (that have no `Host`) read.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentHolder, AttachmentQueries, AttachmentType,
    ClientHost, Compound, EntityRef, Holder, ServerHost,
};

use crate::core::nbt;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnimSync {
    /// Mob-specific state bits (each mob names its own).
    pub flags: u32,
    /// The last triggered one-shot animation, as named in the animation file.
    pub trigger: String,
    /// Bumped on every trigger.
    pub seq: i32,
}

pub static GEO_ANIM: AttachmentType<AnimSync> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "geo_anim",
    default: AnimSync::default,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let mut c = Compound::new();
            nbt::put_int(&mut c, "Flags", v.flags as i32);
            nbt::put_string(&mut c, "Trigger", &v.trigger);
            nbt::put_int(&mut c, "Seq", v.seq);
            Ok(c)
        },
        decode: |c| {
            Ok(AnimSync {
                flags: nbt::int_or(c, "Flags", 0) as u32,
                trigger: nbt::string(c, "Trigger").unwrap_or_default(),
                seq: nbt::int_or(c, "Seq", 0),
            })
        },
    }),
    copy_on_death: false,
    sync: true,
};

fn holder(entity: EntityRef) -> Holder {
    Holder::Entity(entity.id())
}

/// The mob's state bits as the server holds them.
pub fn flags(host: &mut dyn ServerHost, entity: EntityRef) -> u32 {
    GEO_ANIM
        .get_existing(host, holder(entity))
        .ok()
        .flatten()
        .map_or(0, |s| s.flags)
}

pub fn has_flag(host: &mut dyn ServerHost, entity: EntityRef, flag: u32) -> bool {
    flags(host, entity) & flag != 0
}

/// Sets or clears state bit `flag` (GeckoLib's tracked boolean), syncing only on a change.
pub fn set_flag(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    flag: u32,
    on: bool,
) -> Result<(), AttachmentError> {
    let mut s = GEO_ANIM.get(host, holder(entity))?;
    let next = if on { s.flags | flag } else { s.flags & !flag };
    if next != s.flags {
        s.flags = next;
        GEO_ANIM.set(host, holder(entity), s)?;
    }
    Ok(())
}

/// `triggerAnim(controller, name)`: plays one-shot animation `name` on the mob's action layer
/// for everyone tracking it.
pub fn trigger(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    name: &str,
) -> Result<(), AttachmentError> {
    let mut s = GEO_ANIM.get(host, holder(entity))?;
    s.trigger = name.to_owned();
    s.seq = s.seq.wrapping_add(1);
    GEO_ANIM.set(host, holder(entity), s)
}

fn client_table() -> &'static Mutex<HashMap<u32, AnimSync>> {
    static TABLE: OnceLock<Mutex<HashMap<u32, AnimSync>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

/// Copies the synced values of the entities this client sees (called from `client_tick_post`).
pub fn client_tick(host: &dyn ClientHost) {
    let Ok(query) = host.query(&GEO_ANIM) else {
        return;
    };
    let mut next = HashMap::new();
    for row in query.iter().flatten() {
        if let AttachmentHolder::Entity(e) = row.holder {
            next.insert(e.id(), row.value.clone());
        }
    }
    if let Ok(mut table) = client_table().lock() {
        *table = next;
    }
}

/// What the client last copied for entity `id`.
pub fn client_state(id: u32) -> AnimSync {
    client_table()
        .lock()
        .ok()
        .and_then(|t| t.get(&id).cloned())
        .unwrap_or_default()
}
