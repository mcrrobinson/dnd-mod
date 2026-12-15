//! What the Underdark settlements' pieces add to the shared builder (Java `UnderdarkPiece`): pieces are laid
//! out round a centre facing their front (`Frame::Oriented`), with `y = 0` where you stand and the floor block
//! at `y = -1`; they level the cave floor, clear air with the liquids round it sealed off, use natural rock,
//! and house persistent residents and captives. Saved as `Center`, `Front` and `Seed`.

use crate::world::layout::block::{AIR, BlockSpec};
use crate::world::layout::builder::Builder;
use crate::world::layout::canvas::{Nbt, Probe};
use crate::world::layout::dir::Dir;
use crate::world::layout::place;

/// Natural Underdark rock for a spire's or wall's rough outside.
pub fn rock(b: &mut Builder<'_>) -> BlockSpec {
    let r = b.random.next_float();
    BlockSpec::new(if r < 0.45 {
        "minecraft:dripstone_block"
    } else if r < 0.75 {
        "minecraft:deepslate"
    } else if r < 0.92 {
        "minecraft:cobbled_deepslate"
    } else {
        "minecraft:tuff"
    })
}

/// Java `MathHelper.hashCode(x, y, z)`.
pub fn mc_hash(x: i32, y: i32, z: i32) -> i64 {
    let mut l = i64::from(x.wrapping_mul(3_129_871))
        ^ i64::from(z).wrapping_mul(116_129_781)
        ^ i64::from(y);
    l = l
        .wrapping_mul(l)
        .wrapping_mul(42_317_861)
        .wrapping_add(l.wrapping_mul(11));
    l >> 16
}

/// A cheap, repeatable hash of a local position, in [0, 1): the same in every chunk that builds the piece.
pub fn noise(seed: i64, a: i32, y: i32, b: i32) -> f32 {
    let mut h = mc_hash(a, y, b) ^ seed;
    h = h
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    h ^= ((h as u64) >> 29) as i64;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9_u64 as i64);
    (((h as u64) >> 40) & 0xFF_FFFF) as f32 / 0x100_0000 as f32
}

/// Whether a block is open: air, a liquid, or something replaceable (lichen, small fungi, webs).
pub fn open(p: &Probe) -> bool {
    p.soft()
}

