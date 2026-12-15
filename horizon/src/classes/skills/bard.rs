//! Bard skills (Java `BardSkills`): Thunderwave, Song of Rest, Crescendo, Inspiring Presence,
//! Battle Hymn, Silver Tongue, Jack of All Trades, Valor's Combat Inspiration and the rest's Song of
//! Rest dice. Jack of All Trades' max health is an attribute bonus.

use mod_api::{AttributeOperation, LivingRef, PlayerRef, ServerHost, Text};

use super::{
    Cooldowns, Kill, SkillSnap, allies_near, effects, enemies_near, give, hostiles_near,
    knock_away, remove_harmful,
};
use crate::classes::{common, fx};
use crate::core::DndClass;

pub const INSPIRING_PRESENCE: &str = "bard.inspiring_presence";
pub const BATTLE_HYMN: &str = "bard.battle_hymn";
pub const SILVER_TONGUE: &str = "bard.silver_tongue";
pub const JACK_OF_ALL_TRADES: &str = "bard.jack_of_all_trades";
pub const SONG_OF_REST: &str = "bard.song_of_rest";
pub const VALOR: &str = "bard.valor";
pub const LORE: &str = "bard.lore";
pub const IDS: &[&str] = &[
    INSPIRING_PRESENCE,
    BATTLE_HYMN,
    SILVER_TONGUE,
    JACK_OF_ALL_TRADES,
    VALOR,
    LORE,
];

pub const GROUP_KILL_BONUS_XP: i32 = 1;
pub const GROUP_RADIUS: f64 = 16.0;
pub const AURA_RADIUS: f64 = 8.0;
pub const AURA_TICKS: i32 = 60;
pub const HERO_TICKS: i32 = 300;
pub const THUNDERWAVE_RADIUS: f64 = 6.0;
pub const THUNDERWAVE_DAMAGE: f32 = 4.0;
pub const SONG_RADIUS: f64 = 8.0;
pub const SONG_HEAL: f32 = 6.0;
pub const CRESCENDO_RADIUS: f64 = 12.0;
pub const CRESCENDO_TICKS: i32 = 400;
pub const JACK_DAMAGE_MULTIPLIER: f32 = 1.1;
pub const COMBAT_INSPIRATION_ARMOR: f64 = 2.0;
const COMBAT_INSPIRATION_ID: &str = "bard.valor";
const INSPIRED: Cooldowns = Cooldowns("bard.inspired");

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    match id {
        "bard.thunderwave" => {
            let Some(at) = me.position(host) else {
                return false;
            };
            for mob in enemies_near(host, p, THUNDERWAVE_RADIUS) {
                mob.entity().hurt(
                    host,
                    "minecraft:player_attack",
                    THUNDERWAVE_DAMAGE,
                    Some(me),
                    Some(me),
                );
                knock_away(host, at, mob.entity(), 2.0, 0.5);
            }
            fx::particles_at(
                host,
                me,
                "minecraft:sonic_boom",
                [at[0], at[1] + 1.0, at[2]],
                1,
                [0.0; 3],
                0.0,
            );
            effects(
                host,
                p,
                "minecraft:entity.lightning_bolt.thunder",
                "minecraft:note",
                30,
            );
        }
        "bard.song_of_rest" => {
            for ally in allies_near(host, p, SONG_RADIUS) {
                ally.heal(host, SONG_HEAL);
                remove_harmful(host, ally);
            }
            effects(
                host,
                p,
                "minecraft:block.note_block.harp",
                "minecraft:heart",
                20,
            );
        }
        "bard.crescendo" => {
            for ally in allies_near(host, p, CRESCENDO_RADIUS) {
                give(host, ally, "minecraft:strength", CRESCENDO_TICKS, 1);
                give(host, ally, "minecraft:speed", CRESCENDO_TICKS, 1);
                give(host, ally, "minecraft:resistance", CRESCENDO_TICKS, 0);
            }
            for mob in hostiles_near(host, p, CRESCENDO_RADIUS) {
                give(host, mob, "minecraft:glowing", CRESCENDO_TICKS, 0);
                give(host, mob, "minecraft:weakness", CRESCENDO_TICKS, 0);
            }
            effects(
                host,
                p,
                "minecraft:entity.player.levelup",
                "minecraft:note",
                40,
            );
        }
        _ => return false,
    }
    true
}

/// Jack of All Trades: 10% more damage.
pub fn dealt(s: &SkillSnap, amount: f32) -> f32 {
    if s.owns(JACK_OF_ALL_TRADES) {
        amount * JACK_DAMAGE_MULTIPLIER
    } else {
        amount
    }
}

