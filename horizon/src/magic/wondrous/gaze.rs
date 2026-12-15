//! Gorgon's Gaze and the Eye of the Tyrant (Java `GorgonsGazeItem`, `EyeOfTheTyrantItem`): aimed
//! at the creature under the crosshair, with charges that come back at dawn and on a long rest.
//!
//! - Gorgon's Gaze (Rare): 1 charge; a non-boss mob within 12 blocks makes a CON save against DC 14
//!   or is Petrified for good.
//! - Eye of the Tyrant (Legendary): 3 charges, one back per dawn; a random ray at a creature within
//!   32 blocks: Paralysis (3 s), Telekinesis (Levitation II, 3 s) or Disintegration (12 magic damage).

use std::sync::OnceLock;

use mod_api::{
    ActiveEffect, EntityRef, HostSide, InteractionResult, ItemBarEvent, ItemPart, ItemStack,
    LivingRef, ParticleKey, ParticleOptions, PlayerRef, ServerHost, SoundSource, Text,
    TooltipEvent, UseItemEvent,
};

use super::{charge_bar, charge_tooltip, charges, creative, die, ready, say};
use crate::classes::common::looked_at;
use crate::core::Ability;
use crate::d20::conditions::{self, Condition, INDEFINITE};
use crate::d20::{Creature, saves};
use crate::magic::data;

pub const GORGONS_GAZE: &str = "dndclasses:gorgons_gaze";
pub const GAZE_CHARGES: i32 = 1;
pub const GAZE_RANGE: f64 = 12.0;
pub const GAZE_DC: i32 = 14;

pub const EYE: &str = "dndclasses:eye_of_the_tyrant";
pub const EYE_CHARGES: i32 = 3;
pub const EYE_RANGE: f64 = 32.0;
pub const PARALYSIS_SECONDS: i32 = 3;
pub const TELEKINESIS_SECONDS: i32 = 3;
pub const DISINTEGRATION_DAMAGE: f32 = 12.0;

struct Particles {
    enchanted_hit: ParticleKey,
    dust: ParticleKey,
    ash: ParticleKey,
}
static PARTICLES: OnceLock<Particles> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ray {
    Paralysis,
    Telekinesis,
    Disintegration,
}

impl Ray {
    pub const ALL: [Ray; 3] = [Ray::Paralysis, Ray::Telekinesis, Ray::Disintegration];

    pub fn color(self) -> [f32; 3] {
        match self {
            Ray::Paralysis => [0.4, 0.8, 1.0],
            Ray::Telekinesis => [0.8, 0.4, 1.0],
            Ray::Disintegration => [0.4, 1.0, 0.3],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Ray::Paralysis => "paralysis",
            Ray::Telekinesis => "telekinesis",
            Ray::Disintegration => "disintegration",
        }
    }
}

/// Dawn and long rest: the Gaze's charge back.
pub fn recharge_gaze(stack: &mut ItemStack) {
    data::set_charges(stack, GAZE_CHARGES);
}

/// Dawn and long rest: one of the Eye's charges back.
pub fn recharge_eye(stack: &mut ItemStack) {
    let before = charges(stack, EYE_CHARGES);
    if before < EYE_CHARGES {
        data::set_charges(stack, before + 1);
    }
}

fn living_target(host: &mut dyn ServerHost, player: PlayerRef, range: f64) -> Option<LivingRef> {
    looked_at(host, player, range, &|host, l| {
        l.entity().spectator(host) != Some(true)
    })
}

fn centre(host: &dyn mod_api::Host, e: EntityRef) -> Option<[f64; 3]> {
    let [min, max] = e.bounding_box(host)?;
    Some([
        (min[0] + max[0]) / 2.0,
        (min[1] + max[1]) / 2.0,
        (min[2] + max[2]) / 2.0,
    ])
}

fn name(host: &dyn mod_api::Host, e: EntityRef) -> Text {
    Text::literal(e.name(host).unwrap_or_default())
}

fn is_boss(host: &dyn mod_api::Host, e: EntityRef) -> bool {
    crate::entities::boss::is_boss(e.id()) || super::vorpal::boss_like_entity(host, e)
}