/// The Underdark builder helpers, on the shared [`Builder`].
pub trait UnderdarkBuilder {
    /// Whether the block at local a/y/b (in this chunk) holds a liquid.
    fn fluid(&mut self, a: i32, y: i32, b: i32) -> bool;
    /// Air at local a/y/b.
    fn clear(&mut self, a: i32, y: i32, b: i32);
    /// Air from y1 to y2 in column a/b.
    fn clear_column(&mut self, a: i32, b: i32, y1: i32, y2: i32);
    /// Replaces a liquid at local a/y/b with `with`.
    fn seal(&mut self, a: i32, y: i32, b: i32, with: BlockSpec);
    /// Levels the cave floor in column a/b (Java `ground`).
    fn ground(
        &mut self,
        a: i32,
        b: i32,
        depth: i32,
        clear_to: i32,
        fill: BlockSpec,
        top: BlockSpec,
    );
    /// Sets `state` at local a/y/b only where it's open.
    fn solidify(&mut self, a: i32, y: i32, b: i32, state: BlockSpec);
    /// A lantern hanging on a chain `chain` long from the ceiling block above `top`.
    fn hanging_lantern(&mut self, a: i32, top: i32, b: i32, chain: i32, lantern: &'static str);
    /// A standing lantern.
    fn standing_lantern(&mut self, a: i32, y: i32, b: i32, lantern: &'static str);
    /// A persistent resident of `id` kept within `range` blocks of this spot.
    fn resident(
        &mut self,
        a: i32,
        y: i32,
        b: i32,
        id: &str,
        range: i32,
        setup: &mut dyn FnMut(&mut Nbt),
    );
    /// A kneeling captive of `id`, facing `facing` (local).
    fn captive(&mut self, a: i32, y: i32, b: i32, id: &str, facing: Dir);
}

/// The chain block (26.3 renamed `minecraft:chain` to `minecraft:iron_chain`).
pub const CHAIN: &str = "minecraft:iron_chain";

impl UnderdarkBuilder for Builder<'_> {
    fn fluid(&mut self, a: i32, y: i32, b: i32) -> bool {
        self.get(a, y, b).is_some_and(|p| p.fluid)
    }

    fn clear(&mut self, a: i32, y: i32, b: i32) {
        self.set(a, y, b, AIR);
    }

    fn clear_column(&mut self, a: i32, b: i32, y1: i32, y2: i32) {
        for y in y1..=y2 {
            self.set(a, y, b, AIR);
        }
    }

    fn seal(&mut self, a: i32, y: i32, b: i32, with: BlockSpec) {
        if self.fluid(a, y, b) {
            self.set(a, y, b, with);
        }
    }

    fn ground(
        &mut self,
        a: i32,
        b: i32,
        depth: i32,
        clear_to: i32,
        fill: BlockSpec,
        top: BlockSpec,
    ) {
        for y in -depth..=-1 {
            if self.get(a, y, b).is_some_and(|p| open(&p)) {
                self.set(a, y, b, if y == -1 { top } else { fill });
            }
        }
        self.seal(a, -depth - 1, b, fill);
        self.clear_column(a, b, 0, clear_to);
        self.seal(a, clear_to + 1, b, fill);
    }

    fn solidify(&mut self, a: i32, y: i32, b: i32, state: BlockSpec) {
        if self.get(a, y, b).is_some_and(|p| open(&p)) {
            self.set(a, y, b, state);
        }
    }

    fn hanging_lantern(&mut self, a: i32, top: i32, b: i32, chain: i32, lantern: &'static str) {
        let mut y = top;
        while y > top - chain {
            self.set(a, y, b, BlockSpec::new(CHAIN));
            y -= 1;
        }
        self.set(
            a,
            top - chain,
            b,
            BlockSpec::new(lantern).flag("hanging", true),
        );
    }

    fn standing_lantern(&mut self, a: i32, y: i32, b: i32, lantern: &'static str) {
        self.set(a, y, b, BlockSpec::new(lantern).flag("hanging", false));
    }

    fn resident(
        &mut self,
        a: i32,
        y: i32,
        b: i32,
        id: &str,
        range: i32,
        setup: &mut dyn FnMut(&mut Nbt),
    ) {
        let home = self.pos(a, y, b);
        self.npc(a, y, b, id, |nbt| {
            nbt.put("PersistenceRequired", Nbt::Byte(1));
            // Mob.setPositionTarget: saved by 26.3 mobs as home_pos / home_radius.
            nbt.put("home_pos", Nbt::pos(home));
            nbt.put("home_radius", Nbt::Int(range));
            setup(nbt);
        });
    }

    fn captive(&mut self, a: i32, y: i32, b: i32, id: &str, facing: Dir) {
        let yaw = self.dir(facing).yaw();
        self.npc(a, y, b, id, |nbt| {
            nbt.put(
                "Rotation",
                Nbt::List(vec![Nbt::Float(yaw), Nbt::Float(0.0)]),
            );
            nbt.put("NoAI", Nbt::Byte(1));
            nbt.put("PersistenceRequired", Nbt::Byte(1));
            // Read by `entities::underdark::drow::is_captive` (drow leave captives be). TODO(port): `Captives` freeing,
            // reputation and walking off. The Java also crouched the mob (EntityPose.CROUCHING), which vanilla NBT can't carry.
            place::attach(
                nbt,
                "captive",
                Nbt::compound().with("captive", Nbt::Byte(1)),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_noise_are_stable() {
        // MathHelper.hashCode(0, 0, 0) is 0.
        assert_eq!(mc_hash(0, 0, 0), 0);
        let n = noise(42, 3, -10, 7);
        assert!((0.0..1.0).contains(&n));
        assert_eq!(n, noise(42, 3, -10, 7));
    }
}
