//! Physical obstacles, for Barbarians, Fighters and Monks (Java `CollapsedPassageType`, `HeavyBoulderType`,
//! `PortcullisType`, `PortcullisWinchType`, `ChasmType`, `BridgeWinchType`, `CrumblingLedgeType`, `WinchType`).

use std::sync::Arc;

use mod_api::{Compound, LevelRef, PlayerRef, ServerHost, SoundSource};

use crate::core::DndClass;
use crate::core::nbt as cnbt;
use crate::d20::checks::Eligibility;
use crate::d20::label::Label;
use crate::d20::nbt;
use crate::d20::scores::Skill;
use crate::d20::sheet;

use super::fx;
use super::{
    At, FUMBLE_DAMAGE, Look, ObstacleState, ObstacleType, groups, interactions, is_mine, is_sealed,
    is_sealed_mine, register_type, translation_key,
};

pub const COLLAPSED_PASSAGE_ID: &str = "dndclasses:collapsed_passage";
pub const HEAVY_BOULDER_ID: &str = "dndclasses:heavy_boulder";
pub const PORTCULLIS_ID: &str = "dndclasses:portcullis";
pub const PORTCULLIS_WINCH_ID: &str = "dndclasses:portcullis_winch";
pub const CHASM_ID: &str = "dndclasses:chasm";
pub const BRIDGE_WINCH_ID: &str = "dndclasses:bridge_winch";
pub const CRUMBLING_LEDGE_ID: &str = "dndclasses:crumbling_ledge";

pub(crate) fn register_types() {
    register_type(Arc::new(CollapsedPassage));
    register_type(Arc::new(HeavyBoulder));
    register_type(Arc::new(Portcullis));
    register_type(Arc::new(PortcullisWinch));
    register_type(Arc::new(Chasm));
    register_type(Arc::new(BridgeWinch));
    register_type(Arc::new(CrumblingLedge));
}

fn sound(host: &mut dyn ServerHost, at: At, id: &str, volume: f32, pitch: f32) {
    at.sound(host, id, volume, pitch);
}

fn player_sound(host: &mut dyn ServerHost, player: PlayerRef, id: &str, volume: f32, pitch: f32) {
    if let Some(level) = player.entity().level(host) {
        let p = fx::pos_of(host, player.entity());
        fx::sound(host, level, p, id, SoundSource::Blocks, volume, pitch);
    }
}

// ---------------------------------------------------------------- Collapsed Passage

/// A plug of rubble choking a passage. Athletics for Barbarians and Fighters (primary) or Paladins (secondary).
/// Anyone can mine through it (hardness 30), each block with a [`CAVE_IN_CHANCE`] chance of a cave-in.
pub struct CollapsedPassage;

pub const PASSAGE_HARDNESS: f32 = 30.0;
pub const CAVE_IN_CHANCE: f32 = 0.25;
pub const CAVE_IN_DAMAGE: f32 = 3.0;
pub const PASSAGE_FAIL_HUNGER_TICKS: i32 = 200;
pub const PASSAGE_FAIL_SLOWNESS_TICKS: i32 = 60;

/// Gravel comes down on the player's head.
fn cave_in(host: &mut dyn ServerHost, player: PlayerRef) {
    let me = player.entity();
    fx::hurt(host, me, "minecraft:falling_block", CAVE_IN_DAMAGE);
    let Some(level) = me.level(host) else { return };
    let p = fx::pos_of(host, me);
    fx::block_burst(
        host,
        level,
        [p[0], p[1] + 2.2, p[2]],
        "minecraft:falling_dust",
        "minecraft:gravel",
        30,
        [0.5, 0.2, 0.5],
        0.0,
    );
    player_sound(host, player, "minecraft:block.gravel.break", 1.2, 0.6);
}

