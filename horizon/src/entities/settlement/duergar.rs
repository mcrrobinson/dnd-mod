//! The duergar of the Grey Clans (Java `DuergarEntity`, `DuergarSoldierEntity`, `DuergarArbalesterEntity`,
//! `DuergarFactorEntity`, `DuergarTaskmasterEntity`). Guards all: they attack players Hostile with the Grey Clans on
//! sight, anyone who strikes a duergar (every duergar within 16 blocks joins in) and the clans' enemies (the drow).
//! Hold folk keep within 16 blocks of home; natural patrols roam and despawn.
//!
//! Racial traits: Enlarge (once a fight, when first hurt or its target comes within 6 blocks: 1.5x size, +4 damage,
//! +0.3 knockback resistance, +1 reach, for 15 s), Invisibility (once a fight below half health: 6 s invisible,
//! backs off, mobs fighting it lose it, no target for 3 s), Duergar Resilience (poisons last half as long) and
//! Sunlight Sensitivity (Weakness I and Slowness I under a bright sky by day). A fight ends 10 s without a target.

use mod_api::{
    Compound, EntityRef, EquipmentSlot, Goal, GoalContext, GoalFlags, Hand, Holder, LivingRef,
    ServerHost, Tag, Text,
};

use super::folk::{self, BRAINS, Kind, Race};
use crate::entities::common::spec::{Hit, MobSpec};
use crate::entities::common::{self as c, placed};

pub const SOLDIER: &str = "dndclasses:duergar_soldier";
pub const ARBALESTER: &str = "dndclasses:duergar_arbalester";
pub const FACTOR: &str = "dndclasses:duergar_factor";
pub const TASKMASTER: &str = "dndclasses:duergar_taskmaster";
pub const KINDS: &[&str] = &[SOLDIER, ARBALESTER, FACTOR, TASKMASTER];
/// The Grey Clans (`DuergarLaw.FACTION`).
pub const FACTION: &str = "dndclasses:duergar_clans";
pub const FACTOR_ROLE_TAG: &str = "dndclasses.role.duergar_factor";
/// `#dndclasses:duergar_enemies` (the drow). TODO(horizon-api): no entity type tag read in the goal spec.
pub const CLAN_ENEMIES: &[&str] = &[
    "dndclasses:drow_warrior",
    "dndclasses:drow_mage",
    "dndclasses:drow_priestess",
    "dndclasses:drow_elite",
    "dndclasses:drow_matron",
];

pub const ENLARGE_SCALE: f64 = 1.5;
pub const ENLARGE_TICKS: i32 = 15 * 20;
pub const ENLARGE_TRIGGER_RANGE: f64 = 6.0;
pub const ENLARGE_DAMAGE: f32 = 4.0;
pub const ENLARGE_KNOCKBACK: f64 = 0.3;
pub const ENLARGE_REACH: f64 = 1.0;
pub const INVISIBLE_TICKS: i32 = 6 * 20;
pub const RETREAT_TICKS: i32 = 3 * 20;
pub const RETREAT_DISTANCE: f64 = 8.0;
pub const LOSE_TARGET_RANGE: f64 = 32.0;
pub const SUNLIGHT_LEVEL: i32 = 12;
pub const FIGHT_RESET_TICKS: i32 = 10 * 20;
pub const HOME_RANGE: i32 = 16;
/// The duergar hunt the clans' enemies wherever they are.
const NO_HUNT_LIMIT: i32 = 100_000;
// The arbalester.
pub const RANGE: f64 = 20.0;
pub const AXE_RANGE: f64 = 2.5;
pub const BOLT_DAMAGE: f64 = 7.0;
pub const BOLT_SPEED: f64 = 1.6;
pub const AXE_COOLDOWN: i64 = 20;
const CROSSBOW_PULL: i32 = 25;
// The taskmaster.
pub const WHIP_REACH: f64 = 2.5;
pub const DRIVE_RANGE: f64 = 12.0;
pub const DRIVE_TICKS: i32 = 8 * 20;
pub const DRIVE_COOLDOWN: i64 = 20 * 20;

