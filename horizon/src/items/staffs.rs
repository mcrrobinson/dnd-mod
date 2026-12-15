//! The elemental staffs (Java `Items/ExtendedSwordItem`, `ScheduledBlockRestore`): Staff of Fire,
//! Ice and Lightning. Wizard-only; right click fires a 40-block beam and sets off its blast where
//! it lands, then a 1 s cooldown. Fire carves a crater that fills back in; Ice turns the blocks
//! round the impact to ice and freezes living things; Lightning calls down up to 5 bolts.
//! Changed blocks go back 5 s later without block updates. The Monk's Staff has no ability.

use std::sync::{Mutex, OnceLock};

use mod_api::{
    ActiveEffect, AttachmentCodec, AttachmentError, AttachmentType, BlockState, BlockUpdateFlags,
    ClipBlock, ClipFluid, Compound, ExplosionInteraction, ExplosionSettings, Holder, HostSide,
    InteractionResult, ItemPart, LevelRef, ParticleKey, ParticleOptions, PlayerRef, ServerHost,
    Tag, Text, UseItemEvent,
};

use mod_api::HostBlockStates;

use crate::core::DndClass;
use crate::magic::data as magic_data;

pub const STAFF_OF_FIRE: &str = "dndclasses:staff_of_fire";
pub const STAFF_OF_ICE: &str = "dndclasses:staff_of_ice";
pub const STAFF_OF_LIGHTNING: &str = "dndclasses:staff_of_lightning";

pub const BEAM_RANGE: i32 = 40;
pub const CAST_COOLDOWN_TICKS: i32 = 20;
pub const MAX_LIGHTNING_BOLTS: usize = 5;
/// Restored blocks come back over this window, after the rest of the 5 seconds.
pub const RESTORE_TICKS: i32 = 20;
pub const RESTORE_DELAY_TICKS: i32 = 100 - RESTORE_TICKS;
pub const FREEZE_TICKS: i32 = 200;
pub const FREEZE_EFFECT: &str = "dndclasses:freeze";

/// Tell clients, don't update neighbours, no drops (Java `ScheduledBlockRestore.FLAGS`).
pub fn flags() -> BlockUpdateFlags {
    BlockUpdateFlags::CLIENTS | BlockUpdateFlags::KNOWN_SHAPE | BlockUpdateFlags::SUPPRESS_DROPS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Fire,
    Ice,
    Lightning,
}

static PARTICLES: OnceLock<[ParticleKey; 3]> = OnceLock::new();

/// The block offsets within `r` of the centre on each axis, nearest first (Java
/// `BlockPos.iterateOutwards`: by Manhattan distance).
pub fn outwards(r: i32) -> Vec<[i32; 3]> {
    let mut v = Vec::new();
    for x in -r..=r {
        for y in -r..=r {
            for z in -r..=r {
                v.push([x, y, z]);
            }
        }
    }
    v.sort_by_key(|p| p[0].abs() + p[1].abs() + p[2].abs());
    v
}

/// Only Wizards can wield the elemental staffs (Java `ExtendedSwordItem.canWield`).
pub fn can_wield(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::systems::lifecycle::class_of(host, player.uuid()) == DndClass::Wizard
}

/// An Evocation Wizard's Sculpt Spells spares `entity` (party members, pets).
fn sculpt_spares(host: &mut dyn ServerHost, player: PlayerRef, entity: mod_api::EntityRef) -> bool {
    use crate::classes::skills::wizard;
    wizard::is_evoker(host, player.uuid()) && wizard::spares(host, player.uuid(), entity)
}

struct Staff(Element);

