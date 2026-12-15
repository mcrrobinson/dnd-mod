//! Placing obstacles from structure code (Java `ObstaclePlacer`, `StructureObstacles`, `ObstacleTierProcessor`).
//! Like chest loot, a block is only written when the canvas's chunk box holds it, so a piece spanning chunks
//! writes each block once. The block entity is written with the block: `Tier`, `Critical`, `GroupSeed` and the
//! per-type `Data`.

use std::sync::Mutex;

use mod_api::Compound;

use crate::core::nbt as cnbt;
use crate::d20::nbt;
use crate::world::layout::block::BlockSpec;
use crate::world::layout::canvas::{Canvas, Nbt, Pos};
use crate::world::layout::dir::Dir;
use crate::world::layout::place;
use crate::world::layout::random::JavaRandom;

use super::nature::{BEASTS_KEY, GUARDIAN_BEAST_ID, tag_for};
use super::physical::{CHASM_ID, TARGET_KEY};
use super::{BLOCK_ENTITY_ID, Tier};

/// Java `MathHelper.hashCode(int, int, int)`.
pub fn java_hash(x: i32, y: i32, z: i32) -> i64 {
    let l = i64::from(x.wrapping_mul(3_129_871))
        ^ i64::from(z).wrapping_mul(116_129_781)
        ^ i64::from(y);
    let l = l
        .wrapping_mul(l)
        .wrapping_mul(42_317_861)
        .wrapping_add(l.wrapping_mul(11));
    l >> 16
}

/// A group seed that only depends on where the group is, so every chunk of a structure agrees on it (Java
/// `StructureObstacles.seedAt`).
pub fn seed_at(pos: Pos) -> i64 {
    java_hash(pos[0], pos[1], pos[2])
        .wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64)
        .wrapping_add(0x0B57_AC1E)
}

/// The block entity a placed obstacle starts with.
fn block_entity(tier: Tier, critical: bool, group_seed: i64, data: Option<Nbt>) -> Nbt {
    let mut nbt = Nbt::compound()
        .with("id", Nbt::str(BLOCK_ENTITY_ID))
        .with("Tier", Nbt::str(tier.id()))
        .with("Critical", Nbt::Byte(i8::from(critical)))
        .with("ResealTicks", Nbt::Int(0))
        .with("OpenedAt", Nbt::Long(0))
        .with("GroupSeed", Nbt::Long(group_seed));
    if let Some(data) = data {
        nbt.put("Data", data);
    }
    nbt
}

/// The block id for `kind` (namespaced if it wasn't), interned: block specs hold `'static` names, and there are
/// only a few dozen obstacle ids.
fn id(kind: &str) -> &'static str {
    static IDS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let full = if kind.contains(':') {
        kind.to_string()
    } else {
        format!("dndclasses:{kind}")
    };
    let mut ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = ids.iter().find(|k| **k == full) {
        return known;
    }
    let leaked: &'static str = Box::leak(full.into_boxed_str());
    ids.push(leaked);
    leaked
}

fn place_with(
    c: &mut dyn Canvas,
    pos: Pos,
    kind: &str,
    tier: Tier,
    critical: bool,
    group_seed: i64,
    data: Option<Nbt>,
) -> bool {
    if !c.contains(pos) {
        return false;
    }
    c.set(pos, BlockSpec::new(id(kind)));
    c.block_entity(pos, block_entity(tier, critical, group_seed, data));
    true
}

/// Places one sealed obstacle block (`kind` with or without the `dndclasses:` namespace). Returns false if it was
/// outside the chunk box.
pub fn place(
    c: &mut dyn Canvas,
    pos: Pos,
    kind: &str,
    tier: Tier,
    critical: bool,
    group_seed: i64,
) -> bool {
    place_with(c, pos, kind, tier, critical, group_seed, None)
}

/// Fills the box between two corners with one obstacle group. Returns the blocks placed.
pub fn cuboid(
    c: &mut dyn Canvas,
    from: Pos,
    to: Pos,
    kind: &str,
    tier: Tier,
    critical: bool,
    group_seed: i64,
) -> usize {
    let mut placed = 0;
    for x in from[0].min(to[0])..=from[0].max(to[0]) {
        for y in from[1].min(to[1])..=from[1].max(to[1]) {
            for z in from[2].min(to[2])..=from[2].max(to[2]) {
                if place(c, [x, y, z], kind, tier, critical, group_seed) {
                    placed += 1;
                }
            }
        }
    }
    placed
}

