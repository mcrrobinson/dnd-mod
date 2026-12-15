//! Portable Holes laid on walls (Java `PortableHolePassages`, `PortableHolePassageBlock`): a
//! passage 1 wide and 2 high (1x1 in a floor or ceiling), up to 6 deep, for 300 ticks. Each keeps
//! the blocks it replaced, puts every one back exactly when it closes, and pushes anyone inside
//! out to the nearer end. Using the cloth again, or right-clicking the passage, folds it early.
//! Saved with the world, so passages open at a stop close after the restart.

use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentError, BlockKey, BlockPart, BlockShapeKind, Compound, Holder,
    HostBlockStates, InteractionResult, PlayerRef, ServerHost, SoundSource, Tag, Text,
    UseWithoutItemEvent,
};

use super::say;
use crate::items::stack::{
    get_int, get_long, get_string, get_uuid, put_int, put_long, put_string, put_uuid,
};
use crate::items::staffs;

pub const PASSAGE: &str = "dndclasses:portable_hole_passage";
pub const MAX_DEPTH: i32 = 6;
pub const PASSAGE_TICKS: i64 = 300;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Passage {
    pub hole: u128,
    pub owner: u128,
    pub dimension: String,
    pub closes_at: i64,
    pub through: bool,
    pub depth: i32,
    /// (position, original block state string, depth index).
    pub blocks: Vec<([i32; 3], String, i32)>,
    pub front: [f64; 3],
    pub back: [f64; 3],
}

static PASSAGES: Mutex<Option<Vec<Passage>>> = Mutex::new(None);

fn with<R>(host: &mut dyn ServerHost, f: impl FnOnce(&mut Vec<Passage>) -> R) -> R {
    let mut guard = PASSAGES.lock().unwrap_or_else(|e| e.into_inner());
    let list = guard.get_or_insert_with(|| SAVED.get(host, Holder::Level).unwrap_or_default());
    let before = list.clone();
    let out = f(list);
    if *list != before {
        let _ = SAVED.set(host, Holder::Level, list.clone());
    }
    out
}

