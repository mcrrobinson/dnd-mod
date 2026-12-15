//! The Decanter of Endless Water (Java `DecanterOfEndlessWaterItem`): pours water like a bucket
//! that never empties; sneak-use for a geyser that shoves creatures in a 6-block cone about 4 blocks
//! and douses fire along the jet (30 s cooldown).

use std::sync::OnceLock;

use mod_api::{
    ClipBlock, ClipFluid, HostBlockStates, HostSide, InteractionResult, ItemPart, ParticleKey,
    ParticleOptions, ServerHost, SoundSource, Text, TooltipEvent, UseItemEvent,
};

use super::ready;
use crate::items::colored;
use crate::magic::data;

pub const DECANTER: &str = "dndclasses:decanter_of_endless_water";
pub const PUSH_BLOCKS: f64 = 4.0;
pub const REACH: f64 = 6.0;
pub const GEYSER_COOLDOWN_SECONDS: i64 = 30;
/// Vanilla's bucket reach.
const POUR_REACH: f64 = 5.0;
const READY_KEY: &str = "geyserReadyAt";

static PARTICLES: OnceLock<[ParticleKey; 2]> = OnceLock::new();

fn game_time(host: &mut dyn ServerHost, player: mod_api::PlayerRef) -> i64 {
    player
        .entity()
        .level(host)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

fn face_offset(face: mod_api::BlockFace) -> [i32; 3] {
    use mod_api::BlockFace as F;
    match face {
        F::Down => [0, -1, 0],
        F::Up => [0, 1, 0],
        F::North => [0, 0, -1],
        F::South => [0, 0, 1],
        F::West => [-1, 0, 0],
        _ => [1, 0, 0],
    }
}

/// The bucket half: a water source where the player looks. TODO(horizon-api): no bucket emptying
/// call, so waterlogging and the Nether's evaporation aren't handled.
fn pour(host: &mut dyn ServerHost, player: mod_api::PlayerRef) -> bool {
    let entity = player.entity();
    let (Some(eye), Some(look), Some(level)) = (
        entity.eye_position(host),
        entity.view_vector(host),
        entity.level(host),
    ) else {
        return false;
    };
    let end = [
        eye[0] + look[0] * POUR_REACH,
        eye[1] + look[1] * POUR_REACH,
        eye[2] + look[2] * POUR_REACH,
    ];
    let Some(hit) = level
        .clip(host, eye, end, ClipBlock::Outline, ClipFluid::None)
        .filter(|h| !h.miss)
    else {
        return false;
    };
    let replaceable = |host: &mut dyn ServerHost, p: [i32; 3]| {
        level
            .block_state(host, p)
            .is_some_and(|s| host.block_states().replaceable(s) == Some(true))
    };
    let pos = if replaceable(host, hit.block) {
        hit.block
    } else {
        let o = face_offset(hit.face);
        [
            hit.block[0] + o[0],
            hit.block[1] + o[1],
            hit.block[2] + o[2],
        ]
    };
    let (true, true, Some(water)) = (
        replaceable(host, pos),
        player.may_interact(host, pos).unwrap_or(false),
        host.block_state_id("minecraft:water"),
    ) else {
        return false;
    };
    let _ = level.set_block(
        host,
        pos,
        water,
        mod_api::BlockUpdateFlags::NEIGHBORS | mod_api::BlockUpdateFlags::CLIENTS,
    );
    let at = pos.map(|c| f64::from(c) + 0.5);
    level.play_sound(
        host,
        "minecraft:item.bucket.empty",
        at,
        SoundSource::Blocks,
        1.0,
        1.0,
    );
    true
}

fn geyser(
    host: &mut dyn ServerHost,
    player: mod_api::PlayerRef,
    stack: &mut mod_api::ItemStack,
) -> bool {
    let now = game_time(host, player);
    let left = data::ready_in(stack, READY_KEY, now);
    if left > 0 {
        let line = Text::translate(
            "item.dndclasses.decanter_of_endless_water.cooldown",
            vec![Text::literal(((left + 19) / 20).to_string())],
        );
        let _ = player.action_bar(host, colored(line, "gray"));
        return false;
    }
    data::set_ready_at(stack, READY_KEY, now + GEYSER_COOLDOWN_SECONDS * 20);
    let entity = player.entity();
    let (Some(eye), Some(look), Some(level), Some(pos)) = (
        entity.eye_position(host),
        entity.view_vector(host),
        entity.level(host),
        entity.position(host),
    ) else {
        return true;
    };
    let flat_len = (look[0] * look[0] + look[2] * look[2]).sqrt();
    let flat = if flat_len < 1.0e-2 {
        [0.0; 3]
    } else {
        [look[0] / flat_len, 0.0, look[2] / flat_len]
    };
    // Shove: a 1.6 blocks/tick start decays to roughly 4 blocks of travel on the ground.
    let r = REACH + 1.5;
    let near = level.entities_in(
        host,
        [pos[0] - r, pos[1] - r, pos[2] - r],
        [pos[0] + r, pos[1] + r, pos[2] + r],
    );
    for e in near.unwrap_or_default() {
        if e.id() == entity.id() {
            continue;
        }
        let Some(living) = host.living(e) else {
            continue;
        };
        if !living.alive(host).unwrap_or(false) || e.spectator(host).unwrap_or(false) {
            continue;
        }
        let Some(at) = e.position(host) else { continue };
        let to = [at[0] - pos[0], at[1] - pos[1], at[2] - pos[2]];
        let dist = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
        if dist > REACH
            || dist < 1.0e-6
            || (to[0] * look[0] + to[1] * look[1] + to[2] * look[2]) / dist < 0.5
        {
            continue;
        }
        let resist = 1.0
            - living
                .attribute_value(host, "minecraft:knockback_resistance")
                .unwrap_or(0.0);
        if resist <= 0.0 {
            continue;
        }
        let v = e.velocity(host).unwrap_or([0.0; 3]);
        e.set_velocity(
            host,
            [
                v[0] + flat[0] * 1.6 * resist,
                v[1] + 0.35 * resist,
                v[2] + flat[2] * 1.6 * resist,
            ],
        );
        e.clear_fire(host);
    }
    entity.clear_fire(host);
    // Put out fire along the jet.
    let air = host.block_state_id("minecraft:air");
    let mut d = 0.5;
    while d <= REACH {
        let c = [
            eye[0] + look[0] * d,
            eye[1] + look[1] * d,
            eye[2] + look[2] * d,
        ];
        let centre = c.map(|v| v.floor() as i32);
        for dx in -1..=1 {
            for dy in -2..=1 {
                for dz in -1..=1 {
                    let p = [centre[0] + dx, centre[1] + dy, centre[2] + dz];
                    let Some(state) = level.block_state(host, p) else {
                        continue;
                    };
                    let Some(s) = host.block_state_string(state) else {
                        continue;
                    };
                    if (s.starts_with("minecraft:fire") || s.starts_with("minecraft:soul_fire"))
                        && let Some(air) = air
                    {
                        let _ = level.set_block(
                            host,
                            p,
                            air,
                            mod_api::BlockUpdateFlags::NEIGHBORS
                                | mod_api::BlockUpdateFlags::CLIENTS,
                        );
                    } else if s.contains("campfire")
                        && s.contains("lit=true")
                        && let Some(out) = host.block_state_id(&s.replace("lit=true", "lit=false"))
                    {
                        let _ = level.set_block(
                            host,
                            p,
                            out,
                            mod_api::BlockUpdateFlags::NEIGHBORS
                                | mod_api::BlockUpdateFlags::CLIENTS,
                        );
                    }
                }
            }
        }
        if let Some([splash, bubble]) = PARTICLES.get().copied() {
            let p = [c[0], c[1] - 0.3, c[2]];
            level.send_particles(
                host,
                &ParticleOptions::simple(splash),
                None,
                p,
                [0.3; 3],
                0.2,
                8,
            );
            level.send_particles(
                host,
                &ParticleOptions::simple(bubble),
                None,
                p,
                [0.2; 3],
                0.05,
                3,
            );
        }
        d += 0.5;
    }
    level.play_sound(
        host,
        "minecraft:entity.generic.splash",
        pos,
        SoundSource::Players,
        1.0,
        0.7,
    );
    level.play_sound(
        host,
        "minecraft:block.bubble_column.upwards_inside",
        pos,
        SoundSource::Players,
        1.0,
        1.0,
    );
    true
}

pub struct Decanter;

#[mod_api::horizon_part]
impl ItemPart for Decanter {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        if player.entity().is_shift_key_down(host).unwrap_or(false) {
            let mut stack = event.stack.clone();
            if !geyser(host, player, &mut stack) {
                return Some(InteractionResult::Fail);
            }
            let living = host.living(player.entity())?;
            let _ = living.set_hand_item(host, event.hand, Some(stack));
            return Some(InteractionResult::Success);
        }
        Some(if pour(host, player) {
            InteractionResult::Success
        } else {
            InteractionResult::Pass
        })
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if data::is_identified(event.stack) {
            let line = Text::translate("item.dndclasses.decanter_of_endless_water.tooltip", vec![]);
            event.lines.push((colored(line, "gray"), u32::MAX));
        }
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLES.set([
        r.particle_key("minecraft:splash"),
        r.particle_key("minecraft:bubble_pop"),
    ]);
    let key = r.item_key(DECANTER);
    r.item_part(key, Decanter);
}
