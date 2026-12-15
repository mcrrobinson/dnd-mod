//! Craft and element obstacles, for Artificers, Alchemists and Warlocks (Java `CraftElementObstacles`,
//! `ClockworkDoorType`, `AlchemicalSealType`, `MiasmaVentType`, `FireCurtainType`, `FireBrazierType`, `Reagents`).

use std::collections::HashSet;
use std::sync::Arc;

use mod_api::{ItemStack, LevelRef, PlayerRef, ServerHost};

use crate::core::DndClass;
use crate::d20::checks::Eligibility;
use crate::d20::label::Label;
use crate::d20::scores::Skill;
use crate::d20::{dice, lockpicking, nbt, sheet};

use super::auras::Nearby;
use super::physical::Winch;
use super::{
    At, Look, ObstacleState, ObstacleType, STING_DAMAGE, fx, groups, index, is_sealed,
    is_sealed_mine, register_type, sealed_among, translation_key,
};

pub const CLOCKWORK_DOOR_ID: &str = "dndclasses:clockwork_door";
pub const ALCHEMICAL_SEAL_ID: &str = "dndclasses:alchemical_seal";
pub const MIASMA_VENT_ID: &str = "dndclasses:miasma_vent";
pub const FIRE_CURTAIN_ID: &str = "dndclasses:fire_curtain";
pub const FIRE_CURTAIN_BRAZIER_ID: &str = "dndclasses:fire_curtain_brazier";

pub(crate) fn register_types() {
    register_type(Arc::new(ClockworkDoor));
    register_type(Arc::new(AlchemicalSeal));
    register_type(Arc::new(MiasmaVent));
    register_type(Arc::new(FireCurtain));
    register_type(Arc::new(FireBrazier));
}

fn bar_key(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    t: &dyn ObstacleType,
    suffix: &str,
    args: Vec<Label>,
) {
    fx::bar(
        host,
        player,
        Label::tr_args(format!("{}{suffix}", translation_key(t)), args),
    );
}

// ---------------------------------------------------------------- Reagents

/// Any brewed potion: drinkable, splash or lingering, with any potion but plain water (an Awkward Potion counts).
pub fn is_potion(host: &dyn mod_api::Host, stack: &ItemStack) -> bool {
    let id = stack.item().id(host);
    if !matches!(
        id.as_str(),
        "minecraft:potion" | "minecraft:splash_potion" | "minecraft:lingering_potion"
    ) {
        return false;
    }
    crate::magic::registry::potion_id(stack).is_some_and(|p| {
        !matches!(
            p.as_str(),
            "minecraft:water" | "minecraft:empty" | "water" | "empty"
        )
    })
}

/// Uses up one potion: the main hand's, else the off hand's, else the first in the inventory.
pub fn take_potion(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    fx::take(host, player, is_potion)
}

/// Uses up an iron ingot and a redstone dust, or neither if the player lacks one of them.
pub fn take_iron_and_redstone(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    if fx::creative(host, player) {
        return true;
    }
    if fx::count(host, player, "minecraft:iron_ingot") < 1
        || fx::count(host, player, "minecraft:redstone") < 1
    {
        return false;
    }
    fx::take(host, player, |h, s| {
        s.item().id(h) == "minecraft:iron_ingot"
    });
    fx::take(host, player, |h, s| s.item().id(h) == "minecraft:redstone");
    true
}

// ---------------------------------------------------------------- Clockwork Door

/// A brass gear door. Tinker's Tools for Artificers (primary) or Rogues (secondary), using up an iron ingot and a
/// redstone dust per attempt. Smashing the mechanism opens it in place.
pub struct ClockworkDoor;

pub const SPARK_DAMAGE: f32 = 1.0;
pub const JAM_TICKS: i64 = 600;
pub const JAMMED_KEY: &str = "JammedUntil";

fn sparks(host: &mut dyn ServerHost, at: At) {
    fx::burst(
        host,
        at.level,
        at.centre(),
        "minecraft:electric_spark",
        16,
        [0.4; 3],
        0.2,
    );
    at.sound(host, "minecraft:block.redstone_torch.burnout", 1.0, 1.2);
}