const FIRST_NAMES: &[&str] = &[
    "Brakk", "Duerg", "Grimmak", "Horgar", "Khazgrim", "Morgrath", "Thrum", "Ulgrim", "Vorn",
    "Yurk", "Ashka", "Dregga", "Grisla", "Kragna", "Mordra", "Sootha", "Thrava", "Varga",
];
const CLAN_NAMES: &[&str] = &[
    "Ashforge",
    "Blackvein",
    "Cinderhelm",
    "Deepscar",
    "Gloomhammer",
    "Greyhand",
    "Ironsoot",
    "Slagborn",
    "Stonegrudge",
    "Underbrand",
];

pub static SOLDIER_KIND: Kind = Kind {
    id: SOLDIER,
    race: Race::Duergar,
    day_range: HOME_RANGE,
    night_range: HOME_RANGE,
    hunt_range: NO_HUNT_LIMIT,
    attack: 6.0,
};
pub static ARBALESTER_KIND: Kind = Kind {
    id: ARBALESTER,
    race: Race::Duergar,
    day_range: HOME_RANGE,
    night_range: HOME_RANGE,
    hunt_range: NO_HUNT_LIMIT,
    attack: 4.0,
};
pub static FACTOR_KIND: Kind = Kind {
    id: FACTOR,
    race: Race::Duergar,
    day_range: HOME_RANGE,
    night_range: HOME_RANGE,
    hunt_range: NO_HUNT_LIMIT,
    attack: 3.0,
};
pub static TASKMASTER_KIND: Kind = Kind {
    id: TASKMASTER,
    race: Race::Duergar,
    day_range: HOME_RANGE,
    night_range: HOME_RANGE,
    hunt_range: NO_HUNT_LIMIT,
    attack: 5.0,
};

macro_rules! duergar_spec {
    ($name:ident, $kind:ident, $xp:expr, [$($attr:expr),*]) => {
        pub static $name: MobSpec = MobSpec {
            id: $kind.id,
            attributes: &[$($attr),*],
            xp: $xp,
            goals: || folk::guard_goals(0.6),
            targets: || folk::guard_targets(CLAN_ENEMIES),
            keep: &["DuergarMelee", "DuergarCrossbow"],
            on_join: Some(folk::on_join),
            forget: Some(|id| BRAINS.forget(id)),
            clear: Some(folk::clear),
            register: Some(|r| folk::register_part(r, &$kind)),
            on_hit: Some(folk::on_hit),
            on_incoming: Some(folk::on_incoming),
            ..MobSpec::BASE
        };
    };
}

duergar_spec!(
    SOLDIER_SPEC,
    SOLDIER_KIND,
    8,
    [
        ("minecraft:max_health", 30.0),
        ("minecraft:armor", 6.0),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:knockback_resistance", 0.1),
        ("minecraft:follow_range", 24.0)
    ]
);
duergar_spec!(
    ARBALESTER_SPEC,
    ARBALESTER_KIND,
    8,
    [
        ("minecraft:max_health", 24.0),
        ("minecraft:armor", 5.0),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:follow_range", 24.0)
    ]
);
duergar_spec!(
    FACTOR_SPEC,
    FACTOR_KIND,
    8,
    [
        ("minecraft:max_health", 30.0),
        ("minecraft:armor", 4.0),
        ("minecraft:movement_speed", 0.23),
        ("minecraft:follow_range", 16.0)
    ]
);
duergar_spec!(
    TASKMASTER_SPEC,
    TASKMASTER_KIND,
    15,
    [
        ("minecraft:max_health", 40.0),
        ("minecraft:armor", 7.0),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:knockback_resistance", 0.2),
        ("minecraft:follow_range", 24.0)
    ]
);

/// The duergar's own state (Java fields `enlargeTicks`, `enlargeSpent`, ...).
#[derive(Clone, Debug, Default)]
pub struct State {
    pub enlarged: bool,
    pub enlarge_ticks: i32,
    pub enlarge_spent: bool,
    pub invisibility_spent: bool,
    pub retreat_ticks: i32,
    pub calm_ticks: i32,
    /// Fresh and without a home: waits a tick to hear whether the world spawned it (a patrol).
    pub pending_home: bool,
    pub natural: bool,
    pub stage: Stage,
    pub axe_ready: i64,
    /// Poison effects seen last tick and their durations (Duergar Resilience).
    pub poisons: Vec<(String, i32)>,
    pub hurt: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Uncharged,
    Charging(i32),
    Charged(i32),
    Ready,
}

