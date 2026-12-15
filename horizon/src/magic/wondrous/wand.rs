//! The Wand of Magic Missiles (Java `WandOfMagicMissilesItem`, `MagicMissiles`): 7 charges, three
//! 2-damage darts at the nearest hostile in a 30° cone within 24 blocks. When the last charge is
//! spent, roll a d20: on a 1 the wand crumbles. Regains 1d6+1 at dawn and after a long rest.

use std::sync::OnceLock;

use mod_api::{
    EntityRef, HostSide, InteractionResult, ItemBarEvent, ItemPart, MobCategory, ParticleKey,
    ParticleOptions, PlayerRef, ServerHost, SoundSource, Text, TooltipEvent, UseItemEvent,
};

use super::{die, ready};
use crate::items::colored;
use crate::magic::data;

pub const WAND: &str = "dndclasses:wand_of_magic_missiles";
pub const MAX_CHARGES: i32 = 7;
pub const DARTS: i32 = 3;
pub const DART_DAMAGE: f32 = 2.0;
pub const RANGE: f64 = 24.0;
pub const CONE_DEGREES: f64 = 30.0;
const BAR_COLOR: u32 = 0x9F7FFF;

static PARTICLES: OnceLock<[ParticleKey; 3]> = OnceLock::new();

pub fn charges(stack: &mod_api::ItemStack) -> i32 {
    data::charges(stack, MAX_CHARGES).clamp(0, MAX_CHARGES)
}