#[mod_api::horizon_part]
impl ItemPart for Staff {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !can_wield(host, player) {
            let line = crate::items::colored(
                crate::items::tr_or(
                    "message.dndclasses.staff.wizard_only",
                    "Only Wizards can wield elemental staffs!",
                ),
                "red",
            );
            let _ = player.action_bar(host, line);
            return Some(InteractionResult::Fail);
        }
        if magic_data::is_dormant(event.stack) {
            let line = crate::items::colored(
                Text::translate("magic.dndclasses.tooltip.unidentified", vec![]),
                "gray",
            );
            let _ = player.action_bar(host, line);
            return Some(InteractionResult::Fail);
        }
        cast(host, player, self.0)?;
        let group = host.item_cooldown_group(event.stack);
        player.set_item_cooldown(host, &group, CAST_COOLDOWN_TICKS);
        Some(InteractionResult::Success)
    }
}

/// Hitting with a staff as a non-Wizard: Java cancels the attack with the same message.
pub fn attack_with(host: &mut dyn ServerHost, player: PlayerRef, held: &str) -> bool {
    if ![STAFF_OF_FIRE, STAFF_OF_ICE, STAFF_OF_LIGHTNING].contains(&held) || can_wield(host, player)
    {
        return true;
    }
    let line = crate::items::colored(
        crate::items::tr_or(
            "message.dndclasses.staff.wizard_only",
            "Only Wizards can wield elemental staffs!",
        ),
        "red",
    );
    let _ = player.action_bar(host, line);
    false
}