pub fn random_name() -> String {
    format!("{} {}", folk::pick(FIRST_NAMES), folk::pick(CLAN_NAMES))
}

pub fn enlarged(id: u32) -> bool {
    BRAINS.read(id, |n| n.duergar.enlarged)
}

pub fn retreating(id: u32) -> bool {
    BRAINS.read(id, |n| n.duergar.retreat_ticks > 0)
}

/// `DuergarMeleeGoal.getSquaredMaxAttackDistance`: (2 × width + Enlarge's reach + the whip)² + the target's width.
pub fn reach_of(kind: &str) -> fn(f64, f64) -> f64 {
    if kind == TASKMASTER {
        |w, tw| {
            let r = w * 2.0 + WHIP_REACH;
            r * r + tw
        }
    } else {
        |w, tw| {
            let r = w * 2.0;
            r * r + tw
        }
    }
}

/// Whether a fresh duergar waits to hear if it's a natural patrol before it settles down (no home yet).
pub fn defer_home(host: &mut dyn ServerHost, me: EntityRef, fresh: bool, saved: &Compound) -> bool {
    if folk::flag(saved, "Natural") {
        return true;
    }
    if fresh && placed::home(host, me).pos.is_none() && !folk::flag(saved, "Init") {
        BRAINS.with(me.id(), |n| n.duergar.pending_home = true);
        return true;
    }
    false
}

/// `Hooks::mob_spawned` with `natural`: the fresh duergar of `kind` at `pos` is a Grey Reaches patrol, which roams
/// and despawns (the event names no entity, so the waiting one standing there is it).
pub fn mark_natural_at(host: &mut dyn ServerHost, kind: &str, pos: [f64; 3]) {
    for id in BRAINS.ids() {
        if !BRAINS.read(id, |n| {
            n.duergar.pending_home && n.kind.is_some_and(|k| k.id == kind)
        }) {
            continue;
        }
        if let Some(e) = host.entity(id)
            && c::dist_sq(c::pos(host, e), pos) < 0.01
        {
            mark_natural(host, e);
            return;
        }
    }
}

fn mark_natural(host: &mut dyn ServerHost, me: EntityRef) {
    BRAINS.with(me.id(), |n| {
        n.duergar.natural = true;
        n.duergar.pending_home = false;
    });
    let mut saved = folk::SAVED
        .get(host, Holder::Entity(me.id()))
        .unwrap_or_default();
    saved.insert("Natural".into(), Tag::Byte(1));
    let _ = folk::SAVED.set(host, Holder::Entity(me.id()), saved);
}

pub fn initialize(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind, name: &str) {
    match kind.id {
        SOLDIER => {
            folk::equip(host, me, EquipmentSlot::MainHand, "minecraft:iron_pickaxe");
            if c::rand_f32() < 0.3 {
                folk::equip(host, me, EquipmentSlot::Head, "minecraft:iron_helmet");
            }
        }
        ARBALESTER => {
            folk::equip(host, me, EquipmentSlot::MainHand, "minecraft:crossbow");
            folk::equip(host, me, EquipmentSlot::OffHand, "minecraft:iron_axe");
        }
        FACTOR => {
            let title = Text::translate(
                "entity.dndclasses.duergar_factor.named",
                vec![Text::literal(name)],
            );
            let _ = me.set_custom_name(host, Some(title));
            let _ = me.add_tag(host, FACTOR_ROLE_TAG);
            folk::equip(host, me, EquipmentSlot::MainHand, "minecraft:gold_ingot");
        }
        TASKMASTER => {
            let title = Text::translate(
                "entity.dndclasses.duergar_taskmaster.named",
                vec![Text::literal(name)],
            );
            let _ = me.set_custom_name(host, Some(title));
            // The whip: a lead, coiled in the hand.
            folk::equip(host, me, EquipmentSlot::MainHand, "minecraft:lead");
            folk::equip(host, me, EquipmentSlot::Head, "minecraft:iron_helmet");
        }
        _ => {}
    }
}