/// Regains 1d6+1 charges, up to 7.
pub fn recharge(stack: &mut mod_api::ItemStack) {
    let before = charges(stack);
    if before < MAX_CHARGES {
        data::set_charges(stack, MAX_CHARGES.min(before + 1 + die(6)));
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f64; 3], k: f64) -> [f64; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn normalize(a: [f64; 3]) -> [f64; 3] {
    let l = len(a);
    if l < 1e-9 { a } else { scale(a, 1.0 / l) }
}

fn centre(host: &dyn mod_api::Host, e: EntityRef) -> Option<[f64; 3]> {
    let [min, max] = e.bounding_box(host)?;
    Some([
        (min[0] + max[0]) / 2.0,
        (min[1] + max[1]) / 2.0,
        (min[2] + max[2]) / 2.0,
    ])
}

/// Whether `to` (unnormalised, from the eye) lies within the cone around `look` and range.
pub fn in_cone(to: [f64; 3], look: [f64; 3]) -> bool {
    let dist = len(to);
    dist <= RANGE
        && dist > 0.01
        && dot(scale(to, 1.0 / dist), look) >= CONE_DEGREES.to_radians().cos()
}

fn find_target(host: &mut dyn ServerHost, player: PlayerRef) -> Option<EntityRef> {
    let me = player.entity();
    let (eye, look, level, pos) = (
        me.eye_position(host)?,
        me.view_vector(host)?,
        me.level(host)?,
        me.position(host)?,
    );
    let me_living = host.living(me)?;
    let r = RANGE;
    let candidates = level.entities_in(host, sub(pos, [r, r, r]), add(pos, [r, r, r]))?;
    let mut best: Option<(f64, EntityRef)> = None;
    for e in candidates {
        if e.id() == me.id() {
            continue;
        }
        let Some(living) = host.living(e) else {
            continue;
        };
        if !living.alive(host).unwrap_or(false) {
            continue;
        }
        let hostile = e.classification(host) == Some(MobCategory::Monster)
            || host
                .mob(e)
                .and_then(|m| m.target(host))
                .is_some_and(|t| t.entity().id() == me.id());
        let Some(c) = centre(host, e) else { continue };
        if !hostile
            || !in_cone(sub(c, eye), look)
            || !me_living.has_line_of_sight(host, e).unwrap_or(false)
        {
            continue;
        }
        let d2 = dot(
            sub(e.position(host).unwrap_or(c), pos),
            sub(e.position(host).unwrap_or(c), pos),
        );
        if best.is_none_or(|(b, _)| d2 < b) {
            best = Some((d2, e));
        }
    }
    best.map(|(_, e)| e)
}

/// Java `MagicMissiles.fire`: the darts' curving trails, the sounds, and the damage. Also for the
/// classes package's Magic Missile spell.
pub fn fire(
    host: &mut dyn ServerHost,
    caster: EntityRef,
    target: EntityRef,
    darts: i32,
    dart_damage: f32,
) -> bool {
    let (Some(eye), Some(look), Some(level), Some(to)) = (
        caster.eye_position(host),
        caster.view_vector(host),
        caster.level(host),
        centre(host, target),
    ) else {
        return false;
    };
    let from = add(add(eye, scale(look, 0.6)), [0.0, -0.2, 0.0]);
    let dir = sub(to, from);
    let side = cross(dir, [0.0, 1.0, 0.0]);
    let side = if dot(side, side) < 1.0e-4 {
        [1.0, 0.0, 0.0]
    } else {
        normalize(side)
    };
    let up = normalize(cross(side, dir));
    let bow = (len(dir) * 0.2).min(2.0);
    let bends = [
        scale(side, bow),
        scale(side, -bow),
        scale(up, bow),
        scale(up, -bow),
        scale(add(side, up), bow * 0.7),
    ];
    let steps = ((len(dir) * 3.0) as usize).max(8);
    if let Some([hit, rod, _]) = PARTICLES.get().copied() {
        let mut hits = Vec::new();
        let mut rods = Vec::new();
        for d in 0..darts.max(0) as usize {
            let bend = bends[d % bends.len()];
            for i in 0..=steps {
                let t = i as f64 / steps as f64;
                let p = add(add(from, scale(dir, t)), scale(bend, 4.0 * t * (1.0 - t)));
                hits.push(p);
                if i % 3 == 0 {
                    rods.push(p);
                }
            }
        }
        level.send_particles_at(
            host,
            &ParticleOptions::simple(hit),
            None,
            &hits,
            [0.0; 3],
            0.0,
            1,
        );
        level.send_particles_at(
            host,
            &ParticleOptions::simple(rod),
            None,
            &rods,
            [0.0; 3],
            0.0,
            1,
        );
    }
    let category = if host.player(caster.known_uuid(host).unwrap_or(0)).is_some() {
        SoundSource::Players
    } else {
        SoundSource::Hostile
    };
    if let Some(at) = caster.position(host) {
        level.play_sound(
            host,
            "minecraft:entity.evoker.cast_spell",
            at,
            category,
            0.8,
            1.6,
        );
    }
    if let Some(at) = target.position(host) {
        level.play_sound(
            host,
            "minecraft:block.amethyst_block.hit",
            at,
            category,
            1.0,
            1.2,
        );
    }
    target
        .hurt(
            host,
            "minecraft:indirect_magic",
            dart_damage * darts as f32,
            Some(caster),
            Some(caster),
        )
        .unwrap_or(false)
}

pub struct Wand;

#[mod_api::horizon_part]
impl ItemPart for Wand {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        let mut charges = charges(event.stack);
        let gray = |key: &str| colored(Text::translate(key, vec![]), "gray");
        if charges <= 0 {
            let _ = player.action_bar(host, gray("item.dndclasses.wand_of_magic_missiles.empty"));
            return Some(InteractionResult::Fail);
        }
        let Some(target) = find_target(host, player) else {
            let _ = player.action_bar(
                host,
                gray("item.dndclasses.wand_of_magic_missiles.no_target"),
            );
            return Some(InteractionResult::Fail);
        };
        fire(host, player.entity(), target, DARTS, DART_DAMAGE);
        let group = host.item_cooldown_group(event.stack);
        player.set_item_cooldown(host, &group, 10);
        let creative = player.abilities(host).is_some_and(|a| a.instabuild);
        let mut stack = event.stack.clone();
        if !creative {
            charges -= 1;
            data::set_charges(&mut stack, charges);
        }
        let living = host.living(player.entity())?;
        if charges == 0 {
            let roll = die(20);
            if roll == 1 {
                let line = colored(
                    Text::translate("item.dndclasses.wand_of_magic_missiles.crumbles", vec![]),
                    "dark_red",
                );
                let _ = player.tell(host, line);
                crate::magic::attunement::play(
                    host,
                    player,
                    "minecraft:entity.item.break",
                    1.0,
                    0.8,
                );
                let entity = player.entity();
                if let (Some(level), Some(pos), Some([_, _, ash])) = (
                    entity.level(host),
                    entity.position(host),
                    PARTICLES.get().copied(),
                ) {
                    level.send_particles(
                        host,
                        &ParticleOptions::simple(ash),
                        None,
                        [pos[0], pos[1] + 1.0, pos[2]],
                        [0.3; 3],
                        0.02,
                        30,
                    );
                }
                let _ = living.set_hand_item(host, event.hand, stack.shrink(1));
                return Some(InteractionResult::Success);
            }
            let line = Text::translate(
                "item.dndclasses.wand_of_magic_missiles.spent",
                vec![Text::literal(roll.to_string())],
            );
            let _ = player.action_bar(host, colored(line, "gray"));
        }
        let _ = living.set_hand_item(host, event.hand, Some(stack));
        Some(InteractionResult::Success)
    }

    fn item_bar(&self, _host: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        let c = charges(event.stack);
        if data::is_identified(event.stack) && c < MAX_CHARGES {
            *event.bar = Some((
                (13.0 * c as f32 / MAX_CHARGES as f32).round() as i32,
                BAR_COLOR,
            ));
        }
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if !data::is_identified(event.stack) {
            return;
        }
        let args = vec![
            Text::literal(charges(event.stack).to_string()),
            Text::literal(MAX_CHARGES.to_string()),
        ];
        let line = colored(
            Text::translate("item.dndclasses.wand_of_magic_missiles.charges", args),
            "light_purple",
        );
        event.lines.push((line, u32::MAX));
        let desc = colored(
            Text::translate("item.dndclasses.wand_of_magic_missiles.tooltip", vec![]),
            "gray",
        );
        event.lines.push((desc, u32::MAX));
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLES.set([
        r.particle_key("minecraft:enchanted_hit"),
        r.particle_key("minecraft:end_rod"),
        r.particle_key("minecraft:ash"),
    ]);
    let key = r.item_key(WAND);
    r.item_part(key, Wand);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cone_is_thirty_degrees_and_24_blocks() {
        assert!(in_cone([0.0, 0.0, 10.0], [0.0, 0.0, 1.0]));
        assert!(!in_cone([0.0, 0.0, 25.0], [0.0, 0.0, 1.0]));
        assert!(!in_cone([10.0, 0.0, 10.0], [0.0, 0.0, 1.0]));
        assert!(in_cone([4.0, 0.0, 10.0], [0.0, 0.0, 1.0]));
    }
}