/// Fires the beam; `None` when it reaches no block (Java returns `fail` before the cooldown).
fn cast(host: &mut dyn ServerHost, player: PlayerRef, element: Element) -> Option<()> {
    let entity = player.entity();
    let level = entity.level(host)?;
    let start = entity.eye_position(host)?;
    let dir = entity.view_vector(host)?;
    let range = f64::from(BEAM_RANGE);
    let end = [
        start[0] + dir[0] * range,
        start[1] + dir[1] * range,
        start[2] + dir[2] * range,
    ];

    if let Some(keys) = PARTICLES.get() {
        let key = keys[element as usize];
        let points: Vec<[f64; 3]> = (0..BEAM_RANGE)
            .map(|i| {
                let i = f64::from(i);
                [
                    start[0] + dir[0] * i,
                    start[1] + dir[1] * i,
                    start[2] + dir[2] * i,
                ]
            })
            .collect();
        level.send_particles_at(
            host,
            &ParticleOptions::simple(key),
            None,
            &points,
            [0.0; 3],
            0.0,
            1,
        );
    }

    let hit = level.clip(host, start, end, ClipBlock::Collider, ClipFluid::None)?;
    if hit.miss {
        return None;
    }
    let hit_pos = hit.block;

    // Solid, breakable (no bedrock or obsidian) and no block entities.
    let mut saved: Vec<([i32; 3], BlockState)> = Vec::new();
    for off in outwards(3) {
        let pos = [
            hit_pos[0] + off[0],
            hit_pos[1] + off[1],
            hit_pos[2] + off[2],
        ];
        let Some(state) = level.block_state(host, pos) else {
            continue;
        };
        let states = host.block_states();
        let hardness = states.destroy_speed(state).unwrap_or(-1.0);
        if states.replaceable(state).unwrap_or(true)
            || !(0.0..=49.0).contains(&hardness)
            || states.has_block_entity(state).unwrap_or(true)
        {
            continue;
        }
        saved.push((pos, state));
    }

    let centre = [
        f64::from(hit_pos[0]),
        f64::from(hit_pos[1]),
        f64::from(hit_pos[2]),
    ];
    match element {
        Element::Fire => {
            let crater: Vec<_> = saved
                .into_iter()
                .filter(|(p, _)| {
                    let d = [p[0] - hit_pos[0], p[1] - hit_pos[1], p[2] - hit_pos[2]];
                    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= 9
                })
                .collect();
            let air = host.block_state_id("minecraft:air")?;
            for (pos, _) in &crater {
                let _ = level.set_block(host, *pos, air, flags());
            }
            let c = [centre[0] + 0.5, centre[1] + 0.5, centre[2] + 0.5];
            let _ = level.explode(
                host,
                Some(entity),
                c,
                3.0,
                true,
                ExplosionInteraction::None,
                ExplosionSettings::default(),
            );
            schedule(host, level, crater, air);
        }
        Element::Lightning => {
            let _ = level.explode(
                host,
                Some(entity),
                centre,
                3.0,
                false,
                ExplosionInteraction::None,
                ExplosionSettings::default(),
            );
            let mut targets: Vec<[i32; 3]> = saved
                .iter()
                .map(|(p, _)| [p[0], p[1] + 1, p[2]])
                .filter(|up| {
                    level
                        .block_state(host, *up)
                        .is_some_and(|s| host.block_states().replaceable(s) == Some(true))
                })
                .collect();
            // Sculpt Spells: no bolts within 3 blocks of an Evocation Wizard's party members or pets.
            if crate::classes::skills::wizard::is_evoker(host, player.uuid()) {
                let (min, max) = (
                    [centre[0] - 8.0, centre[1] - 8.0, centre[2] - 8.0],
                    [centre[0] + 8.0, centre[1] + 8.0, centre[2] + 8.0],
                );
                let mut spared: Vec<[f64; 3]> = Vec::new();
                for e in level.entities_in(host, min, max).unwrap_or_default() {
                    if host.living(e).is_some()
                        && sculpt_spares(host, player, e)
                        && let Some(at) = e.position(host)
                    {
                        spared.push(at);
                    }
                }
                targets.retain(|t| {
                    let at = [
                        f64::from(t[0]) + 0.5,
                        f64::from(t[1]),
                        f64::from(t[2]) + 0.5,
                    ];
                    !spared
                        .iter()
                        .any(|s| (0..3).map(|i| (s[i] - at[i]).powi(2)).sum::<f64>() < 9.0)
                });
            }
            shuffle(host, &mut targets);
            let dimension = player
                .dimension(host)
                .map(|d| d.to_string())
                .unwrap_or_default();
            // TODO(horizon-api): no way to set the bolt's channeler (Java `setChanneler`).
            for pos in targets.into_iter().take(MAX_LIGHTNING_BOLTS) {
                let at = [
                    f64::from(pos[0]) + 0.5,
                    f64::from(pos[1]),
                    f64::from(pos[2]) + 0.5,
                ];
                host.summon(&dimension, "minecraft:lightning_bolt", at, Compound::new());
            }
        }
        Element::Ice => {
            // Everything living in a 7 wide, 11 tall box round the impact freezes for 10 s.
            let min = [centre[0] - 3.0, centre[1] - 5.0, centre[2] - 3.0];
            let max = [centre[0] + 4.0, centre[1] + 6.0, centre[2] + 4.0];
            let freeze = host.effect_key(FREEZE_EFFECT);
            for e in level.entities_in(host, min, max).unwrap_or_default() {
                if e.spectator(host) == Some(true) || sculpt_spares(host, player, e) {
                    continue;
                }
                if let (Some(living), Some(key)) = (host.living(e), freeze) {
                    living.add_effect(
                        host,
                        &ActiveEffect::new(key, FREEZE_TICKS, 0, false, true, true),
                    );
                }
            }
            let _ = level.explode(
                host,
                Some(entity),
                centre,
                3.0,
                false,
                ExplosionInteraction::None,
                ExplosionSettings::default(),
            );
            let ice = host.block_state_id("minecraft:ice")?;
            for (pos, _) in &saved {
                let _ = level.set_block(host, *pos, ice, flags());
            }
            schedule(host, level, saved, ice);
        }
    }
    Some(())
}

/// Java's `Collections.shuffle` order isn't reproducible here; any fair shuffle will do.
// TODO(horizon-api): no server random on `ServerHost`; a time-seeded xorshift stands in.
fn shuffle<T>(_host: &mut dyn ServerHost, v: &mut [T]) {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64 | 1);
    for i in (1..v.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        v.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

// --- Scheduled restores ---

/// One staff's changed blocks, waiting to go back (Java `ScheduledBlockRestore.Task`).
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub dimension: String,
    pub blocks: Vec<([i32; 3], String)>,
    pub placeholder: String,
    pub ticks: i32,
    pub per_tick: usize,
}

