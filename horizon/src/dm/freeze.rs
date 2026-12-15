//! `/dm freeze` (Java `DmFreeze`): pauses mobs and players.
//!
//! - Mobs: `NoAI` on (the old value kept and put back), target dropped, `NoGravity` while airborne so
//!   flyers hang in place, glowing, tagged [`TAG`].
//! - Players: movement speed x0, held at the spot they were frozen at, and an action bar line. Saved with
//!   the player, so reconnecting doesn't escape it. Cancelling their attacks and clicks is the
//!   [`super::blocks_interaction`] contract.
//! - Frozen creatures take no damage ([`super::blocks_damage`]). DMs are never frozen.

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, AttributeModifier, AttributeOperation,
    Compound, EntityRef, Holder, Identifier, ModifierLifetime, ServerHost, Tag,
};

use crate::quest::util::{Color, PlayerId, TextExt, lit};

pub const TAG: &str = "dndclasses.dm_frozen";
const WAS_NO_AI: &str = "dndclasses.dm_frozen.no_ai";
const WAS_NO_GRAVITY: &str = "dndclasses.dm_frozen.no_gravity";
const WAS_GLOWING: &str = "dndclasses.dm_frozen.glowing";
const SPEED: &str = "minecraft:movement_speed";
const MESSAGE_INTERVAL: u64 = 40;
/// A frozen player further than this (squared) from their spot was teleported, not walking.
const TELEPORT_SQ: f64 = 64.0;

fn speed_modifier_id() -> Option<Identifier> {
    Identifier::from_parts("dndclasses", "dm_freeze").ok()
}

fn encode(pos: &Option<[f64; 3]>) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    if let Some([x, y, z]) = pos {
        c.insert("X".into(), Tag::Double(x.to_bits()));
        c.insert("Y".into(), Tag::Double(y.to_bits()));
        c.insert("Z".into(), Tag::Double(z.to_bits()));
    }
    Ok(c)
}

fn decode(c: &Compound) -> Result<Option<[f64; 3]>, AttachmentError> {
    let get = |k: &str| match c.get(&k.into()) {
        Some(Tag::Double(b)) => Some(f64::from_bits(*b)),
        _ => None,
    };
    Ok(match (get("X"), get("Y"), get("Z")) {
        (Some(x), Some(y), Some(z)) => Some([x, y, z]),
        _ => None,
    })
}

/// Where a frozen player is held (Java persistent data `DmFreeze`).
pub static HELD_AT: AttachmentType<Option<[f64; 3]>> = AttachmentType {
    namespace: "dndclasses",
    name: "dm_freeze",
    default: || None,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: false,
};

fn has_tag(host: &dyn ServerHost, entity: EntityRef, tag: &str) -> bool {
    entity
        .tags(host)
        .unwrap_or_default()
        .iter()
        .any(|t| t == tag)
}

pub fn is_frozen(host: &dyn ServerHost, entity: EntityRef) -> bool {
    has_tag(host, entity, TAG)
}

fn player_of(host: &dyn ServerHost, entity: EntityRef) -> Option<PlayerId> {
    entity
        .known_uuid(host)
        .filter(|u| host.player(*u).is_some())
}

/// Mobs and non-DM players that are alive, for `/dm freeze radius`.
pub fn freezable(host: &mut dyn ServerHost, entity: EntityRef) -> bool {
    let alive = host
        .living(entity)
        .is_some_and(|l| l.alive(host).unwrap_or(false));
    if !alive {
        return false;
    }
    match player_of(host, entity) {
        Some(p) => !super::is_dm(host, p),
        None => host.mob(entity).is_some(),
    }
}

