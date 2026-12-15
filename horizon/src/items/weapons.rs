//! Racial weapons (Java `Items/racial/RacialAxeItem`, `ElvenLongbowItem`, `HalflingSlingItem`,
//! `SlingItems`, `GnomishRepeaterItem`, `RacialGear.modifyDealtDamage`, `BowItemMixin`) and the
//! Kobold Sling's shared throw.
//!
//! Attack damage, attack speed, durability and the axe/bow/crossbow behaviour are the item
//! declarations' (axe, bow and crossbow templates); here are the extras.

use std::sync::OnceLock;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, EquipmentSlot,
    GetEnchantmentLevelEvent, Hand, Holder, HostSide, Identifier, InteractionResult, ItemKey,
    ItemPart, ItemStack, ServerHost, Tag, Text, TooltipEvent, UseItemEvent,
};

use super::{armor, stack};
use crate::core::DndRace;

pub const DWARVEN_WARAXE: &str = "dndclasses:dwarven_waraxe";
pub const ORCISH_GREATAXE: &str = "dndclasses:orcish_greataxe";
pub const ELVEN_LONGBOW: &str = "dndclasses:elven_longbow";
pub const HALFLING_SLING: &str = "dndclasses:halfling_sling";
pub const GNOMISH_REPEATER: &str = "dndclasses:gnomish_repeater";
pub const KOBOLD_SLING: &str = "dndclasses:kobold_sling";
pub const SLING_STONE: &str = "dndclasses:sling_stone";

/// The Dwarven Waraxe's damage against `#dndclasses:goblins`.
pub const WARAXE_GOBLIN_MULTIPLIER: f32 = 1.5;
/// Elven Longbow arrow speed multiplier.
pub const LONGBOW_ARROW_SPEED: f64 = 1.2;
/// Built-in Power levels, added to the enchantment's.
pub const LONGBOW_BUILT_IN_POWER: u32 = 1;
/// Java `SlingItems.SPEED`.
pub const SLING_SPEED: f64 = 1.6;
pub const HALFLING_SLING_DAMAGE: f32 = 4.0;
pub const HALFLING_SLING_COOLDOWN: i32 = 16;
pub const KOBOLD_SLING_DAMAGE: f32 = 3.0;
pub const KOBOLD_SLING_COOLDOWN: i32 = 20;
/// Java `GnomishRepeaterItem.QUICK_CHARGE`: the Tinkers' Repeater has Quick Charge III and Multishot.
pub const REPEATER_QUICK_CHARGE: u32 = 3;

static LONGBOW_KEY: OnceLock<ItemKey> = OnceLock::new();

fn encode_damage(v: &f32) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    c.insert("Damage".into(), Tag::Float(v.to_bits()));
    Ok(c)
}

fn decode_damage(c: &Compound) -> Result<f32, AttachmentError> {
    Ok(match c.get(&"Damage".into()) {
        Some(Tag::Float(bits)) => f32::from_bits(*bits),
        _ => HALFLING_SLING_DAMAGE,
    })
}

/// A sling stone's damage (Java `SlingStoneEntity.damage`, saved as `Damage`), set when a sling
/// throws it. The entities package's `dndclasses:sling_stone` reads it on impact.
pub static SLING_DAMAGE: AttachmentType<f32> = AttachmentType {
    namespace: "dndclasses",
    name: "sling_damage",
    default: || HALFLING_SLING_DAMAGE,
    codec: Some(AttachmentCodec {
        encode: encode_damage,
        decode: decode_damage,
    }),
    copy_on_death: false,
    sync: false,
};

/// The multiplier for a player's melee blow with `weapon` on an entity of type `kind`
/// (Java `RacialGear.modifyDealtDamage`).
pub fn melee_multiplier(host: &mut dyn ServerHost, weapon: &ItemStack, kind: &str) -> f32 {
    if stack::is(host, weapon, DWARVEN_WARAXE)
        && host.entity_type_in_tag(kind, "dndclasses:goblins")
    {
        WARAXE_GOBLIN_MULTIPLIER
    } else {
        1.0
    }
}