static TASKS: Mutex<Option<Vec<Task>>> = Mutex::new(None);

/// Blocks per tick to restore `count` blocks over `window` ticks.
pub fn per_tick(count: usize, window: i32) -> usize {
    let window = window.max(1) as usize;
    count.div_ceil(window).max(1)
}

fn schedule(
    host: &mut dyn ServerHost,
    level: LevelRef,
    blocks: Vec<([i32; 3], BlockState)>,
    placeholder: BlockState,
) {
    schedule_restore(
        host,
        level,
        blocks,
        placeholder,
        RESTORE_DELAY_TICKS,
        RESTORE_TICKS,
    );
}

/// Java `ScheduledBlockRestore.schedule`: puts `blocks` back after `delay` ticks, spread over
/// `window` ticks, wherever the spot still holds `placeholder` or something replaceable. Also used
/// by the Immovable Rod.
pub fn schedule_restore(
    host: &mut dyn ServerHost,
    level: LevelRef,
    blocks: Vec<([i32; 3], BlockState)>,
    placeholder: BlockState,
    delay: i32,
    window: i32,
) {
    if blocks.is_empty() {
        return;
    }
    let mut blocks: Vec<_> = blocks
        .into_iter()
        .filter_map(|(p, s)| host.block_state_string(s).map(|s| (p, s)))
        .collect();
    shuffle(host, &mut blocks);
    let task = Task {
        dimension: level.dimension().id(host).unwrap_or_default(),
        per_tick: per_tick(blocks.len(), window),
        blocks,
        placeholder: host.block_state_string(placeholder).unwrap_or_default(),
        ticks: delay,
    };
    let Ok(mut tasks) = TASKS.lock() else { return };
    let list = tasks.get_or_insert_with(|| load(host));
    list.push(task);
    save(host, list);
}

/// End of the server tick: counts down, then restores a batch per tick. A block only goes back if
/// its spot still holds the placeholder or something replaceable.
pub fn server_tick_end(host: &mut dyn ServerHost) {
    let Ok(mut guard) = TASKS.lock() else { return };
    let tasks = guard.get_or_insert_with(|| load(host));
    if tasks.is_empty() {
        return;
    }
    let mut i = 0;
    while i < tasks.len() {
        let task = &mut tasks[i];
        task.ticks -= 1;
        if task.ticks <= 0
            && let Some(level) = host.level(&task.dimension)
        {
            for _ in 0..task.per_tick {
                let Some((pos, state)) = task.blocks.pop() else {
                    break;
                };
                let Some(target) = host.block_state_id(&state) else {
                    continue;
                };
                let current = level.block_state(host, pos);
                let current_str = current.and_then(|c| host.block_state_string(c));
                let replaceable =
                    current.is_some_and(|c| host.block_states().replaceable(c) == Some(true));
                if current_str.as_deref() == Some(task.placeholder.as_str()) || replaceable {
                    let _ = level.set_block(host, pos, target, flags());
                }
            }
        }
        if task.blocks.is_empty() {
            tasks.remove(i);
        } else {
            i += 1;
        }
    }
    save(host, tasks);
}

