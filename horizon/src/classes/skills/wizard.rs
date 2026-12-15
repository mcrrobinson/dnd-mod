//! Wizard skills (Java `WizardSkills`): Frost Nova, Arcane Shield, Meteor Swarm, Arcane Focus, Spell
//! Mastery, and Abjuration's Arcane Ward. Mage Armor and Fortitude are attribute bonuses; Arcane
//! Explosion and the armor rule live in `classes::wizard`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    ExplosionInteraction, ExplosionSettings, ItemStack, LivingRef, PlayerRef, ServerHost,
};

use super::{
    Area, AreaKind, FREEZE, Kill, MobInfo, SkillHit, SkillSnap, effects, give, hostiles_near,
};
use crate::classes::{common, fx};

pub const ARCANE_FOCUS: &str = "wizard.arcane_focus";
pub const SPELL_MASTERY: &str = "wizard.spell_mastery";
pub const EVOCATION: &str = "wizard.evocation";
pub const ABJURATION: &str = "wizard.abjuration";
pub const IDS: &[&str] = &[
    ARCANE_FOCUS,
    SPELL_MASTERY,
    "wizard.mage_armor",
    "wizard.fortitude",
    EVOCATION,
    ABJURATION,
];

/// Whether the player is a Wizard of the School of Evocation (Java `WizardSkills.isEvoker`).
pub fn is_evoker(host: &mut dyn mod_api::ServerHost, player: u128) -> bool {
    common::class_of(host, player) == crate::core::DndClass::Wizard
        && common::has_subclass(host, player, EVOCATION)
}

/// Sculpt Spells (Java `WizardSkills.spares`): a party member of the Wizard's, or a pet of theirs or of a
/// party member.
pub fn spares(
    host: &mut dyn mod_api::ServerHost,
    wizard: u128,
    target: mod_api::EntityRef,
) -> bool {
    if let Some(uuid) = target
        .known_uuid(host)
        .filter(|u| host.player(*u).is_some())
        && crate::systems::party::same_party(host, wizard, uuid)
    {
        return true;
    }
    let Some(owner) = host.living(target).and_then(|l| l.owner(host)) else {
        return false;
    };
    owner == wizard || crate::systems::party::same_party(host, wizard, owner)
}

/// The staffs (Java `ExtendedSwordItem`).
pub const STAFFS: &[&str] = &[
    "dndclasses:staff_of_ice",
    "dndclasses:staff_of_fire",
    "dndclasses:staff_of_lightning",
];

pub const SPELL_KILL_BONUS_XP: i32 = 3;
pub const ARCANE_FOCUS_MULTIPLIER: f32 = 1.25;
pub const FROZEN_TARGET_MULTIPLIER: f32 = 1.5;
pub const FROST_NOVA_RADIUS: f64 = 6.0;
pub const FROST_NOVA_TICKS: i32 = 3 * 20;
pub const ARCANE_SHIELD_TICKS: i32 = 15 * 20;
pub const METEOR_RANGE: f64 = 30.0;
pub const METEOR_SWARM_TICKS: i32 = 3 * 20;
pub const METEOR_INTERVAL_TICKS: u64 = 3;
pub const METEOR_SPREAD: f64 = 5.0;
pub const METEOR_HEIGHT: f64 = 20.0;
pub const METEOR_POWER: f32 = 1.5;
pub const ARCANE_WARD_PER_CAST: f32 = 4.0;
pub const ARCANE_WARD_MAX: f32 = 8.0;
pub const ARCANE_WARD_TICKS: u64 = 60 * 20;

pub fn is_staff(host: &dyn mod_api::Host, stack: &ItemStack) -> bool {
    STAFFS.iter().any(|id| common::is_item(host, stack, id))
}

