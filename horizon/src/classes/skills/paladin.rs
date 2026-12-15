//! Paladin skills (Java `PaladinSkills`): Sacred Weapon, Divine Shield, Avenging Angel, Circle of
//! Healing, Divine Smite, Aura of Courage, Aura of Protection, and Devotion's Purity of Spirit.
//! Divine Judgment lives in `classes::paladin`.

use mod_api::{AttributeOperation, LivingRef, PlayerRef, ServerHost};

use super::{Cooldowns, Kill, MobInfo, Post, SkillHit, SkillSnap, effects, give, post};
use crate::classes::{common, fx};
use crate::core::DndClass;

pub const DIVINE_SMITE: &str = "paladin.divine_smite";
pub const AURA_OF_COURAGE: &str = "paladin.aura_of_courage";
pub const AURA_OF_PROTECTION: &str = "paladin.aura_of_protection";
pub const CIRCLE_OF_HEALING: &str = "paladin.circle_of_healing";
pub const DEVOTION: &str = "paladin.devotion";
pub const CONQUEST: &str = "paladin.conquest";
pub const IDS: &[&str] = &[
    DIVINE_SMITE,
    AURA_OF_COURAGE,
    AURA_OF_PROTECTION,
    DEVOTION,
    CONQUEST,
];

pub const UNDEAD_KILL_BONUS_XP: i32 = 3;
pub const GROUP_KILL_BONUS_XP: i32 = 1;
pub const GROUP_RADIUS: f64 = 16.0;
pub const SMITE_BONUS: f32 = 4.0;
pub const SACRED_WEAPON_TICKS: i32 = 15 * 20;
pub const SACRED_FIRE_TICKS: i32 = 4 * 20;
pub const AURA_RADIUS: f64 = 8.0;
pub const AURA_PROTECTION: f32 = 0.85;
pub const SHIELD_TICKS: i32 = 15 * 20;
pub const ANGEL_TICKS: i32 = 20 * 20;
pub const ANGEL_RADIUS: f64 = 10.0;
pub const ANGEL_FIRE_TICKS: i32 = 3 * 20;
pub const PURITY_UNDEAD_MULTIPLIER: f32 = 0.85;
pub const HEAL_RADIUS: f64 = 10.0;
pub const PARTY_HEAL_RADIUS: f64 = 24.0;
pub const HEAL_ABSORPTION_TICKS: i32 = 30 * 20;
pub const AURA_DEATH_SAVE_BONUS: i32 = 2;
pub const AURA_MIN_SAVE_BONUS: i32 = 1;
const SHIELD_KNOCKBACK: &str = "paladin.divine_shield";

const SACRED_WEAPON: Cooldowns = Cooldowns("paladin.sacred_weapon");
const DIVINE_SHIELD: Cooldowns = Cooldowns("paladin.divine_shield");
const AVENGING_ANGEL: Cooldowns = Cooldowns("paladin.avenging_angel");

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let Some(me) = host.living(p.entity()) else {
        return false;
    };
    let uuid = p.uuid();
    match id {
        "paladin.sacred_weapon" => {
            give(host, me, "minecraft:strength", SACRED_WEAPON_TICKS, 0);
            SACRED_WEAPON.start(uuid, SACRED_WEAPON_TICKS);
            effects(
                host,
                p,
                "minecraft:item.firecharge.use",
                "minecraft:flame",
                30,
            );
        }
        "paladin.divine_shield" => {
            give(host, me, "minecraft:absorption", SHIELD_TICKS, 2);
            set_shield_knockback(host, me, true);
            DIVINE_SHIELD.start(uuid, SHIELD_TICKS);
            effects(
                host,
                p,
                "minecraft:item.shield.block",
                "minecraft:enchanted_hit",
                30,
            );
        }
        "paladin.avenging_angel" => {
            give(host, me, "minecraft:strength", ANGEL_TICKS, 1);
            give(host, me, "minecraft:regeneration", ANGEL_TICKS, 1);
            give(host, me, "minecraft:resistance", ANGEL_TICKS, 1);
            AVENGING_ANGEL.start(uuid, ANGEL_TICKS);
            burn_undead(host, p);
            effects(
                host,
                p,
                "minecraft:block.beacon.activate",
                "minecraft:end_rod",
                40,
            );
        }
        CIRCLE_OF_HEALING => circle_of_healing(host, p),
        _ => return false,
    }
    true
}

