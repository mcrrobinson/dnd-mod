//! Wizard (Java `WizardSkills`, `LivingEntityMixin` freeze immunity, `PowerUpEffect` WIZARD case).
//!
//! - Immune to the mod's Freeze effect.
//! - Can't wear armor heavier than iron: any piece with more armor than iron in its slot comes off
//!   into the inventory (or drops). The Wizard set is allowed.
//! - Arcane Explosion: an explosion round the Wizard that keeps blocks, reach 12/28/48/72 blocks
//!   (power half that), with Resistance V for 2-5 s first so it doesn't hurt the caster.

use std::sync::{Mutex, OnceLock};

use mod_api::{
    EffectApplicable, EffectKey, EquipmentSlot, ExplosionInteraction, ExplosionSettings, LivingRef,
    PayloadCodec, PlayerRef, RenderLevelStageEvent, ServerHost, ToClient, WorldDepth, WorldQuad,
};

use super::common::{self, per_rank, ticks};
use crate::core::DndClass;

pub const FREEZE: &str = "dndclasses:freeze";
pub const ARCANE_EXPLOSION_REACH: [f32; 4] = [12.0, 28.0, 48.0, 72.0];
pub const ARCANE_EXPLOSION_RESISTANCE_SECONDS: [f64; 4] = [2.0, 3.0, 4.0, 5.0];
/// Damage type of the blast (declared by the assets package).
pub const EXPLOSION_DAMAGE_TYPE: &str = "dndclasses:wizard_explosion";
pub const WIZARD_ARMOR_PREFIX: &str = "dndclasses:wizard_";

/// Iron armor points per slot (`ArmorMaterials.IRON`), and the vanilla modifier id each slot's
/// armor item grants on `minecraft:armor`.
/// Slot, the vanilla armor modifier id, the slot's name in the mod armor's modifier ids
/// (`dndclasses:armor.<slot>.armor`, `data/dndclasses/horizon/item`), iron's armor.
pub const IRON_LIMITS: [(EquipmentSlot, &str, &str, f64); 4] = [
    (EquipmentSlot::Head, "minecraft:armor.helmet", "head", 2.0),
    (
        EquipmentSlot::Chest,
        "minecraft:armor.chestplate",
        "chest",
        6.0,
    ),
    (EquipmentSlot::Legs, "minecraft:armor.leggings", "legs", 5.0),
    (EquipmentSlot::Feet, "minecraft:armor.boots", "feet", 2.0),
];

/// A vanilla explosion reaches twice its power.
pub fn explosion_power(reach: f32) -> f32 {
    reach / 2.0
}

/// Arcane Explosion.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(living) = host.living(p.entity()) else {
        return false;
    };
    let (Some(level), Some(center)) = (p.level(host), p.entity().position(host)) else {
        return false;
    };
    common::add_effect(
        host,
        living,
        "minecraft:resistance",
        ticks(per_rank(&ARCANE_EXPLOSION_RESISTANCE_SECONDS, rank)),
        4,
    );
    let settings = ExplosionSettings {
        damage_type: Some(EXPLOSION_DAMAGE_TYPE.to_owned()),
        ..Default::default()
    };
    let power = explosion_power(per_rank(&ARCANE_EXPLOSION_REACH, rank));
    send_sphere(
        host,
        p,
        level,
        center,
        per_rank(&ARCANE_EXPLOSION_REACH, rank),
    );
    level
        .explode(
            host,
            Some(p.entity()),
            center,
            power,
            false,
            ExplosionInteraction::None,
            settings,
        )
        .is_ok()
}

/// `mob_effect_applicable`: Wizards can't be frozen.
pub fn effect_applicable(
    host: &mut dyn ServerHost,
    entity: LivingRef,
    effect: EffectKey,
) -> Option<EffectApplicable> {
    let uuid = common::player_uuid_of(host, entity.entity())?;
    if common::class_of(host, uuid) != DndClass::Wizard {
        return None;
    }
    (host.effect_key(FREEZE) == Some(effect)).then_some(EffectApplicable::Deny)
}

/// Whether armor granting `armor` points in the slot whose iron piece grants `iron` is too heavy.
pub fn too_heavy(armor: f64, iron: f64, item_id: &str) -> bool {
    !item_id.starts_with(WIZARD_ARMOR_PREFIX) && armor > iron
}

/// Every tick for Wizards: take off armor heavier than iron.
pub fn remove_heavy_armor(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let modifiers = living
        .attribute_modifiers(host, "minecraft:armor")
        .unwrap_or_default();
    for (slot, vanilla_id, mod_slot, iron) in IRON_LIMITS {
        let mod_path = format!("armor.{mod_slot}.armor");
        let Some(stack) = living.equipment(host, slot) else {
            continue;
        };
        let armor: f64 = modifiers
            .iter()
            .filter(|m| {
                m.id.to_string() == vanilla_id
                    || m.id.namespace() == crate::core::MOD_ID && m.id.path() == mod_path
            })
            .map(|m| m.amount)
            .sum();
        if !too_heavy(armor, iron, &common::item_id(host, &stack)) {
            continue;
        }
        if living.set_equipment(host, slot, None).is_ok() {
            let _ = p.give_stack(host, stack);
            let text = common::msg(
                "wizard.armor_too_heavy",
                "Wizards can't wear armor heavier than iron!",
                "red",
            );
            common::action_bar(host, p, text);
        }
    }
}

// ---- The blast sphere (Java `S2C_WIZARD_EFFECTS`, `MySphereRenderState`) ----

/// Server to client: where an Arcane Explosion went off and how far it reaches.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct SpherePacket {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub reach: f32,
}

