//! The Ancient Red's lair actions (Java `LairAction`, `AncientLairActions`). Damage is `dndclasses:lair_action`,
//! credited to the dragon.
//!
//! - **Magma Vents**: under up to 4 players, 30 ticks of warning, then a vent erupts 2.5 blocks wide and 6 high.
//!   DEX 15: 10 damage and 5 s alight, half and 2 s on a success. With mob griefing the stone at its centre turns
//!   to magma.
//! - **Tremor**: the lair shakes for 40 ticks and rocks fall round everyone on the ground. DEX 15: 4 damage and
//!   Prone for 60 ticks on a failure.
//! - **Volcanic Gas**: 3 clouds (4 blocks, 160 ticks) within 8 blocks of random players. CON 13 on entering, once
//!   per cloud: Poisoned for 120 ticks on a failure.

use mod_api::{BlockUpdateFlags, EntityRef, LevelRef, PlayerRef, ServerHost};

use crate::core::Ability;
use crate::d20::Creature;
use crate::d20::conditions::{self, Condition};
use crate::entities::common as c;
use crate::world::layout::ancient::layout::{HALL_DEPTH, HALL_HEIGHT, HALL_OUT, HALL_RADIUS};

pub const VENT_TARGETS: usize = 4;
pub const VENT_WARNING: i32 = 30;
pub const VENT_RADIUS: f64 = 2.5;
pub const VENT_HEIGHT: f64 = 6.0;
pub const VENT_DAMAGE: f32 = 10.0;
pub const VENT_BURN_SECONDS: i32 = 5;
pub const VENT_BURN_SAVED_SECONDS: i32 = 2;
pub const TREMOR_TICKS: i32 = 40;
pub const TREMOR_DAMAGE: f32 = 4.0;
pub const TREMOR_PRONE_TICKS: i32 = 60;
pub const GAS_CLOUDS: usize = 3;
pub const GAS_RADIUS: f64 = 4.0;
pub const GAS_TICKS: i32 = 160;
pub const GAS_SPREAD: f64 = 8.0;
pub const GAS_POISON_TICKS: i32 = 120;

pub const MAGMA_VENTS_DC: i32 = 15;
pub const TREMOR_DC: i32 = 15;
pub const VOLCANIC_GAS_DC: i32 = 13;
const MAGMA_VENTS: &str = "save.dndclasses.magma_vents";
const TREMOR: &str = "save.dndclasses.tremor";
const VOLCANIC_GAS: &str = "save.dndclasses.volcanic_gas";
const DAMAGE: &str = "dndclasses:lair_action";

/// One lair action: its id (logged as `lair_<id>`) and what it starts.
#[derive(Clone, Copy)]
pub struct LairAction {
    id: &'static str,
    run: fn(&mut dyn ServerHost, EntityRef, &[PlayerRef]) -> Vec<Effect>,
}

impl LairAction {
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// Runs the action against the players in the lair; returns the effects that play out over the next ticks.
    pub fn run(
        &self,
        host: &mut dyn ServerHost,
        dragon: EntityRef,
        in_lair: &[PlayerRef],
    ) -> Vec<Effect> {
        (self.run)(host, dragon, in_lair)
    }
}

/// `AncientLairActions.RED`.
pub const RED: [LairAction; 3] = [
    LairAction {
        id: "magma_vents",
        run: magma_vents,
    },
    LairAction {
        id: "tremor",
        run: tremor,
    },
    LairAction {
        id: "volcanic_gas",
        run: volcanic_gas,
    },
];

/// A scheduled part of a lair action (`LairAction.Effect`), ticked by the dragon until it's done.
#[derive(Clone, Debug)]
pub enum Effect {
    Vent {
        pos: [i32; 3],
        age: i32,
    },
    Tremor {
        players: Vec<u128>,
        age: i32,
    },
    Gas {
        centre: [f64; 3],
        saved: Vec<u32>,
        age: i32,
    },
}

fn shuffle<T>(v: &mut [T]) {
    for i in (1..v.len()).rev() {
        let j = c::rand_int(i as i32 + 1) as usize;
        v.swap(i, j);
    }
}

fn magma_vents(host: &mut dyn ServerHost, dragon: EntityRef, in_lair: &[PlayerRef]) -> Vec<Effect> {
    let mut targets = in_lair.to_vec();
    shuffle(&mut targets);
    let Some(level) = dragon.level(host) else {
        return Vec::new();
    };
    let spots: Vec<[i32; 3]> = targets
        .into_iter()
        .take(VENT_TARGETS)
        .filter_map(|p| p.entity().block_position(host))
        .collect();
    spots
        .into_iter()
        .map(|pos| Effect::Vent {
            pos: ground(host, level, pos),
            age: 0,
        })
        .collect()
}