/// Fills a doorway `width` wide (from `bottom_left` along `along`) and `height` tall with one group.
#[allow(clippy::too_many_arguments)]
pub fn doorway(
    c: &mut dyn Canvas,
    bottom_left: Pos,
    along: Dir,
    width: i32,
    height: i32,
    kind: &str,
    tier: Tier,
    critical: bool,
    group_seed: i64,
) -> usize {
    let [dx, _, dz] = along.offset();
    let to = [
        bottom_left[0] + dx * (width - 1),
        bottom_left[1] + height - 1,
        bottom_left[2] + dz * (width - 1),
    ];
    cuboid(c, bottom_left, to, kind, tier, critical, group_seed)
}

/// Lays a chasm's retracted bridge: `length` blocks from `near_corner` along `along` and `width` to its right.
#[allow(clippy::too_many_arguments)]
pub fn chasm(
    c: &mut dyn Canvas,
    near_corner: Pos,
    along: Dir,
    length: i32,
    width: i32,
    tier: Tier,
    critical: bool,
    group_seed: i64,
) -> usize {
    let [ax, _, az] = along.offset();
    let [rx, _, rz] = along.cw().offset();
    let far = [
        near_corner[0] + ax * (length - 1) + rx * (width - 1),
        near_corner[1],
        near_corner[2] + az * (length - 1) + rz * (width - 1),
    ];
    cuboid(c, near_corner, far, CHASM_ID, tier, critical, group_seed)
}

/// A winch (portcullis or bridge winch, or a fire curtain brazier) linked to the group at `target`. A winch
/// whose target is gone links itself to the nearest one on first use.
pub fn winch(
    c: &mut dyn Canvas,
    pos: Pos,
    kind: &str,
    target: Pos,
    tier: Tier,
    group_seed: i64,
) -> bool {
    let data = Nbt::compound().with(
        TARGET_KEY,
        Nbt::compound()
            .with("X", Nbt::Int(target[0]))
            .with("Y", Nbt::Int(target[1]))
            .with("Z", Nbt::Int(target[2])),
    );
    place_with(c, pos, kind, tier, false, group_seed, Some(data))
}

/// The UUID of a post's `index`th beast: placed beasts get a fixed one, so the post can list them up front.
pub fn beast_uuid(post: Pos, index: usize) -> u128 {
    let mut random = JavaRandom::new(seed_at(post) ^ index as i64);
    let most = (random.next_long() as u64 & !0xF000) | 0x4000; // version 4
    let least = (random.next_long() as u64 & 0x3FFF_FFFF_FFFF_FFFF) | 0x8000_0000_0000_0000;
    (u128::from(most) << 64) | u128::from(least)
}

fn uuid_ints(uuid: u128) -> Vec<i32> {
    (0..4)
        .map(|i| (uuid >> (96 - 32 * i)) as u32 as i32)
        .collect()
}

/// A Guardian Beast post at `post` with `beasts` mobs of `entity` beside it, already bound to it (tagged and
/// listed in the post's `Data.Beasts`). They spawn from the chunk holding the post, at the first `spots` that
/// chunk holds too, else on top of the post. Returns whether the post was in this chunk.
pub fn guardian_post(
    c: &mut dyn Canvas,
    post: Pos,
    entity: &str,
    spots: &[Pos],
    beasts: usize,
    tier: Tier,
    critical: bool,
) -> bool {
    if !c.contains(post) {
        return false;
    }
    let tag = tag_for(post);
    let mut uuids = Vec::new();
    let mut spot = 0;
    for i in 0..beasts {
        let mut at = [post[0], post[1] + 1, post[2]];
        while spot < spots.len() {
            let candidate = spots[spot];
            spot += 1;
            if c.contains(candidate) {
                at = candidate;
                break;
            }
        }
        // The Java faced each beast a random way from the world's random; worldgen here has none to share.
        let uuid = beast_uuid(post, i);
        let mut nbt = place::mob_nbt(entity, at, 0.0, true);
        place::tag(&mut nbt, &tag);
        nbt.put("UUID", Nbt::IntArray(uuid_ints(uuid)));
        c.entity(nbt);
        uuids.push(Nbt::Str(super::hidden::uuid_string(uuid)));
    }
    let data = (!uuids.is_empty()).then(|| Nbt::compound().with(BEASTS_KEY, Nbt::List(uuids)));
    place_with(
        c,
        post,
        GUARDIAN_BEAST_ID,
        tier,
        critical,
        seed_at(post),
        data,
    )
}