pub const SPHERE_PAYLOAD: &str = "dndclasses:wizard_powerup";
/// Players this close to the blast see its sphere (Java's 4096 squared).
pub const SPHERE_VIEW_RANGE: f64 = 64.0;
/// The sphere grows to the blast's reach and fades out over a second.
pub const SPHERE_TICKS: f32 = 20.0;
/// Java's `0xffec64`, a pale gold.
pub const SPHERE_RGB: u32 = 0x00FF_EC64;
const SPHERE_STACKS: usize = 24;
const SPHERE_SLICES: usize = 32;

pub static SPHERE: OnceLock<ToClient<SpherePacket>> = OnceLock::new();

fn send_sphere(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    level: mod_api::LevelRef,
    pos: [f64; 3],
    reach: f32,
) {
    let Some(token) = SPHERE.get() else {
        return;
    };
    // Halfway up to the eyes, as Java's
    let eye = p.entity().eye_position(host).map_or(pos[1] + 0.8, |e| e[1]);
    let at = [pos[0], pos[1] + (eye - pos[1]) / 2.0, pos[2]];
    let packet = SpherePacket {
        x: at[0],
        y: at[1],
        z: at[2],
        reach,
    };
    let _ = token.send_near(host, level, pos, SPHERE_VIEW_RANGE, None, &packet);
}

/// The sphere being drawn: centre, reach, and the game time it started (set on its first frame).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sphere {
    at: [f64; 3],
    reach: f32,
    start: Option<i64>,
}

fn sphere() -> &'static Mutex<Option<Sphere>> {
    static S: Mutex<Option<Sphere>> = Mutex::new(None);
    &S
}

/// The payload handler: a newer blast replaces the one on screen.
pub fn on_sphere(packet: SpherePacket) {
    *sphere().lock().unwrap_or_else(|e| e.into_inner()) = Some(Sphere {
        at: [packet.x, packet.y, packet.z],
        reach: packet.reach,
        start: None,
    });
}

/// The sphere's radius and alpha `progress` of the way through: from 0.1 blocks to the reach,
/// opaque to clear.
pub fn sphere_frame(progress: f32, reach: f32) -> (f64, u32) {
    let radius = 0.1 + progress * (reach - 0.1);
    let alpha = ((1.0 - progress) * 255.0) as u32;
    (f64::from(radius), alpha.min(255))
}

/// A UV sphere of `stacks` bands and `slices` segments as quads (Java `RenderUtils.renderSolidSphere`).
pub fn sphere_quads(at: [f64; 3], radius: f64, stacks: usize, slices: usize) -> Vec<[[f64; 3]; 4]> {
    use std::f64::consts::{PI, TAU};
    let point = |phi: f64, theta: f64| {
        [
            at[0] + radius * phi.sin() * theta.cos(),
            at[1] + radius * phi.cos(),
            at[2] + radius * phi.sin() * theta.sin(),
        ]
    };
    let mut quads = Vec::with_capacity(stacks * slices);
    for i in 0..stacks {
        let (phi1, phi2) = (
            PI * i as f64 / stacks as f64,
            PI * (i + 1) as f64 / stacks as f64,
        );
        for j in 0..slices {
            let (t1, t2) = (
                TAU * j as f64 / slices as f64,
                TAU * (j + 1) as f64 / slices as f64,
            );
            quads.push([
                point(phi1, t1),
                point(phi2, t1),
                point(phi2, t2),
                point(phi1, t2),
            ]);
        }
    }
    quads
}

/// `render_level_stage`: draws the growing, fading sphere after the rest of the world.
pub fn render_level_stage(event: &mut RenderLevelStageEvent<'_>) {
    if event.stage != mod_api::RenderLevelStage::AfterLevel {
        return;
    }
    let now = event.view.game_time;
    let mut guard = sphere().lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return;
    };
    let start = *s.start.get_or_insert(now);
    let progress = ((now - start) as f32 + event.view.partial_tick) / SPHERE_TICKS;
    // Below 0 if the world clock went backwards (another world, /time set)
    if !(0.0..1.0).contains(&progress) {
        *guard = None;
        return;
    }
    let (radius, alpha) = sphere_frame(progress, s.reach);
    let color = (alpha << 24) | SPHERE_RGB;
    let quads: Vec<WorldQuad> = sphere_quads(s.at, radius, SPHERE_STACKS, SPHERE_SLICES)
        .into_iter()
        .map(|corners| WorldQuad::new(corners, color, WorldDepth::Tested))
        .collect();
    drop(guard);
    let _ = event.draw.quads(&quads);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_grows_and_fades() {
        assert_eq!(sphere_frame(0.0, 12.0), (f64::from(0.1f32), 255));
        let (r, a) = sphere_frame(0.5, 12.0);
        assert!((r - 6.05).abs() < 1e-5 && a == 127);
    }

    #[test]
    fn sphere_quads_lie_on_the_sphere() {
        let at = [1.0, 64.0, -3.0];
        let quads = sphere_quads(at, 2.0, 24, 32);
        assert_eq!(quads.len(), 24 * 32);
        for q in &quads {
            for c in q {
                let d = ((c[0] - at[0]).powi(2) + (c[1] - at[1]).powi(2) + (c[2] - at[2]).powi(2))
                    .sqrt();
                assert!((d - 2.0).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn explosion_reach() {
        assert_eq!(explosion_power(per_rank(&ARCANE_EXPLOSION_REACH, 1)), 6.0);
        assert_eq!(explosion_power(per_rank(&ARCANE_EXPLOSION_REACH, 4)), 36.0);
    }

    #[test]
    fn armor_limit() {
        assert!(too_heavy(8.0, 6.0, "minecraft:diamond_chestplate"));
        assert!(!too_heavy(6.0, 6.0, "minecraft:iron_chestplate"));
        assert!(!too_heavy(9.0, 6.0, "dndclasses:wizard_chestplate"));
    }
}