impl ObstacleType for CollapsedPassage {
    fn id(&self) -> &str {
        COLLAPSED_PASSAGE_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:gravel")
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Athletics)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        match class {
            DndClass::Barbarian | DndClass::Fighter => Eligibility::Primary,
            DndClass::Paladin => Eligibility::Secondary,
            _ => Eligibility::None,
        }
    }

    fn breakable(&self) -> bool {
        true
    }

    fn hardness(&self) -> f32 {
        PASSAGE_HARDNESS
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        fx::effect(
            host,
            player.entity(),
            "minecraft:hunger",
            PASSAGE_FAIL_HUNGER_TICKS,
            0,
        );
        fx::effect(
            host,
            player.entity(),
            "minecraft:slowness",
            PASSAGE_FAIL_SLOWNESS_TICKS,
            0,
        );
        sound(host, at, "minecraft:block.gravel.hit", 1.0, 0.7);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, _at: At, player: PlayerRef) {
        cave_in(host, player);
    }

    fn on_broken_by_hand(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        if fx::rand_float(host, at.level) < CAVE_IN_CHANCE {
            cave_in(host, player);
        }
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        let dust = if at.pos[1] % 2 == 0 {
            "minecraft:gravel"
        } else {
            "minecraft:cobblestone"
        };
        let c = at.centre();
        fx::block_burst(
            host,
            at.level,
            c,
            "minecraft:block",
            dust,
            20,
            [0.4; 3],
            0.1,
        );
        fx::block_burst(
            host,
            at.level,
            [c[0], c[1] + 0.4, c[2]],
            "minecraft:falling_dust",
            "minecraft:gravel",
            6,
            [0.4, 0.1, 0.4],
            0.0,
        );
        if first {
            sound(host, at, "minecraft:block.gravel.break", 1.5, 0.6);
            sound(host, at, "minecraft:block.stone.break", 1.2, 0.7);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            sound(host, at, "minecraft:block.gravel.place", 1.2, 0.7);
        }
    }
}

// ---------------------------------------------------------------- Heavy Boulder

/// A boulder wedged in a corridor. Only a Barbarian can heave it aside. It can't be mined, but its blast
/// resistance is only 6, so one TNT clears the whole boulder, and the bang raises an alarm.
pub struct HeavyBoulder;

pub const BOULDER_BLAST_RESISTANCE: f32 = 6.0;
pub const BOULDER_FAIL_SLOWNESS_TICKS: i32 = 100;
pub const BOULDER_FAIL_SLOWNESS_AMPLIFIER: i32 = 1;

fn stone_dust(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
    fx::block_burst(
        host,
        level,
        fx::centre(pos),
        "minecraft:block",
        "minecraft:stone",
        20,
        [0.4; 3],
        0.15,
    );
}