/// Elven Longbow: Power I built in, on top of any Power enchantment. Raising the level every read
/// sees gives vanilla's +0.5 per level +0.5, as Java's `applyBuiltInPower` did.
pub fn get_enchantment_level(event: &mut GetEnchantmentLevelEvent<'_>) {
    let Some(key) = LONGBOW_KEY.get() else { return };
    if event.stack.item() != *key {
        return;
    }
    let Ok(power) = Identifier::parse("minecraft:power") else {
        return;
    };
    if event.target.is_some_and(|t| *t != power) {
        return;
    }
    let level = event.enchantments.level(&power);
    event
        .enchantments
        .set(power, level + LONGBOW_BUILT_IN_POWER);
}

/// Elven Longbow: arrows fly 20% faster (and so hit harder).
pub fn entity_shoot_bow(host: &mut dyn ServerHost, player: u128, projectile: u32) {
    let Some(p) = host.player(player) else { return };
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    let hand = living.used_item_hand(host).unwrap_or(Hand::Main);
    let bow = living.hand_item(host, hand);
    if !bow.is_some_and(|b| stack::is(host, &b, ELVEN_LONGBOW)) {
        return;
    }
    let Some(arrow) = host.entity(projectile) else {
        return;
    };
    if let Some(v) = arrow.velocity(host) {
        arrow.set_velocity(host, v.map(|c| c * LONGBOW_ARROW_SPEED));
    }
}

/// The first cobblestone: offhand, then the inventory (Java `SlingItems.findAmmo`). The slot is the
/// player inventory index; `None` for the offhand.
fn find_ammo(
    host: &mut dyn ServerHost,
    player: mod_api::PlayerRef,
) -> Option<(Option<u32>, ItemStack)> {
    let living = host.living(player.entity())?;
    if let Some(off) = living.hand_item(host, Hand::Off)
        && stack::is(host, &off, "minecraft:cobblestone")
    {
        return Some((None, off));
    }
    player
        .inventory_slots(host)?
        .into_iter()
        .find(|(_, s)| stack::is(host, s, "minecraft:cobblestone"))
        .map(|(slot, s)| (Some(slot), s))
}

/// Slings a stone doing `damage`, then puts the sling on a `cooldown`-tick cooldown (Java
/// `SlingItems.sling`).
pub fn sling(
    host: HostSide,
    event: &UseItemEvent<'_>,
    damage: f32,
    cooldown: i32,
) -> Option<InteractionResult> {
    let HostSide::Server(host) = host else {
        return Some(InteractionResult::Success);
    };
    let player = host.player(event.player)?;
    let creative = player.abilities(host).is_some_and(|a| a.instabuild);
    let ammo = find_ammo(host, player);
    if ammo.is_none() && !creative {
        let line = super::colored(
            Text::translate("item.dndclasses.halfling_sling.no_ammo", vec![]),
            "gray",
        );
        let _ = player.action_bar(host, line);
        return Some(InteractionResult::Fail);
    }
    let entity = player.entity();
    let (Some(level), Some(eye), Some(look)) = (
        entity.level(host),
        entity.eye_position(host),
        entity.view_vector(host),
    ) else {
        return Some(InteractionResult::Fail);
    };
    let pos = entity.position(host).unwrap_or(eye);
    // TODO(horizon-api): vanilla's 1/(rand*0.4+0.8) pitch jitter needs the level random here.
    level.play_sound(
        host,
        "minecraft:entity.snowball.throw",
        pos,
        mod_api::SoundSource::Players,
        0.6,
        0.6,
    );

    // Java `setVelocity(user, pitch, yaw, 0, SPEED, 1.0)`: along the look, plus the thrower's motion.
    let own = entity.velocity(host).unwrap_or([0.0; 3]);
    let on_ground = entity.on_ground(host).unwrap_or(true);
    let motion = [
        look[0] * SLING_SPEED + own[0],
        look[1] * SLING_SPEED + if on_ground { 0.0 } else { own[1] },
        look[2] * SLING_SPEED + own[2],
    ];
    let mut nbt = Compound::new();
    nbt.insert(
        "Motion".into(),
        Tag::List(motion.iter().map(|m| Tag::Double(m.to_bits())).collect()),
    );
    let mut owner = Compound::new();
    stack::put_uuid(&mut owner, "Owner", player.uuid());
    nbt.extend(owner);
    let dimension = player
        .dimension(host)
        .map(|d| d.to_string())
        .unwrap_or_default();
    let spawn = [eye[0], eye[1] - 0.1, eye[2]];
    if let Some(id) = host.summon(&dimension, SLING_STONE, spawn, nbt) {
        let _ = SLING_DAMAGE.set(host, Holder::Entity(id), damage);
    }

    if !creative {
        if let Some((slot, ammo)) = ammo {
            let rest = ammo.shrink(1);
            match slot {
                Some(slot) => {
                    let _ = player.set_inventory_slot(host, slot, rest);
                }
                None => {
                    if let Some(living) = host.living(entity) {
                        let _ = living.set_hand_item(host, Hand::Off, rest);
                    }
                }
            }
        }
        if let Some(living) = host.living(entity) {
            let slot = if event.hand == Hand::Main {
                EquipmentSlot::MainHand
            } else {
                EquipmentSlot::OffHand
            };
            living.hurt_and_break(host, slot, 1);
        }
    }
    let group = host.item_cooldown_group(event.stack);
    player.set_item_cooldown(host, &group, cooldown);
    Some(InteractionResult::Success)
}

