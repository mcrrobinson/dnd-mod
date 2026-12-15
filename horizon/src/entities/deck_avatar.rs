//! The Deck of Many Things' Skull (Java `DeckAvatarEntity`): an Avatar of Death, a black-robed skeleton with a
//! scythe. It hunts only the player who drew it and ignores damage from anyone else; the first time someone else
//! hits it, a second Avatar rises (5e). It goes when its quarry dies or leaves, or after [`LIFE_TICKS`] ticks, and
//! drops nothing.
//!
//! Note: the Java Avatar is a wither skeleton (its look and size); it's declared from the `zombie`
//! template here like the mod's other humanoids, robed and hooded, and its blow adds the Wither itself.

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, EquipmentSlot,
    GeneralEntityTickEvent, GoalRegistrar, Holder, Identifier, ItemStack, LevelRandomHost,
    LivingIncomingDamageEvent, LivingRef, PlayerRef, ServerHost, SpawnReason, Tag, Text,
};

use super::common::spec::{self, GoalList, Hit, MobSpec};
use super::common::{self as c, Brains};
use super::settlement::anger::{ints_uuid, uuid_ints};

pub const ID: &str = "dndclasses:deck_avatar";
pub const HEALTH: f64 = 60.0;
pub const DAMAGE: f64 = 8.0;
pub const SPEED: f64 = 0.3;
pub const LIFE_TICKS: i32 = 6000;
pub const ROBE_COLOR: i32 = 0x16121C;
/// The wither skeleton's blow: Wither for 10 s.
pub const WITHER_TICKS: i32 = 200;