impl ObstacleType for HeavyBoulder {
    fn id(&self) -> &str {
        HEAVY_BOULDER_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:stone")
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Athletics)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Barbarian {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    fn breakable(&self) -> bool {
        false
    }

    fn blast_resistance(&self) -> f32 {
        BOULDER_BLAST_RESISTANCE
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        fx::effect(
            host,
            player.entity(),
            "minecraft:slowness",
            BOULDER_FAIL_SLOWNESS_TICKS,
            BOULDER_FAIL_SLOWNESS_AMPLIFIER,
        );
        sound(host, at, "minecraft:block.stone.hit", 1.0, 0.5);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        // It rocks back onto you
        fx::hurt(
            host,
            player.entity(),
            "minecraft:falling_block",
            FUMBLE_DAMAGE,
        );
        sound(host, at, "minecraft:entity.iron_golem.damage", 1.0, 0.5);
    }

    /// One block blown away takes the rest of the boulder with it.
    fn on_exploded(&self, host: &mut dyn ServerHost, at: At) {
        let mut cleared = 0;
        for d in fx::DIRECTIONS {
            let next = At {
                level: at.level,
                pos: fx::offset(at.pos, d),
            };
            if !is_mine(host, self, next) {
                continue;
            }
            for part in groups::group(host, next) {
                if part == at.pos {
                    continue;
                }
                stone_dust(host, at.level, part);
                fx::set_air(host, at.level, part);
                cleared += 1;
            }
        }
        fx::log(format!(
            "[Obstacle] heavy boulder at {:?} blown apart ({cleared} more blocks)",
            at.pos
        ));
        interactions::alarm(host, at, interactions::ALARM_RADIUS, None);
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        stone_dust(host, at.level, at.pos);
        let c = at.centre();
        fx::burst(
            host,
            at.level,
            [c[0], c[1] - 0.3, c[2]],
            "minecraft:cloud",
            4,
            [0.4, 0.1, 0.4],
            0.02,
        );
        if first {
            sound(host, at, "minecraft:block.grindstone.use", 1.5, 0.5);
            sound(host, at, "minecraft:block.stone.break", 1.5, 0.5);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            sound(host, at, "minecraft:block.stone.place", 1.2, 0.5);
        }
    }
}

// ---------------------------------------------------------------- winches

pub const TARGET_KEY: &str = "Target";

/// A winch that works another obstacle group (its target): a portcullis, a chasm's bridge, a fire curtain. The
/// target's position is kept in the winch's `Data.Target` ({X, Y, Z}), set by the placer or `/dndobstacle link`;
/// a winch with none links itself to the nearest target block within its link radius the first time it's used.
pub struct Winch {
    pub target_id: &'static str,
    pub link_radius: i32,
}

fn read_pos(c: &Compound) -> Option<[i32; 3]> {
    Some([cnbt::int(c, "X")?, cnbt::int(c, "Y")?, cnbt::int(c, "Z")?])
}

fn write_pos(pos: [i32; 3]) -> Compound {
    let mut c = Compound::new();
    cnbt::put_int(&mut c, "X", pos[0]);
    cnbt::put_int(&mut c, "Y", pos[1]);
    cnbt::put_int(&mut c, "Z", pos[2]);
    c
}

impl Winch {
    fn is_target(&self, host: &dyn mod_api::Host, at: At) -> bool {
        at.level
            .block(host, at.pos)
            .is_some_and(|b| b.id(host) == self.target_id)
    }

    /// Links the winch at `winch` to the target group at `target`. False if either is the wrong kind.
    pub fn link(&self, host: &mut dyn ServerHost, winch: At, target: [i32; 3]) -> bool {
        if !self.is_target(
            host,
            At {
                level: winch.level,
                pos: target,
            },
        ) {
            return false;
        }
        groups::edit(host, winch, |f| {
            nbt::put_compound(&mut f.data, TARGET_KEY, write_pos(target))
        })
    }