pub fn on_join(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind, saved: &Compound) {
    if kind.race != Race::Duergar {
        return;
    }
    let mut ticks = folk::int(saved, "EnlargeTicks");
    let enlarged = folk::flag(saved, "Enlarged");
    if enlarged && ticks <= 0 {
        ticks = ENLARGE_TICKS;
    }
    BRAINS.with(me.id(), |n| {
        n.duergar.enlarged = enlarged;
        n.duergar.enlarge_ticks = ticks;
        n.duergar.enlarge_spent = folk::flag(saved, "EnlargeSpent");
        n.duergar.invisibility_spent = folk::flag(saved, "InvisibilitySpent");
        n.duergar.natural = folk::flag(saved, "Natural");
    });
    set_enlarged(host, me, enlarged);
}

pub fn write(n: &folk::Npc, saved: &mut Compound) {
    if n.kind.is_some_and(|k| k.race == Race::Duergar) {
        let d = &n.duergar;
        saved.insert("Enlarged".into(), Tag::Byte(d.enlarged as i8));
        saved.insert("EnlargeTicks".into(), Tag::Int(d.enlarge_ticks));
        saved.insert("EnlargeSpent".into(), Tag::Byte(d.enlarge_spent as i8));
        saved.insert(
            "InvisibilitySpent".into(),
            Tag::Byte(d.invisibility_spent as i8),
        );
    }
}

/// `afterHurt` is run by the tick (the damage hook can't touch the world).
pub fn on_hit(hit: Hit<'_>) {
    if folk::race_of(hit.victim) == Some(Race::Duergar) {
        BRAINS.with(hit.victim, |n| n.duergar.hurt = true);
    }
}

pub fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind, age: i64) {
    if BRAINS.read(me.id(), |n| n.duergar.pending_home) && age >= 1 {
        BRAINS.with(me.id(), |n| n.duergar.pending_home = false);
        if let Some(mob) = host.mob(me) {
            mob.set_persistence_required(host);
        }
        if let Some(p) = me.block_position(host) {
            placed::set_home(host, me, p, None);
            placed::restrict(host, me, p, HOME_RANGE);
            BRAINS.with(me.id(), |n| n.home = Some(p));
        }
    }
    let target = folk::target_of(host, me);
    if BRAINS.with(me.id(), |n| std::mem::take(&mut n.duergar.hurt)) {
        after_hurt(host, me, kind, target);
    }
    let mut changed = false;
    let mut shrink = false;
    BRAINS.with(me.id(), |n| {
        let d = &mut n.duergar;
        if d.retreat_ticks > 0 {
            d.retreat_ticks -= 1;
        }
        if d.enlarge_ticks > 0 {
            d.enlarge_ticks -= 1;
            shrink = d.enlarge_ticks == 0;
        }
    });
    if shrink {
        set_enlarged(host, me, false);
        c::sound(host, me, "minecraft:entity.iron_golem.damage", 0.6, 1.4);
        changed = true;
    }
    match target {
        Some(t) => {
            BRAINS.with(me.id(), |n| n.duergar.calm_ticks = 0);
            if c::dist_sq(c::pos(host, me), c::pos(host, t))
                <= ENLARGE_TRIGGER_RANGE * ENLARGE_TRIGGER_RANGE
            {
                changed |= try_enlarge(host, me, kind, Some(t));
            }
        }
        None => {
            BRAINS.with(me.id(), |n| {
                let d = &mut n.duergar;
                if d.retreat_ticks <= 0 {
                    d.calm_ticks += 1;
                    if d.calm_ticks >= FIGHT_RESET_TICKS
                        && (d.enlarge_spent || d.invisibility_spent)
                    {
                        d.enlarge_spent = false;
                        d.invisibility_spent = false;
                        changed = true;
                    }
                }
            });
        }
    }
    if age % 20 == 0 && in_sunlight(host, me) {
        c::effect(host, me, "minecraft:weakness", 40, 0, true, true);
        c::effect(host, me, "minecraft:slowness", 40, 0, true, true);
    }
    resilience(host, me);
    match kind.id {
        ARBALESTER => arbalester_tick(host, me, kind),
        TASKMASTER if target.is_some() && age >= BRAINS.read(me.id(), |n| n.special_ready) => {
            drive(host, me, age)
        }
        _ => {}
    }
    if changed {
        folk::save(host, me);
    }
}