impl ObstacleType for ClockworkDoor {
    fn id(&self) -> &str {
        CLOCKWORK_DOOR_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:copper_block")
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::TinkersTools)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        match class {
            DndClass::Artificer => Eligibility::Primary,
            DndClass::Rogue => Eligibility::Secondary,
            _ => Eligibility::None,
        }
    }

    fn breakable(&self) -> bool {
        true
    }

    /// An empty hand, or the parts it takes.
    fn accepts(&self, host: &mut dyn ServerHost, held: Option<&ItemStack>) -> bool {
        held.is_none_or(|s| {
            matches!(
                s.item().id(host).as_str(),
                "minecraft:iron_ingot" | "minecraft:redstone"
            )
        })
    }

    fn pay_for_attempt(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
        let until = groups::fields(host, at)
            .and_then(|f| nbt::long(&f.data, JAMMED_KEY))
            .unwrap_or(0);
        let jammed_for = until - fx::now(host, at.level);
        if jammed_for > 0 {
            bar_key(
                host,
                player,
                self,
                ".jammed",
                vec![Label::literal(((jammed_for + 19) / 20).to_string())],
            );
            at.sound(host, "minecraft:block.chain.hit", 1.0, 0.6);
            return false;
        }
        if !take_iron_and_redstone(host, player) {
            bar_key(host, player, self, ".parts", Vec::new());
            return false;
        }
        fx::log(format!(
            "[Obstacle] {} spent an iron ingot and a redstone dust on the clockwork door at {:?}",
            fx::name(host, player),
            at.pos
        ));
        true
    }

    fn progress_keys(&self) -> Vec<&'static str> {
        vec![JAMMED_KEY]
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        sparks(host, at);
        fx::hurt(host, player.entity(), "minecraft:generic", SPARK_DAMAGE);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        self.on_failure(host, at, player);
        let until = fx::now(host, at.level) + JAM_TICKS;
        for part in groups::group(host, at) {
            groups::edit(
                host,
                At {
                    level: at.level,
                    pos: part,
                },
                |f| nbt::put_long(&mut f.data, JAMMED_KEY, until),
            );
        }
        at.sound(host, "minecraft:block.anvil.land", 0.8, 0.7);
        fx::log(format!(
            "[Obstacle] {} jammed the clockwork door at {:?} until {until}",
            fx::name(host, player),
            at.pos
        ));
    }

    fn opens_when_broken(&self) -> bool {
        true
    }

    /// Smashing the mechanism opens the door.
    fn on_broken_by_hand(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        let opened = groups::open(host, at);
        sparks(host, at);
        at.sound(host, "minecraft:entity.item.break", 1.2, 0.6);
        bar_key(host, player, self, ".smashed", Vec::new());
        fx::log(format!(
            "[Obstacle] {} smashed the clockwork door at {:?} ({opened} blocks opened)",
            fx::name(host, player),
            at.pos
        ));
        // Mountain Dwarves who see it take offence (Java `MountainDwarfEntity.witness`).
        crate::entities::settlement::dwarves::witness(host, player, at.pos);
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        fx::burst(
            host,
            at.level,
            at.centre(),
            "minecraft:crit",
            6,
            [0.3; 3],
            0.05,
        );
        if first {
            at.sound(host, "minecraft:block.piston.contract", 1.0, 0.7);
            at.sound(host, "minecraft:block.iron_door.open", 1.0, 0.8);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.piston.extend", 1.0, 0.7);
            at.sound(host, "minecraft:block.iron_door.close", 1.0, 0.8);
        }
    }
}

// ---------------------------------------------------------------- Alchemical Seal

/// Amber resin over a reagent cache. Only an Alchemist dissolves it (Alchemist's Supplies, a potion per attempt).
/// While sealed, a container touching it is glued shut. Breaking it shatters the seal and forces the containers.
pub struct AlchemicalSeal;

pub const ALCHEMICAL_HARDNESS: f32 = 3.0;
pub const ACID_DAMAGE: f32 = 3.0;
pub const ACID_POISON_TICKS: i32 = 100;