    /// The target group's position: the stored one if it's still there, else the nearest one (then stored).
    pub fn target(&self, host: &mut dyn ServerHost, winch: At) -> Option<[i32; 3]> {
        let f = groups::fields(host, winch)?;
        if let Some(stored) = nbt::compound(&f.data, TARGET_KEY).and_then(read_pos)
            && self.is_target(
                host,
                At {
                    level: winch.level,
                    pos: stored,
                },
            )
        {
            return Some(stored);
        }
        let r = self.link_radius;
        let mut best: Option<([i32; 3], f64)> = None;
        for dx in -r..=r {
            for dy in -r..=r {
                for dz in -r..=r {
                    let pos = [winch.pos[0] + dx, winch.pos[1] + dy, winch.pos[2] + dz];
                    let d = fx::block_dist_sq(pos, winch.pos);
                    if d <= f64::from(r * r)
                        && best.is_none_or(|(_, b)| d < b)
                        && self.is_target(
                            host,
                            At {
                                level: winch.level,
                                pos,
                            },
                        )
                    {
                        best = Some((pos, d));
                    }
                }
            }
        }
        let (pos, _) = best?;
        groups::edit(host, winch, |f| {
            nbt::put_compound(&mut f.data, TARGET_KEY, write_pos(pos))
        });
        Some(pos)
    }
}

/// The winch kind of an obstacle id, for `/dndobstacle link`.
pub fn winch_of(id: &str) -> Option<Winch> {
    match id {
        PORTCULLIS_WINCH_ID => Some(PORTCULLIS_WINCH),
        BRIDGE_WINCH_ID => Some(BRIDGE_WINCH),
        super::craft::FIRE_CURTAIN_BRAZIER_ID => Some(super::craft::BRAZIER_WINCH),
        _ => None,
    }
}

/// Sets the winch's `key` flag; true if it wasn't set yet (cleared by a reset).
fn first_time(host: &mut dyn ServerHost, at: At, key: &str) -> bool {
    let Some(f) = groups::fields(host, at) else {
        return false;
    };
    if nbt::bool_or(&f.data, key, false) {
        return false;
    }
    groups::edit(host, at, |f| nbt::put_bool(&mut f.data, key, true))
}

fn bar_key(host: &mut dyn ServerHost, player: PlayerRef, t: &dyn ObstacleType, suffix: &str) {
    fx::bar(
        host,
        player,
        Label::tr(format!("{}{suffix}", translation_key(t))),
    );
}

// ---------------------------------------------------------------- Portcullis

/// An iron portcullis, raised from its winch. Anyone can mine through instead (hardness 50 per bar).
pub struct Portcullis;

impl ObstacleType for Portcullis {
    fn id(&self) -> &str {
        PORTCULLIS_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:iron_chain")
    }

    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Fighter {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    /// Worked from its winch, so a Fighter isn't told to right-click the gate.
    fn interactive(&self) -> bool {
        false
    }

    fn breakable(&self) -> bool {
        true
    }

    fn own_who_text(&self) -> bool {
        true
    }

    fn alarms_on_fumble(&self) -> bool {
        false
    }

    fn on_broken_by_hand(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        sound(host, at, "minecraft:block.chain.break", 1.2, 0.6);
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            sound(host, at, "minecraft:block.iron_door.open", 1.2, 0.6);
            sound(host, at, "minecraft:block.chain.place", 1.2, 0.5);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            sound(host, at, "minecraft:block.iron_door.close", 1.2, 0.6);
            sound(host, at, "minecraft:block.anvil.land", 0.4, 0.7);
        }
    }
}

// ---------------------------------------------------------------- Portcullis Winch

/// The winch beside a portcullis. Anyone can crank it (Athletics); Tanks hold it longer, and a Fighter can wedge
/// a raised gate open for good.
pub struct PortcullisWinch;

pub const RAISE_TICKS: i32 = 80;
pub const TANK_RAISE_TICKS: i32 = 100;
pub const WHIP_DAMAGE: f32 = 2.0;
pub const PORTCULLIS_LINK_RADIUS: i32 = 6;
const RAISED_KEY: &str = "Raised";
pub const PORTCULLIS_WINCH: Winch = Winch {
    target_id: PORTCULLIS_ID,
    link_radius: PORTCULLIS_LINK_RADIUS,
};

/// Barbarians, Fighters and Paladins: the Tank role (class_info.json).
pub fn is_tank(class: DndClass) -> bool {
    crate::systems::party::synergies::class_role(class)
        == Some(crate::systems::class_info::PartyRole::Tank)
}

impl ObstacleType for PortcullisWinch {
    fn id(&self) -> &str {
        PORTCULLIS_WINCH_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:oak_planks")
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Athletics)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if is_tank(class) {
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

    fn alarms_on_fumble(&self) -> bool {
        false
    }

    fn solve(&self, host: &mut dyn ServerHost, at: At, solver: PlayerRef) -> bool {
        let Some(gate) = PORTCULLIS_WINCH.target(host, at) else {
            bar_key(host, solver, self, ".no_gate");
            return false;
        };
        let gate = At {
            level: at.level,
            pos: gate,
        };
        let class = sheet::class_of(host, solver.uuid());
        let on_timer = groups::open_on_timer(host, gate);
        if !is_sealed(host, gate) && !on_timer {
            bar_key(host, solver, self, ".already_open");
            return false;
        }
        if class == DndClass::Fighter && on_timer && !fx::creative(host, solver) {
            groups::set_reseal_ticks(host, gate, 0);
            super::set_block_state(host, at, ObstacleState::Open);
            sound(host, at, "minecraft:block.anvil.place", 0.8, 1.4);
            bar_key(host, solver, self, ".wedged");
            fx::log(format!(
                "[Obstacle] {} wedged the portcullis at {:?} open",
                fx::name(host, solver),
                gate.pos
            ));
            // The winch earns its XP once per reset, so a wedge after the raise earns nothing more
            return first_time(host, at, RAISED_KEY);
        }
        let ticks = if is_tank(class) {
            TANK_RAISE_TICKS
        } else {
            RAISE_TICKS
        };
        groups::open_for(host, gate, ticks);
        sound(host, at, "minecraft:block.chain.place", 1.0, 0.8);
        fx::bar(
            host,
            solver,
            Label::tr_args(
                format!("{}.raised", translation_key(self)),
                vec![Label::literal((ticks / 20).to_string())],
            ),
        );
        fx::log(format!(
            "[Obstacle] {} raised the portcullis at {:?} for {ticks} ticks",
            fx::name(host, solver),
            gate.pos
        ));
        // XP only for the first raise, so cranking it again and again isn't a way to level
        first_time(host, at, RAISED_KEY)
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        sound(host, at, "minecraft:block.chain.hit", 1.0, 0.6);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        fx::hurt(host, player.entity(), "minecraft:generic", WHIP_DAMAGE);
        sound(host, at, "minecraft:block.chain.break", 1.0, 0.5);
    }

    /// A wedged winch being reset lets its gate drop.
    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first && let Some(gate) = PORTCULLIS_WINCH.target(host, at) {
            groups::seal(
                host,
                At {
                    level: at.level,
                    pos: gate,
                },
            );
        }
    }

