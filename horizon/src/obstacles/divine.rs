//! Divine and death obstacles, for Clerics, Paladins, Necromancers and Blood Hunters (Java `HolyWardType`,
//! `DesecratedAltarType`, `DreadWardType`, `OssuaryGateType`, `BloodSealType`, `RisenUndead`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mod_api::{LevelRef, PlayerRef, ServerHost, SoundSource, SpawnReason};

use crate::core::DndClass;
use crate::d20::checks::Eligibility;
use crate::d20::conditions::{self, Condition};
use crate::d20::label::Label;
use crate::d20::nbt;
use crate::d20::scores::Skill;
use crate::d20::{Creature, sheet};

use super::auras::Nearby;
use super::{
    At, FUMBLE_DAMAGE, Look, ObstacleState, ObstacleType, STING_DAMAGE, fx, groups, index,
    interactions, is_mine, is_sealed_mine, register_type, sealed_among, state_at, translation_key,
};

pub const HOLY_WARD_ID: &str = "dndclasses:holy_ward";
pub const DESECRATED_ALTAR_ID: &str = "dndclasses:desecrated_altar";
pub const DREAD_WARD_ID: &str = "dndclasses:dread_ward";
pub const OSSUARY_GATE_ID: &str = "dndclasses:ossuary_gate";
pub const BLOOD_SEAL_ID: &str = "dndclasses:blood_seal";