const CONTAINERS: &[&str] = &[
    "minecraft:chest",
    "minecraft:trapped_chest",
    "minecraft:barrel",
    "minecraft:shulker_box",
    "minecraft:dispenser",
    "minecraft:dropper",
    "minecraft:hopper",
];

/// A container with a sealed Alchemical Seal on any side is glued shut (survival only). Checked before
/// lockpicking. True refuses the use.
pub fn glued_shut(host: &mut dyn ServerHost, player: PlayerRef, at: At) -> bool {
    if fx::creative(host, player) || player.is_spectator(host).unwrap_or(false) {
        return false;
    }
    let Some(be) =
        at.level
            .block_entities(host, at.pos, [at.pos[0] + 1, at.pos[1] + 1, at.pos[2] + 1])
    else {
        return false;
    };
    if !be.iter().any(|b| CONTAINERS.contains(&b.id.as_str())) {
        return false;
    }
    let glued = fx::DIRECTIONS.iter().any(|d| {
        is_sealed_mine(
            host,
            &AlchemicalSeal,
            At {
                level: at.level,
                pos: fx::offset(at.pos, *d),
            },
        )
    });
    if glued {
        bar_key(host, player, &AlchemicalSeal, ".glued", Vec::new());
        at.sound(host, "minecraft:block.honey_block.step", 1.0, 0.8);
    }
    glued
}

/// Forces a container open (Java `LootRuin.forceOpen`): rolls its loot table and loses each stack with chance
/// `lockpicking::RUIN_CHANCE`. Returns how many stacks were ruined.
// TODO(horizon-api): the survivors are dropped beside it rather than put in the container (no container write
// outside a transaction here), and a container already filled isn't ruined.
fn force_open(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    player: PlayerRef,
) -> usize {
    let Some(be) = host.block_entity(level, pos) else {
        return 0;
    };
    let Some(mut data) = be.data(host) else {
        return 0;
    };
    let Some(table) = crate::core::nbt::string(&data, "LootTable") else {
        return 0;
    };
    let items = level
        .roll_loot(host, &table, fx::centre(pos), None, Some(player.entity()))
        .ok()
        .flatten()
        .unwrap_or_default();
    let (kept, ruined) =
        lockpicking::ruin(items, || dice::random_below(1_000_000) as f32 / 1_000_000.0);
    data.remove(&"LootTable".into());
    data.remove(&"LootTableSeed".into());
    let _ = be.replace_data(host, data);
    for stack in kept {
        let _ = level.pop_resource(host, pos, stack);
    }
    ruined
}

impl ObstacleType for AlchemicalSeal {
    fn id(&self) -> &str {
        ALCHEMICAL_SEAL_ID
    }