/// Arcane Ward: the absorption it put on, and the tick it lapses.
fn wards() -> &'static Mutex<HashMap<u128, (f32, u64)>> {
    static W: OnceLock<Mutex<HashMap<u128, (f32, u64)>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    match id {
        "wizard.frost_nova" => {
            for mob in hostiles_near(host, p, FROST_NOVA_RADIUS) {
                give(host, mob, FREEZE, FROST_NOVA_TICKS, 0);
                if let Some(pos) = mob.entity().position(host) {
                    fx::particles_at(
                        host,
                        me,
                        "minecraft:snowflake",
                        [pos[0], pos[1] + 1.0, pos[2]],
                        10,
                        [0.3, 0.5, 0.3],
                        0.02,
                    );
                }
            }
            if let Some(pos) = me.position(host) {
                let r = FROST_NOVA_RADIUS / 2.0;
                fx::particles_at(
                    host,
                    me,
                    "minecraft:snowflake",
                    [pos[0], pos[1] + 0.2, pos[2]],
                    80,
                    [r, 0.1, r],
                    0.05,
                );
            }
            effects(
                host,
                p,
                "minecraft:block.glass.break",
                "minecraft:item_snowball",
                30,
            );
        }
        "wizard.arcane_shield" => {
            let Some(living) = host.living(me) else {
                return false;
            };
            give(host, living, "minecraft:absorption", ARCANE_SHIELD_TICKS, 1);
            effects(
                host,
                p,
                "minecraft:block.amethyst_block.chime",
                "minecraft:enchant",
                40,
            );
        }
        "wizard.meteor_swarm" => {
            let (Some((_, at)), Some(level)) =
                (super::view_hit(host, p, METEOR_RANGE), p.level(host))
            else {
                return false;
            };
            super::start_area(
                AreaKind::MeteorSwarm,
                p.uuid(),
                level,
                at,
                METEOR_SWARM_TICKS + 1,
                true,
            );
            effects(
                host,
                p,
                "minecraft:entity.blaze.shoot",
                "minecraft:flame",
                30,
            );
        }
        _ => return false,
    }
    true
}

/// Meteor Swarm: a meteor every 3 ticks somewhere within 5 blocks.
// TODO(horizon-api): no fireball spawn; each meteor drops as a streak of flame from up to 20 blocks
// above its spot to the first block below, and explodes there (power 1.5, blocks kept, the wizard
// the source).
pub fn meteor_swarm(host: &mut dyn ServerHost, area: &Area, now: u64) {
    let left = (METEOR_SWARM_TICKS as u64).saturating_sub(area.age(now));
    if !left.is_multiple_of(METEOR_INTERVAL_TICKS) {
        return;
    }
    let level = area.level;
    let angle = super::unit() * std::f64::consts::TAU;
    let dist = super::unit().sqrt() * METEOR_SPREAD;
    let ground = [
        area.center[0] + angle.cos() * dist,
        area.center[1] + 0.5,
        area.center[2] + angle.sin() * dist,
    ];
    let up = [ground[0], ground[1] + METEOR_HEIGHT, ground[2]];
    let top = match level.clip(
        host,
        ground,
        up,
        mod_api::ClipBlock::Collider,
        mod_api::ClipFluid::None,
    ) {
        Some(hit) if !hit.miss => [hit.location[0], hit.location[1] - 1.0, hit.location[2]],
        _ => up,
    };
    let down = [top[0], top[1] - 2.0 * METEOR_HEIGHT, top[2]];
    let impact = match level.clip(
        host,
        top,
        down,
        mod_api::ClipBlock::Collider,
        mod_api::ClipFluid::None,
    ) {
        Some(hit) if !hit.miss => hit.location,
        _ => ground,
    };
    let steps = ((top[1] - impact[1]).max(0.0) * 2.0) as i32;
    for i in 0..steps {
        let at = [top[0], top[1] - f64::from(i) * 0.5, top[2]];
        fx::particles_in(host, level, "minecraft:flame", at, 1, [0.1; 3], 0.0);
    }
    level.play_sound(
        host,
        "minecraft:entity.ghast.shoot",
        top,
        mod_api::SoundSource::Players,
        0.6,
        0.8,
    );
    let owner = host.player(area.owner).map(|p| p.entity());
    let _ = level.explode(
        host,
        owner,
        impact,
        METEOR_POWER,
        false,
        ExplosionInteraction::None,
        ExplosionSettings::default(),
    );
}