fn tremor(host: &mut dyn ServerHost, dragon: EntityRef, in_lair: &[PlayerRef]) -> Vec<Effect> {
    hoard_dust(host, dragon);
    vec![Effect::Tremor {
        players: in_lair.iter().map(|p| p.uuid()).collect(),
        age: 0,
    }]
}

/// `AncientLairs.tremor`: the tremor shakes dust down from the hoard hall's dome onto anyone inside. Cosmetic.
fn hoard_dust(host: &mut dyn ServerHost, dragon: EntityRef) {
    let (Some(lair), Some(level)) = (super::lair(dragon.id()), dragon.level(host)) else {
        return;
    };
    let Some(c) = hall_center(host, level, lair) else {
        return;
    };
    let mut heard = false;
    for player in level.online_players(host).unwrap_or_default() {
        let Some(feet) = player.entity().block_position(host) else {
            continue;
        };
        if !in_hall(c, feet) {
            continue;
        }
        heard = true;
        let at = c::pos(host, player.entity());
        level.play_sound(
            host,
            "minecraft:block.gravel.break",
            at,
            mod_api::SoundSource::Blocks,
            1.5,
            0.5,
        );
    }
    if !heard {
        return;
    }
    let (Some(dust), Some(blackstone)) = (
        c::particle("minecraft:falling_dust"),
        host.block_state_id("minecraft:blackstone"),
    ) else {
        return;
    };
    let options = mod_api::ParticleOptions::simple(dust);
    let (radius, height) = (f64::from(HALL_RADIUS), f64::from(HALL_HEIGHT));
    for _ in 0..80 {
        let angle = c::rand_f32() as f64 * std::f64::consts::TAU;
        let r = (c::rand_f32() as f64).sqrt() * (radius - 1.0);
        let t = r / radius;
        let y = f64::from(c[1]) + height * (1.0 - t * t).sqrt() - 0.5;
        let at = [
            f64::from(c[0]) + 0.5 + angle.cos() * r,
            y,
            f64::from(c[2]) + 0.5 + angle.sin() * r,
        ];
        level.send_particles(
            host,
            &options,
            Some(blackstone),
            at,
            [0.1, 0.0, 0.1],
            0.0,
            1,
        );
    }
    log::info!("[Lair] the tremor shakes dust from the hoard hall at {c:?}");
}

/// The hoard hall's floor middle for the lair centred on `lair` (`AncientLairs.hall(..).layout().hallCenter()`).
/// TODO(horizon-api): no structure piece lookup, so the hall is found in the world: it lies [`HALL_OUT`] blocks
/// towards the crater's mouth, [`HALL_DEPTH`] under the crater floor, and only the true middle has air two and
/// one blocks under the dome's top (the other three ways land in the dome's shell or the rock round it).
pub fn hall_center(host: &mut dyn ServerHost, level: LevelRef, lair: [i32; 3]) -> Option<[i32; 3]> {
    let air = |host: &mut dyn ServerHost, p: [i32; 3]| {
        level
            .block(host, p)
            .is_some_and(|b| matches!(b.id(host).as_str(), "minecraft:air" | "minecraft:cave_air"))
    };
    hall_candidates(lair).into_iter().find(|c| {
        air(host, [c[0], c[1] + HALL_HEIGHT - 1, c[2]])
            && air(host, [c[0], c[1] + HALL_HEIGHT - 2, c[2]])
    })
}

/// The four places the hall's middle could be, one per way the mouth could face.
pub fn hall_candidates(lair: [i32; 3]) -> [[i32; 3]; 4] {
    let y = lair[1] - 1 - HALL_DEPTH;
    [[0, 1], [0, -1], [1, 0], [-1, 0]]
        .map(|[dx, dz]| [lair[0] + dx * HALL_OUT, y, lair[2] + dz * HALL_OUT])
}

/// `HoardHallPiece.inHall`.
pub fn in_hall(c: [i32; 3], pos: [i32; 3]) -> bool {
    let (dx, dz) = (f64::from(pos[0] - c[0]), f64::from(pos[2] - c[2]));
    let dy = pos[1] - c[1];
    let r = f64::from(HALL_RADIUS + 1);
    (-1..=HALL_HEIGHT + 1).contains(&dy) && dx * dx + dz * dz <= r * r
}