    fn look(&self) -> Look {
        Look::glow("minecraft:honey_block", 3)
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::AlchemistsSupplies)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Alchemist {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    fn breakable(&self) -> bool {
        true
    }

    fn hardness(&self) -> f32 {
        ALCHEMICAL_HARDNESS
    }

    fn accepts(&self, host: &mut dyn ServerHost, held: Option<&ItemStack>) -> bool {
        held.is_none_or(|s| is_potion(host, s))
    }

    fn pay_for_attempt(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
        if !take_potion(host, player) {
            fx::bar(host, player, Label::tr("obstacle.dndclasses.needs_potion"));
            return false;
        }
        fx::log(format!(
            "[Obstacle] {} poured a potion on the {} at {:?}",
            fx::name(host, player),
            self.id(),
            at.pos
        ));
        true
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        at.sound(host, "minecraft:block.fire.extinguish", 0.6, 1.6);
        fx::burst(
            host,
            at.level,
            at.centre(),
            "minecraft:smoke",
            8,
            [0.3; 3],
            0.02,
        );
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        self.on_failure(host, at, player);
        let p = fx::pos_of(host, player.entity());
        fx::burst(
            host,
            at.level,
            [p[0], p[1] + 1.0, p[2]],
            "minecraft:falling_honey",
            12,
            [0.4; 3],
            0.0,
        );
        fx::hurt(host, player.entity(), "minecraft:magic", ACID_DAMAGE);
        fx::effect(
            host,
            player.entity(),
            "minecraft:poison",
            ACID_POISON_TICKS,
            0,
        );
    }

    fn opens_when_broken(&self) -> bool {
        true
    }

    /// The whole seal shatters, and the cache behind it is forced: some of it is ruined.
    fn on_broken_by_hand(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        let mut containers: Vec<[i32; 3]> = Vec::new();
        let mut seen = HashSet::new();
        for part in groups::group(host, at) {
            let found = at
                .level
                .block_entities(
                    host,
                    [part[0] - 1, part[1] - 1, part[2] - 1],
                    [part[0] + 2, part[1] + 2, part[2] + 2],
                )
                .unwrap_or_default();
            for be in found {
                if CONTAINERS.contains(&be.id.as_str()) && seen.insert(be.pos) {
                    containers.push(be.pos);
                }
            }
        }
        groups::open(host, at);
        let ruined: usize = containers
            .iter()
            .map(|c| force_open(host, at.level, *c, player))
            .sum();
        at.sound(host, "minecraft:block.glass.break", 1.0, 0.7);
        bar_key(
            host,
            player,
            self,
            ".smashed",
            vec![Label::literal(ruined.to_string())],
        );
        fx::log(format!(
            "[Obstacle] {} broke the alchemical seal at {:?}: {} container(s), {ruined} stack(s) ruined",
            fx::name(host, player),
            at.pos,
            containers.len()
        ));
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        fx::burst(
            host,
            at.level,
            at.centre(),
            "minecraft:dripping_honey",
            6,
            [0.35; 3],
            0.0,
        );
        if first {
            at.sound(host, "minecraft:block.honey_block.break", 1.0, 0.8);
            at.sound(host, "minecraft:block.brewing_stand.brew", 0.8, 1.2);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.honey_block.place", 1.0, 0.8);
        }
    }
}

// ---------------------------------------------------------------- Miasma Vent

/// A grated vent filling the air within [`MIASMA_ZONE_RADIUS`] blocks with poison gas. Only an Alchemist
/// neutralises it (a potion per attempt). Rogues breathe it without harm.
pub struct MiasmaVent;

pub const MIASMA_ZONE_RADIUS: i32 = 5;
pub const MIASMA_POISON_AMPLIFIER: i32 = 1;
pub const MIASMA_POISON_TICKS: i32 = 60;
pub const MIASMA_NAUSEA_TICKS: i32 = 140;
pub const MIASMA_BURST_TICKS: i32 = 200;
const MIASMA_CHECK_INTERVAL: i64 = 20;
const IMMUNE_MESSAGE_INTERVAL: i64 = 100;
const PARTICLE_RANGE: i32 = 32;
const GAS: [f32; 3] = [0.45, 0.72, 0.18];

/// Rogues (immune to poison) breathe the miasma without harm.
pub fn miasma_immune(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    sheet::class_of(host, player.uuid()) == DndClass::Rogue
}

/// One dose of gas. Returns whether any of it took.
fn gas(host: &mut dyn ServerHost, player: PlayerRef, poison_ticks: i32, nausea_ticks: i32) -> bool {
    if miasma_immune(host, player) {
        return false;
    }
    let poisoned = fx::effect(
        host,
        player.entity(),
        "minecraft:poison",
        poison_ticks,
        MIASMA_POISON_AMPLIFIER,
    );
    let nauseous = fx::effect(host, player.entity(), "minecraft:nausea", nausea_ticks, 0);
    poisoned || nauseous
}

fn gas_burst(host: &mut dyn ServerHost, at: At) {
    let c = at.centre();
    fx::dust(
        host,
        at.level,
        [c[0], c[1] + 0.5, c[2]],
        GAS,
        1.6,
        60,
        [1.5, 1.0, 1.5],
        0.0,
    );
    at.sound(host, "minecraft:block.fire.extinguish", 1.0, 0.5);
}

impl ObstacleType for MiasmaVent {
    fn id(&self) -> &str {
        MIASMA_VENT_ID
    }