fn set_shield_knockback(host: &mut dyn ServerHost, living: LivingRef, on: bool) {
    common::keep_modifier(
        host,
        living,
        "minecraft:knockback_resistance",
        SHIELD_KNOCKBACK,
        1.0,
        AttributeOperation::AddValue,
        on,
    );
}

fn burn_undead(host: &mut dyn ServerHost, p: PlayerRef) {
    for mob in super::living_around(host, p, ANGEL_RADIUS) {
        if common::is_undead(host, mob.entity()) {
            super::set_on_fire(host, mob.entity(), ANGEL_FIRE_TICKS);
        }
    }
}

fn circle_of_healing(host: &mut dyn ServerHost, p: PlayerRef) {
    for ally in super::players_near(host, p, HEAL_RADIUS) {
        if let Some(l) = host.living(ally.entity())
            && let Some(max) = l.max_health(host)
        {
            l.heal(host, max);
        }
    }
    let mut party = common::nearby_party_members(host, p.uuid(), PARTY_HEAL_RADIUS);
    party.push(p.uuid());
    for member in party {
        let Some(l) = common::player_living(host, member) else {
            continue;
        };
        if let Some(max) = l.max_health(host) {
            l.heal(host, max);
        }
        give(host, l, "minecraft:absorption", HEAL_ABSORPTION_TICKS, 0);
        if let Some(pos) = l.entity().position(host) {
            fx::particles_at(
                host,
                l.entity(),
                "minecraft:heart",
                [pos[0], pos[1] + 1.2, pos[2]],
                5,
                [0.4; 3],
                0.0,
            );
        }
    }
    let me = p.entity();
    let Some(at) = me.position(host) else {
        return;
    };
    let points = (HEAL_RADIUS * 8.0) as i32;
    for i in 0..points {
        let angle = std::f64::consts::TAU * f64::from(i) / f64::from(points);
        let ring = [
            at[0] + angle.cos() * HEAL_RADIUS,
            at[1] + 0.3,
            at[2] + angle.sin() * HEAL_RADIUS,
        ];
        fx::particles_at(
            host,
            me,
            "minecraft:happy_villager",
            ring,
            2,
            [0.1, 0.2, 0.1],
            0.0,
        );
    }
    fx::particles_at(
        host,
        me,
        "minecraft:heart",
        [at[0], at[1] + 1.0, at[2]],
        12,
        [1.5, 0.5, 1.5],
        0.0,
    );
    fx::sound_pitched(host, me, "minecraft:block.amethyst_block.chime", 1.5, 1.0);
    fx::sound_pitched(host, me, "minecraft:entity.player.levelup", 0.6, 1.6);
}

/// Undead kills, and a monster kill with another player within 16 blocks.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    let mut xp = if common::is_undead(host, kill.victim) {
        UNDEAD_KILL_BONUS_XP
    } else {
        0
    };
    if monster && super::players_near(host, kill.killer, GROUP_RADIUS).len() > 1 {
        xp += GROUP_KILL_BONUS_XP;
    }
    xp
}

/// Divine Smite (+4 to undead) and Sacred Weapon's fire, on melee hits.
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, target: &MobInfo, mut amount: f32) -> f32 {
    if !hit.melee_by(s.entity_id()) {
        return amount;
    }
    if s.owns(DIVINE_SMITE) && target.undead {
        amount += SMITE_BONUS;
    }
    if SACRED_WEAPON.active(s.uuid)
        && let Some(t) = hit.victim_id()
    {
        post(Post::Fire {
            target: t,
            ticks: SACRED_FIRE_TICKS,
        });
    }
    amount
}

/// Purity of Spirit (Devotion): undead hit 15% softer.
pub fn taken(s: &SkillSnap, hit: &SkillHit<'_>, attacker: Option<&MobInfo>, amount: f32) -> f32 {
    if s.owns(DEVOTION) && attacker.is_some_and(|a| a.undead) && !hit.bypasses() {
        amount * PURITY_UNDEAD_MULTIPLIER
    } else {
        amount
    }
}

/// Purity of Spirit: a Devotion paladin can't be withered or poisoned.
pub fn blocks_effect(host: &mut dyn ServerHost, player: u128, effect: &str) -> bool {
    matches!(effect, "minecraft:wither" | "minecraft:poison")
        && common::class_of(host, player) == DndClass::Paladin
        && common::has_subclass(host, player, DEVOTION)
}

