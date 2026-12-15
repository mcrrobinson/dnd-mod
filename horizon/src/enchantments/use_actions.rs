//! Right-click enchantments: Lunge (Java `ClassEvents`, second `UseItemCallback`) and
//! Invulnerability (Java `Invulnerability`).

use std::sync::OnceLock;

use mod_api::{
    ActiveEffect, Flow, HostSide, InteractionResult, ParticleKey, ParticleOptions,
    RightClickItemEvent, ServerHost,
};

use super::{INVULNERABILITY, INVULNERABILITY_EFFECT, LUNGE};
use crate::items::stack;

/// Java `Invulnerability.DURATION_TICKS`.
pub const INVULNERABILITY_TICKS: i32 = 40;
/// Cooldown after use: 20 s at level I, 10 s at level II.
pub const INVULNERABILITY_COOLDOWN: i32 = 400;
pub const INVULNERABILITY_COOLDOWN_LEVEL_2: i32 = 200;
/// Lunge's cooldown, 5 s.
pub const LUNGE_COOLDOWN: i32 = 100;

static CLOUD: OnceLock<ParticleKey> = OnceLock::new();

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = CLOUD.set(r.particle_key("minecraft:cloud"));
}

pub fn invulnerability_cooldown(level: u32) -> i32 {
    if level >= 2 {
        INVULNERABILITY_COOLDOWN_LEVEL_2
    } else {
        INVULNERABILITY_COOLDOWN
    }
}

/// The push a Lunge of `level` gives along the look vector: 1 block/tick per level, plus 0.3 up.
pub fn lunge_motion(look: [f64; 3], level: u32) -> [f64; 3] {
    let strength = f64::from(level);
    [look[0] * strength, 0.3, look[2] * strength]
}

pub fn right_click_item(host: HostSide, event: &mut RightClickItemEvent<'_>) -> Flow {
    let HostSide::Server(host) = host else {
        return Flow::Continue;
    };
    let stack = event.click.stack;
    let invulnerability = stack::enchantment_level(stack, INVULNERABILITY);
    let lunge = stack::enchantment_level(stack, LUNGE);
    if invulnerability == 0 && lunge == 0 {
        return Flow::Continue;
    }
    let Some(player) = host.player(event.click.player) else {
        return Flow::Continue;
    };
    let group = host.item_cooldown_group(stack);
    let cooling = player.has_item_cooldown(host, &group).unwrap_or(false);

    // Java registers Invulnerability's callback first; a used Invulnerability ends the click.
    if invulnerability > 0 {
        if cooling {
            return Flow::Continue;
        }
        activate_invulnerability(host, player, &group, invulnerability);
        *event.cancellation_result = InteractionResult::Success;
        return Flow::Cancel;
    }
    if cooling {
        *event.cancellation_result = InteractionResult::Fail;
        return Flow::Cancel;
    }
    let entity = player.entity();
    let look = entity.view_vector(host).unwrap_or([0.0, 0.0, 0.0]);
    entity.push(host, lunge_motion(look, lunge));
    player.set_item_cooldown(host, &group, LUNGE_COOLDOWN);
    lunge_effects(host, entity);
    *event.cancellation_result = InteractionResult::Success;
    Flow::Cancel
}

fn activate_invulnerability(
    host: &mut dyn ServerHost,
    player: mod_api::PlayerRef,
    group: &str,
    level: u32,
) {
    if let (Some(key), Some(living)) = (
        host.effect_key(INVULNERABILITY_EFFECT),
        host.living(player.entity()),
    ) {
        living.add_effect(
            host,
            &ActiveEffect::new(key, INVULNERABILITY_TICKS, 0, false, true, true),
        );
    }
    player.set_item_cooldown(host, group, invulnerability_cooldown(level));
}

/// The cloud puff the Java sent as `S2C_LUNGE_EFFECTS_PACKET` to the player and those tracking
/// them; server particles reach the same players.
fn lunge_effects(host: &mut dyn ServerHost, entity: mod_api::EntityRef) {
    let (Some(level), Some(pos), Some(cloud)) =
        (entity.level(host), entity.position(host), CLOUD.get())
    else {
        return;
    };
    level.send_particles(
        host,
        &ParticleOptions::simple(*cloud),
        None,
        [pos[0], pos[1] + 0.5, pos[2]],
        [0.3, 0.2, 0.3],
        0.02,
        12,
    );
}

/// Older versions left the saved Invulnerable flag on; clear it when a player joins.
pub fn player_logged_in(host: &mut dyn ServerHost, player: u128) {
    if let Some(p) = host.player(player) {
        let e = p.entity();
        if e.permanently_invulnerable(host) == Some(true) {
            e.set_invulnerable(host, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lunge_scales_horizontal_motion_by_level() {
        assert_eq!(lunge_motion([0.6, -0.5, 0.8], 2), [1.2, 0.3, 1.6]);
        assert_eq!(invulnerability_cooldown(1), 400);
        assert_eq!(invulnerability_cooldown(2), 200);
    }
}