fn after_hurt(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind, target: Option<EntityRef>) {
    let attacker = LivingRef::new(me)
        .last_attacker(host)
        .filter(|a| c::is_alive(host, *a));
    let threat = attacker.or(target);
    let mut changed = false;
    if threat.is_some() {
        changed |= try_enlarge(host, me, kind, threat);
    }
    let l = LivingRef::new(me);
    if let (Some(h), Some(max)) = (l.health(host), l.max_health(host))
        && h < max * 0.5
    {
        changed |= try_vanish(host, me, threat);
    }
    if changed {
        folk::save(host, me);
    }
}

/// Enlarge's size, damage (added in the blow) and knockback resistance.
/// TODO(horizon-api): no attribute modifiers; the scale and knockback bases are raised and put back.
fn set_enlarged(host: &mut dyn ServerHost, me: EntityRef, on: bool) {
    let was = BRAINS.with(me.id(), |n| std::mem::replace(&mut n.duergar.enlarged, on));
    let l = LivingRef::new(me);
    l.set_attribute_base(
        host,
        "minecraft:scale",
        if on { ENLARGE_SCALE } else { 1.0 },
    );
    if was != on {
        let kb = l
            .attribute_base(host, "minecraft:knockback_resistance")
            .unwrap_or(0.0);
        let delta = if on {
            ENLARGE_KNOCKBACK
        } else {
            -ENLARGE_KNOCKBACK
        };
        l.set_attribute_base(
            host,
            "minecraft:knockback_resistance",
            (kb + delta).max(0.0),
        );
    }
    if !on {
        BRAINS.with(me.id(), |n| n.duergar.enlarge_ticks = 0);
    }
}

/// `tryEnlarge`: once a fight, if there's room for the bigger box.
fn try_enlarge(
    host: &mut dyn ServerHost,
    me: EntityRef,
    kind: &Kind,
    target: Option<EntityRef>,
) -> bool {
    if kind.id == FACTOR || BRAINS.read(me.id(), |n| n.duergar.enlarge_spent || n.duergar.enlarged)
    {
        return false;
    }
    let (Some(level), Some(dims)) = (me.level(host), me.dimensions(host)) else {
        return false;
    };
    let p = c::pos(host, me);
    let (w, h) = (dims[0] * ENLARGE_SCALE / 2.0, dims[1] * ENLARGE_SCALE);
    if level
        .has_collisions(
            host,
            [
                p[0] - w,
                p[1] + 0.01,
                p[2] - w,
                p[0] + w,
                p[1] + h,
                p[2] + w,
            ],
        )
        .unwrap_or(true)
    {
        return false;
    }
    BRAINS.with(me.id(), |n| {
        n.duergar.enlarge_spent = true;
        n.duergar.enlarge_ticks = ENLARGE_TICKS;
    });
    set_enlarged(host, me, true);
    BRAINS.with(me.id(), |n| n.duergar.enlarge_ticks = ENLARGE_TICKS);
    c::sound(host, me, "minecraft:entity.iron_golem.repair", 1.0, 0.6);
    let y = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:large_smoke",
        [p[0], y, p[2]],
        20,
        [0.5, 0.8, 0.5],
        0.02,
    );
    c::log_action(host, me, "enlarge", target);
    true
}

/// `tryVanish`: invisible for 6 s, backing off from `threat`, once a fight.
fn try_vanish(host: &mut dyn ServerHost, me: EntityRef, threat: Option<EntityRef>) -> bool {
    if BRAINS.read(me.id(), |n| n.duergar.invisibility_spent) {
        return false;
    }
    BRAINS.with(me.id(), |n| {
        n.duergar.invisibility_spent = true;
        n.duergar.retreat_ticks = RETREAT_TICKS;
    });
    c::effect(
        host,
        me,
        "minecraft:invisibility",
        INVISIBLE_TICKS,
        0,
        false,
        false,
    );
    folk::set_target(host, me, None);
    let (min, max) = c::box_grown(host, me, LOSE_TARGET_RANGE);
    for m in c::living_in(host, me, min, max) {
        if host
            .mob(m)
            .and_then(|mob| mob.target(host))
            .is_some_and(|t| t.entity().id() == me.id())
        {
            folk::set_target(host, m, None);
        }
    }
    let p = c::pos(host, me);
    if let Some(t) = threat {
        // TODO(horizon-api): `NoPenaltyTargeting.findFrom`: a straight run away stands in.
        let tp = c::pos(host, t);
        let (dx, dz) = (p[0] - tp[0], p[2] - tp[2]);
        let len = (dx * dx + dz * dz).sqrt().max(1.0e-3);
        let to = [
            p[0] + dx / len * RETREAT_DISTANCE,
            p[1],
            p[2] + dz / len * RETREAT_DISTANCE,
        ];
        if let Some(mob) = host.mob(me) {
            mob.move_to(host, to, 1.3);
        }
    }
    c::sound(
        host,
        me,
        "minecraft:entity.illusioner.mirror_move",
        1.0,
        0.8,
    );
    let y = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:smoke",
        [p[0], y, p[2]],
        30,
        [0.4, 0.6, 0.4],
        0.03,
    );
    c::log_action(host, me, "invisibility", threat);
    true
}