/// A kill with another player within 16 blocks.
pub fn kill_xp(host: &mut dyn ServerHost, kill: &Kill<'_>, monster: bool) -> i32 {
    if !monster {
        return 0;
    }
    let near = super::players_near(host, kill.killer, GROUP_RADIUS).len() > 1;
    i32::from(near) * GROUP_KILL_BONUS_XP
}

/// Silver Tongue (Hero of the Village), and the Inspiring Presence / Battle Hymn auras on other players.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    // TODO(merge): systems — the starter wolf in the bestiary (`Progression.unlockBestiary`).
    if super::owns(host, uuid, SILVER_TONGUE) {
        common::add_effect_flags(
            host,
            living,
            "minecraft:hero_of_the_village",
            HERO_TICKS,
            0,
            true,
            false,
            true,
        );
    }
    let speed = super::owns(host, uuid, INSPIRING_PRESENCE);
    let strength = super::owns(host, uuid, BATTLE_HYMN);
    if !speed && !strength {
        return;
    }
    for other in super::players_near(host, p, AURA_RADIUS)
        .into_iter()
        .skip(1)
    {
        let Some(l) = host.living(other.entity()) else {
            continue;
        };
        if speed {
            common::add_effect_flags(host, l, "minecraft:speed", AURA_TICKS, 0, true, true, true);
        }
        if strength {
            common::add_effect_flags(
                host,
                l,
                "minecraft:strength",
                AURA_TICKS,
                0,
                true,
                true,
                true,
            );
        }
    }
    expire_inspiration(host);
}

/// Valor's Combat Inspiration: listeners of a Valor bard's instrument get +2 armor for `ticks`.
// TODO(merge): items — `InstrumentItem` calls this with the players who heard the song.
pub fn combat_inspiration(host: &mut dyn ServerHost, bard: u128, listeners: &[u128], ticks: i32) {
    if common::class_of(host, bard) != DndClass::Bard || !common::has_subclass(host, bard, VALOR) {
        return;
    }
    for listener in listeners {
        if let Some(l) = common::player_living(host, *listener) {
            set_inspired_armor(host, l, true);
            INSPIRED.start(*listener, ticks);
        }
    }
}

fn set_inspired_armor(host: &mut dyn ServerHost, living: LivingRef, on: bool) {
    common::keep_modifier(
        host,
        living,
        "minecraft:armor",
        COMBAT_INSPIRATION_ID,
        COMBAT_INSPIRATION_ARMOR,
        AttributeOperation::AddValue,
        on,
    );
}

fn expire_inspiration(host: &mut dyn ServerHost) {
    for p in host.players().server_players() {
        if INSPIRED.finished(p.uuid())
            && let Some(l) = host.living(p.entity())
        {
            set_inspired_armor(host, l, false);
        }
    }
}

/// Song of Rest on a short rest: the best bard among the resting party heals each rester 1d6, or 2d6
/// with the Song of Rest node. Returns the dice rolled and healed amount.
// TODO(merge): systems — `RestSession` calls this for each player with the companions resting.
pub fn song_of_rest(host: &mut dyn ServerHost, player: u128, companions: &[u128]) -> Option<i32> {
    let mut dice = 0;
    let mut bard = None;
    for c in companions {
        if common::class_of(host, *c) != DndClass::Bard {
            continue;
        }
        let n = if common::has_passive(host, *c, SONG_OF_REST) {
            2
        } else {
            1
        };
        if n > dice {
            dice = n;
            bard = Some(*c);
        }
    }
    let bard = bard?;
    let rolls: Vec<i32> = (0..dice).map(|_| 1 + super::pick(6) as i32).collect();
    let healed: i32 = rolls.iter().sum();
    let p = host.player(player)?;
    let living = host.living(p.entity())?;
    living.heal(host, healed as f32);
    let who = if bard == player {
        String::new()
    } else {
        host.player(bard)
            .and_then(|b| b.name(host))
            .map(|n| format!(" ({n})"))
            .unwrap_or_default()
    };
    let rolled = rolls
        .iter()
        .map(i32::to_string)
        .collect::<Vec<_>>()
        .join(" + ");
    let text = common::msg_args(
        "bard.song_of_rest",
        "Song of Rest%s: %sd6: %s = %s HP",
        "light_purple",
        vec![
            Text::literal(who),
            Text::literal(dice.to_string()),
            Text::literal(rolled),
            Text::literal(healed.to_string()),
        ],
    );
    let _ = p.tell(host, text);
    fx::sound_pitched(
        host,
        p.entity(),
        "minecraft:block.note_block.harp",
        0.8,
        1.2,
    );
    Some(healed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jack_of_all_trades() {
        let s = SkillSnap {
            owned: vec![JACK_OF_ALL_TRADES],
            ..Default::default()
        };
        assert_eq!(dealt(&s, 10.0), 11.0);
        assert_eq!(dealt(&SkillSnap::default(), 10.0), 10.0);
    }
}