struct Sling {
    damage: f32,
    cooldown: i32,
}

#[mod_api::horizon_part]
impl ItemPart for Sling {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        sling(host, event, self.damage, self.cooldown)
    }
    // Only the Kobold Sling (Java `KoboldSlingItem.appendTooltip`).
    fn tooltip(&self, host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        description(host, KOBOLD_SLING, event);
    }
}

/// The item's description, when the config shows them (Java `ArmorTooltips.appendDescription`).
fn description(host: &dyn mod_api::ClientHost, item: &str, event: &mut TooltipEvent<'_>) {
    let key = format!("item.{}", item.replacen(':', ".", 1));
    super::config::append_description(host, &key, event.lines);
}

/// The "Made for ..." line on a racial weapon, then its description.
struct RacialWeapon(&'static [DndRace], &'static str);

#[mod_api::horizon_part]
impl ItemPart for RacialWeapon {
    fn tooltip(&self, host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if let Some(line) = armor::made_for_line(self.0) {
            event.lines.push((line, u32::MAX));
        }
        description(host, self.1, event);
    }
}

/// A Halfling Sling with the "Made for" line too.
struct HalflingSling;

#[mod_api::horizon_part]
impl ItemPart for HalflingSling {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        sling(host, event, HALFLING_SLING_DAMAGE, HALFLING_SLING_COOLDOWN)
    }
    fn tooltip(&self, host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if let Some(line) = armor::made_for_line(&[DndRace::Halfling]) {
            event.lines.push((line, u32::MAX));
        }
        description(host, HALFLING_SLING, event);
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let longbow = r.item_key(ELVEN_LONGBOW);
    let _ = LONGBOW_KEY.set(longbow);
    r.item_part(longbow, RacialWeapon(&[DndRace::Elf], ELVEN_LONGBOW));
    let waraxe = r.item_key(DWARVEN_WARAXE);
    r.item_part(waraxe, RacialWeapon(&[DndRace::Dwarf], DWARVEN_WARAXE));
    let greataxe = r.item_key(ORCISH_GREATAXE);
    r.item_part(greataxe, RacialWeapon(&[DndRace::HalfOrc], ORCISH_GREATAXE));
    let repeater = r.item_key(GNOMISH_REPEATER);
    r.item_part(repeater, RacialWeapon(&[DndRace::Gnome], GNOMISH_REPEATER));
    let halfling = r.item_key(HALFLING_SLING);
    r.item_part(halfling, HalflingSling);
    let kobold = r.item_key(KOBOLD_SLING);
    r.item_part(
        kobold,
        Sling {
            damage: KOBOLD_SLING_DAMAGE,
            cooldown: KOBOLD_SLING_COOLDOWN,
        },
    );
}
