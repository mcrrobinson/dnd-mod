//! Fighter skills (Java `FighterSkills`): Action Surge, Riposte, Indomitable, Second Wind, Improved
//! Critical, Battle Master's Combat Superiority and Indomitable's death-save reroll. Brawler and
//! Defensive Style are attribute bonuses; Champion's crit range belongs to the d20 package.

use mod_api::{AttributeOperation, HurtSource, LivingRef, PlayerRef, ServerHost};

use super::{Cooldowns, Kill, Post, SkillHit, SkillSnap, effects, give, heal_later, post};
use crate::classes::common;
use crate::core::DndClass;

pub const IMPROVED_CRITICAL: &str = "fighter.improved_critical";
pub const SECOND_WIND: &str = "fighter.second_wind";
pub const INDOMITABLE: &str = "fighter.indomitable";
pub const CHAMPION: &str = "fighter.champion";
pub const BATTLE_MASTER: &str = "fighter.battle_master";
pub const IDS: &[&str] = &[
    IMPROVED_CRITICAL,
    SECOND_WIND,
    "fighter.brawler",
    "fighter.defensive_style",
    CHAMPION,
    BATTLE_MASTER,
];

pub const MELEE_KILL_BONUS_XP: i32 = 2;
pub const CROWD_KILL_BONUS_XP: i32 = 3;
pub const CROWD_SIZE: usize = 3;
pub const CROWD_RADIUS: f64 = 6.0;
pub const CRIT_BONUS: f32 = 1.25;
pub const ACTION_SURGE_TICKS: i32 = 160;
pub const RIPOSTE_REFLECT: f32 = 0.5;
pub const RIPOSTE_TICKS: i32 = 120;
pub const SECOND_WIND_THRESHOLD: f32 = 0.25;
pub const SECOND_WIND_HEAL: f32 = 6.0;
pub const SECOND_WIND_COOLDOWN_TICKS: i32 = 1200;
pub const INDOMITABLE_TICKS: i32 = 300;
pub const SUPERIOR_CRITICAL_RANGE: i32 = 18;
pub const COMBAT_SUPERIORITY_COOLDOWN_TICKS: i32 = 5 * 20;
const INDOMITABLE_KNOCKBACK: &str = "fighter.indomitable";

const SUPERIORITY: Cooldowns = Cooldowns("fighter.superiority");
const RIPOSTE: Cooldowns = Cooldowns("fighter.riposte");
const SECOND: Cooldowns = Cooldowns("fighter.second_wind");
const INDOMITABLE_CD: Cooldowns = Cooldowns("fighter.indomitable");
const REROLLED: Cooldowns = Cooldowns("fighter.indomitable_reroll");

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let Some(me) = host.living(p.entity()) else {
        return false;
    };
    let uuid = p.uuid();
    match id {
        "fighter.action_surge" => {
            give(host, me, "minecraft:haste", ACTION_SURGE_TICKS, 1);
            give(host, me, "minecraft:speed", ACTION_SURGE_TICKS, 1);
            give(host, me, "minecraft:strength", ACTION_SURGE_TICKS, 0);
            effects(
                host,
                p,
                "minecraft:entity.player.attack.sweep",
                "minecraft:crit",
                30,
            );
        }
        "fighter.riposte" => {
            RIPOSTE.start(uuid, RIPOSTE_TICKS);
            effects(
                host,
                p,
                "minecraft:item.shield.block",
                "minecraft:enchanted_hit",
                20,
            );
        }
        "fighter.indomitable" => {
            give(host, me, "minecraft:resistance", INDOMITABLE_TICKS, 1);
            give(host, me, "minecraft:strength", INDOMITABLE_TICKS, 1);
            INDOMITABLE_CD.start(uuid, INDOMITABLE_TICKS);
            set_knockback_immune(host, me, true);
            effects(
                host,
                p,
                "minecraft:item.armor.equip_netherite",
                "minecraft:totem_of_undying",
                30,
            );
        }
        _ => return false,
    }
    true
}