    fn look(&self) -> Look {
        Look::glow("minecraft:iron_block", 4)
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::AlchemistsSupplies)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Alchemist {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    fn breakable(&self) -> bool {
        false
    }

    fn solid(&self, _state: ObstacleState) -> bool {
        true
    }

    fn accepts(&self, host: &mut dyn ServerHost, held: Option<&ItemStack>) -> bool {
        held.is_none_or(|s| is_potion(host, s))
    }

    fn pay_for_attempt(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
        if !take_potion(host, player) {
            fx::bar(host, player, Label::tr("obstacle.dndclasses.needs_potion"));
            return false;
        }
        fx::log(format!(
            "[Obstacle] {} poured a potion into the {} at {:?}",
            fx::name(host, player),
            self.id(),
            at.pos
        ));
        true
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        gas_burst(host, at);
        gas(host, player, MIASMA_BURST_TICKS, MIASMA_BURST_TICKS);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        gas_burst(host, at);
        let c = at.centre();
        let r = f64::from(MIASMA_ZONE_RADIUS);
        for other in fx::players(host, at.level) {
            if fx::affected(host, other)
                && fx::dist_sq(fx::pos_of(host, other.entity()), c) <= r * r
            {
                gas(host, other, MIASMA_BURST_TICKS, MIASMA_BURST_TICKS);
            }
        }
    }

    fn aura_interval(&self) -> i64 {
        MIASMA_CHECK_INTERVAL
    }

    fn aura_range(&self) -> i32 {
        PARTICLE_RANGE
    }

    fn aura_tick(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        players: &[PlayerRef],
        nearby: &mut Nearby,
    ) {
        let mut vents = HashSet::new();
        let time = fx::now(host, level);
        let r = f64::from(MIASMA_ZONE_RADIUS);
        for &player in players {
            for pos in nearby.within(host, player, PARTICLE_RANGE) {
                if is_sealed_mine(host, self, At { level, pos }) {
                    vents.insert(pos);
                }
            }
            if !fx::affected(host, player) {
                continue;
            }
            let p = fx::pos_of(host, player.entity());
            let body = [p[0], p[1] + 0.9, p[2]];
            let near = nearby.within(host, player, MIASMA_ZONE_RADIUS + 2);
            if !sealed_among(host, self, level, &near, |pos| {
                fx::dist_sq(fx::centre(pos), body) <= r * r
            }) {
                continue;
            }
            if gas(host, player, MIASMA_POISON_TICKS, MIASMA_NAUSEA_TICKS) {
                bar_key(host, player, self, ".choking", Vec::new());
            } else if time % IMMUNE_MESSAGE_INTERVAL == 0 {
                bar_key(host, player, self, ".immune", Vec::new());
            }
        }
        for pos in vents {
            let c = fx::centre(pos);
            fx::dust(
                host,
                level,
                [c[0], c[1] + 0.7, c[2]],
                GAS,
                1.6,
                10,
                [1.6, 0.8, 1.6],
                0.0,
            );
            fx::burst(
                host,
                level,
                [c[0], c[1] + 0.5, c[2]],
                "minecraft:sneeze",
                3,
                [0.2; 3],
                0.02,
            );
        }
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        let c = at.centre();
        fx::burst(
            host,
            at.level,
            [c[0], c[1] + 0.5, c[2]],
            "minecraft:cloud",
            8,
            [0.3, 0.2, 0.3],
            0.02,
        );
        if first {
            at.sound(host, "minecraft:block.fire.extinguish", 1.0, 1.2);
            at.sound(host, "minecraft:block.brewing_stand.brew", 0.8, 0.8);
        }
    }
}

// ---------------------------------------------------------------- Fire Curtain

/// A doorway of eternal soul fire with a brazier on the far side. No roll: a Warlock, or anyone with Fire
/// Resistance, walks through and douses the brazier. Anyone else finds it solid, and touching it burns.
pub struct FireCurtain;

pub const BURN_SECONDS: i32 = 3;
pub const STING_INTERVAL: i64 = 10;
const TOUCH_MARGIN: f64 = 0.2;
const TOUCH_RANGE: i32 = 3;
/// How far round a passing player the curtain blocks are let through.
const PASS_RANGE: i32 = 3;

/// Whether the fire lets this player through: Warlocks, Fire Resistance, creative, spectators. Reads only what
/// the client knows too, so both sides agree on the collision.
pub fn can_pass(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let class = crate::core::CHARACTER
        .get_existing(host, mod_api::Holder::Player(player.uuid()))
        .ok()
        .flatten()
        .map(|c| c.class)
        .unwrap_or_default();
    passes(host, player, class)
}

/// [`can_pass`] for a class already known (the client reads its own from the synced snapshot).
pub fn passes(host: &dyn mod_api::Host, player: PlayerRef, class: DndClass) -> bool {
    player.is_creative(host).unwrap_or(false)
        || player.is_spectator(host).unwrap_or(false)
        || class == DndClass::Warlock
        || player.entity().fire_immune(host).unwrap_or(false)
        || fx::has_effect(host, player.entity(), "minecraft:fire_resistance")
}

/// The sealed curtain blocks round `centre` as collision exclusion boxes.
pub fn pass_boxes(host: &dyn mod_api::Host, level: LevelRef, centre: [i32; 3]) -> Vec<[f64; 6]> {
    let mut out = Vec::new();
    let r = PASS_RANGE;
    for dx in -r..=r {
        for dy in -r..=r {
            for dz in -r..=r {
                let pos = [centre[0] + dx, centre[1] + dy, centre[2] + dz];
                if is_sealed_mine(host, &FireCurtain, At { level, pos }) && out.len() < 64 {
                    let (lo, hi) = fx::block_box(pos, 0.0);
                    out.push([lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]);
                }
            }
        }
    }
    out
}

impl FireCurtain {
    fn scorch(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        player
            .entity()
            .set_remaining_fire_ticks(host, BURN_SECONDS * 20);
        fx::hurt(host, player.entity(), "minecraft:in_fire", STING_DAMAGE);
        bar_key(host, player, self, ".scorched", Vec::new());
    }
}

impl ObstacleType for FireCurtain {
    fn id(&self) -> &str {
        FIRE_CURTAIN_ID
    }