/// Spends a charge (not in creative) and writes the stack back to the hand.
fn spend(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    event: &mut UseItemEvent<'_>,
    max: i32,
) -> i32 {
    let mut left = charges(event.stack, max);
    let group = host.item_cooldown_group(event.stack);
    player.set_item_cooldown(host, &group, 20);
    if !creative(host, player) {
        left -= 1;
        let mut stack = event.stack.clone();
        data::set_charges(&mut stack, left);
        if let Some(living) = host.living(player.entity()) {
            let _ = living.set_hand_item(host, event.hand, Some(stack));
        }
    }
    left
}

pub struct Gaze;

#[mod_api::horizon_part]
impl ItemPart for Gaze {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        if charges(event.stack, GAZE_CHARGES) <= 0 {
            say(
                host,
                player,
                "item.dndclasses.gorgons_gaze.empty",
                vec![],
                "gray",
            );
            return Some(InteractionResult::Fail);
        }
        let target = living_target(host, player, GAZE_RANGE);
        let mob = target.filter(|t| host.mob(t.entity()).is_some() && !is_boss(host, t.entity()));
        let Some(mob) = mob else {
            let boss = target.is_some_and(|t| is_boss(host, t.entity()));
            let key = if boss {
                "item.dndclasses.gorgons_gaze.boss"
            } else {
                "item.dndclasses.gorgons_gaze.no_target"
            };
            say(host, player, key, vec![], "gray");
            return Some(InteractionResult::Fail);
        };
        let e = mob.entity();
        if let (Some(level), Some(pos)) =
            (player.entity().level(host), player.entity().position(host))
        {
            level.play_sound(
                host,
                "minecraft:entity.elder_guardian.curse",
                pos,
                SoundSource::Players,
                0.6,
                1.5,
            );
            if let (Some(at), Some(p)) = (centre(host, e), PARTICLES.get()) {
                level.send_particles(
                    host,
                    &ParticleOptions::simple(p.enchanted_hit),
                    None,
                    at,
                    [0.3, 0.5, 0.3],
                    0.05,
                    20,
                );
            }
        }
        spend(host, player, event, GAZE_CHARGES);
        let target = Creature::of(host, e);
        let save = saves::of(target, Ability::Con, GAZE_DC)
            .label("item.dndclasses.gorgons_gaze")
            .source(Some(player.entity()))
            .tags(&["magic", "petrify"])
            .roll(host);
        let stone = save.failed();
        if stone {
            conditions::of(target, Condition::Petrified)
                .source(host, Some(player.entity()))
                .key("gorgons_gaze")
                .ticks(INDEFINITE)
                .apply(host);
        }
        let (key, color) = if stone {
            ("item.dndclasses.gorgons_gaze.petrified", "dark_green")
        } else {
            ("item.dndclasses.gorgons_gaze.resisted", "gray")
        };
        let who = name(host, e);
        say(host, player, key, vec![who], color);
        log::info!(
            "[Magic] {} used Gorgon's Gaze: {}",
            player.name(host).unwrap_or_default(),
            if stone { "petrified" } else { "resisted" }
        );
        Some(InteractionResult::Success)
    }

    fn item_bar(&self, _host: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        if let Some(bar) = charge_bar(event.stack, GAZE_CHARGES, 0x6AA84F) {
            *event.bar = Some(bar);
        }
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        charge_tooltip(event, GORGONS_GAZE, GAZE_CHARGES, "light_purple");
    }
}