pub(crate) fn register_types() {
    register_type(Arc::new(HolyWard));
    register_type(Arc::new(DesecratedAltar));
    register_type(Arc::new(DreadWard));
    register_type(Arc::new(OssuaryGate));
    register_type(Arc::new(BloodSeal));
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

// ---------------------------------------------------------------- Risen undead

const RISE_SEARCH_RADIUS: i32 = 3;

/// Raises `count` of `kind` round `pos`, going for `target` (Java `RisenUndead.raise`). Returns how many stood up.
pub fn raise(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    kind: &str,
    count: i32,
    target: Option<PlayerRef>,
) -> i32 {
    let mut raised = 0;
    let mut attempts = 0;
    while raised < count && attempts < count * 12 {
        attempts += 1;
        let Some(spot) = free_spot(host, level, pos) else {
            break;
        };
        let at = [
            f64::from(spot[0]) + 0.5,
            f64::from(spot[1]),
            f64::from(spot[2]) + 0.5,
        ];
        let Some(mob) = level.spawn_mob(host, kind, at, SpawnReason::Event) else {
            break;
        };
        if let Some(t) = target
            && fx::affected(host, t)
            && let (Some(m), Some(l)) = (host.mob(mob), host.living(t.entity()))
        {
            m.set_target(host, Some(l));
        }
        fx::burst(
            host,
            level,
            [at[0], at[1] + 0.2, at[2]],
            "minecraft:soul",
            10,
            [0.3, 0.1, 0.3],
            0.02,
        );
        fx::burst(
            host,
            level,
            [at[0], at[1] + 0.5, at[2]],
            "minecraft:large_smoke",
            6,
            [0.3, 0.4, 0.3],
            0.01,
        );
        raised += 1;
    }
    if raised > 0 {
        fx::sound(
            host,
            level,
            fx::centre(pos),
            "minecraft:entity.zombie_villager.cure",
            SoundSource::Hostile,
            1.0,
            0.5,
        );
    }
    fx::log(format!("[Obstacle] {raised} {kind} rose at {pos:?}"));
    raised
}

/// A random spot near `pos` with two blocks of room over a sturdy floor.
fn free_spot(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<[i32; 3]> {
    for _ in 0..16 {
        let base = [
            pos[0] + fx::rand_between(host, level, -RISE_SEARCH_RADIUS, RISE_SEARCH_RADIUS),
            pos[1],
            pos[2] + fx::rand_between(host, level, -RISE_SEARCH_RADIUS, RISE_SEARCH_RADIUS),
        ];
        for dy in (-2..=1).rev() {
            let feet = [base[0], base[1] + dy, base[2]];
            let room = |p: [i32; 3]| {
                let (lo, hi) = fx::block_box(p, -0.001);
                !level
                    .has_collisions(host, [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]])
                    .unwrap_or(true)
            };
            let floor = level
                .block_face_sturdy(
                    host,
                    [feet[0], feet[1] - 1, feet[2]],
                    mod_api::BlockFace::Up,
                    mod_api::SupportType::Full,
                )
                .unwrap_or(false);
            if room(feet) && room([feet[0], feet[1] + 1, feet[2]]) && floor {
                return Some(feet);
            }
        }
    }
    None
}

// ---------------------------------------------------------------- Holy Ward

/// A gold-glyph door in pale stone. Religion for Clerics (primary) or Paladins (secondary). It can't be broken;
/// anyone can douse it with [`POTIONS_TO_OPEN`] thrown Potions of Healing instead.
pub struct HolyWard;

pub const HOLY_FUMBLE_BLINDNESS_TICKS: i32 = 60;
pub const POTIONS_TO_OPEN: i32 = 3;
pub const DOUSE_RADIUS: f64 = 2.5;
pub const DOUSED_KEY: &str = "Doused";
/// How long after throwing a healing splash potion its impact still counts as that potion.
const THROW_WINDOW_TICKS: i64 = 200;

fn radiance(host: &mut dyn ServerHost, at: At, count: i32) {
    fx::burst(
        host,
        at.level,
        at.centre(),
        "minecraft:end_rod",
        count,
        [0.4; 3],
        0.08,
    );
}

/// Thrower to the game time they last threw a healing splash or lingering potion.
// TODO(horizon-api): a thrown potion's contents aren't readable at impact (`potion_splash` gives only the item id
// and position; `projectile_impact` the projectile, its owner and kind), so a healing potion is recognised by its
// thrower having just thrown one (`right_click_item`).
static HEALING_THROWS: Mutex<Option<HashMap<u128, i64>>> = Mutex::new(None);

/// A player used an item: remembers a thrown Potion of Healing.
pub fn on_use_item(host: &mut dyn ServerHost, player: u128, stack: &mod_api::ItemStack) {
    let id = stack.item().id(host);
    if !matches!(
        id.as_str(),
        "minecraft:splash_potion" | "minecraft:lingering_potion"
    ) {
        return;
    }
    let healing = crate::magic::registry::potion_id(stack).is_some_and(|p| p.ends_with("healing"));
    if !healing {
        return;
    }
    let Some(p) = host.player(player) else { return };
    let Some(level) = p.entity().level(host) else {
        return;
    };
    let now = fx::now(host, level);
    if let Ok(mut m) = HEALING_THROWS.lock() {
        m.get_or_insert_with(HashMap::new).insert(player, now);
    }
}

/// A projectile landed: a healing potion thrown by a player counts towards dousing a ward.
pub fn on_projectile_impact(
    host: &mut dyn ServerHost,
    dimension: &str,
    kind: &str,
    owner: u32,
    at: [f64; 3],
) {
    if !matches!(
        kind,
        "minecraft:splash_potion" | "minecraft:lingering_potion"
    ) {
        return;
    }
    let Some(level) = host.level(dimension) else {
        return;
    };
    let Some(thrower) = host
        .entity(owner)
        .and_then(|e| e.uuid(host))
        .and_then(|u| host.player(u))
    else {
        return;
    };
    let now = fx::now(host, level);
    let thrown = HEALING_THROWS
        .lock()
        .ok()
        .and_then(|mut m| m.as_mut().and_then(|m| m.remove(&thrower.uuid())));
    if thrown.is_none_or(|t| now - t > THROW_WINDOW_TICKS) {
        return;
    }
    HolyWard.on_potion_burst(host, level, at, Some(thrower));
}

impl HolyWard {
    /// A Potion of Healing burst at `at`: counts towards dousing the nearest sealed ward. True if it counted.
    pub fn on_potion_burst(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        at: [f64; 3],
        thrower: Option<PlayerRef>,
    ) -> bool {
        let Some(ward) = self.nearest_ward(host, level, at) else {
            return false;
        };
        let ward = At { level, pos: ward };
        let doused = groups::data_int(host, ward, DOUSED_KEY) + 1;
        fx::burst(
            host,
            level,
            ward.centre(),
            "minecraft:end_rod",
            20,
            [0.5; 3],
            0.05,
        );
        ward.sound(host, "minecraft:block.fire.extinguish", 1.0, 1.4);
        fx::log(format!(
            "[Obstacle] holy ward at {:?} doused {doused}/{POTIONS_TO_OPEN}",
            ward.pos
        ));
        if doused >= POTIONS_TO_OPEN {
            // The fallback: no class XP, no solved event
            groups::open(host, ward);
            if let Some(p) = thrower {
                bar_key(host, p, self, ".doused_open", Vec::new());
            }
            return true;
        }
        groups::set_data_int(host, ward, DOUSED_KEY, doused);
        if let Some(p) = thrower {
            bar_key(
                host,
                p,
                self,
                ".doused",
                vec![
                    Label::literal(doused.to_string()),
                    Label::literal(POTIONS_TO_OPEN.to_string()),
                ],
            );
        }
        true
    }

    fn nearest_ward(
        &self,
        host: &dyn mod_api::Host,
        level: LevelRef,
        at: [f64; 3],
    ) -> Option<[i32; 3]> {
        let mut best = None;
        let mut best_d = DOUSE_RADIUS * DOUSE_RADIUS;
        for pos in index::within(
            host,
            level,
            fx::block_of(at),
            DOUSE_RADIUS.ceil() as i32 + 1,
        ) {
            if !is_sealed_mine(host, self, At { level, pos }) {
                continue;
            }
            let d = fx::dist_sq(fx::centre(pos), at);
            if d <= best_d {
                best = Some(pos);
                best_d = d;
            }
        }
        best
    }
}

impl ObstacleType for HolyWard {
    fn id(&self) -> &str {
        HOLY_WARD_ID
    }

    fn look(&self) -> Look {
        Look::glow("minecraft:stone", 8)
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Religion)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        match class {
            DndClass::Cleric => Eligibility::Primary,
            DndClass::Paladin => Eligibility::Secondary,
            _ => Eligibility::None,
        }
    }

    fn breakable(&self) -> bool {
        false
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        fx::hurt(host, player.entity(), "minecraft:magic", STING_DAMAGE);
        at.sound(host, "minecraft:block.beacon.deactivate", 0.8, 1.6);
        radiance(host, at, 8);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        fx::hurt(host, player.entity(), "minecraft:magic", FUMBLE_DAMAGE);
        fx::effect(
            host,
            player.entity(),
            "minecraft:blindness",
            HOLY_FUMBLE_BLINDNESS_TICKS,
            0,
        );
        at.sound(host, "minecraft:block.bell.use", 1.5, 0.5);
        radiance(host, at, 30);
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        radiance(host, at, 10);
        fx::burst(
            host,
            at.level,
            at.centre(),
            "minecraft:glow",
            6,
            [0.4; 3],
            0.02,
        );
        if first {
            at.sound(host, "minecraft:block.beacon.power_select", 1.2, 1.2);
            at.sound(host, "minecraft:block.bell.resonate", 1.0, 1.0);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        groups::edit(host, at, |f| {
            f.data.remove(&DOUSED_KEY.into());
        });
        if first {
            at.sound(host, "minecraft:block.beacon.activate", 0.8, 1.6);
        }
    }

    fn progress_keys(&self) -> Vec<&'static str> {
        vec![DOUSED_KEY]
    }
}