fn set_knockback_immune(host: &mut dyn ServerHost, living: LivingRef, on: bool) {
    common::keep_modifier(
        host,
        living,
        "minecraft:knockback_resistance",
        INDOMITABLE_KNOCKBACK,
        1.0,
        AttributeOperation::AddValue,
        on,
    );
}

/// Melee kills, more in a crowd of hostiles.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    if !monster || !kill.melee {
        return 0;
    }
    let crowded = super::hostiles_near(host, kill.killer, CROWD_RADIUS).len() + 1 >= CROWD_SIZE;
    MELEE_KILL_BONUS_XP + if crowded { CROWD_KILL_BONUS_XP } else { 0 }
}

/// Riposte: half of a melee hit goes back to the attacker as thorns damage.
pub fn taken(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    if hit.damage_type != "minecraft:thorns"
        && hit.causing > 0
        && hit.melee_by(hit.causing)
        && hit.causing != s.entity_id()
        && RIPOSTE.active(s.uuid)
        && let Some(attacker) = hit.attacker_id()
    {
        post(Post::Hurt {
            target: attacker,
            damage_type: "minecraft:thorns",
            amount: amount * RIPOSTE_REFLECT,
            by: s.uuid,
        });
    }
    amount
}

/// Combat Superiority (Battle Master): blocking a melee hit with a shield gives a mana, every 5 s.
pub fn on_shield_block(s: &SkillSnap, source: &HurtSource<'_>) {
    if s.class != DndClass::Fighter
        || !s.owns(BATTLE_MASTER)
        || common::damage_in_tag(source.damage_type, "minecraft:is_projectile")
        || source.causing <= 0
        || source.causing != source.direct
        || !SUPERIORITY.ready(s.uuid)
    {
        return;
    }
    SUPERIORITY.start(s.uuid, COMBAT_SUPERIORITY_COOLDOWN_TICKS);
    post(Post::Mana { player: s.uuid });
    if let Ok(me) = u32::try_from(s.entity) {
        post(Post::Sound {
            target: me,
            sound: "minecraft:block.amethyst_block.chime",
            volume: 0.8,
            pitch: 1.6,
        });
    }
}

/// Second Wind below a quarter health, once a minute; Indomitable's knockback immunity ending.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    if super::owns(host, uuid, SECOND_WIND)
        && common::is_alive(host, living)
        && let (Some(h), Some(max)) = (living.health(host), living.max_health(host))
        && h < max * SECOND_WIND_THRESHOLD
        && SECOND.ready(uuid)
    {
        heal_later(uuid, SECOND_WIND_HEAL);
        SECOND.start(uuid, SECOND_WIND_COOLDOWN_TICKS);
        effects(
            host,
            p,
            "minecraft:entity.player.levelup",
            "minecraft:heart",
            8,
        );
    }
    if INDOMITABLE_CD.finished(uuid) {
        set_knockback_immune(host, living, false);
    }
}

/// After a class change: Indomitable's modifier goes.
pub fn forget_modifiers(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    if INDOMITABLE_CD.remove(p.uuid())
        || common::has_modifier(
            host,
            living,
            "minecraft:knockback_resistance",
            INDOMITABLE_KNOCKBACK,
        )
    {
        set_knockback_immune(host, living, false);
    }
}

/// Indomitable: one failed death save rerolled per downing.
// TODO(merge): d20/systems — `Revives` asks this on a failed save, and resets it on revive.
pub fn indomitable_reroll(host: &mut dyn ServerHost, player: u128) -> bool {
    if common::class_of(host, player) != DndClass::Fighter
        || !common::has_passive(host, player, INDOMITABLE)
        || REROLLED.active(player)
    {
        return false;
    }
    REROLLED.start(player, i32::MAX / 2);
    if let Some(p) = host.player(player) {
        let text = common::msg(
            "fighter.indomitable",
            "Indomitable! You reroll the failed save.",
            "gold",
        );
        let _ = p.tell(host, text);
    }
    true
}

pub fn reset_indomitable_reroll(player: u128) {
    REROLLED.remove(player);
}