/// Duergar Resilience: a poison effect (vanilla Poison, or any with "poison" in its id) lasts half as long. A
/// freshly applied one (longer than it was last tick) is cut to half.
fn resilience(host: &mut dyn ServerHost, me: EntityRef) {
    let l = LivingRef::new(me);
    let effects = l.effects(host).unwrap_or_default();
    let mut seen = Vec::new();
    let last = BRAINS.read(me.id(), |n| n.duergar.poisons.clone());
    for e in effects {
        let id = e.id.id(host);
        if !is_poison(&id) {
            continue;
        }
        let before = last.iter().find(|(k, _)| *k == id).map(|(_, d)| *d);
        let mut duration = e.duration;
        if before.is_none_or(|b| duration > b) && duration > 1 {
            duration = (duration / 2).max(1);
            let _ = l.remove_effect(host, e.id);
            let mut halved = e.clone();
            halved.duration = duration;
            let _ = l.add_effect(host, &halved);
        }
        seen.push((id, duration));
    }
    BRAINS.with(me.id(), |n| n.duergar.poisons = seen);
}

pub fn is_poison(id: &str) -> bool {
    id == "minecraft:poison" || id.rsplit(':').next().is_some_and(|p| p.contains("poison"))
}

/// Sunlight Sensitivity: off the Underdark, in a level with sky light, by day, sky light 12+ at the eyes.
fn in_sunlight(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    let Some(level) = me.level(host) else {
        return false;
    };
    let dim = level.dimension().id(host).unwrap_or_default();
    if dim == crate::world::underdark::LEVEL || dim != "minecraft:overworld" {
        return false;
    }
    if !level
        .day_time(host)
        .is_some_and(crate::entities::kobolds::is_day)
    {
        return false;
    }
    let p = c::pos(host, me);
    let eyes = [
        p[0].floor() as i32,
        c::eye_y(host, me).floor() as i32,
        p[2].floor() as i32,
    ];
    level
        .brightness(host, mod_api::LightLayer::Sky, eyes)
        .unwrap_or(0)
        >= SUNLIGHT_LEVEL
}

/// Drive: Speed I and Strength I to every duergar within 12 blocks (itself too), every 20 s in a fight.
fn drive(host: &mut dyn ServerHost, me: EntityRef, age: i64) {
    BRAINS.with(me.id(), |n| n.special_ready = age + DRIVE_COOLDOWN);
    let (min, max) = c::box_grown(host, me, DRIVE_RANGE);
    let mut driven = 0;
    for d in c::living_in(host, me, min, max) {
        if folk::race_of(d.id()) == Some(Race::Duergar) && c::is_alive(host, d) {
            c::effect(host, d, "minecraft:speed", DRIVE_TICKS, 0, false, true);
            c::effect(host, d, "minecraft:strength", DRIVE_TICKS, 0, false, true);
            driven += 1;
        }
    }
    LivingRef::new(me).swing(host, Hand::Main, false);
    c::sound(host, me, "minecraft:entity.player.attack.sweep", 1.0, 0.6);
    c::sound(host, me, "minecraft:entity.vindicator.celebrate", 1.2, 0.6);
    let p = c::pos(host, me);
    let y = c::eye_y(host, me) + 0.3;
    c::particles(
        host,
        me,
        "minecraft:angry_villager",
        [p[0], y, p[2]],
        3,
        [0.3, 0.2, 0.3],
        0.0,
    );
    let target = folk::target_of(host, me);
    c::log_action(host, me, &format!("drive x{driven}"), target);
}