    fn look(&self) -> Look {
        Look::glow("minecraft:white_wool", 10)
    }

    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Warlock {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    fn breakable(&self) -> bool {
        false
    }

    fn interactive(&self) -> bool {
        false
    }

    fn own_who_text(&self) -> bool {
        true
    }

    fn alarms_on_fumble(&self) -> bool {
        false
    }

    fn aura_interval(&self) -> i64 {
        STING_INTERVAL
    }

    fn aura_range(&self) -> i32 {
        TOUCH_RANGE
    }

    fn aura_tick(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        players: &[PlayerRef],
        nearby: &mut Nearby,
    ) {
        for &player in players {
            if !crate::d20::Creature::player(player).alive(host) || can_pass(host, player) {
                continue;
            }
            let (lo, hi) = fx::player_box(host, player);
            let body = (
                [
                    lo[0] - TOUCH_MARGIN,
                    lo[1] - TOUCH_MARGIN,
                    lo[2] - TOUCH_MARGIN,
                ],
                [
                    hi[0] + TOUCH_MARGIN,
                    hi[1] + TOUCH_MARGIN,
                    hi[2] + TOUCH_MARGIN,
                ],
            );
            let near = nearby.within(host, player, TOUCH_RANGE);
            if sealed_among(host, self, level, &near, |pos| {
                fx::boxes_touch(fx::block_box(pos, 0.0), body)
            }) {
                self.scorch(host, player);
            }
        }
    }

    /// Players the fire lets through get the curtain blocks round them as collision exclusions (Java
    /// `FireCurtainType.collides`); the client sets the same boxes ([`super::hint::client_tick`]).
    // TODO(horizon-api): collision exclusions are for players only, so fire-immune mobs are stopped by it too.
    fn server_tick(&self, host: &mut dyn ServerHost) {
        for level in host.levels().list_levels() {
            for player in fx::players(host, level) {
                let centre = fx::block_of(fx::pos_of(host, player.entity()));
                let near = !index::within(host, level, centre, PASS_RANGE + 1).is_empty();
                let boxes = if near && can_pass(host, player) {
                    pass_boxes(host, level, centre)
                } else {
                    Vec::new()
                };
                if near || PASSING.lock().is_ok_and(|s| s.contains(&player.uuid())) {
                    let _ = player.entity().set_collision_exclusions(host, &boxes);
                    if let Ok(mut s) = PASSING.lock() {
                        if boxes.is_empty() {
                            s.remove(&player.uuid());
                        } else {
                            s.insert(player.uuid());
                        }
                    }
                }
            }
        }
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        fx::burst(
            host,
            at.level,
            at.centre(),
            "minecraft:large_smoke",
            6,
            [0.3, 0.4, 0.3],
            0.02,
        );
        if first {
            at.sound(host, "minecraft:block.fire.extinguish", 1.2, 0.7);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        let c = at.centre();
        fx::burst(
            host,
            at.level,
            [c[0], c[1] - 0.2, c[2]],
            "minecraft:soul_fire_flame",
            6,
            [0.3; 3],
            0.02,
        );
        if first {
            at.sound(host, "minecraft:item.firecharge.use", 1.0, 0.7);
        }
    }
}

/// Players with curtain exclusions set, so they're cleared once they walk off.
static PASSING: std::sync::LazyLock<std::sync::Mutex<HashSet<u128>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashSet::new()));

// ---------------------------------------------------------------- Fire Curtain Brazier

/// The soul-fire brazier beyond a Fire Curtain: whoever gets through douses it and the curtain dies for everyone.
pub struct FireBrazier;

pub const BRAZIER_LINK_RADIUS: i32 = 8;
pub const BRAZIER_WINCH: Winch = Winch {
    target_id: FIRE_CURTAIN_ID,
    link_radius: BRAZIER_LINK_RADIUS,
};

impl ObstacleType for FireBrazier {
    fn id(&self) -> &str {
        FIRE_CURTAIN_BRAZIER_ID
    }