// Saved with the world, so pending restores finish after a restart (Java `PersistentState`).
#[allow(clippy::ptr_arg)] // the codec signature is `fn(&T)` with T = Vec<Task>
fn encode(tasks: &Vec<Task>) -> Result<Compound, AttachmentError> {
    let list = tasks
        .iter()
        .map(|t| {
            let mut c = Compound::new();
            c.insert("Dimension".into(), Tag::String(t.dimension.as_str().into()));
            c.insert("Ticks".into(), Tag::Int(t.ticks));
            c.insert("PerTick".into(), Tag::Int(t.per_tick as i32));
            c.insert(
                "Placeholder".into(),
                Tag::String(t.placeholder.as_str().into()),
            );
            let blocks = t
                .blocks
                .iter()
                .map(|(p, s)| {
                    let mut b = Compound::new();
                    b.insert("Pos".into(), Tag::IntArray(p.to_vec()));
                    b.insert("State".into(), Tag::String(s.as_str().into()));
                    Tag::Compound(b)
                })
                .collect();
            c.insert("Blocks".into(), Tag::List(blocks));
            Tag::Compound(c)
        })
        .collect();
    let mut root = Compound::new();
    root.insert("Tasks".into(), Tag::List(list));
    Ok(root)
}

fn decode(root: &Compound) -> Result<Vec<Task>, AttachmentError> {
    use crate::items::stack::{get_int, get_string};
    let Some(Tag::List(list)) = root.get(&"Tasks".into()) else {
        return Ok(Vec::new());
    };
    Ok(list
        .iter()
        .filter_map(|t| {
            let Tag::Compound(c) = t else { return None };
            let blocks = match c.get(&"Blocks".into()) {
                Some(Tag::List(b)) => b
                    .iter()
                    .filter_map(|b| {
                        let Tag::Compound(b) = b else { return None };
                        let Some(Tag::IntArray(p)) = b.get(&"Pos".into()) else {
                            return None;
                        };
                        (p.len() == 3).then(|| {
                            (
                                [p[0], p[1], p[2]],
                                get_string(b, "State").unwrap_or_default(),
                            )
                        })
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Some(Task {
                dimension: get_string(c, "Dimension")?,
                blocks,
                placeholder: get_string(c, "Placeholder").unwrap_or_default(),
                ticks: get_int(c, "Ticks").unwrap_or(0),
                per_tick: get_int(c, "PerTick").unwrap_or(1).max(1) as usize,
            })
        })
        .collect())
}

pub static RESTORES: AttachmentType<Vec<Task>> = AttachmentType {
    namespace: "dndclasses",
    name: "staff_restores",
    default: Vec::new,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: false,
};

fn load(host: &mut dyn ServerHost) -> Vec<Task> {
    RESTORES.get(host, Holder::Level).unwrap_or_default()
}

fn save(host: &mut dyn ServerHost, tasks: &[Task]) {
    let _ = RESTORES.set(host, Holder::Level, tasks.to_vec());
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLES.set([
        r.particle_key("minecraft:flame"),
        r.particle_key("minecraft:snowflake"),
        r.particle_key("minecraft:explosion"),
    ]);
    for (id, element) in [
        (STAFF_OF_FIRE, Element::Fire),
        (STAFF_OF_ICE, Element::Ice),
        (STAFF_OF_LIGHTNING, Element::Lightning),
    ] {
        let key = r.item_key(id);
        r.item_part(key, Staff(element));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outwards_is_nearest_first_and_covers_the_cube() {
        let v = outwards(3);
        assert_eq!(v.len(), 343);
        assert_eq!(v[0], [0, 0, 0]);
        assert_eq!(
            v[1..7]
                .iter()
                .map(|p| p[0].abs() + p[1].abs() + p[2].abs())
                .max(),
            Some(1)
        );
    }

    #[test]
    fn restores_spread_over_the_window() {
        assert_eq!(per_tick(343, 20), 18);
        assert_eq!(per_tick(5, 20), 1);
        assert_eq!(per_tick(0, 20), 1);
    }

    #[test]
    fn tasks_codec_round_trips() {
        let tasks = vec![Task {
            dimension: "minecraft:overworld".into(),
            blocks: vec![([1, 2, 3], "minecraft:stone".into())],
            placeholder: "minecraft:ice".into(),
            ticks: 80,
            per_tick: 1,
        }];
        assert_eq!(decode(&encode(&tasks).unwrap()).unwrap(), tasks);
    }
}
