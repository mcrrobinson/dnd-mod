//! Boss trophies with a use (Java `PhylacteryLocketItem`, `WarlordsWarhornItem`).
//!
//! - Phylactery Locket: when a killing blow lands, you're left on 2 health with Resistance V for
//!   3 s and blink about 8 blocks away; recharges in 20 minutes or on a long rest.
//! - Warlord's Warhorn: Strength I and Speed I for 15 s to you and your party within 16 blocks,
//!   and goblin warriors in range are frightened for 6 s; 2-minute cooldown.

use std::sync::OnceLock;

use mod_api::{
    ActiveEffect, Flow, HostSide, InteractionResult, ItemPart, LivingDeathEvent, ParticleKey,
    ParticleOptions, PlayerRef, ServerHost, SoundSource, Text, TooltipEvent, UseItemEvent,
};

use super::ready;
use crate::items::colored;
use crate::magic::{data, effects, fresh_uuid, inv};

pub const LOCKET: &str = "dndclasses:phylactery_locket";
pub const HEALTH_LEFT: f32 = 2.0;
pub const RESISTANCE_SECONDS: i32 = 3;
pub const BLINK_DISTANCE: f64 = 8.0;
pub const RECHARGE_MINUTES: i64 = 20;
const LOCKET_READY: &str = "locketReadyAt";

pub const WARHORN: &str = "dndclasses:warlords_warhorn";
pub const RADIUS: f64 = 16.0;
pub const BUFF_SECONDS: i32 = 15;
pub const FRIGHTEN_SECONDS: i32 = 6;
pub const COOLDOWN_SECONDS: i64 = 120;
const HORN_READY: &str = "hornReadyAt";
const GOBLIN_WARRIOR: &str = "dndclasses:goblin_warrior";

static PARTICLES: OnceLock<[ParticleKey; 2]> = OnceLock::new();