// ---------------------------------------------------------------- Desecrated Altar

/// A cracked blackstone altar burning with soul fire. A Cleric consecrates it (Religion): spawners within
/// [`SPAWNER_RADIUS`] stop for [`CONSECRATED_TICKS`] and the party is healed. Anyone can smash it, but undead rise.
pub struct DesecratedAltar;

pub const SPAWNER_RADIUS: i32 = 12;
pub const CONSECRATED_TICKS: i32 = 20 * 60 * 10;
pub const HEAL_RADIUS: f64 = 8.0;
pub const HEAL_AMOUNT: f32 = 8.0;
pub const ALTAR_FAIL_WITHER_TICKS: i32 = 100;
pub const ALTAR_FUMBLE_RISEN: i32 = 2;
pub const ALTAR_HARDNESS: f32 = 5.0;
pub const ALTAR_BREAK_RISEN: i32 = 4;
const CONSECRATED_KEY: &str = "Consecrated";

fn soul_flare(host: &mut dyn ServerHost, at: At, count: i32) {
    let c = at.centre();
    fx::burst(
        host,
        at.level,
        [c[0], c[1] + 0.5, c[2]],
        "minecraft:soul_fire_flame",
        count,
        [0.3; 3],
        0.03,
    );
}

/// Whether a consecrated altar keeps the spawner at `spawner` quiet (Java `MobSpawnerLogicMixin`).
pub fn spawner_suppressed(host: &dyn mod_api::Host, level: LevelRef, spawner: [i32; 3]) -> bool {
    consecrated_near(host, level, spawner, SPAWNER_RADIUS)
}

