//! The Immovable Rod (Java `ImmovableRodItem`, `ImmovableRodBlock`): fixes a rod block in the
//! air (or underfoot, looking down at nothing) for 60 s, after which the spot goes back. Using the
//! rod again, or the rod block, takes it down early.

use mod_api::HostBlockStates;
use mod_api::{
    BlockKey, BlockPart, ClipBlock, ClipFluid, Compound, HostSide, InteractionResult, ItemPart,
    ServerHost, SoundSource, Tag, Text, TooltipEvent, UseItemEvent, UseWithoutItemEvent,
};

use super::ready;
use crate::items::colored;
use crate::items::stack::{get_string, put_string};
use crate::items::staffs;
use crate::magic::data;

pub const ROD: &str = "dndclasses:immovable_rod";
pub const REACH: f64 = 4.0;
pub const AIR_DISTANCE: f64 = 2.5;
pub const HOLD_SECONDS: i32 = 60;
const PLACED_KEY: &str = "rod";

fn placed(stack: &mod_api::ItemStack) -> Option<Compound> {
    match data::get(stack)?.get(&PLACED_KEY.into()) {
        Some(Tag::Compound(c)) => Some(c.clone()),
        _ => None,
    }
}

fn placed_pos(c: &Compound) -> Option<[i32; 3]> {
    match c.get(&"Pos".into()) {
        Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
        _ => None,
    }
}

fn gray(host: &mut dyn ServerHost, player: mod_api::PlayerRef, key: &str) {
    let _ = player.action_bar(host, colored(Text::translate(key, vec![]), "gray"));
}

fn play(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: [i32; 3],
    sound: &str,
    volume: f32,
    pitch: f32,
) {
    let at = pos.map(|c| f64::from(c) + 0.5);
    level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
}

/// Takes a fixed rod down: puts back what was there. Whether there was one to recall.
fn recall(
    host: &mut dyn ServerHost,
    player: mod_api::PlayerRef,
    stack: &mut mod_api::ItemStack,
) -> bool {
    let Some(placed) = placed(stack) else {
        return false;
    };
    data::edit(stack, |c| {
        c.remove(&PLACED_KEY.into());
    });
    let (Some(pos), Some(dim)) = (placed_pos(&placed), get_string(&placed, "Dim")) else {
        return false;
    };
    let Some(level) = host.level(&dim) else {
        return false;
    };
    let here = level.block(host, pos).map(|b| b.id(host));
    if here.as_deref() != Some(ROD) {
        return false;
    }
    let original = get_string(&placed, "State").and_then(|s| host.block_state_id(&s));
    if let Some(original) = original {
        let _ = level.set_block(host, pos, original, staffs::flags());
    }
    play(
        host,
        level,
        pos,
        "minecraft:block.stone_button.click_off",
        1.0,
        1.4,
    );
    gray(host, player, "item.dndclasses.immovable_rod.recalled");
    true
}

pub struct Rod;