fn game_time(host: &mut dyn ServerHost, player: PlayerRef) -> i64 {
    player
        .entity()
        .level(host)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

fn unit() -> f64 {
    (fresh_uuid() % 1_000_000) as f64 / 1_000_000.0
}

/// Long rest: the Locket recharges (from [`super::long_rest`]).
pub fn recharge(stack: &mut mod_api::ItemStack) {
    data::clear_ready_at(stack, LOCKET_READY);
}

/// `living_death`: a charged, active Locket saves its wearer (Java `BossItems.locketSaves`).
/// Runs before the Downed rules (lib.rs order) and skips the downed and damage that bypasses them. The
/// hit's amount isn't passed here, so only the bypassing damage types count (not Java's huge `/kill` hits).
pub fn living_death(host: &mut dyn ServerHost, event: &LivingDeathEvent<'_>) -> Flow {
    let Some(entity) = host.entity(event.entity) else {
        return Flow::Continue;
    };
    let Some(player) = entity.known_uuid(host).and_then(|u| host.player(u)) else {
        return Flow::Continue;
    };
    if player.is_creative(host).unwrap_or(false)
        || player.is_spectator(host).unwrap_or(false)
        || !effects::has(entity.id() as i32, LOCKET)
        || crate::systems::downed::is_downed(host, player.uuid())
        || crate::systems::downed::events::bypasses(event.source.damage_type, 0.0)
    {
        return Flow::Continue;
    }
    // A held totem goes first.
    let living = host.living(entity);
    let totem = |h: mod_api::Hand, host: &mut dyn ServerHost| {
        living
            .and_then(|l| l.hand_item(host, h))
            .is_some_and(|s| crate::items::stack::is(host, &s, "minecraft:totem_of_undying"))
    };
    if totem(mod_api::Hand::Main, host) || totem(mod_api::Hand::Off, host) {
        return Flow::Continue;
    }
    let now = game_time(host, player);
    let found = inv::slots(host, player).into_iter().find(|(_, s)| {
        crate::items::stack::is(host, s, LOCKET) && data::ready_in(s, LOCKET_READY, now) == 0
    });
    let Some((slot, mut locket)) = found else {
        return Flow::Continue;
    };
    data::set_ready_at(&mut locket, LOCKET_READY, now + RECHARGE_MINUTES * 60 * 20);
    inv::write(host, player, slot, locket);
    save(host, player);
    Flow::Cancel
}

fn save(host: &mut dyn ServerHost, player: PlayerRef) {
    let entity = player.entity();
    let Some(living) = host.living(entity) else {
        return;
    };
    living.set_health(host, HEALTH_LEFT);
    entity.clear_fire(host);
    entity.reset_fall_distance(host);
    if let Some(res) = host.effect_key("minecraft:resistance") {
        living.add_effect(
            host,
            &ActiveEffect::new(res, RESISTANCE_SECONDS * 20, 4, false, true, true),
        );
    }
    let (Some(level), Some(from)) = (entity.level(host), entity.position(host)) else {
        return;
    };
    if let Some([soul, _]) = PARTICLES.get().copied() {
        level.send_particles(
            host,
            &ParticleOptions::simple(soul),
            None,
            [from[0], from[1] + 1.0, from[2]],
            [0.4, 0.6, 0.4],
            0.05,
            30,
        );
    }
    // Blink: up to 24 tries at a spot about 8 blocks away with room to stand.
    let (min_y, height) = level.height(host).unwrap_or((-64, 384));
    for _ in 0..24 {
        let angle = unit() * std::f64::consts::TAU;
        let distance = BLINK_DISTANCE + (unit() - 0.5) * 2.0;
        let x = from[0] + angle.cos() * distance;
        let z = from[2] + angle.sin() * distance;
        let y = (from[1] + (fresh_uuid() % 9) as f64 - 4.0)
            .clamp(f64::from(min_y), f64::from(min_y + height - 1));
        if living.random_teleport(host, [x, y, z], None) {
            entity.reset_fall_distance(host);
            break;
        }
    }
    level.play_sound(
        host,
        "minecraft:item.totem.use",
        from,
        SoundSource::Players,
        0.7,
        1.4,
    );
    if let Some(at) = entity.position(host) {
        level.play_sound(
            host,
            "minecraft:entity.enderman.teleport",
            at,
            SoundSource::Players,
            1.0,
            1.0,
        );
    }
    let line = colored(
        Text::translate("item.dndclasses.phylactery_locket.saved", vec![]),
        "dark_aqua",
    );
    let _ = player.tell(host, line);
}

pub struct Locket;

#[mod_api::horizon_part]
impl ItemPart for Locket {
    fn tooltip(&self, host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if !data::is_identified(event.stack) {
            return;
        }
        // The client only has its current level; game time is the same in every dimension.
        let now = [
            "minecraft:overworld",
            "minecraft:the_nether",
            "minecraft:the_end",
        ]
        .into_iter()
        .find_map(|d| host.level(d).and_then(|l| l.game_time(host)));
        if let Some(now) = now {
            let line = if data::ready_in(event.stack, LOCKET_READY, now) == 0 {
                colored(
                    Text::translate("item.dndclasses.phylactery_locket.charged", vec![]),
                    "aqua",
                )
            } else {
                colored(
                    Text::translate("item.dndclasses.phylactery_locket.spent", vec![]),
                    "dark_gray",
                )
            };
            event.lines.push((line, u32::MAX));
        }
        event.lines.push((
            colored(
                Text::translate("item.dndclasses.phylactery_locket.tooltip", vec![]),
                "gray",
            ),
            u32::MAX,
        ));
    }
}

fn horn_cooldown(host: &mut dyn ServerHost, player: PlayerRef, stack: &mod_api::ItemStack) {
    let left = data::ready_in(stack, HORN_READY, game_time(host, player));
    let line = Text::translate(
        "item.dndclasses.warlords_warhorn.cooldown",
        vec![Text::literal(((left + 19) / 20).max(1).to_string())],
    );
    let _ = player.action_bar(host, colored(line, "gray"));
}

pub struct Warhorn;

#[mod_api::horizon_part]
impl ItemPart for Warhorn {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        let now = game_time(host, player);
        let creative = player.abilities(host).is_some_and(|a| a.instabuild);
        if data::ready_in(event.stack, HORN_READY, now) > 0 && !creative {
            horn_cooldown(host, player, event.stack);
            return Some(InteractionResult::Fail);
        }
        let mut stack = event.stack.clone();
        data::set_ready_at(&mut stack, HORN_READY, now + COOLDOWN_SECONDS * 20);
        let group = host.item_cooldown_group(event.stack);
        player.set_item_cooldown(host, &group, (COOLDOWN_SECONDS * 20) as i32);
        let mut allies = vec![player];
        allies.extend(crate::systems::party::nearby_members(host, player, RADIUS));
        for &ally in &allies {
            let Some(l) = host.living(ally.entity()) else {
                continue;
            };
            for id in ["minecraft:strength", "minecraft:speed"] {
                if let Some(k) = host.effect_key(id) {
                    l.add_effect(
                        host,
                        &ActiveEffect::new(k, BUFF_SECONDS * 20, 0, false, true, true),
                    );
                }
            }
        }
        let entity = player.entity();
        let (level, pos) = (entity.level(host)?, entity.position(host)?);
        let r = RADIUS;
        let mut frightened = 0;
        for e in level
            .entities_in(
                host,
                [pos[0] - r, pos[1] - r, pos[2] - r],
                [pos[0] + r, pos[1] + r, pos[2] + r],
            )
            .unwrap_or_default()
        {
            if e.kind(host).map(|k| k.id(host)).as_deref() != Some(GOBLIN_WARRIOR) {
                continue;
            }
            let Some(at) = e.position(host) else { continue };
            if (0..3).map(|i| (at[i] - pos[i]).powi(2)).sum::<f64>() > r * r {
                continue;
            }
            if !host.living(e).and_then(|l| l.alive(host)).unwrap_or(false) {
                continue;
            }
            let goblin = crate::d20::Creature::of(host, e);
            let applied =
                crate::d20::conditions::of(goblin, crate::d20::conditions::Condition::Frightened)
                    .source(host, Some(entity))
                    .ticks(FRIGHTEN_SECONDS * 20)
                    .apply(host);
            if applied.is_none() {
                continue;
            }
            frightened += 1;
            if let Some(mob) = host.mob(e)
                && mob
                    .target(host)
                    .is_some_and(|t| t.entity().id() == entity.id())
            {
                mob.set_target(host, None);
            }
        }
        level.play_sound(
            host,
            "minecraft:event.raid.horn",
            pos,
            SoundSource::Players,
            4.0,
            1.0,
        );
        if let (Some([_, note]), Some(eye)) = (PARTICLES.get().copied(), entity.eye_position(host))
        {
            level.send_particles(
                host,
                &ParticleOptions::simple(note),
                None,
                [eye[0], eye[1] + 0.5, eye[2]],
                [0.6, 0.3, 0.6],
                1.0,
                6,
            );
        }
        let line = Text::translate(
            "item.dndclasses.warlords_warhorn.sounded",
            vec![
                Text::literal(allies.len().to_string()),
                Text::literal(frightened.to_string()),
            ],
        );
        let _ = player.action_bar(host, colored(line, "gold"));
        let living = host.living(entity)?;
        let _ = living.set_hand_item(host, event.hand, Some(stack));
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if data::is_identified(event.stack) {
            event.lines.push((
                colored(
                    Text::translate("item.dndclasses.warlords_warhorn.tooltip", vec![]),
                    "gray",
                ),
                u32::MAX,
            ));
        }
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLES.set([
        r.particle_key("minecraft:soul"),
        r.particle_key("minecraft:note"),
    ]);
    let locket = r.item_key(LOCKET);
    r.item_part(locket, Locket);
    let horn = r.item_key(WARHORN);
    r.item_part(horn, Warhorn);
}