/// Claims movement and looking while the arbalester has a target and a crossbow; the part's tick loads and shoots.
pub struct CrossbowGoal;

impl Goal for CrossbowGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "DuergarCrossbow"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        mob.target(host)
            .is_some_and(|t| t.alive(host).unwrap_or(false))
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
        BRAINS.with(cx.mob().entity().id(), |n| {
            n.duergar.stage = Stage::Uncharged
        });
    }
}

/// `CrossbowGoal.tick`: load, hold a moment, shoot; walk closer when out of range or sight; the off-hand axe on
/// anything close.
fn arbalester_tick(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind) {
    let Some(target) = folk::target_of(host, me) else {
        return;
    };
    if folk::mainhand_id(host, me) != "minecraft:crossbow" {
        return;
    }
    let Some(mob) = host.mob(me) else {
        return;
    };
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);
    let tp = c::pos(host, target);
    let distance = c::dist_sq(c::pos(host, me), tp);
    let in_range = sees && distance <= RANGE * RANGE;
    if in_range {
        mob.stop(host);
    } else {
        mob.move_to(host, tp, 1.0);
    }
    if let Some(eye) = target.eye_position(host) {
        mob.look_at(host, eye);
    }
    let age = me.tick_count(host).unwrap_or(0) as i64;
    let axe_reach = AXE_RANGE
        + if enlarged(me.id()) {
            ENLARGE_REACH
        } else {
            0.0
        };
    if distance <= axe_reach * axe_reach && age >= BRAINS.read(me.id(), |n| n.duergar.axe_ready) {
        BRAINS.with(me.id(), |n| n.duergar.axe_ready = age + AXE_COOLDOWN);
        // The hand axe: the attack damage attribute plus an iron axe's modifier.
        let damage = kind.attack
            + folk::weapon_bonus("minecraft:iron_axe")
            + if enlarged(me.id()) {
                ENLARGE_DAMAGE
            } else {
                0.0
            };
        LivingRef::new(me).swing(host, Hand::Off, false);
        let _ = target.hurt(host, "minecraft:mob_attack", damage, Some(me), Some(me));
    }
    let stage = BRAINS.read(me.id(), |n| n.duergar.stage);
    let next = match stage {
        Stage::Uncharged if in_range => {
            let _ = LivingRef::new(me).start_using_item(host, Hand::Main);
            Stage::Charging(0)
        }
        Stage::Uncharged => Stage::Uncharged,
        Stage::Charging(t) if t + 1 >= CROSSBOW_PULL => {
            let _ = LivingRef::new(me).release_using_item(host);
            c::sound(host, me, "minecraft:item.crossbow.loading_end", 1.0, 1.0);
            Stage::Charged(15 + c::rand_int(20))
        }
        Stage::Charging(t) => Stage::Charging(t + 1),
        Stage::Charged(h) if h <= 1 => Stage::Ready,
        Stage::Charged(h) => Stage::Charged(h - 1),
        Stage::Ready if in_range => {
            // A heavy bolt: 7 at the crossbow's speed (an arrow's damage scales with its speed).
            super::elves::shoot_arrow(
                host,
                me,
                target,
                BOLT_SPEED,
                14.0,
                Some(BOLT_DAMAGE / BOLT_SPEED),
            );
            c::sound(
                host,
                me,
                "minecraft:item.crossbow.shoot",
                1.0,
                1.0 / (c::rand_f32() * 0.5 + 1.0) + 0.2,
            );
            Stage::Uncharged
        }
        Stage::Ready => Stage::Ready,
    };
    BRAINS.with(me.id(), |n| n.duergar.stage = next);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisons() {
        assert!(is_poison("minecraft:poison"));
        assert!(is_poison("dndclasses:drow_poison"));
        assert!(!is_poison("minecraft:wither"));
        assert!(!is_poison("poisonous:wither"));
    }

    #[test]
    fn whip_reach() {
        let plain = reach_of(SOLDIER)(0.7, 0.6);
        let whip = reach_of(TASKMASTER)(0.7, 0.6);
        assert!((plain - (1.4f64 * 1.4 + 0.6)).abs() < 1e-9);
        assert!(whip > plain);
    }
}