    fn progress_keys(&self) -> Vec<&'static str> {
        vec![RAISED_KEY]
    }
}

// ---------------------------------------------------------------- Chasm

/// The top layer of a chasm's gap: the retracted bridge. Sealed it has no collision (you fall through) but
/// protects its shell; open it's the lowered bridge. Nobody rolls: a Monk's triple jump gets across.
pub struct Chasm;

pub const CHASM_LENGTH: i32 = 7;

impl ObstacleType for Chasm {
    fn id(&self) -> &str {
        CHASM_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:oak_planks")
    }

    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Monk {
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

    /// Only the lowered bridge has collision.
    fn solid(&self, state: ObstacleState) -> bool {
        state == ObstacleState::Open
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        let c = at.centre();
        fx::block_burst(
            host,
            at.level,
            [c[0], c[1] + 0.3, c[2]],
            "minecraft:block",
            "minecraft:spruce_planks",
            6,
            [0.3, 0.1, 0.3],
            0.05,
        );
        if first {
            sound(host, at, "minecraft:block.wooden_trapdoor.close", 1.5, 0.6);
            sound(host, at, "minecraft:block.chain.place", 1.2, 0.7);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            sound(host, at, "minecraft:block.wooden_trapdoor.open", 1.5, 0.6);
        }
    }
}

// ---------------------------------------------------------------- Bridge Winch

/// The winch on the far side of a chasm: whoever gets across lowers the bridge for everyone. No roll.
pub struct BridgeWinch;

pub const BRIDGE_LINK_RADIUS: i32 = 8;
pub const BRIDGE_WINCH: Winch = Winch {
    target_id: CHASM_ID,
    link_radius: BRIDGE_LINK_RADIUS,
};

impl ObstacleType for BridgeWinch {
    fn id(&self) -> &str {
        BRIDGE_WINCH_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:oak_planks")
    }

    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, _class: DndClass) -> Eligibility {
        Eligibility::Untrained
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
        let Some(bridge) = BRIDGE_WINCH.target(host, at) else {
            bar_key(host, solver, self, ".no_bridge");
            return false;
        };
        let lowered = groups::open(
            host,
            At {
                level: at.level,
                pos: bridge,
            },
        );
        if lowered == 0 {
            bar_key(host, solver, self, ".already");
            return false;
        }
        sound(host, at, "minecraft:block.chain.place", 1.0, 0.8);
        bar_key(host, solver, self, ".lowered");
        fx::log(format!(
            "[Obstacle] {} lowered the bridge at {bridge:?} ({lowered} blocks)",
            fx::name(host, solver)
        ));
        true
    }
}

// ---------------------------------------------------------------- Crumbling Ledge

/// Ledge blocks that give way [`CRUMBLE_TICKS`] after a player first stands on one ([`MONK_CRUMBLE_TICKS`] for a
/// Monk) and come back [`REFORM_TICKS`] later once nothing is in the way. No roll, nothing to break.
pub struct CrumblingLedge;

