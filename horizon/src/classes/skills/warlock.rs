//! Warlock skills (Java `WarlockSkills`): Eldritch Blast, Hex, Hellgate, Hellfire, Rain Ward, Dark
//! One's Blessing, the Fiend's Dark One's Own Luck and the Great Old One's Entropic Ward.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{PlayerRef, ServerHost};

use super::{
    Area, AreaKind, Cooldowns, Kill, MobInfo, SkillHit, SkillSnap, effects, give, look_target,
};
use crate::classes::{common, fx};
use crate::core::DndClass;

pub const HELLFIRE: &str = "warlock.hellfire";
pub const RAIN_WARD: &str = "warlock.rain_ward";
pub const DARK_ONES_BLESSING: &str = "warlock.dark_ones_blessing";
pub const FIEND: &str = "warlock.fiend";
pub const GREAT_OLD_ONE: &str = "warlock.great_old_one";
pub const IDS: &[&str] = &[
    HELLFIRE,
    RAIN_WARD,
    DARK_ONES_BLESSING,
    FIEND,
    GREAT_OLD_ONE,
];

pub const DARK_ONES_LUCK_COOLDOWN_TICKS: i32 = 2 * 60 * 20;
pub const ENTROPIC_WARD_COOLDOWN_TICKS: i32 = 60 * 20;
pub const FIRE_KILL_BONUS_XP: i32 = 2;
pub const NETHER_KILL_BONUS_XP: i32 = 1;
pub const HELLFIRE_MULTIPLIER: f32 = 1.25;
pub const ELDRITCH_BLAST_RANGE: f64 = 20.0;
pub const ELDRITCH_BLAST_DAMAGE: f32 = 8.0;
pub const HEX_RANGE: f64 = 20.0;
pub const HEX_TICKS: i32 = 15 * 20;
pub const HEX_MULTIPLIER: f32 = 1.3;
pub const RAIN_WARD_MULTIPLIER: f32 = 0.5;
pub const BLESSING_ABSORPTION: f32 = 4.0;
pub const BLESSING_MAX_ABSORPTION: f32 = 8.0;
pub const HELLGATE_RADIUS: f64 = 6.0;
pub const HELLGATE_TICKS: i32 = 10 * 20;
pub const HELLGATE_DAMAGE: f32 = 2.0;
pub const HELLGATE_BURN_TICKS: i32 = 3 * 20;
const LUCK: Cooldowns = Cooldowns("warlock.dark_ones_luck");
const WARD: Cooldowns = Cooldowns("warlock.entropic_ward");

/// Hexed mobs by network id: the warlock and the server tick it ends.
fn hexes() -> &'static Mutex<HashMap<u32, (u128, u64)>> {
    static H: OnceLock<Mutex<HashMap<u32, (u128, u64)>>> = OnceLock::new();
    H.get_or_init(Default::default)
}

fn hexed_by(target: u32, warlock: u128) -> bool {
    let now = super::now();
    hexes().lock().is_ok_and(|h| {
        h.get(&target)
            .is_some_and(|(owner, end)| *owner == warlock && now < *end)
    })
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    match id {
        "warlock.eldritch_blast" => {
            let Some(target) = look_target(host, p, ELDRITCH_BLAST_RANGE) else {
                return false;
            };
            if let (Some(eye), Some(to)) = (
                me.eye_position(host),
                super::center_of(host, target.entity()),
            ) {
                super::beam(host, me, "minecraft:dragon_breath", eye, to);
            }
            target.entity().hurt(
                host,
                "minecraft:indirect_magic",
                ELDRITCH_BLAST_DAMAGE,
                Some(me),
                Some(me),
            );
            fx::sound_pitched(host, me, "minecraft:entity.evoker.cast_spell", 1.0, 1.4);
        }
        "warlock.hex" => {
            let Some(target) = look_target(host, p, HEX_RANGE) else {
                return false;
            };
            give(host, target, "minecraft:weakness", HEX_TICKS, 1);
            give(host, target, "minecraft:slowness", HEX_TICKS, 1);
            give(host, target, "minecraft:glowing", HEX_TICKS, 0);
            if let Ok(mut h) = hexes().lock() {
                let now = super::now();
                h.retain(|_, (_, end)| now < *end);
                h.insert(target.entity().id(), (p.uuid(), now + HEX_TICKS as u64));
            }
            fx::particles(host, target.entity(), "minecraft:witch", 30, 0.5);
            fx::sound_pitched(
                host,
                target.entity(),
                "minecraft:entity.evoker.prepare_wololo",
                1.0,
                0.8,
            );
        }
        "warlock.hellgate" => {
            let (Some(level), Some(at), Some(living)) =
                (p.level(host), me.position(host), host.living(me))
            else {
                return false;
            };
            super::start_area(
                AreaKind::Hellgate,
                p.uuid(),
                level,
                at,
                HELLGATE_TICKS,
                false,
            );
            give(host, living, "minecraft:strength", HELLGATE_TICKS, 0);
            ring(host, level, at);
            effects(
                host,
                p,
                "minecraft:entity.blaze.shoot",
                "minecraft:lava",
                20,
            );
        }
        _ => return false,
    }
    true
}

fn ring(host: &mut dyn ServerHost, level: mod_api::LevelRef, c: [f64; 3]) {
    for i in 0..48 {
        let angle = std::f64::consts::TAU * f64::from(i) / 48.0;
        let at = [
            c[0] + angle.cos() * HELLGATE_RADIUS,
            c[1] + 0.1,
            c[2] + angle.sin() * HELLGATE_RADIUS,
        ];
        fx::particles_in(
            host,
            level,
            "minecraft:flame",
            at,
            2,
            [0.05, 0.3, 0.05],
            0.01,
        );
    }
}