    fn look(&self) -> Look {
        Look::glow("minecraft:lantern", 12)
    }

    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Warlock {
            Eligibility::Primary
        } else {
            Eligibility::Untrained
        }
    }

    fn breakable(&self) -> bool {
        false
    }

    fn solid(&self, _state: ObstacleState) -> bool {
        true
    }

    fn own_who_text(&self) -> bool {
        true
    }

    fn solve(&self, host: &mut dyn ServerHost, at: At, solver: PlayerRef) -> bool {
        let Some(curtain) = BRAZIER_WINCH.target(host, at) else {
            bar_key(host, solver, self, ".no_curtain", Vec::new());
            return false;
        };
        let curtain = At {
            level: at.level,
            pos: curtain,
        };
        if !is_sealed(host, curtain) {
            bar_key(host, solver, self, ".already", Vec::new());
            return false;
        }
        let doused = groups::open(host, curtain);
        groups::open(host, at);
        bar_key(host, solver, self, ".doused", Vec::new());
        fx::log(format!(
            "[Obstacle] {} doused the brazier at {:?}: the fire curtain at {:?} is out ({doused} blocks)",
            fx::name(host, solver),
            at.pos,
            curtain.pos
        ));
        true
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        let c = at.centre();
        fx::burst(
            host,
            at.level,
            [c[0], c[1] + 0.5, c[2]],
            "minecraft:large_smoke",
            8,
            [0.2, 0.3, 0.2],
            0.02,
        );
        if first {
            at.sound(host, "minecraft:block.fire.extinguish", 1.0, 0.9);
        }
    }

    /// Relighting the brazier relights its curtain.
    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if !first {
            return;
        }
        at.sound(host, "minecraft:item.firecharge.use", 1.0, 0.8);
        if let Some(curtain) = BRAZIER_WINCH.target(host, at) {
            groups::seal(
                host,
                At {
                    level: at.level,
                    pos: curtain,
                },
            );
        }
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut s) = PASSING.lock() {
        s.clear();
    }
}