/// Devotion clears Wither and Poison; Aura of Courage clears Weakness and Slowness round the
/// paladin; Avenging Angel keeps burning undead; Divine Shield's knockback immunity ends.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    if common::has_subclass(host, uuid, DEVOTION) {
        common::remove_effect(host, living, "minecraft:wither");
        common::remove_effect(host, living, "minecraft:poison");
    }
    if common::has_passive(host, uuid, AURA_OF_COURAGE) {
        for ally in super::players_near(host, p, AURA_RADIUS) {
            if let Some(l) = host.living(ally.entity()) {
                common::remove_effect(host, l, "minecraft:weakness");
                common::remove_effect(host, l, "minecraft:slowness");
            }
        }
        if !crate::systems::downed::is_downed(host, uuid) {
            let covered = super::players_near(host, p, AURA_RADIUS);
            crate::d20::conditions::class_features::aura_of_courage_tick(host, p, &covered);
        }
    }
    if AVENGING_ANGEL.active(uuid) {
        burn_undead(host, p);
    }
    if DIVINE_SHIELD.finished(uuid) {
        set_shield_knockback(host, living, false);
    }
}

/// Marks every player standing within 8 blocks of a paladin with Aura of Protection (the paladin too),
/// for the damage hook's 15% reduction.
pub fn mark_protected(host: &mut dyn ServerHost, players: &[PlayerRef]) {
    let mut sources = Vec::new();
    for p in players {
        if common::class_of(host, p.uuid()) == DndClass::Paladin
            && common::has_passive(host, p.uuid(), AURA_OF_PROTECTION)
            && let Some(pos) = p.entity().position(host)
        {
            sources.push((p.level(host), pos));
        }
    }
    let mut marks = Vec::new();
    for p in players {
        let e = p.entity();
        let level = p.level(host);
        let covered = e.position(host).is_some_and(|pos| {
            sources.iter().any(|(l, at)| {
                *l == level && (0..3).all(|i| (pos[i] - at[i]).abs() <= AURA_RADIUS + 1.0)
            })
        });
        marks.push((e.id(), covered));
    }
    super::set_protected(&marks);
}

/// The best Aura of Protection save bonus for a player: a nearby paladin's CHA modifier, at least 1.
// `classes::specials` hands this to d20, which takes the CHA modifier from the Paladin's sheet.
pub fn aura_save(host: &mut dyn ServerHost, player: u128) -> Option<(u128, i32)> {
    let p = host.player(player)?;
    super::players_near(host, p, AURA_RADIUS)
        .into_iter()
        .filter(|pal| {
            common::class_of(host, pal.uuid()) == DndClass::Paladin
                && common::has_passive(host, pal.uuid(), AURA_OF_PROTECTION)
        })
        .map(|pal| (pal.uuid(), AURA_MIN_SAVE_BONUS))
        .max_by_key(|(_, b)| *b)
}

/// +2 to death saves near another paladin with Aura of Protection.
// A death-save modifier (`classes::specials`); Downed Paladins don't count.
pub fn aura_death_save_bonus(host: &mut dyn ServerHost, player: u128) -> i32 {
    let Some(p) = host.player(player) else {
        return 0;
    };
    let near = super::players_near(host, p, AURA_RADIUS)
        .into_iter()
        .any(|pal| {
            pal.uuid() != player
                && common::class_of(host, pal.uuid()) == DndClass::Paladin
                && common::has_passive(host, pal.uuid(), AURA_OF_PROTECTION)
                && !crate::systems::downed::is_downed(host, pal.uuid())
        });
    if near { AURA_DEATH_SAVE_BONUS } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smite_needs_melee_and_undead() {
        let s = SkillSnap {
            entity: 3,
            owned: vec![DIVINE_SMITE],
            ..Default::default()
        };
        let melee = SkillHit {
            damage_type: "minecraft:player_attack",
            causing: 3,
            direct: 3,
            victim: 4,
            victim_kind: "minecraft:zombie",
        };
        let undead = MobInfo {
            undead: true,
            ..Default::default()
        };
        assert_eq!(dealt(&s, &melee, &undead, 5.0), 9.0);
        assert_eq!(dealt(&s, &melee, &MobInfo::default(), 5.0), 5.0);
        let arrow = SkillHit { direct: 8, ..melee };
        assert_eq!(dealt(&s, &arrow, &undead, 5.0), 5.0);
    }
}