fn volcanic_gas(
    host: &mut dyn ServerHost,
    dragon: EntityRef,
    in_lair: &[PlayerRef],
) -> Vec<Effect> {
    let Some(level) = dragon.level(host) else {
        return Vec::new();
    };
    if in_lair.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for _ in 0..GAS_CLOUDS {
        let player = in_lair[c::rand_int(in_lair.len() as i32) as usize];
        let p = c::pos(host, player.entity());
        let angle = c::rand_f32() as f64 * std::f64::consts::TAU;
        let distance = c::rand_f32() as f64 * GAS_SPREAD;
        let at = [
            (p[0] + angle.cos() * distance).floor() as i32,
            p[1].floor() as i32,
            (p[2] + angle.sin() * distance).floor() as i32,
        ];
        let g = ground(host, level, at);
        out.push(Effect::Gas {
            centre: [g[0] as f64 + 0.5, g[1] as f64 + 1.0, g[2] as f64 + 0.5],
            saved: Vec::new(),
            age: 0,
        });
    }
    out
}

/// The first block with something solid under it, from `pos` down up to 8 blocks.
fn ground(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> [i32; 3] {
    let mut p = pos;
    for _ in 0..8 {
        let (x, y, z) = (p[0] as f64, (p[1] - 1) as f64, p[2] as f64);
        if level
            .has_collisions(
                host,
                [x + 0.05, y + 0.05, z + 0.05, x + 0.95, y + 0.95, z + 0.95],
            )
            .unwrap_or(false)
        {
            return p;
        }
        p[1] -= 1;
    }
    pos
}

fn can_hurt(host: &mut dyn ServerHost, dragon: EntityRef, e: EntityRef) -> bool {
    c::is_alive(host, e)
        && e.id() != dragon.id()
        && !c::is_untouchable_player(host, e)
        && !super::is_ally(host, dragon, e)
}

impl Effect {
    /// One tick; true when finished.
    pub fn tick(&mut self, host: &mut dyn ServerHost, dragon: EntityRef) -> bool {
        match self {
            Effect::Vent { pos, age } => {
                *age += 1;
                vent(host, dragon, *pos, *age)
            }
            Effect::Tremor { players, age } => {
                *age += 1;
                shake(host, dragon, players, *age)
            }
            Effect::Gas { centre, saved, age } => {
                *age += 1;
                gas(host, dragon, *centre, saved, *age)
            }
        }
    }
}

fn vent(host: &mut dyn ServerHost, dragon: EntityRef, pos: [i32; 3], age: i32) -> bool {
    let (x, y, z) = (
        pos[0] as f64 + 0.5,
        pos[1] as f64 + 0.1,
        pos[2] as f64 + 0.5,
    );
    let Some(level) = dragon.level(host) else {
        return true;
    };
    if age == 1 {
        level.play_sound(
            host,
            "minecraft:block.lava.ambient",
            [x, y, z],
            mod_api::SoundSource::Hostile,
            2.0,
            0.5,
        );
        level.play_sound(
            host,
            "minecraft:ambient.basalt_deltas.mood",
            [x, y, z],
            mod_api::SoundSource::Hostile,
            1.5,
            0.6,
        );
    }
    if age < VENT_WARNING {
        if age % 2 == 0 {
            // The ground glows: a ring of embers where the vent will open.
            for i in 0..16 {
                let a = i as f64 / 16.0 * std::f64::consts::TAU;
                let at = [x + a.cos() * VENT_RADIUS, y, z + a.sin() * VENT_RADIUS];
                c::particles(
                    host,
                    dragon,
                    "minecraft:small_flame",
                    at,
                    1,
                    [0.05, 0.0, 0.05],
                    0.0,
                );
            }
            c::particles(
                host,
                dragon,
                "minecraft:smoke",
                [x, y, z],
                4,
                [0.8, 0.1, 0.8],
                0.01,
            );
            c::particles(
                host,
                dragon,
                "minecraft:dripping_lava",
                [x, y + 0.2, z],
                2,
                [0.6, 0.1, 0.6],
                0.0,
            );
        }
        return false;
    }
    level.play_sound(
        host,
        "minecraft:entity.generic.explode",
        [x, y, z],
        mod_api::SoundSource::Hostile,
        1.5,
        0.6,
    );
    level.play_sound(
        host,
        "minecraft:block.lava.pop",
        [x, y, z],
        mod_api::SoundSource::Hostile,
        2.0,
        0.5,
    );
    for h in 0..12 {
        c::particles(
            host,
            dragon,
            "minecraft:flame",
            [x, y + h as f64 * 0.5, z],
            10,
            [0.6, 0.2, 0.6],
            0.02,
        );
    }
    c::particles(
        host,
        dragon,
        "minecraft:lava",
        [x, y + 0.5, z],
        30,
        [1.2, 1.0, 1.2],
        0.0,
    );
    c::particles(
        host,
        dragon,
        "minecraft:large_smoke",
        [x, y + 3.0, z],
        20,
        [1.0, 2.0, 1.0],
        0.02,
    );
    c::log_action(host, dragon, "magma_vent", None);
    let min = [x - VENT_RADIUS, y - 0.5, z - VENT_RADIUS];
    let max = [x + VENT_RADIUS, y + VENT_HEIGHT, z + VENT_RADIUS];
    for victim in c::living_in(host, dragon, min, max) {
        let v = c::pos(host, victim);
        if !can_hurt(host, dragon, victim)
            || (v[0] - x).powi(2) + (v[2] - z).powi(2) > VENT_RADIUS * VENT_RADIUS
        {
            continue;
        }
        if super::breath::is_unaffected(host, victim, "minecraft:in_fire") {
            continue;
        }
        let save = crate::d20::saves::of(Creature::of(host, victim), Ability::Dex, MAGMA_VENTS_DC)
            .label(MAGMA_VENTS)
            .source(Some(dragon))
            .exposure_entity(Some(dragon), "magma_vent", 10)
            .tags(&["dragon", "fire"])
            .halves_damage()
            .on_success("save.dndclasses.effect.half_damage")
            .roll(host);
        if victim.hurt(
            host,
            DAMAGE,
            save.damage(VENT_DAMAGE),
            Some(dragon),
            Some(dragon),
        ) == Some(true)
        {
            let secs = if save.succeeded() {
                VENT_BURN_SAVED_SECONDS
            } else {
                VENT_BURN_SECONDS
            };
            let now = victim.fire_ticks(host).unwrap_or(0);
            victim.set_remaining_fire_ticks(host, now.max(secs * 20));
        }
    }
    if super::griefing(host, level) {
        let floor = [pos[0], pos[1] - 1, pos[2]];
        let id = level
            .block_state(host, floor)
            .and_then(|s| host.block_state_string(s))
            .unwrap_or_default();
        let base = id.split('[').next().unwrap_or_default();
        // `#base_stone_overworld`, `#base_stone_nether`, smooth basalt, polished blackstone, cobblestone.
        let stone = matches!(
            base,
            "minecraft:stone"
                | "minecraft:granite"
                | "minecraft:diorite"
                | "minecraft:andesite"
                | "minecraft:tuff"
                | "minecraft:deepslate"
                | "minecraft:netherrack"
                | "minecraft:basalt"
                | "minecraft:blackstone"
                | "minecraft:smooth_basalt"
                | "minecraft:polished_blackstone"
                | "minecraft:cobblestone"
        );
        if stone && let Some(magma) = host.block_state_id("minecraft:magma_block") {
            let _ = level.set_block(
                host,
                floor,
                magma,
                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
            );
        }
    }
    true
}

fn shake(host: &mut dyn ServerHost, dragon: EntityRef, players: &[u128], age: i32) -> bool {
    let level = dragon.level(host);
    let (basalt, blackstone) = (
        host.block_state_id("minecraft:basalt"),
        host.block_state_id("minecraft:blackstone"),
    );
    for uuid in players {
        let Some(player) = host.player(*uuid) else {
            continue;
        };
        let e = player.entity();
        if age == 1 {
            c::sound(host, e, "minecraft:entity.warden.emerge", 1.0, 0.5);
        }
        if !c::is_alive(host, e) || e.level(host) != level || !e.on_ground(host).unwrap_or(false) {
            continue;
        }
        // A nudge each other tick shakes the camera a little.
        if age % 2 == 0 {
            c::add_velocity(
                host,
                e,
                [
                    (c::rand_f32() as f64 - 0.5) * 0.08,
                    0.02,
                    (c::rand_f32() as f64 - 0.5) * 0.08,
                ],
            );
        }
        let p = c::pos(host, e);
        if let (Some(lv), Some(dust), Some(key)) =
            (level, basalt, c::particle("minecraft:falling_dust"))
        {
            lv.send_particles(
                host,
                &mod_api::ParticleOptions::simple(key),
                Some(dust),
                [p[0], p[1] + 6.0, p[2]],
                [3.0, 1.0, 3.0],
                0.0,
                6,
            );
        }
        if age % 5 == 0 {
            if let (Some(lv), Some(rock), Some(key)) =
                (level, blackstone, c::particle("minecraft:block"))
            {
                lv.send_particles(
                    host,
                    &mod_api::ParticleOptions::simple(key),
                    Some(rock),
                    [p[0], p[1] + 0.2, p[2]],
                    [2.0, 0.1, 2.0],
                    0.1,
                    12,
                );
            }
            c::sound(host, e, "minecraft:block.deepslate.break", 1.0, 0.6);
        }
        if age == TREMOR_TICKS / 2 && can_hurt(host, dragon, e) {
            let creature = Creature::player(player);
            let save = crate::d20::saves::of(creature, Ability::Dex, TREMOR_DC)
                .label(TREMOR)
                .source(Some(dragon))
                .exposure_entity(Some(dragon), "tremor", 20)
                .tags(&["dragon"])
                .on_success("save.dndclasses.effect.tremor")
                .on_failure("save.dndclasses.effect.tremor.failure")
                .roll(host);
            if save.fresh && save.failed() {
                e.hurt(host, DAMAGE, TREMOR_DAMAGE, Some(dragon), Some(dragon));
                conditions::of(creature, Condition::Prone)
                    .source(host, Some(dragon))
                    .key("tremor")
                    .ticks(TREMOR_PRONE_TICKS)
                    .apply(host);
            }
        }
    }
    age >= TREMOR_TICKS
}

fn gas(
    host: &mut dyn ServerHost,
    dragon: EntityRef,
    centre: [f64; 3],
    saved: &mut Vec<u32>,
    age: i32,
) -> bool {
    if age == 1
        && let Some(level) = dragon.level(host)
    {
        level.play_sound(
            host,
            "minecraft:block.fire.extinguish",
            centre,
            mod_api::SoundSource::Hostile,
            1.5,
            0.5,
        );
    }
    if age % 4 == 0 {
        c::dust(
            host,
            dragon,
            [0.75, 0.72, 0.35],
            2.5,
            centre,
            30,
            [GAS_RADIUS * 0.5, GAS_RADIUS * 0.4, GAS_RADIUS * 0.5],
        );
        c::particles(
            host,
            dragon,
            "minecraft:large_smoke",
            centre,
            6,
            [GAS_RADIUS * 0.4, GAS_RADIUS * 0.3, GAS_RADIUS * 0.4],
            0.005,
        );
    }
    let min = [
        centre[0] - GAS_RADIUS,
        centre[1] - GAS_RADIUS,
        centre[2] - GAS_RADIUS,
    ];
    let max = [
        centre[0] + GAS_RADIUS,
        centre[1] + GAS_RADIUS,
        centre[2] + GAS_RADIUS,
    ];
    for victim in c::living_in(host, dragon, min, max) {
        if saved.contains(&victim.id()) || !can_hurt(host, dragon, victim) {
            continue;
        }
        let v = [
            c::pos(host, victim)[0],
            c::body_y(host, victim, 0.5),
            c::pos(host, victim)[2],
        ];
        if c::dist_sq(v, centre) > GAS_RADIUS * GAS_RADIUS {
            continue;
        }
        saved.push(victim.id());
        let creature = Creature::of(host, victim);
        let save = crate::d20::saves::of(creature, Ability::Con, VOLCANIC_GAS_DC)
            .label(VOLCANIC_GAS)
            .source(Some(dragon))
            .tags(&["poison", "dragon"])
            .on_success("save.dndclasses.effect.volcanic_gas")
            .on_failure("save.dndclasses.effect.volcanic_gas.failure")
            .roll(host);
        if save.failed() {
            conditions::of(creature, Condition::Poisoned)
                .source(host, Some(dragon))
                .key("volcanic_gas")
                .ticks(GAS_POISON_TICKS)
                .apply(host);
        }
    }
    age >= GAS_TICKS
}

/// The lair actions' saves for creature study.
pub fn register_saves(id: &str) {
    use crate::d20::saves::register_mob_save;
    register_mob_save(
        id,
        MAGMA_VENTS,
        Ability::Dex,
        MAGMA_VENTS_DC,
        true,
        "save.dndclasses.effect.half_damage",
    );
    register_mob_save(
        id,
        TREMOR,
        Ability::Dex,
        TREMOR_DC,
        false,
        "save.dndclasses.effect.tremor",
    );
    register_mob_save(
        id,
        VOLCANIC_GAS,
        Ability::Con,
        VOLCANIC_GAS_DC,
        false,
        "save.dndclasses.effect.volcanic_gas",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hoard_hall_spots() {
        let lair = [100, 81, -40];
        let c = hall_candidates(lair);
        assert!(c.contains(&[100, 60, -31]));
        assert!(c.contains(&[91, 60, -40]));
        let mid = [100, 60, -31];
        assert!(in_hall(mid, [100, 61, -31]));
        assert!(in_hall(mid, [119, 74, -31]));
        assert!(!in_hall(mid, [120, 61, -31]));
        assert!(!in_hall(mid, [100, 76, -31]));
    }
}