// ---------------------------------------------------------------- tier processor

/// The design's DC ladder by depth: the surface (0 or less) is Easy, floors 1-2 Medium, 3 and deeper Hard. Very
/// Hard is only set explicitly.
pub fn tier_for_depth(depth: i32) -> Tier {
    if depth <= 0 {
        Tier::Easy
    } else if depth <= 2 {
        Tier::Medium
    } else {
        Tier::Hard
    }
}

/// The saved group seed, made unique to one placement of a template (Java `ObstacleTierProcessor.mixSeed`).
pub fn mix_seed(saved: i64, origin: Pos) -> i64 {
    java_hash(origin[0], origin[1], origin[2]).wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64)
        ^ saved
}

/// `dndclasses:obstacle_tier` (Java `ObstacleTierProcessor`): an obstacle's template block entity as placed with
/// its origin at `origin`. `tier` wins, else `depth` picks one, else the saved tier stays (Medium if none).
// TODO(horizon-api): no structure processor registration, so templates can't run this yet; kept for when they
// can (and for structure code that copies template block entities by hand).
pub fn rewrite(
    saved: Option<&Compound>,
    origin: Pos,
    tier: Option<Tier>,
    depth: Option<i32>,
    critical: Option<bool>,
) -> Compound {
    let mut nbt = saved.cloned().unwrap_or_default();
    match tier.or(depth.map(tier_for_depth)) {
        Some(t) => cnbt::put_string(&mut nbt, "Tier", t.id()),
        None if cnbt::string(&nbt, "Tier").is_none() => {
            cnbt::put_string(&mut nbt, "Tier", Tier::Medium.id())
        }
        None => {}
    }
    if let Some(c) = critical {
        nbt::put_bool(&mut nbt, "Critical", c);
    }
    let seed = mix_seed(nbt::long(&nbt, "GroupSeed").unwrap_or(0), origin);
    nbt::put_long(&mut nbt, "GroupSeed", seed);
    nbt
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::layout::canvas::{BBox, Recorder};

    #[test]
    fn java_hash_matches() {
        // MathHelper.hashCode, worked with Java's wrapping int and long arithmetic
        assert_eq!(java_hash(0, 0, 0), 0);
        assert_eq!(java_hash(1, 2, 3), -33_674_130_277_896);
        assert_eq!(java_hash(100, 64, -200), 33_831_745_463_433);
    }

    #[test]
    fn depth_ladder() {
        assert_eq!(tier_for_depth(-1), Tier::Easy);
        assert_eq!(tier_for_depth(0), Tier::Easy);
        assert_eq!(tier_for_depth(2), Tier::Medium);
        assert_eq!(tier_for_depth(3), Tier::Hard);
    }

    #[test]
    fn rewrite_keeps_or_sets_tier() {
        let fresh = rewrite(None, [1, 2, 3], None, None, None);
        assert_eq!(cnbt::string(&fresh, "Tier").as_deref(), Some("medium"));
        let deep = rewrite(Some(&fresh), [1, 2, 3], None, Some(4), Some(true));
        assert_eq!(cnbt::string(&deep, "Tier").as_deref(), Some("hard"));
        assert!(nbt::bool_or(&deep, "Critical", false));
        assert_eq!(nbt::long(&fresh, "GroupSeed"), Some(mix_seed(0, [1, 2, 3])));
    }

    #[test]
    fn beast_uuids_are_v4_and_distinct() {
        let a = beast_uuid([0, 64, 0], 0);
        let b = beast_uuid([0, 64, 0], 1);
        assert_ne!(a, b);
        assert_eq!((a >> 76) & 0xF, 4);
        assert_eq!(uuid_ints(a).len(), 4);
    }

    #[test]
    fn guardian_post_binds_its_beasts() {
        let mut rec = Recorder::new(BBox::new([-16, 0, -16], [16, 128, 16]), 64);
        assert!(guardian_post(
            &mut rec,
            [0, 64, 0],
            "minecraft:wolf",
            &[[2, 64, 0]],
            2,
            Tier::Hard,
            false
        ));
        assert_eq!(rec.entities.len(), 2);
        let be = &rec.block_entities[&[0, 64, 0]];
        assert_eq!(be.get("Tier"), Some(&Nbt::str("hard")));
        match be.get("Data").and_then(|d| d.get(BEASTS_KEY)) {
            Some(Nbt::List(l)) => assert_eq!(l.len(), 2),
            other => panic!("no beasts: {other:?}"),
        }
    }
}