pub const CRUMBLE_TICKS: i64 = 10;
pub const MONK_CRUMBLE_TICKS: i64 = 40;
pub const REFORM_TICKS: i64 = 100;
const REFORM_RETRY_TICKS: i64 = 20;

pub fn crumble_ticks(class: DndClass) -> i64 {
    if class == DndClass::Monk {
        MONK_CRUMBLE_TICKS
    } else {
        CRUMBLE_TICKS
    }
}

impl CrumblingLedge {
    /// Starts the crumble timer of each sealed ledge block under the player's feet.
    fn check_feet(&self, host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef) {
        let (lo, hi) = fx::player_box(host, player);
        let y = (lo[1] - 0.05).floor() as i32;
        for x in lo[0].floor() as i32..=(hi[0] - 1.0e-6).floor() as i32 {
            for z in lo[2].floor() as i32..=(hi[2] - 1.0e-6).floor() as i32 {
                let at = At {
                    level,
                    pos: [x, y, z],
                };
                if !is_sealed_mine(host, self, at) || fx::is_scheduled(at) {
                    continue;
                }
                let ticks = crumble_ticks(sheet::class_of(host, player.uuid()));
                fx::schedule_tick(host, at, ticks);
                sound(host, at, "minecraft:block.gravel.step", 1.0, 0.6);
                fx::block_burst(
                    host,
                    level,
                    [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                    "minecraft:falling_dust",
                    "minecraft:stone_bricks",
                    6,
                    [0.3, 0.0, 0.3],
                    0.0,
                );
                fx::log(format!(
                    "[Obstacle] {} stepped on a crumbling ledge at {:?}: gives way in {ticks} ticks",
                    fx::name(host, player),
                    at.pos
                ));
            }
        }
    }
}

impl ObstacleType for CrumblingLedge {
    fn id(&self) -> &str {
        CRUMBLING_LEDGE_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:stone")
    }

    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, _class: DndClass) -> Eligibility {
        Eligibility::None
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

    /// Every tick: what's under each player's feet (no index lookup).
    fn aura_interval(&self) -> i64 {
        1
    }

    fn aura_tick(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        players: &[PlayerRef],
        _nearby: &mut super::auras::Nearby,
    ) {
        for &player in players {
            if player.entity().on_ground(host) == Some(true) && fx::affected(host, player) {
                self.check_feet(host, level, player);
            }
        }
    }

    fn scheduled_tick(&self, host: &mut dyn ServerHost, at: At) {
        if super::state_at(host, at) == Some(ObstacleState::Sealed) {
            super::set_block_state(host, at, ObstacleState::Open);
            fx::block_burst(
                host,
                at.level,
                at.centre(),
                "minecraft:block",
                "minecraft:stone_bricks",
                24,
                [0.35; 3],
                0.1,
            );
            sound(host, at, "minecraft:block.stone.break", 1.0, 0.6);
            fx::schedule_tick(host, at, REFORM_TICKS);
            return;
        }
        let (lo, hi) = fx::block_box(at.pos, 0.0);
        let blocked = at
            .level
            .entities_in(host, lo, hi)
            .unwrap_or_default()
            .into_iter()
            .any(|e| host.living(e).is_some());
        if blocked {
            fx::schedule_tick(host, at, REFORM_RETRY_TICKS);
            return;
        }
        super::set_block_state(host, at, ObstacleState::Sealed);
        sound(host, at, "minecraft:block.stone.place", 0.6, 0.8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crumble_timing_and_tanks() {
        assert_eq!(crumble_ticks(DndClass::Monk), 40);
        assert_eq!(crumble_ticks(DndClass::Wizard), 10);
        assert_eq!(read_pos(&write_pos([1, -2, 3])), Some([1, -2, 3]));
    }

    #[test]
    fn winch_eligibility() {
        assert_eq!(
            PortcullisWinch.eligibility(DndClass::Wizard),
            Eligibility::Untrained
        );
        assert!(!Chasm.solid(ObstacleState::Sealed));
        assert!(Chasm.solid(ObstacleState::Open));
    }
}