fn game_time(host: &dyn mod_api::Host) -> i64 {
    host.level("minecraft:overworld")
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

/// A block the passage replaces: anything solid. Air, plants, torches and liquids stay.
fn is_solid(
    host: &dyn mod_api::Host,
    level: mod_api::LevelRef,
    pos: [i32; 3],
) -> Option<mod_api::BlockState> {
    let state = level.block_state(host, pos)?;
    if host.block_states().replaceable(state) == Some(true) {
        return None;
    }
    let shape = level
        .block_shape(host, state, pos, BlockShapeKind::Collision)
        .unwrap_or_default();
    (!shape.is_empty()).then_some(state)
}

/// A solid block the passage can't take: unbreakable, a block entity, a passage, out of the world,
/// not the player's to change, or guarded by an obstacle (`ObstacleInteractions.isProtected`).
fn is_blocked(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: mod_api::LevelRef,
    pos: [i32; 3],
    state: mod_api::BlockState,
) -> bool {
    let states = host.block_states();
    let unbreakable = states.destroy_speed(state).is_some_and(|s| s < 0.0);
    let entity = states.has_block_entity(state) == Some(true);
    let passage = host
        .block_state_string(state)
        .is_some_and(|s| s.starts_with(PASSAGE));
    let inside = level.in_world_bounds(host, pos).unwrap_or(false);
    unbreakable
        || entity
        || passage
        || !inside
        || !player.may_interact(host, pos).unwrap_or(false)
        || crate::obstacles::interactions::is_protected(host, crate::obstacles::At { level, pos })
}

fn add(a: [i32; 3], b: [i32; 3], k: i32) -> [i32; 3] {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

/// Lays the hole on the clicked face (Java `PortableHoleItem.useOnBlock` + `open`).
pub fn lay(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hole: u128,
    hit: [i32; 3],
    face: [i32; 3],
) -> InteractionResult {
    let e = player.entity();
    let Some(level) = e.level(host) else {
        return InteractionResult::Fail;
    };
    let vertical = face[1] != 0;
    let inward = [-face[0], -face[1], -face[2]];
    let base = if vertical {
        hit
    } else {
        // At the player's height: the clicked block or the one below it.
        let feet = e.position(host).map_or(hit[1], |p| p[1].floor() as i32);
        [hit[0], feet.clamp(hit[1] - 1, hit[1]), hit[2]]
    };
    let name = player.name(host).unwrap_or_default();
    let refuse = |host: &mut dyn ServerHost, why: &str| {
        say(
            host,
            player,
            "item.dndclasses.portable_hole.refuse",
            vec![],
            "gray",
        );
        log::info!("[Magic] {name} couldn't lay a Portable Hole at {base:?} ({why})");
        InteractionResult::Fail
    };
    if !player.may_build(host).unwrap_or(false) {
        return refuse(host, "adventure");
    }
    let mut passage = Passage {
        hole,
        owner: player.uuid(),
        dimension: level.dimension().id(host).unwrap_or_default(),
        ..Passage::default()
    };
    for d in 0..MAX_DEPTH {
        let lower = add(base, inward, d);
        let slice: Vec<[i32; 3]> = if vertical {
            vec![lower]
        } else {
            vec![lower, add(lower, [0, 1, 0], 1)]
        };
        let solid: Vec<([i32; 3], mod_api::BlockState)> = slice
            .iter()
            .filter_map(|p| is_solid(host, level, *p).map(|s| (*p, s)))
            .collect();
        let blocked = solid
            .iter()
            .any(|(p, s)| is_blocked(host, player, level, *p, *s));
        if d == 0 && (solid.is_empty() || blocked) {
            return refuse(host, if blocked { "blocked" } else { "nothing" });
        }
        if solid.is_empty() {
            passage.through = true;
            break;
        }
        if blocked {
            break;
        }
        for (p, s) in solid {
            if let Some(text) = host.block_state_string(s) {
                passage.blocks.push((p, text, d));
            }
        }
        passage.depth = d + 1;
    }
    let bottom = [
        f64::from(base[0]) + 0.5,
        f64::from(base[1]),
        f64::from(base[2]) + 0.5,
    ];
    let inv = inward.map(f64::from);
    let depth = f64::from(passage.depth);
    passage.front = [bottom[0] - inv[0], bottom[1] - inv[1], bottom[2] - inv[2]];
    passage.back = [
        bottom[0] + inv[0] * depth,
        bottom[1] + inv[1] * depth,
        bottom[2] + inv[2] * depth,
    ];
    if vertical && inward[1] < 0 {
        passage.front = [bottom[0], bottom[1] + 1.0, bottom[2]];
        passage.back = [bottom[0], bottom[1] - depth, bottom[2]];
    }
    passage.closes_at = game_time(host) + PASSAGE_TICKS;
    let Some(hollow) = host.block_state_id(PASSAGE) else {
        return refuse(host, "no passage block");
    };
    let positions: Vec<[i32; 3]> = passage.blocks.iter().map(|b| b.0).collect();
    let (count, deep, through) = (positions.len(), passage.depth, passage.through);
    // Saved before the blocks change, so a crash can't lose the originals.
    with(host, |list| list.push(passage));
    for pos in positions {
        let _ = level.set_block(host, pos, hollow, staffs::flags());
    }
    let at = base.map(|c| f64::from(c) + 0.5);
    level.play_sound(
        host,
        "minecraft:item.armor.equip_leather",
        at,
        SoundSource::Blocks,
        1.0,
        0.5,
    );
    level.play_sound(
        host,
        "minecraft:block.portal.trigger",
        at,
        SoundSource::Blocks,
        0.15,
        2.0,
    );
    say(
        host,
        player,
        "item.dndclasses.portable_hole.laid",
        vec![Text::literal(deep.to_string())],
        "dark_aqua",
    );
    log::info!(
        "[Magic] {name} laid a Portable Hole at {base:?} facing {face:?}: {count} blocks, {deep} deep{}",
        if through { ", through" } else { "" }
    );
    InteractionResult::Success
}

/// Puts the blocks back and pushes out anyone inside.
fn close(host: &mut dyn ServerHost, passage: &Passage, why: &str) {
    let Some(level) = host.level(&passage.dimension) else {
        return;
    };
    push_out(host, level, passage);
    let mut restored = 0;
    for (pos, state, _) in &passage.blocks {
        let current = level
            .block_state(host, *pos)
            .and_then(|s| host.block_state_string(s));
        if current.as_deref().is_some_and(|c| c.starts_with(PASSAGE))
            && let Some(id) = host.block_state_id(state)
        {
            let _ = level.set_block(host, *pos, id, staffs::flags());
            restored += 1;
        }
    }
    log::info!("[Magic] Portable Hole closed ({why}): {restored} blocks back");
}

fn push_out(host: &mut dyn ServerHost, level: mod_api::LevelRef, passage: &Passage) {
    let Some(first) = passage.blocks.first() else {
        return;
    };
    let mut min = first.0.map(f64::from);
    let mut max = min;
    for (p, _, _) in &passage.blocks {
        for i in 0..3 {
            min[i] = min[i].min(f64::from(p[i]));
            max[i] = max[i].max(f64::from(p[i]) + 1.0);
        }
    }
    let shrink = |v: [f64; 3], k: f64| v.map(|c| c + k);
    for entity in level
        .entities_in(host, shrink(min, 0.05), shrink(max, -0.05))
        .unwrap_or_default()
    {
        if host.living(entity).and_then(|l| l.alive(host)) != Some(true) {
            continue;
        }
        let Some(at) = entity.position(host) else {
            continue;
        };
        let nearest = passage
            .blocks
            .iter()
            .min_by(|a, b| dist2(a.0, at).total_cmp(&dist2(b.0, at)))
            .map_or(0, |b| b.2);
        let back = passage.through && f64::from(nearest) >= f64::from(passage.depth) / 2.0;
        let to = if back { passage.back } else { passage.front };
        let _ = entity.stop_riding(host);
        let _ = entity.teleport_to(host, to, None);
        log::info!(
            "[Magic] Portable Hole closing pushes {} out the {}",
            entity.name(host).unwrap_or_default(),
            if back { "back" } else { "front" }
        );
    }
}

fn dist2(block: [i32; 3], at: [f64; 3]) -> f64 {
    (0..3)
        .map(|i| (f64::from(block[i]) + 0.5 - at[i]).powi(2))
        .sum()
}

/// Folds every passage of `hole` (the cloth used again, an Astral rift). True if one was open.
pub fn close_hole(host: &mut dyn ServerHost, hole: u128, why: &str) -> bool {
    let closing: Vec<Passage> = with(host, |list| {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(list)
            .into_iter()
            .partition(|p| p.hole == hole);
        *list = kept;
        gone
    });
    for p in &closing {
        close(host, p, why);
    }
    !closing.is_empty()
}

/// The passage holding `pos`, folded (right-click on it).
pub fn close_at(host: &mut dyn ServerHost, dimension: &str, pos: [i32; 3], why: &str) -> bool {
    let closing: Vec<Passage> = with(host, |list| {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(list)
            .into_iter()
            .partition(|p| p.dimension == dimension && p.blocks.iter().any(|b| b.0 == pos));
        *list = kept;
        gone
    });
    for p in &closing {
        close(host, p, why);
    }
    !closing.is_empty()
}

/// Whether a passage of `hole` is laid.
pub fn is_laid(host: &mut dyn ServerHost, hole: u128) -> bool {
    with(host, |list| list.iter().any(|p| p.hole == hole))
}

/// End of the server tick: closes passages whose time is up.
pub fn server_tick_end(host: &mut dyn ServerHost) {
    let now = game_time(host);
    let due: Vec<Passage> = with(host, |list| {
        if list.iter().all(|p| p.closes_at > now) {
            return Vec::new();
        }
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(list)
            .into_iter()
            .partition(|p| p.closes_at <= now);
        *list = kept;
        gone
    });
    for p in &due {
        close(host, p, "time");
    }
}

/// The passage block: right-click folds the whole passage.
pub struct PassageBlock;

#[mod_api::horizon_part]
impl BlockPart for PassageBlock {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let dimension = event.click.dimension.key().to_string();
        let name = host
            .player(event.click.player)
            .and_then(|p| p.name(host))
            .unwrap_or_default();
        close_at(
            host,
            &dimension,
            event.click.pos,
            &format!("{name} (right-click)"),
        );
        Some(InteractionResult::Success)
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let block: BlockKey = r.block_key(PASSAGE);
    r.block_part(block, PassageBlock);
}

fn vec3(v: [f64; 3]) -> Tag {
    Tag::List(v.iter().map(|c| Tag::Double(c.to_bits())).collect())
}

fn read_vec3(t: Option<&Tag>) -> [f64; 3] {
    let mut out = [0.0; 3];
    if let Some(Tag::List(l)) = t {
        for (i, c) in l.iter().take(3).enumerate() {
            if let Tag::Double(bits) = c {
                out[i] = f64::from_bits(*bits);
            }
        }
    }
    out
}

#[allow(clippy::ptr_arg)] // the codec signature is `fn(&T)` with T = Vec<Passage>
fn encode(list: &Vec<Passage>) -> Result<Compound, AttachmentError> {
    let passages = list
        .iter()
        .map(|p| {
            let mut c = Compound::new();
            put_uuid(&mut c, "Hole", p.hole);
            put_uuid(&mut c, "Owner", p.owner);
            put_string(&mut c, "Dimension", &p.dimension);
            put_long(&mut c, "ClosesAt", p.closes_at);
            put_int(&mut c, "Through", i32::from(p.through));
            put_int(&mut c, "Depth", p.depth);
            c.insert("Front".into(), vec3(p.front));
            c.insert("Back".into(), vec3(p.back));
            let blocks = p
                .blocks
                .iter()
                .map(|(pos, state, d)| {
                    let mut b = Compound::new();
                    b.insert("Pos".into(), Tag::IntArray(pos.to_vec()));
                    put_string(&mut b, "State", state);
                    put_int(&mut b, "D", *d);
                    Tag::Compound(b)
                })
                .collect();
            c.insert("Blocks".into(), Tag::List(blocks));
            Tag::Compound(c)
        })
        .collect();
    let mut root = Compound::new();
    root.insert("Passages".into(), Tag::List(passages));
    Ok(root)
}

fn decode(root: &Compound) -> Result<Vec<Passage>, AttachmentError> {
    let Some(Tag::List(list)) = root.get(&"Passages".into()) else {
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
                                get_int(b, "D").unwrap_or(0),
                            )
                        })
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Some(Passage {
                hole: get_uuid(c, "Hole")?,
                owner: get_uuid(c, "Owner").unwrap_or(0),
                dimension: get_string(c, "Dimension")?,
                closes_at: get_long(c, "ClosesAt").unwrap_or(0),
                through: get_int(c, "Through").unwrap_or(0) != 0,
                depth: get_int(c, "Depth").unwrap_or(0),
                blocks,
                front: read_vec3(c.get(&"Front".into())),
                back: read_vec3(c.get(&"Back".into())),
            })
        })
        .collect())
}

pub static SAVED: mod_api::AttachmentType<Vec<Passage>> = mod_api::AttachmentType {
    namespace: "dndclasses",
    name: "portable_hole_passages",
    default: Vec::new,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: false,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passages_round_trip() {
        let p = Passage {
            hole: 7,
            owner: 9,
            dimension: "minecraft:overworld".into(),
            closes_at: 300,
            through: true,
            depth: 2,
            blocks: vec![([1, 2, 3], "minecraft:stone".into(), 0)],
            front: [0.5, 64.0, 1.5],
            back: [0.5, 64.0, -1.5],
        };
        let saved = encode(&vec![p.clone()]).unwrap();
        assert_eq!(decode(&saved).unwrap(), vec![p]);
    }
}