/// Whether a consecrated (open) altar is within `radius` blocks of `centre` (the Lich asks too).
pub fn consecrated_near(
    host: &dyn mod_api::Host,
    level: LevelRef,
    centre: [i32; 3],
    radius: i32,
) -> bool {
    index::within(host, level, centre, radius)
        .into_iter()
        .any(|pos| {
            let at = At { level, pos };
            is_mine(host, &DesecratedAltar, at) && state_at(host, at) == Some(ObstacleState::Open)
        })
}

impl ObstacleType for DesecratedAltar {
    fn id(&self) -> &str {
        DESECRATED_ALTAR_ID
    }

    fn look(&self) -> Look {
        Look {
            sounds: "minecraft:gilded_blackstone",
            light: (10, 12),
        }
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Religion)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Cleric {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    fn breakable(&self) -> bool {
        true
    }

    fn hardness(&self) -> f32 {
        ALTAR_HARDNESS
    }

    /// It's an altar: you can stand on it either way.
    fn solid(&self, _state: ObstacleState) -> bool {
        true
    }

    fn solve(&self, host: &mut dyn ServerHost, at: At, solver: PlayerRef) -> bool {
        if groups::open_for(host, at, CONSECRATED_TICKS) == 0 {
            return false;
        }
        let mut healed = crate::systems::party::nearby_members(host, solver, HEAL_RADIUS);
        healed.push(solver);
        for p in &healed {
            if let Some(l) = host.living(p.entity()) {
                l.heal(host, HEAL_AMOUNT);
            }
            let pos = fx::pos_of(host, p.entity());
            fx::burst(
                host,
                at.level,
                [pos[0], pos[1] + 1.4, pos[2]],
                "minecraft:heart",
                5,
                [0.4, 0.3, 0.4],
                0.0,
            );
        }
        let mut spawners = 0;
        let r = SPAWNER_RADIUS;
        if let Some(found) = at.level.block_entities(
            host,
            [at.pos[0] - r, at.pos[1] - r, at.pos[2] - r],
            [at.pos[0] + r + 1, at.pos[1] + r + 1, at.pos[2] + r + 1],
        ) {
            for be in found
                .into_iter()
                .filter(|b| b.id == "minecraft:mob_spawner")
            {
                spawners += 1;
                fx::burst(
                    host,
                    at.level,
                    fx::centre(be.pos),
                    "minecraft:end_rod",
                    12,
                    [0.4; 3],
                    0.02,
                );
            }
        }
        bar_key(
            host,
            solver,
            self,
            ".consecrated",
            vec![
                Label::literal(spawners.to_string()),
                Label::literal((CONSECRATED_TICKS / 20 / 60).to_string()),
            ],
        );
        fx::log(format!(
            "[Obstacle] {} consecrated the altar at {:?}: {spawners} spawners quiet, {} healed",
            fx::name(host, solver),
            at.pos,
            healed.len()
        ));
        // XP for the first consecration only, so waiting out the 10 minutes isn't a way to level
        let first = groups::fields(host, at)
            .is_some_and(|f| !nbt::bool_or(&f.data, CONSECRATED_KEY, false));
        if first {
            for part in groups::group(host, at) {
                groups::edit(
                    host,
                    At {
                        level: at.level,
                        pos: part,
                    },
                    |f| nbt::put_bool(&mut f.data, CONSECRATED_KEY, true),
                );
            }
        }
        first
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        fx::effect(
            host,
            player.entity(),
            "minecraft:wither",
            ALTAR_FAIL_WITHER_TICKS,
            0,
        );
        at.sound(host, "minecraft:particle.soul_escape", 1.5, 0.6);
        soul_flare(host, at, 10);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        self.on_failure(host, at, player);
        raise(
            host,
            at.level,
            at.pos,
            "minecraft:zombie",
            ALTAR_FUMBLE_RISEN,
            Some(player),
        );
    }

    fn on_broken_by_hand(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        soul_flare(host, at, 30);
        at.sound(host, "minecraft:entity.wither.ambient", 0.8, 0.6);
        bar_key(host, player, self, ".smashed", Vec::new());
        for i in 0..ALTAR_BREAK_RISEN {
            raise(
                host,
                at.level,
                at.pos,
                if i % 2 == 0 {
                    "minecraft:zombie"
                } else {
                    "minecraft:skeleton"
                },
                1,
                Some(player),
            );
        }
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        let c = at.centre();
        fx::burst(
            host,
            at.level,
            [c[0], c[1] + 0.5, c[2]],
            "minecraft:end_rod",
            24,
            [0.4, 0.6, 0.4],
            0.05,
        );
        if first {
            at.sound(host, "minecraft:block.beacon.power_select", 1.2, 1.0);
            at.sound(host, "minecraft:block.bell.resonate", 1.0, 1.2);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        soul_flare(host, at, 12);
        if first {
            at.sound(host, "minecraft:particle.soul_escape", 1.5, 0.5);
        }
    }

    fn progress_keys(&self) -> Vec<&'static str> {
        vec![CONSECRATED_KEY]
    }
}

// ---------------------------------------------------------------- Dread Ward

/// Black-bannered stone that fills the passage round it with dread: an aura, no roll. A Paladin, and anyone within
/// [`SHIELD_RADIUS`] of one, is immune.
pub struct DreadWard;

pub const ZONE_RADIUS: i32 = 2;
pub const SHIELD_RADIUS: f64 = 6.0;
pub const DREAD_EFFECT_TICKS: i32 = 30;
pub const DREAD_SLOWNESS_AMPLIFIER: i32 = 3;
pub const DREAD_WEAKNESS_AMPLIFIER: i32 = 1;
const DREAD_CHECK_INTERVAL: i64 = 20;

/// A Paladin, or anyone within [`SHIELD_RADIUS`] blocks of one, ignores the dread.
pub fn shielded(host: &mut dyn ServerHost, players: &[PlayerRef], player: PlayerRef) -> bool {
    if sheet::class_of(host, player.uuid()) == DndClass::Paladin {
        return true;
    }
    let me = fx::pos_of(host, player.entity());
    players.iter().any(|o| {
        o.uuid() != player.uuid()
            && Creature::player(*o).alive(host)
            && !o.is_spectator(host).unwrap_or(false)
            && sheet::class_of(host, o.uuid()) == DndClass::Paladin
            && fx::dist_sq(fx::pos_of(host, o.entity()), me) <= SHIELD_RADIUS * SHIELD_RADIUS
    })
}

impl DreadWard {
    fn frighten(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        players: &[PlayerRef],
        player: PlayerRef,
    ) {
        let p = fx::pos_of(host, player.entity());
        if shielded(host, players, player) {
            if sheet::class_of(host, player.uuid()) != DndClass::Paladin {
                bar_key(host, player, self, ".shielded", Vec::new());
            }
            fx::burst(
                host,
                level,
                [p[0], p[1] + 1.1, p[2]],
                "minecraft:wax_off",
                3,
                [0.3, 0.4, 0.3],
                0.0,
            );
            return;
        }
        let me = Creature::player(player);
        let fresh = !conditions::has(me, Condition::Frightened);
        let _ = conditions::of(me, Condition::Frightened)
            .source_name_key(&translation_key(self))
            .key("dread_ward")
            .ticks(DREAD_EFFECT_TICKS)
            .silent()
            .apply(host);
        fx::effect_full(
            host,
            player.entity(),
            "minecraft:slowness",
            DREAD_EFFECT_TICKS,
            DREAD_SLOWNESS_AMPLIFIER,
            true,
            false,
        );
        fx::effect_full(
            host,
            player.entity(),
            "minecraft:weakness",
            DREAD_EFFECT_TICKS,
            DREAD_WEAKNESS_AMPLIFIER,
            true,
            false,
        );
        bar_key(host, player, self, ".afraid", Vec::new());
        fx::burst(
            host,
            level,
            [p[0], p[1] + 1.4, p[2]],
            "minecraft:sculk_soul",
            2,
            [0.3; 3],
            0.01,
        );
        if fresh {
            fx::sound(
                host,
                level,
                p,
                "minecraft:ambient.cave",
                SoundSource::Ambient,
                1.0,
                0.6,
            );
        }
    }
}

impl ObstacleType for DreadWard {
    fn id(&self) -> &str {
        DREAD_WARD_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:deepslate_bricks")
    }

    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Paladin {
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

    fn solid(&self, _state: ObstacleState) -> bool {
        true
    }

    fn aura_interval(&self) -> i64 {
        DREAD_CHECK_INTERVAL
    }

    fn aura_range(&self) -> i32 {
        ZONE_RADIUS + 3
    }

    fn aura_tick(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        players: &[PlayerRef],
        nearby: &mut Nearby,
    ) {
        for &player in players {
            if !fx::affected(host, player) {
                continue;
            }
            let body = fx::player_box(host, player);
            let near = nearby.within(host, player, ZONE_RADIUS + 3);
            if sealed_among(host, self, level, &near, |pos| {
                fx::boxes_touch(fx::block_box(pos, f64::from(ZONE_RADIUS)), body)
            }) {
                self.frighten(host, level, players, player);
            }
        }
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.beacon.deactivate", 1.0, 0.6);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, _first: bool) {
        fx::burst(
            host,
            at.level,
            at.centre(),
            "minecraft:sculk_soul",
            4,
            [0.4; 3],
            0.02,
        );
    }
}

// ---------------------------------------------------------------- Ossuary Gate

/// A gate of stacked bone. A Necromancer commands it open (Intimidation). Breaking any block brings the whole gate
/// down, and skeletons rise.
pub struct OssuaryGate;

pub const OSSUARY_HARDNESS: f32 = 2.0;
pub const OSSUARY_FUMBLE_RISEN: i32 = 2;
pub const BREAK_SKELETONS: i32 = 4;
pub const BREAK_WITHER_SKELETONS: i32 = 1;

fn bones(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
    fx::block_burst(
        host,
        level,
        fx::centre(pos),
        "minecraft:block",
        "minecraft:bone_block",
        16,
        [0.4; 3],
        0.1,
    );
}

impl ObstacleType for OssuaryGate {
    fn id(&self) -> &str {
        OSSUARY_GATE_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:bone_block")
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Intimidation)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Necromancer {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    fn breakable(&self) -> bool {
        true
    }

    fn hardness(&self) -> f32 {
        OSSUARY_HARDNESS
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        at.sound(host, "minecraft:entity.skeleton.ambient", 1.5, 0.5);
        at.sound(host, "minecraft:entity.witch.celebrate", 0.8, 0.6);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        self.on_failure(host, at, player);
        raise(
            host,
            at.level,
            at.pos,
            "minecraft:skeleton",
            OSSUARY_FUMBLE_RISEN,
            Some(player),
        );
    }

    /// One broken block brings the whole gate down, and the bones get up.
    fn on_broken_by_hand(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        let mut collapsed = 0;
        for part in groups::group(host, at) {
            if part != at.pos {
                bones(host, at.level, part);
                fx::set_air(host, at.level, part);
                collapsed += 1;
            }
        }
        bones(host, at.level, at.pos);
        at.sound(host, "minecraft:entity.skeleton.death", 1.5, 0.5);
        bar_key(host, player, self, ".smashed", Vec::new());
        fx::log(format!(
            "[Obstacle] {} smashed the ossuary gate at {:?} ({collapsed} more blocks)",
            fx::name(host, player),
            at.pos
        ));
        raise(
            host,
            at.level,
            at.pos,
            "minecraft:skeleton",
            BREAK_SKELETONS,
            Some(player),
        );
        raise(
            host,
            at.level,
            at.pos,
            "minecraft:wither_skeleton",
            BREAK_WITHER_SKELETONS,
            Some(player),
        );
        interactions::alarm(host, at, interactions::ALARM_RADIUS, Some(player));
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        bones(host, at.level, at.pos);
        fx::burst(
            host,
            at.level,
            at.centre(),
            "minecraft:soul",
            4,
            [0.3; 3],
            0.02,
        );
        if first {
            at.sound(host, "minecraft:entity.skeleton.hurt", 1.2, 0.5);
            at.sound(host, "minecraft:block.bone_block.break", 1.5, 0.7);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.bone_block.place", 1.5, 0.6);
        }
    }
}

// ---------------------------------------------------------------- Blood Seal

/// A dripping red sigil door that opens for a price in blood. A Blood Hunter pays [`HUNTER_PRICE`] health; anyone
/// else pays towards [`PRICE`], shared by up to [`MAX_SHARERS`] players within [`SHARE_RADIUS`]. Never lethal.
pub struct BloodSeal;

pub const HUNTER_PRICE: f32 = 4.0;
pub const PRICE: i32 = 16;
pub const MAX_SHARERS: i32 = 3;
pub const SHARE_RADIUS: f64 = 4.0;
pub const PAID_KEY: &str = "Paid";

/// "4" or "2.5" hearts for `health` points.
pub fn hearts(health: f32) -> String {
    let h = health / 2.0;
    if h == h.floor() {
        format!("{}", h as i32)
    } else {
        format!("{h}")
    }
}

/// The share one payer owes: the price over the sharers, rounded up, never more than what's left.
pub fn share(paid: i32, sharers: i32) -> i32 {
    (PRICE - paid).min((PRICE as f32 / sharers.max(1) as f32).ceil() as i32)
}

fn blood(host: &mut dyn ServerHost, level: LevelRef, at: [f64; 3], count: i32) {
    fx::block_burst(
        host,
        level,
        at,
        "minecraft:block",
        "minecraft:redstone_block",
        count,
        [0.3; 3],
        0.05,
    );
}

impl BloodSeal {
    /// Players (not spectators or creative) within reach who could share the price, at most [`MAX_SHARERS`].
    fn sharers(&self, host: &mut dyn ServerHost, at: At) -> i32 {
        let c = at.centre();
        let near = fx::players(host, at.level)
            .into_iter()
            .filter(|p| {
                fx::affected(host, *p)
                    && fx::dist_sq(fx::pos_of(host, p.entity()), c) <= SHARE_RADIUS * SHARE_RADIUS
            })
            .count() as i32;
        near.clamp(1, MAX_SHARERS)
    }