/// Arcane Ward (Abjuration): every cast adds 4 absorption, up to a ward of 8, lasting a minute.
pub fn after_activate(host: &mut dyn ServerHost, player: u128) {
    if !common::has_subclass(host, player, ABJURATION) {
        return;
    }
    let Some(p) = host.player(player) else {
        return;
    };
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    let now = super::now();
    let absorption = living.absorption(host).unwrap_or(0.0);
    let current = wards()
        .lock()
        .ok()
        .and_then(|w| w.get(&player).copied())
        .filter(|(_, until)| now < *until)
        .map_or(0.0, |(amount, _)| amount.min(absorption));
    let add = ARCANE_WARD_PER_CAST.min(ARCANE_WARD_MAX - current);
    if add > 0.0 {
        living.set_absorption(host, absorption + add);
    }
    if let Ok(mut w) = wards().lock() {
        w.insert(player, (current + add, now + ARCANE_WARD_TICKS));
    }
    effects(
        host,
        p,
        "minecraft:block.amethyst_block.hit",
        "minecraft:enchant",
        15,
    );
}

/// Takes what is left of the ward off the absorption.
pub fn drop_ward(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let Some((amount, _)) = wards().lock().ok().and_then(|mut w| w.remove(&p.uuid())) else {
        return;
    };
    let absorption = living.absorption(host).unwrap_or(0.0);
    living.set_absorption(host, absorption - amount.min(absorption));
}

/// The ward lapses after a minute or without Abjuration, and shrinks as absorption is used up.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    let Some((amount, until)) = wards().lock().ok().and_then(|w| w.get(&uuid).copied()) else {
        return;
    };
    if super::now() >= until || !common::has_subclass(host, uuid, ABJURATION) {
        drop_ward(host, p, living);
        return;
    }
    let absorption = living.absorption(host).unwrap_or(0.0);
    if absorption < amount
        && let Ok(mut w) = wards().lock()
    {
        w.insert(uuid, (absorption, until));
    }
}

pub fn forget(player: u128) {
    if let Ok(mut w) = wards().lock() {
        w.remove(&player);
    }
}

fn is_staff_damage(s: &SkillSnap, hit: &SkillHit<'_>) -> bool {
    if !hit.melee_by(s.entity_id()) {
        return false;
    }
    hit.explosion() || (hit.damage_type == "minecraft:player_attack" && s.staff)
}

/// Monsters killed by spells: staff hits, explosions, magic.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    let staff = host
        .living(kill.killer.entity())
        .and_then(|l| common::main_hand(host, l))
        .is_some_and(|s| is_staff(host, &s));
    let t = kill.damage_type;
    let spell = (kill.melee && t == "minecraft:player_attack" && staff)
        || common::damage_in_tag(t, "minecraft:is_explosion")
        || matches!(
            t,
            "dndclasses:wizard_explosion" | "minecraft:magic" | "minecraft:indirect_magic"
        );
    i32::from(monster && spell) * SPELL_KILL_BONUS_XP
}

/// Arcane Focus (×1.25 with a staff or blast) and Spell Mastery (×1.5 on frozen targets).
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, target: &MobInfo, mut amount: f32) -> f32 {
    if !is_staff_damage(s, hit) {
        return amount;
    }
    if s.owns(ARCANE_FOCUS) {
        amount *= ARCANE_FOCUS_MULTIPLIER;
    }
    if s.owns(SPELL_MASTERY) && target.frozen {
        amount *= FROZEN_TARGET_MULTIPLIER;
    }
    amount
}

/// Spell Mastery: the wizard's own blasts don't hurt them.
pub fn taken(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    let own_blast = hit.causing == s.entity
        && (hit.explosion() || hit.damage_type == crate::classes::wizard::EXPLOSION_DAMAGE_TYPE);
    if s.owns(SPELL_MASTERY) && own_blast {
        0.0
    } else {
        amount
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staff_focus_and_frozen() {
        let s = SkillSnap {
            entity: 1,
            owned: vec![ARCANE_FOCUS, SPELL_MASTERY],
            staff: true,
            ..Default::default()
        };
        let hit = SkillHit {
            damage_type: "minecraft:player_attack",
            causing: 1,
            direct: 1,
            victim: 2,
            victim_kind: "minecraft:zombie",
        };
        let frozen = MobInfo {
            frozen: true,
            ..Default::default()
        };
        assert_eq!(dealt(&s, &hit, &frozen, 8.0), 15.0);
        let bare = SkillSnap {
            staff: false,
            ..s.clone()
        };
        assert_eq!(dealt(&bare, &hit, &frozen, 8.0), 8.0);
    }
}