/// Freezes a mob or player. False for anything else, a DM, or something already frozen.
pub fn freeze(host: &mut dyn ServerHost, entity: EntityRef) -> bool {
    if is_frozen(host, entity) {
        return false;
    }
    if let Some(player) = player_of(host, entity) {
        if super::is_dm(host, player) {
            return false;
        }
        let pos = entity.position(host);
        let _ = HELD_AT.set(host, Holder::Player(player), pos);
        crate::quest::host::action_bar(
            host,
            player,
            lit("The Dungeon Master holds the scene.").color(Color::Aqua),
        );
    } else if let Some(mob) = host.mob(entity) {
        for (was, tag) in [
            (mob.no_ai(host).unwrap_or(false), WAS_NO_AI),
            (entity.no_gravity(host).unwrap_or(false), WAS_NO_GRAVITY),
            (entity.glowing(host).unwrap_or(false), WAS_GLOWING),
        ] {
            if was {
                entity.add_tag(host, tag);
            }
        }
        mob.set_no_ai(host, true);
        mob.set_target(host, None);
        if !entity.on_ground(host).unwrap_or(true) {
            entity.set_no_gravity(host, true);
        }
        entity.set_glowing(host, true);
    } else {
        return false;
    }
    entity.set_velocity(host, [0.0; 3]);
    entity.add_tag(host, TAG);
    super::guard::set_frozen(entity, true);
    true
}

/// Lifts a freeze and puts back what it changed. False if the entity wasn't frozen.
pub fn unfreeze(host: &mut dyn ServerHost, entity: EntityRef) -> bool {
    if !is_frozen(host, entity) {
        return false;
    }
    entity.remove_tag(host, TAG);
    super::guard::set_frozen(entity, false);
    if let Some(player) = player_of(host, entity) {
        let _ = HELD_AT.set(host, Holder::Player(player), None);
        if let (Some(living), Some(id)) = (host.living(entity), speed_modifier_id()) {
            living.remove_attribute_modifier(host, SPEED, &id);
        }
        crate::quest::host::action_bar(host, player, lit("The scene moves on.").color(Color::Aqua));
    } else if let Some(mob) = host.mob(entity) {
        let no_ai = has_tag(host, entity, WAS_NO_AI);
        let no_gravity = has_tag(host, entity, WAS_NO_GRAVITY);
        let glowing = has_tag(host, entity, WAS_GLOWING);
        for tag in [WAS_NO_AI, WAS_NO_GRAVITY, WAS_GLOWING] {
            entity.remove_tag(host, tag);
        }
        mob.set_no_ai(host, no_ai);
        entity.set_no_gravity(host, no_gravity);
        entity.set_glowing(host, glowing);
    }
    true
}

pub fn tick(host: &mut dyn ServerHost, tick: u64) {
    for p in host.players().server_players() {
        if is_frozen(host, p.entity()) {
            hold(host, p.uuid(), tick);
        }
    }
}

/// Keeps a frozen player in place: slowed to nothing, pulled back if they jump, fly or get pushed.
fn hold(host: &mut dyn ServerHost, player: PlayerId, tick: u64) {
    let Some(p) = host.player(player) else { return };
    let entity = p.entity();
    if let (Some(living), Some(id)) = (host.living(entity), speed_modifier_id()) {
        let has = living
            .attribute_modifiers(host, SPEED)
            .unwrap_or_default()
            .iter()
            .any(|m| m.id == id);
        if !has {
            let modifier = AttributeModifier::new(id, -1.0, AttributeOperation::AddMultipliedTotal);
            living.add_attribute_modifier(host, SPEED, modifier, ModifierLifetime::Transient);
        }
    }
    let Some(now) = entity.position(host) else {
        return;
    };
    let held = HELD_AT.get(host, Holder::Player(player)).ok().flatten();
    match held {
        // Frozen by a tag alone (`/tag add`), or moved too far to have walked in a tick (a /tp or
        // portal): hold them where they are now.
        None => {
            let _ = HELD_AT.set(host, Holder::Player(player), Some(now));
        }
        Some(at) => {
            let moved =
                (now[0] - at[0]).powi(2) + (now[1] - at[1]).powi(2) + (now[2] - at[2]).powi(2);
            if moved > TELEPORT_SQ {
                let _ = HELD_AT.set(host, Holder::Player(player), Some(now));
            } else if moved > 0.01 {
                entity.teleport_to(host, at, None);
            }
        }
    }
    p.set_velocity(host, [0.0; 3]);
    if tick.is_multiple_of(MESSAGE_INTERVAL) {
        crate::quest::host::action_bar(
            host,
            player,
            lit("The Dungeon Master holds the scene.").color(Color::Aqua),
        );
    }
}