    /// Takes `amount` health, unless it would kill. Returns whether it was paid.
    fn pay(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef, amount: f32) -> bool {
        let Some(l) = host.living(player.entity()) else {
            return false;
        };
        let health = l.health(host).unwrap_or(0.0);
        if health <= amount {
            bar_key(
                host,
                player,
                self,
                ".too_weak",
                vec![Label::literal(hearts(amount))],
            );
            at.sound(host, "minecraft:block.sculk_sensor.clicking_stop", 1.0, 0.6);
            return false;
        }
        l.set_health(host, health - amount);
        let p = fx::pos_of(host, player.entity());
        fx::sound(
            host,
            at.level,
            p,
            "minecraft:entity.player.hurt",
            SoundSource::Players,
            1.0,
            0.8,
        );
        at.sound(host, "minecraft:block.honey_block.slide", 1.2, 0.5);
        blood(host, at.level, [p[0], p[1] + 1.1, p[2]], 12);
        blood(host, at.level, at.centre(), 12);
        true
    }
}

impl ObstacleType for BloodSeal {
    fn id(&self) -> &str {
        BLOOD_SEAL_ID
    }

    fn look(&self) -> Look {
        Look::glow("minecraft:nether_wart", 4)
    }

    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::BloodHunter {
            Eligibility::Primary
        } else {
            Eligibility::Untrained
        }
    }

