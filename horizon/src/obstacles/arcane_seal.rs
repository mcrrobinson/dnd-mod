//! Arcane Seals (Java `ArcaneSealType`): a violet glyph wall filling a doorway, dispelled with an Arcana check.
//! - Lesser: Wizards (primary) and Warlocks (secondary). Anyone can mine it instead (hardness 50), but each block
//!   lashes out for 6 magic damage and Weakness I for 30 seconds.
//! - Greater: gold-rimmed, Wizards only, and can't be broken by hand.
//!
//! Nobody can dispel either while under the Beholder's Anti-Magic.

use std::sync::{Arc, RwLock};

use mod_api::{ActiveEffect, PlayerRef, ServerHost};

use crate::core::DndClass;
use crate::d20::checks::Eligibility;
use crate::d20::scores::Skill;

use super::{At, FUMBLE_DAMAGE, Look, ObstacleType, particle, register_type};

pub const BACKLASH_DAMAGE: f32 = 2.0;
pub const FUMBLE_WEAKNESS_TICKS: i32 = 200;
pub const BREAK_DAMAGE: f32 = 6.0;
pub const BREAK_WEAKNESS_TICKS: i32 = 600;
pub const LESSER_ID: &str = "dndclasses:lesser_arcane_seal";
pub const GREATER_ID: &str = "dndclasses:greater_arcane_seal";

/// Whether Anti-Magic stops this player (and tells them so). From the mobs package (the Beholder).
pub type AntiMagic = fn(&mut dyn ServerHost, PlayerRef) -> bool;
// TODO(merge): mobs — `obstacles::arcane_seal::set_anti_magic(anti_magic_effect::blocks)`.
static ANTI_MAGIC: RwLock<Option<AntiMagic>> = RwLock::new(None);

pub fn set_anti_magic(f: AntiMagic) {
    if let Ok(mut a) = ANTI_MAGIC.write() {
        *a = Some(f);
    }
}

pub struct ArcaneSeal {
    pub greater: bool,
}

pub(crate) fn register_types() {
    register_type(Arc::new(ArcaneSeal { greater: false }));
    register_type(Arc::new(ArcaneSeal { greater: true }));
}

fn hurt_and_weaken(host: &mut dyn ServerHost, player: PlayerRef, damage: f32, weakness: i32) {
    let me = player.entity();
    let _ = me.hurt(host, "minecraft:magic", damage, None, None);
    if weakness > 0
        && let (Some(l), Some(key)) = (host.living(me), host.effect_key("minecraft:weakness"))
    {
        l.add_effect(
            host,
            &ActiveEffect::new(key, weakness, 0, false, true, true),
        );
    }
}

impl ObstacleType for ArcaneSeal {
    fn id(&self) -> &str {
        if self.greater { GREATER_ID } else { LESSER_ID }
    }

    fn look(&self) -> Look {
        // Java: amethyst sounds, light 7 sealed and 2 open
        Look {
            sounds: "minecraft:amethyst_block",
            light: (7, 2),
        }
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Arcana)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        match class {
            DndClass::Wizard => Eligibility::Primary,
            DndClass::Warlock if !self.greater => Eligibility::Secondary,
            _ => Eligibility::None,
        }
    }

    fn breakable(&self) -> bool {
        !self.greater
    }

    fn blocked(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        ANTI_MAGIC
            .read()
            .ok()
            .and_then(|a| *a)
            .is_some_and(|f| f(host, player))
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        hurt_and_weaken(host, player, BACKLASH_DAMAGE, 0);
        at.sound(host, "minecraft:block.amethyst_block.hit", 1.0, 0.6);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        hurt_and_weaken(host, player, FUMBLE_DAMAGE, FUMBLE_WEAKNESS_TICKS);
        at.sound(host, "minecraft:entity.evoker.cast_spell", 1.0, 0.5);
        at.particles(host, particle("minecraft:witch"), 20, 0.6, 0.2);
    }

    fn on_broken_by_hand(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        hurt_and_weaken(host, player, BREAK_DAMAGE, BREAK_WEAKNESS_TICKS);
        at.sound(host, "minecraft:entity.evoker.cast_spell", 1.0, 0.7);
        at.particles(host, particle("minecraft:witch"), 30, 0.5, 0.3);
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        at.particles(host, particle("minecraft:witch"), 12, 0.35, 0.05);
        at.particles(host, particle("minecraft:enchant"), 10, 0.4, 0.6);
        if first {
            at.sound(host, "minecraft:block.amethyst_cluster.break", 1.2, 0.8);
            at.sound(host, "minecraft:block.glass.break", 0.8, 1.2);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        at.particles(host, particle("minecraft:portal"), 8, 0.3, 0.2);
        if first {
            at.sound(host, "minecraft:block.beacon.activate", 0.8, 1.4);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eligibility_by_seal() {
        let lesser = ArcaneSeal { greater: false };
        let greater = ArcaneSeal { greater: true };
        assert_eq!(
            lesser.eligibility(DndClass::Warlock),
            Eligibility::Secondary
        );
        assert_eq!(greater.eligibility(DndClass::Warlock), Eligibility::None);
        assert_eq!(greater.eligibility(DndClass::Wizard), Eligibility::Primary);
        assert!(lesser.breakable() && !greater.breakable());
        assert_eq!(
            crate::obstacles::text::solver_list(&lesser),
            "A Wizard or Warlock"
        );
    }
}