#[mod_api::horizon_part]
impl ItemPart for Rod {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        let group = host.item_cooldown_group(event.stack);
        player.set_item_cooldown(host, &group, 10);
        let living = host.living(player.entity())?;
        let mut stack = event.stack.clone();
        if recall(host, player, &mut stack) {
            let _ = living.set_hand_item(host, event.hand, Some(stack));
            return Some(InteractionResult::Success);
        }
        let entity = player.entity();
        let (eye, look, level, feet) = (
            entity.eye_position(host)?,
            entity.view_vector(host)?,
            entity.level(host)?,
            entity.position(host)?,
        );
        let end = [
            eye[0] + look[0] * REACH,
            eye[1] + look[1] * REACH,
            eye[2] + look[2] * REACH,
        ];
        let hit = level
            .clip(host, eye, end, ClipBlock::Outline, ClipFluid::None)
            .filter(|h| !h.miss);
        let pitch = entity.rotation(host).map_or(0.0, |r| r[1]);
        let under_feet = pitch >= 60.0 && hit.is_none();
        let replaceable = |host: &mut dyn ServerHost, p: [i32; 3]| {
            level
                .block_state(host, p)
                .is_some_and(|s| host.block_states().replaceable(s) == Some(true))
        };
        let pos = if under_feet {
            [
                feet[0].floor() as i32,
                (feet[1] - 1.0e-3).ceil() as i32 - 1,
                feet[2].floor() as i32,
            ]
        } else if let Some(h) = hit {
            if replaceable(host, h.block) {
                h.block
            } else {
                let [dx, dy, dz] = face_offset(h.face);
                [h.block[0] + dx, h.block[1] + dy, h.block[2] + dz]
            }
        } else {
            let p = [
                eye[0] + look[0] * AIR_DISTANCE,
                eye[1] + look[1] * AIR_DISTANCE,
                eye[2] + look[2] * AIR_DISTANCE,
            ];
            p.map(|c| c.floor() as i32)
        };
        let in_height = level
            .height(host)
            .is_some_and(|(min, h)| pos[1] >= min && pos[1] < min + h);
        let original = level.block_state(host, pos);
        let rod_state = host.block_state_id(ROD);
        // TODO(horizon-api): Java also checks the rod's collision shape against entities.
        let allowed = replaceable(host, pos)
            && in_height
            && player.may_interact(host, pos).unwrap_or(false)
            && !crate::obstacles::interactions::is_protected(
                host,
                crate::obstacles::At { level, pos },
            );
        let (Some(original), Some(rod_state), true) = (original, rod_state, allowed) else {
            gray(host, player, "item.dndclasses.immovable_rod.blocked");
            return Some(InteractionResult::Fail);
        };
        let _ = level.set_block(host, pos, rod_state, staffs::flags());
        staffs::schedule_restore(
            host,
            level,
            vec![(pos, original)],
            rod_state,
            HOLD_SECONDS * 20,
            1,
        );
        if under_feet {
            // Falling into the rod's top: lift them onto it so they stand there.
            entity.teleport_to(host, [feet[0], f64::from(pos[1]) + 1.0, feet[2]], None);
            entity.set_velocity(host, [0.0; 3]);
            entity.reset_fall_distance(host);
        }
        let dim = level.dimension().id(host).unwrap_or_default();
        let state = host.block_state_string(original).unwrap_or_default();
        data::edit(&mut stack, |c| {
            let mut p = Compound::new();
            p.insert("Pos".into(), Tag::IntArray(pos.to_vec()));
            put_string(&mut p, "Dim", &dim);
            put_string(&mut p, "State", &state);
            c.insert(PLACED_KEY.into(), Tag::Compound(p));
        });
        let _ = living.set_hand_item(host, event.hand, Some(stack));
        play(
            host,
            level,
            pos,
            "minecraft:block.stone_button.click_on",
            1.0,
            0.8,
        );
        play(host, level, pos, "minecraft:block.anvil.place", 0.3, 1.8);
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if !data::is_identified(event.stack) {
            return;
        }
        let line = Text::translate(
            "item.dndclasses.immovable_rod.tooltip",
            vec![Text::literal(HOLD_SECONDS.to_string())],
        );
        event.lines.push((colored(line, "gray"), u32::MAX));
        if let Some(pos) = placed(event.stack).as_ref().and_then(placed_pos) {
            let at = Text::literal(format!("{}, {}, {}", pos[0], pos[1], pos[2]));
            event.lines.push((
                colored(
                    Text::translate("item.dndclasses.immovable_rod.placed", vec![at]),
                    "dark_aqua",
                ),
                u32::MAX,
            ));
        }
    }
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

/// The fixed rod: using it takes it down (Java `ImmovableRodBlock.onUse`); the restore then finds
/// air and puts the original back.
pub struct RodBlock;

#[mod_api::horizon_part]
impl BlockPart for RodBlock {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let level = host.level(&event.click.dimension.key().to_string())?;
        let air = host.block_state_id("minecraft:air")?;
        let _ = level.set_block(host, event.click.pos, air, staffs::flags());
        play(
            host,
            level,
            event.click.pos,
            "minecraft:block.stone_button.click_on",
            1.0,
            1.4,
        );
        Some(InteractionResult::Success)
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let item = r.item_key(ROD);
    r.item_part(item, Rod);
    let block: BlockKey = r.block_key(ROD);
    r.block_part(block, RodBlock);
}