    fn breakable(&self) -> bool {
        false
    }

    fn own_who_text(&self) -> bool {
        true
    }

    fn alarms_on_fumble(&self) -> bool {
        false
    }

    fn solve(&self, host: &mut dyn ServerHost, at: At, solver: PlayerRef) -> bool {
        if fx::creative(host, solver) {
            return groups::open(host, at) > 0;
        }
        if sheet::class_of(host, solver.uuid()) == DndClass::BloodHunter {
            if !self.pay(host, at, solver, HUNTER_PRICE) {
                return false;
            }
            fx::log(format!(
                "[Obstacle] {} paid the blood seal at {:?} as a Blood Hunter",
                fx::name(host, solver),
                at.pos
            ));
            return groups::open(host, at) > 0;
        }
        let mut paid = groups::data_int(host, at, PAID_KEY);
        let sharers = self.sharers(host, at);
        let owed = share(paid, sharers);
        if !self.pay(host, at, solver, owed as f32) {
            return false;
        }
        paid += owed;
        fx::log(format!(
            "[Obstacle] {} paid {owed} toward the blood seal at {:?}: {paid}/{PRICE} ({sharers} sharing)",
            fx::name(host, solver),
            at.pos
        ));
        if paid >= PRICE {
            groups::open(host, at);
            bar_key(host, solver, self, ".paid_open", Vec::new());
        } else {
            groups::set_data_int(host, at, PAID_KEY, paid);
            bar_key(
                host,
                solver,
                self,
                ".paid",
                vec![
                    Label::literal(hearts(owed as f32)),
                    Label::literal(hearts((PRICE - paid) as f32)),
                ],
            );
        }
        // Paying the full price is the fallback: it earns nothing
        false
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        blood(host, at.level, at.centre(), 16);
        let c = at.centre();
        fx::burst(
            host,
            at.level,
            [c[0], c[1] - 0.3, c[2]],
            "minecraft:dripping_lava",
            4,
            [0.4, 0.2, 0.4],
            0.0,
        );
        if first {
            at.sound(host, "minecraft:block.respawn_anchor.deplete", 1.2, 0.7);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        groups::edit(host, at, |f| {
            f.data.remove(&PAID_KEY.into());
        });
        if first {
            at.sound(host, "minecraft:block.respawn_anchor.charge", 1.0, 0.6);
        }
    }

    fn progress_keys(&self) -> Vec<&'static str> {
        vec![PAID_KEY]
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut m) = HEALING_THROWS.lock() {
        *m = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blood_price_shares() {
        assert_eq!(share(0, 1), 16);
        assert_eq!(share(0, 3), 6);
        assert_eq!(share(12, 3), 4);
        assert_eq!(hearts(4.0), "2");
        assert_eq!(hearts(5.0), "2.5");
    }
}