/// Damage that gets through to anything (`DamageTypeTags.BYPASSES_INVULNERABILITY`).
const BYPASSES: &[&str] = &["minecraft:out_of_world", "minecraft:generic_kill"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Saved {
    quarry: Option<u128>,
    second: bool,
    called_second: bool,
    life_ticks: i32,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "deck_avatar",
    default: Saved::default,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            if let Some(q) = s.quarry {
                c.insert("Quarry".into(), Tag::IntArray(uuid_ints(q).to_vec()));
            }
            c.insert("Second".into(), Tag::Byte(s.second as i8));
            c.insert("CalledSecond".into(), Tag::Byte(s.called_second as i8));
            c.insert("LifeTicks".into(), Tag::Int(s.life_ticks));
            Ok(c)
        },
        decode: |c| {
            Ok(Saved {
                quarry: match c.get(&"Quarry".into()) {
                    Some(Tag::IntArray(v)) if v.len() == 4 => {
                        Some(ints_uuid([v[0], v[1], v[2], v[3]]))
                    }
                    _ => None,
                },
                second: matches!(c.get(&"Second".into()), Some(Tag::Byte(1))),
                called_second: matches!(c.get(&"CalledSecond".into()), Some(Tag::Byte(1))),
                life_ticks: match c.get(&"LifeTicks".into()) {
                    Some(Tag::Int(t)) => *t,
                    _ => 0,
                },
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

#[derive(Clone, Debug, Default)]
struct Avatar {
    loaded: bool,
    saved: Saved,
    /// The quarry's entity id this tick, for the damage hook (which can't look entities up).
    quarry_id: Option<u32>,
    /// Someone else struck it since the last tick.
    struck_by_other: bool,
    /// Its blows that landed since the last tick.
    hits: Vec<u32>,
}

static BRAINS: Brains<Avatar> = Brains::new();

fn goals() -> GoalList {
    // Only movement goals and the swing: its one target is set every tick.
    vec![
        (1, spec::swim()),
        (2, spec::melee(1.0, true)),
        (5, spec::wander_far(1.0)),
        (6, spec::look_at_player(8.0)),
        (6, spec::look_around()),
    ]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", HEALTH),
        ("minecraft:attack_damage", DAMAGE),
        ("minecraft:movement_speed", SPEED),
        ("minecraft:follow_range", 64.0),
        ("minecraft:knockback_resistance", 0.5),
    ],
    xp: 0,
    goals,
    targets: Vec::new,
    on_join: Some(on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, AvatarPart);
    }),
    on_hit: Some(on_hit),
    on_incoming: Some(on_incoming),
    no_drops: Some(|_| true),
    ..MobSpec::BASE
};

pub struct AvatarPart;

#[mod_api::horizon_part]
impl EntityPart for AvatarPart {
    fn register_goals(&self, _goals: &mut GoalRegistrar<'_>) {}

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if c::is_alive(host, me) {
            tick(host, me);
        }
    }
}

fn on_join(host: &mut dyn ServerHost, me: EntityRef, _fresh: bool) {
    let saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    if let Some(mob) = host.mob(me) {
        mob.set_persistence_required(host);
    }
    BRAINS.with(me.id(), |a| {
        if !a.loaded {
            a.saved = saved;
        }
        a.loaded = true;
    });
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let saved = BRAINS.read(me.id(), |a| a.saved);
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

fn item(host: &mut dyn ServerHost, id: &str) -> Option<ItemStack> {
    let key = host.item_key(&Identifier::parse(id).ok()?)?;
    Some(ItemStack::of(key))
}

/// `dress`: a black leather hood, robe and skirt, and a netherite hoe for a scythe. None of it drops (the spec's
/// `no_drops`).
fn dress(host: &mut dyn ServerHost, me: EntityRef) {
    let l = LivingRef::new(me);
    for (slot, id) in [
        (EquipmentSlot::Head, "minecraft:leather_helmet"),
        (EquipmentSlot::Chest, "minecraft:leather_chestplate"),
        (EquipmentSlot::Legs, "minecraft:leather_leggings"),
    ] {
        if let Some(mut stack) = item(host, id) {
            let mut patch = Compound::new();
            patch.insert("minecraft:dyed_color".into(), Tag::Int(ROBE_COLOR));
            let _ = stack.apply_components(&patch);
            let _ = l.set_equipment(host, slot, Some(stack));
        }
    }
    if let Some(hoe) = item(host, "minecraft:netherite_hoe") {
        let _ = l.set_equipment(host, EquipmentSlot::MainHand, Some(hoe));
    }
}

/// `DeckAvatarEntity.rise`: an Avatar rises 3 blocks ahead of `player` (a second one beside `first` when someone
/// else struck it). Returns the new Avatar.
pub fn rise(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    first: Option<EntityRef>,
) -> Option<EntityRef> {
    let pe = player.entity();
    let level = pe.level(host)?;
    let p = c::pos(host, pe);
    let [yaw, _] = pe.rotation(host).unwrap_or([0.0; 2]);
    let at = match first {
        Some(f) => {
            let fp = c::pos(host, f);
            [fp[0] + 1.5, p[1], fp[2]]
        }
        None => {
            // The look's horizontal part: -sin(yaw), cos(yaw).
            let r = (yaw as f64).to_radians();
            [p[0] - r.sin() * 3.0, p[1], p[2] + r.cos() * 3.0]
        }
    };
    let avatar = level.spawn_mob(host, ID, at, SpawnReason::MobSummoned)?;
    avatar.set_rotation(host, yaw + 180.0, 0.0);
    let saved = Saved {
        quarry: Some(player.uuid()),
        second: first.is_some(),
        called_second: false,
        life_ticks: 0,
    };
    BRAINS.with(avatar.id(), |a| {
        a.loaded = true;
        a.saved = saved;
        a.quarry_id = Some(pe.id());
    });
    save(host, avatar);
    dress(host, avatar);
    let name = player.name(host).unwrap_or_default();
    let _ = avatar.set_custom_name(
        host,
        Some(Text::translate(
            "entity.dndclasses.deck_avatar.named",
            vec![Text::literal(name.clone())],
        )),
    );
    if let Some(mob) = host.mob(avatar) {
        mob.set_persistence_required(host);
        mob.set_target(host, Some(LivingRef::new(pe)));
    }
    c::particles(
        host,
        avatar,
        "minecraft:soul",
        [at[0], p[1] + 1.0, at[2]],
        40,
        [0.4, 1.0, 0.4],
        0.05,
    );
    let _ = level.play_sound(
        host,
        "minecraft:entity.wither.spawn",
        at,
        mod_api::SoundSource::Hostile,
        0.6,
        1.4,
    );
    let key = if first.is_some() {
        "deck.dndclasses.skull.second"
    } else {
        "deck.dndclasses.skull.done"
    };
    let _ = player.tell(
        host,
        crate::items::colored(Text::translate(key, vec![]), "dark_red"),
    );
    log::info!(
        "[Deck] An Avatar of Death rises for {name}{}",
        if first.is_some() { " (the second)" } else { "" }
    );
    Some(avatar)
}

fn vanish(host: &mut dyn ServerHost, me: EntityRef, why: &str) {
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:smoke",
        [p[0], y, p[2]],
        30,
        [0.3, 0.8, 0.3],
        0.02,
    );
    log::info!("[Deck] An Avatar of Death fades ({why})");
    me.discard(host);
}

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |a| a.loaded) {
        on_join(host, me, false);
    }
    let life = BRAINS.with(me.id(), |a| {
        a.saved.life_ticks += 1;
        a.saved.life_ticks
    });
    if life % 20 == 0 {
        save(host, me);
    }
    if life > LIFE_TICKS {
        vanish(host, me, "time");
        return;
    }
    let quarry = BRAINS.read(me.id(), |a| a.saved.quarry);
    let target = quarry
        .and_then(|u| host.entity_by_uuid(mod_api::EntityUuid(u)))
        .and_then(|e| c::as_player(host, e));
    let Some(player) = target else {
        vanish(host, me, "quarry gone");
        return;
    };
    let pe = player.entity();
    if !c::is_alive(host, pe) || player.is_spectator(host).unwrap_or(false) {
        vanish(host, me, "quarry died");
        return;
    }
    BRAINS.with(me.id(), |a| a.quarry_id = Some(pe.id()));
    if let Some(mob) = host.mob(me)
        && mob.target(host).map(|t| t.entity().id()) != Some(pe.id())
    {
        mob.set_target(host, Some(LivingRef::new(pe)));
    }

    // Someone else's blow: ignored, and the first one calls a second Avatar.
    if BRAINS.with(me.id(), |a| std::mem::take(&mut a.struck_by_other)) {
        let call = BRAINS.with(me.id(), |a| {
            let call = !a.saved.second && !a.saved.called_second;
            if call {
                a.saved.called_second = true;
            }
            call
        });
        if call {
            save(host, me);
            rise(host, player, Some(me));
        }
        if let Some(level) = me.level(host) {
            let at = c::pos(host, me);
            let _ = level.play_sound(
                host,
                "minecraft:entity.wither_skeleton.ambient",
                at,
                mod_api::SoundSource::Hostile,
                1.0,
                0.5,
            );
        }
    }

    // The wither skeleton's blow.
    for victim in BRAINS.with(me.id(), |a| std::mem::take(&mut a.hits)) {
        if let Some(v) = host.entity(victim) {
            c::effect(host, v, "minecraft:wither", WITHER_TICKS, 0, false, true);
        }
    }
}