/// The Hellgate: its ring every 5 ticks; everything but players and the warlock's pets inside burns
/// and takes fire damage every second.
pub fn hellgate(host: &mut dyn ServerHost, area: &Area, now: u64) {
    if now.is_multiple_of(5) {
        ring(host, area.level, area.center);
    }
    if !now.is_multiple_of(20) {
        return;
    }
    let owner = host.player(area.owner).map(|p| p.entity());
    let c = area.center;
    for mob in super::living_in_area(host, area.level, c, HELLGATE_RADIUS, 3.0) {
        let e = mob.entity();
        let Some(pos) = e.position(host) else {
            continue;
        };
        let (dx, dz) = (pos[0] - c[0], pos[2] - c[2]);
        if common::is_player(host, e)
            || mob.owner(host) == Some(area.owner)
            || dx * dx + dz * dz > HELLGATE_RADIUS * HELLGATE_RADIUS
        {
            continue;
        }
        super::set_on_fire(host, e, HELLGATE_BURN_TICKS);
        e.hurt(host, "minecraft:in_fire", HELLGATE_DAMAGE, None, owner);
    }
}

/// Fire kills, and kills in the Nether.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>) -> i32 {
    let mut xp = if common::is_fire_damage(kill.damage_type) {
        FIRE_KILL_BONUS_XP
    } else {
        0
    };
    if kill
        .killer
        .dimension(host)
        .is_some_and(|d| d.to_string() == "minecraft:the_nether")
    {
        xp += NETHER_KILL_BONUS_XP;
    }
    xp
}

/// The hex ends with its target; Dark One's Blessing gives 4 absorption a kill, up to 8.
pub fn on_kill(host: &mut dyn ServerHost, kill: &Kill<'_>) {
    if let Ok(mut h) = hexes().lock() {
        h.remove(&kill.victim.id());
    }
    if super::owns(host, kill.killer.uuid(), DARK_ONES_BLESSING)
        && let Some(me) = host.living(kill.killer.entity())
    {
        let absorption = me.absorption(host).unwrap_or(0.0);
        if absorption < BLESSING_MAX_ABSORPTION {
            me.set_absorption(
                host,
                BLESSING_MAX_ABSORPTION.min(absorption + BLESSING_ABSORPTION),
            );
        }
    }
}

/// Hellfire (×1.25 on burning targets) and Hex (×1.3 on the warlock's hexed target).
pub fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, target: &MobInfo, mut amount: f32) -> f32 {
    if s.owns(HELLFIRE) && target.on_fire {
        amount *= HELLFIRE_MULTIPLIER;
    }
    if hit.victim_id().is_some_and(|t| hexed_by(t, s.uuid)) {
        amount *= HEX_MULTIPLIER;
    }
    amount
}

/// Rain Ward halves the rain's sting.
pub fn taken(s: &SkillSnap, hit: &SkillHit<'_>, amount: f32) -> f32 {
    if s.owns(RAIN_WARD) && hit.damage_type == crate::classes::warlock::WET_DAMAGE_TYPE {
        amount * RAIN_WARD_MULTIPLIER
    } else {
        amount
    }
}

/// Entropic Ward (Great Old One): a projectile about to hit misses, once a minute.
pub fn entropic_ward(host: &mut dyn ServerHost, p: PlayerRef) -> bool {
    let uuid = p.uuid();
    if common::class_of(host, uuid) != DndClass::Warlock
        || !common::has_subclass(host, uuid, GREAT_OLD_ONE)
        || !WARD.ready(uuid)
    {
        return false;
    }
    WARD.start(uuid, ENTROPIC_WARD_COOLDOWN_TICKS);
    let text = common::msg(
        "warlock.entropic_ward",
        "Entropic Ward turns the shot aside",
        "dark_purple",
    );
    common::action_bar(host, p, text);
    true
}

/// Dark One's Own Luck (Fiend): reroll a d20, once every two minutes.
// Registered with `d20::dice::register_reroll` (`classes::specials`).
pub fn dark_ones_luck(host: &mut dyn ServerHost, player: u128) -> bool {
    if common::class_of(host, player) != DndClass::Warlock
        || !common::has_subclass(host, player, FIEND)
        || !LUCK.ready(player)
    {
        return false;
    }
    LUCK.start(player, DARK_ONES_LUCK_COOLDOWN_TICKS);
    if let Some(p) = host.player(player) {
        let text = common::msg(
            "warlock.dark_ones_luck",
            "Dark One's Own Luck: you roll again",
            "dark_red",
        );
        let _ = p.tell(host, text);
        fx::sound_pitched(host, p.entity(), "minecraft:entity.blaze.ambient", 0.6, 0.7);
    }
    true
}

pub fn forget(player: u128) {
    let _ = player;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hellfire_on_burning() {
        let s = SkillSnap {
            owned: vec![HELLFIRE],
            ..Default::default()
        };
        let hit = SkillHit {
            damage_type: "minecraft:player_attack",
            causing: 1,
            direct: 1,
            victim: 2,
            victim_kind: "minecraft:zombie",
        };
        let burning = MobInfo {
            on_fire: true,
            ..Default::default()
        };
        assert_eq!(dealt(&s, &hit, &burning, 4.0), 5.0);
    }
}