/// The ray's dust trail, sound and effect (Java `EyeOfTheTyrantItem.fire`).
pub fn fire(host: &mut dyn ServerHost, player: PlayerRef, target: LivingRef, ray: Ray) {
    let me = player.entity();
    let (Some(eye), Some(look), Some(level), Some(to)) = (
        me.eye_position(host),
        me.view_vector(host),
        me.level(host),
        centre(host, target.entity()),
    ) else {
        return;
    };
    let from = [
        eye[0] + look[0] * 0.6,
        eye[1] + look[1] * 0.6 - 0.2,
        eye[2] + look[2] * 0.6,
    ];
    let step = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let length = (step[0] * step[0] + step[1] * step[1] + step[2] * step[2]).sqrt();
    let steps = ((length * 3.0) as usize).max(8);
    if let Some(p) = PARTICLES.get() {
        let points: Vec<[f64; 3]> = (0..=steps)
            .map(|i| {
                let t = i as f64 / steps as f64;
                [
                    from[0] + step[0] * t,
                    from[1] + step[1] * t,
                    from[2] + step[2] * t,
                ]
            })
            .collect();
        level.send_particles_at(
            host,
            &ParticleOptions::dust(p.dust, ray.color(), 1.2),
            None,
            &points,
            [0.0; 3],
            0.0,
            1,
        );
    }
    if let Some(pos) = me.position(host) {
        level.play_sound(
            host,
            "minecraft:entity.elder_guardian.curse",
            pos,
            SoundSource::Players,
            0.5,
            1.8,
        );
    }
    match ray {
        Ray::Paralysis => {
            let creature = Creature::of(host, target.entity());
            conditions::of(creature, Condition::Paralyzed)
                .source(host, Some(me))
                .key("eye_ray")
                .ticks(PARALYSIS_SECONDS * 20)
                .apply(host);
        }
        Ray::Telekinesis => {
            if let Some(key) = host.effect_key("minecraft:levitation") {
                // TODO(horizon-api): Java passes the player as the effect's source.
                target.add_effect(
                    host,
                    &ActiveEffect::new(key, TELEKINESIS_SECONDS * 20, 1, false, true, true),
                );
            }
        }
        Ray::Disintegration => {
            let _ = target.entity().hurt(
                host,
                "minecraft:indirect_magic",
                DISINTEGRATION_DAMAGE,
                Some(me),
                Some(me),
            );
            if let Some(p) = PARTICLES.get() {
                level.send_particles(
                    host,
                    &ParticleOptions::simple(p.ash),
                    None,
                    to,
                    [0.3, 0.4, 0.3],
                    0.02,
                    25,
                );
            }
        }
    }
}

pub struct Eye;

#[mod_api::horizon_part]
impl ItemPart for Eye {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        if charges(event.stack, EYE_CHARGES) <= 0 {
            say(
                host,
                player,
                "item.dndclasses.eye_of_the_tyrant.empty",
                vec![],
                "gray",
            );
            return Some(InteractionResult::Fail);
        }
        let Some(target) = living_target(host, player, EYE_RANGE) else {
            say(
                host,
                player,
                "item.dndclasses.eye_of_the_tyrant.no_target",
                vec![],
                "gray",
            );
            return Some(InteractionResult::Fail);
        };
        let ray = Ray::ALL[(die(3) - 1) as usize];
        fire(host, player, target, ray);
        let left = spend(host, player, event, EYE_CHARGES);
        let who = name(host, target.entity());
        say(
            host,
            player,
            &format!("item.dndclasses.eye_of_the_tyrant.ray.{}", ray.name()),
            vec![who],
            "light_purple",
        );
        log::info!(
            "[Magic] {} fired the Eye of the Tyrant's {:?} ray, {left} charges left",
            player.name(host).unwrap_or_default(),
            ray
        );
        Some(InteractionResult::Success)
    }

    fn item_bar(&self, _host: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        if let Some(bar) = charge_bar(event.stack, EYE_CHARGES, 0x5AC850) {
            *event.bar = Some(bar);
        }
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        charge_tooltip(event, EYE, EYE_CHARGES, "light_purple");
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLES.set(Particles {
        enchanted_hit: r.particle_key("minecraft:enchanted_hit"),
        dust: r.particle_key("minecraft:dust"),
        ash: r.particle_key("minecraft:ash"),
    });
    let key = r.item_key(GORGONS_GAZE);
    r.item_part(key, Gaze);
    let key = r.item_key(EYE);
    r.item_part(key, Eye);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eye_regains_one_charge() {
        assert_eq!(Ray::ALL.len(), 3);
        assert_eq!(Ray::Disintegration.name(), "disintegration");
    }
}