fn on_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && hit.attacker == hit.direct && BRAINS.read(hit.attacker, |a| a.loaded) {
        BRAINS.with(hit.attacker, |a| a.hits.push(hit.victim));
    }
}

/// Damage only from its quarry (or what gets through anything); anyone else's blow, and unattributed damage, is
/// refused. That also keeps the `zombie` template from burning in daylight.
fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    if e.entity <= 0 || !BRAINS.read(e.entity as u32, |a| a.loaded) {
        return;
    }
    if BYPASSES.contains(&e.source.damage_type) {
        return;
    }
    let me = e.entity as u32;
    let attacker = e.source.causing;
    if attacker > 0 && BRAINS.read(me, |a| a.quarry_id) == Some(attacker as u32) {
        return;
    }
    if attacker > 0 {
        log::info!("[Deck] The Avatar of Death ignores a blow from entity {attacker}");
        BRAINS.with(me, |a| a.struck_by_other = true);
    }
    // Fire, a fall, the sun: nothing but its quarry harms it.
    e.cancelled = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_round_trip() {
        let s = Saved {
            quarry: Some(0xdead_beef_u128 << 64 | 7),
            second: true,
            called_second: false,
            life_ticks: 120,
        };
        let codec = SAVED.codec.as_ref().unwrap();
        let back = (codec.decode)(&(codec.encode)(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }
}
