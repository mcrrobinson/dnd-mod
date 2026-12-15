//! The drow of the Spider Houses (Java `entity/drow`: `DrowEntity`, `DrowHostility`, `DrowAllies`, `DrowSaves`,
//! `DrowPoison`, `DrowDarkness`, `FaerieFire`, `DrowBoltEntity`, `HandCrossbowGoal` and the four kinds), and the
//! Magic Missile they share with the Matron Mother ([`super::matron`]).
//!
//! Every drow has a skin variant, a name of a House, fights players below Neutral with the drow and elves, never
//! other drow or spiders, rallies the drow round it when a player strikes it, and wilts in sunlight (Weakness and
//! Slowness). Hand-crossbow bolts carry Drow Poison: a CON save, and three failures in 10 s put the victim to sleep
//! until something hurts it.
//!
//! - **Warrior**: hand crossbow at 6-14 blocks, a sword up close; one in five carries a shield that stops half the
//!   projectiles from the front.
//! - **Mage**: keeps 8-12 blocks off and casts Darkness, Faerie Fire (+2 damage from every hit) and Magic Missile.
//! - **Priestess**: a poisoned scourge, cave spiders, Healing Word for hurt drow and a Dread that Frightens.
//! - **Elite**: crossbow and sword, parries a quarter of the blows from the front, levitates up to ledges and
//!   answers the Matron's call.

use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentType, AttributeModifier, AttributeOperation, Compound, EntityPart,
    EntityRef, EquipmentSlot, GeneralEntityTickEvent, Goal, GoalContext, GoalFlags, GoalRegistrar,
    Hand, Holder, Identifier, ItemStack, LevelRandomHost, LevelRef, LivingIncomingDamageEvent,
    LivingRef, ModifierLifetime, ParticleOptions, PlayerRef, ServerHost, SpawnReason, Tag, Text,
};

use super::matron;
use crate::core::Ability;
use crate::d20::Creature;
use crate::d20::conditions::{self, Condition};
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::settlement::anger;
use crate::faction::model::ReputationTier;

pub const WARRIOR: &str = "dndclasses:drow_warrior";
pub const MAGE: &str = "dndclasses:drow_mage";
pub const PRIESTESS: &str = "dndclasses:drow_priestess";
pub const ELITE: &str = "dndclasses:drow_elite";
pub const MATRON: &str = "dndclasses:drow_matron";
pub const KINDS: [&str; 5] = [WARRIOR, MAGE, PRIESTESS, ELITE, MATRON];

/// `DrowEntity`.
pub const VARIANTS: i32 = 6;
pub const MELEE_RANGE: f64 = 4.0;
pub const BOLT_MIN_RANGE: f64 = 6.0;
pub const BOLT_MAX_RANGE: f64 = 14.0;
pub const BOLT_INTERVAL: i32 = 50;
pub const BOLT_DAMAGE: f32 = 3.0;
const BOLT_SPEED: f64 = 2.2;
pub const RALLY_RANGE: f64 = 16.0;
pub const SHIELD_BLOCK_CHANCE: f32 = 0.5;
/// `DrowWarriorEntity.SHIELD_CHANCE`.
pub const SHIELD_CHANCE: f32 = 0.2;

/// `DrowMageEntity`.
pub const MAGE_MIN_RANGE: f64 = 8.0;
pub const MAGE_MAX_RANGE: f64 = 12.0;
pub const CAST_RANGE: f64 = 16.0;
pub const MAGE_DARKNESS_COOLDOWN: i32 = 400;
pub const FAERIE_FIRE_COOLDOWN: i32 = 300;
pub const FAERIE_FIRE_TICKS: i32 = 200;
pub const MISSILE_COOLDOWN: i32 = 60;
pub const MISSILE_DARTS: i32 = 3;
pub const MISSILE_DAMAGE: f32 = 2.0;
pub(super) const GLOBAL_COOLDOWN: i32 = 20;

/// `DrowPriestessEntity`.
pub const SUMMON_TAG: &str = "drow_summon";
pub const SUMMON_COOLDOWN: i32 = 300;
pub const SUMMON_COUNT: usize = 2;
pub const MAX_SUMMONS: usize = 4;
pub const HEAL_COOLDOWN: i32 = 200;
pub const HEAL_RANGE: f64 = 8.0;
pub const HEAL_AMOUNT: f32 = 6.0;
pub const DREAD_COOLDOWN: i32 = 360;
pub const DREAD_RANGE: f64 = 6.0;

/// `DrowEliteEntity`.
pub const PARRY_CHANCE: f32 = 0.25;
pub const LEVITATE_COOLDOWN: i32 = 200;
pub const CALL_STRENGTH_TICKS: i32 = 2400;
pub const CALL_ARRIVED: f64 = 5.0;
pub const CALL_FOLLOW_BONUS: f64 = 32.0;
const CALL_FOLLOW_ID: &str = "dndclasses:matrons_call";

/// `DrowSaves`.
pub const POISON_DC: i32 = 13;
pub const DREAD_DC: i32 = 13;
pub const DREAD_TICKS: i32 = 100;
pub const MATRON_POISON_DC: i32 = 14;
const POISON_SAVE: &str = "save.dndclasses.drow_poison";
const POISON_EFFECT: &str = "save.dndclasses.effect.drow_poison";
const DREAD_SAVE: &str = "save.dndclasses.drow_dread";
const DREAD_EFFECT: &str = "save.dndclasses.effect.drow_dread";

/// `DrowPoison`.
pub const POISON_EFFECT_ID: &str = "dndclasses:drow_poison";
pub const FAIL_TICKS: i32 = 120;
pub const SAVED_TICKS: i32 = FAIL_TICKS / 2;
pub const STACK_WINDOW: i64 = 200;
pub const SLEEP_STACKS: usize = 3;
pub const SLEEP_TICKS: i32 = 60;
pub const SLEEP_KEY: &str = "drow_sleep";
pub const EXPOSURE_TICKS: i64 = 20;

/// `FaerieFire`.
pub const FAERIE_FIRE_ID: &str = "dndclasses:faerie_fire";
pub const FAERIE_BONUS: f32 = 2.0;

/// `DrowDarkness`.
pub const DARKNESS_RADIUS: f64 = 4.0;
pub const DARKNESS_DURATION: i64 = 160;
pub const DARKNESS_PULSE: i64 = 10;
pub const DARKNESS_KEY: &str = "drow_darkness";

/// `ElfEntity` and its kinds: the drow go for them on sight.
pub const ELVES: &[&str] = &[
    "dndclasses:wood_elf",
    "dndclasses:elf_warden",
    "dndclasses:elf_speaker",
    "dndclasses:elf_fletcher",
];

const FIRST_NAMES: &[&str] = &[
    "Zaknafein",
    "Dinin",
    "Nalfein",
    "Jarlaxle",
    "Ryld",
    "Pharaun",
    "Valas",
    "Tsabrak",
    "Quenthel",
    "Triel",
    "Vierna",
    "Maya",
    "Briza",
    "Zesstra",
    "Ilphrin",
    "Nathrae",
    "Viconia",
    "Halisstra",
    "Danifae",
    "Sabal",
    "Chalithra",
    "Belaern",
    "Ilmryn",
    "Merinid",
    "Szordrin",
    "Vhurdaer",
];
const HOUSES: &[&str] = &[
    "Do'Urden",
    "Baenre",
    "Xorlarrin",
    "Mizzrym",
    "Melarn",
    "Agrach Dyrr",
    "Barrison Del'Armgo",
    "Faen Tlabbar",
    "Hun'ett",
    "Tlin'orzza",
    "Vandree",
    "Auvryndar",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Warrior,
    Mage,
    Priestess,
    Elite,
    Matron,
}

impl Kind {
    pub fn of(kind: &str) -> Option<Kind> {
        Some(match kind {
            WARRIOR => Kind::Warrior,
            MAGE => Kind::Mage,
            PRIESTESS => Kind::Priestess,
            ELITE => Kind::Elite,
            MATRON => Kind::Matron,
            _ => return None,
        })
    }

    /// `hasHandCrossbow`.
    pub fn has_crossbow(self) -> bool {
        matches!(self, Kind::Warrior | Kind::Elite)
    }

    /// `DrowSaves.poisonOf`.
    pub fn poison_dc(self) -> i32 {
        if self == Kind::Matron {
            MATRON_POISON_DC
        } else {
            POISON_DC
        }
    }

    /// The attack damage attribute (`createXAttributes`), dealt as is: the Java stripped its blades' modifiers.
    fn attack_damage(self) -> f32 {
        match self {
            Kind::Warrior => 5.0,
            Kind::Mage => 3.0,
            Kind::Priestess => 6.0,
            Kind::Elite => 7.0,
            Kind::Matron => 8.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Drow {
    pub loaded: bool,
    pub kind: Kind,
    pub shield: bool,
    pub last_target: Option<u32>,
    pub struck_by: Vec<u32>,
    /// A blow refused by the shield or a parry since the last tick (its sound plays there).
    pub blocked: Option<f32>,
    /// Crossbow kinds: the target is out of sword reach (`HandCrossbowGoal.canStart`).
    pub ranged: bool,
    pub bolt_cooldown: i32,
    pub seen_ticks: i32,
    pub repath: i32,
    // Mage
    pub darkness_cooldown: i32,
    pub faerie_cooldown: i32,
    pub missile_cooldown: i32,
    pub global_cooldown: i32,
    pub stab_cooldown: i32,
    // Priestess (and the Matron's swarm)
    pub summon_cooldown: i32,
    pub heal_cooldown: i32,
    pub dread_cooldown: i32,
    pub summons: Vec<u128>,
    // Elite
    pub levitate_cooldown: i32,
    pub called_to: Option<[i32; 3]>,
    pub en_route: bool,
}

pub(super) static BRAINS: Brains<Drow> = Brains::new();

/// Drow and spiders (`DrowAllies.isAlly`), by entity id.
static ALLIES: Brains<()> = Brains::new();

/// Hand-crossbow bolts in flight: projectile id to its drow.
static BOLTS: Brains<u32> = Brains::new();

/// `DrowPoison.STACKS`: fresh failures by game time, per victim.
static STACKS: Brains<Vec<i64>> = Brains::new();

/// Asleep from Drow Poison, per victim.
static SLEEPERS: Brains<()> = Brains::new();

/// Faerie Fire until this server tick, per victim (the damage hook can't read effects).
static FAERIE: Brains<u64> = Brains::new();

/// Sleepers hurt since the last server tick, to wake there.
static WAKE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

#[derive(Clone, Debug)]
struct Zone {
    dimension: String,
    center: [f64; 3],
    radius: f64,
    ends_at: i64,
    caster: Option<u32>,
}

/// `DrowDarkness.ZONES`.
static ZONES: Mutex<Vec<Zone>> = Mutex::new(Vec::new());

/// Java NBT: `Variant`, `Summons`, `CalledTo`, and the first-join flag (structure drow arrive in chunk NBT).
#[derive(Clone, Debug, Default, PartialEq)]
struct Saved {
    initialised: bool,
    variant: i32,
    summons: Vec<u128>,
    called_to: Option<[i32; 3]>,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "drow",
    default: Saved::default,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            c.insert("Init".into(), Tag::Byte(s.initialised as i8));
            c.insert("Variant".into(), Tag::Int(s.variant));
            let list = s
                .summons
                .iter()
                .map(|u| Tag::IntArray(anger::uuid_ints(*u).to_vec()))
                .collect();
            c.insert("Summons".into(), Tag::List(list));
            if let Some(p) = s.called_to {
                c.insert("CalledTo".into(), Tag::IntArray(p.to_vec()));
            }
            Ok(c)
        },
        decode: |c| {
            Ok(Saved {
                initialised: matches!(c.get(&"Init".into()), Some(Tag::Byte(1))),
                variant: match c.get(&"Variant".into()) {
                    Some(Tag::Int(v)) => *v,
                    _ => 0,
                },
                summons: uuid_list(c.get(&"Summons".into())),
                called_to: match c.get(&"CalledTo".into()) {
                    Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
                    _ => None,
                },
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

pub(super) fn uuid_list(tag: Option<&Tag>) -> Vec<u128> {
    match tag {
        Some(Tag::List(l)) => l
            .iter()
            .filter_map(|t| match t {
                Tag::IntArray(v) if v.len() == 4 => {
                    Some(anger::ints_uuid([v[0], v[1], v[2], v[3]]))
                }
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The world package's `captive` attachment on a caged prisoner (`world::underdark::piece`); read by `is_captive`
/// (Java `Captives.isCaptive`), cleared by `world::underdark::captives::free`.
pub static CAPTIVE: AttachmentType<bool> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "captive",
    default: || false,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let mut c = Compound::new();
            c.insert("captive".into(), Tag::Byte(*v as i8));
            Ok(c)
        },
        decode: |c| Ok(matches!(c.get(&"captive".into()), Some(Tag::Byte(1)))),
    }),
    copy_on_death: false,
    sync: false,
};

pub fn kind_of(id: u32) -> Option<Kind> {
    BRAINS.contains(id).then(|| BRAINS.read(id, |d| d.kind))
}

pub fn is_drow(id: u32) -> bool {
    BRAINS.contains(id)
}

/// `DrowAllies.isAlly`: a drow or a spider.
pub fn is_ally(id: u32) -> bool {
    ALLIES.contains(id)
}

/// `#dndclasses:faction/drow`.
pub fn is_drow_kind(kind: &str) -> bool {
    Kind::of(kind).is_some()
}

/// `entity_join_level` / `entity_leave_level` for every entity: the ally set, bolts and per-victim tables.
pub fn note_entity(id: u32, kind: &str, joined: bool) {
    let ally = is_drow_kind(kind) || matches!(kind, "minecraft:spider" | "minecraft:cave_spider");
    if joined {
        if ally {
            ALLIES.with(id, |_| ());
        }
        if let Some(k) = Kind::of(kind) {
            BRAINS.with(id, |d| d.kind = k);
        }
        return;
    }
    ALLIES.forget(id);
    BOLTS.forget(id);
    STACKS.forget(id);
    SLEEPERS.forget(id);
    FAERIE.forget(id);
}

pub fn clear() {
    ALLIES.clear();
    BOLTS.clear();
    STACKS.clear();
    SLEEPERS.clear();
    FAERIE.clear();
    if let Ok(mut z) = ZONES.lock() {
        z.clear();
    }
    if let Ok(mut w) = WAKE.lock() {
        w.clear();
    }
}

// ---- Specs ----

fn goals() -> GoalList {
    vec![
        (0, spec::swim()),
        (5, spec::wander_far(0.8)),
        (6, spec::look_at_player(10.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        // `RevengeGoal(this, DrowEntity.class).setGroupRevenge()`.
        (1, spec::revenge(true)),
        // `DrowHostility.targets` is checked in the tick.
        (2, spec::target_players(true)),
        (3, spec::target_species(ELVES, 10, true, false)),
    ]
}

const KEEP: &[&str] = &[
    "DrowMelee",
    "DrowCrossbow",
    "DrowKeepDistance",
    "DrowAnswerCall",
];

macro_rules! drow_spec {
    ($id:expr, $kind:expr, $xp:expr, [$($attr:expr),* $(,)?]) => {
        MobSpec {
            id: $id,
            attributes: &[$($attr),*],
            xp: $xp,
            goals,
            targets,
            keep: KEEP,
            on_join: Some(on_join),
            forget: Some(forget),
            register: Some(|_r| {
                #[cfg(not(target_arch = "wasm32"))]
                _r.entity_part($id, DrowPart($kind));
            }),
            ..MobSpec::BASE
        }
    };
}

/// The hooks that hear every hit sit on the warrior's spec alone, so they run once per hit.
pub static WARRIOR_SPEC: MobSpec = MobSpec {
    on_hit: Some(on_hit),
    on_incoming: Some(on_incoming),
    on_death: Some(on_death),
    ..drow_spec!(
        WARRIOR,
        Kind::Warrior,
        10,
        [
            ("minecraft:max_health", 26.0),
            ("minecraft:armor", 4.0),
            ("minecraft:movement_speed", 0.30),
            ("minecraft:attack_damage", 5.0),
            ("minecraft:follow_range", 24.0),
        ]
    )
};

pub static MAGE_SPEC: MobSpec = MobSpec {
    on_death: Some(on_death),
    ..drow_spec!(
        MAGE,
        Kind::Mage,
        12,
        [
            ("minecraft:max_health", 22.0),
            ("minecraft:armor", 2.0),
            ("minecraft:movement_speed", 0.28),
            ("minecraft:attack_damage", 3.0),
            ("minecraft:follow_range", 24.0),
        ]
    )
};

pub static PRIESTESS_SPEC: MobSpec = MobSpec {
    on_death: Some(on_death),
    ..drow_spec!(
        PRIESTESS,
        Kind::Priestess,
        20,
        [
            ("minecraft:max_health", 40.0),
            ("minecraft:armor", 5.0),
            ("minecraft:movement_speed", 0.28),
            ("minecraft:attack_damage", 6.0),
            ("minecraft:follow_range", 24.0),
        ]
    )
};

pub static ELITE_SPEC: MobSpec = MobSpec {
    on_death: Some(on_death),
    ..drow_spec!(
        ELITE,
        Kind::Elite,
        20,
        [
            ("minecraft:max_health", 40.0),
            ("minecraft:armor", 8.0),
            ("minecraft:movement_speed", 0.32),
            ("minecraft:attack_damage", 7.0),
            ("minecraft:follow_range", 28.0),
        ]
    )
};

pub static MATRON_SPEC: MobSpec = MobSpec {
    on_death: Some(on_death),
    clear: Some(matron::clear),
    ..drow_spec!(
        MATRON,
        Kind::Matron,
        matron::XP,
        [
            ("minecraft:max_health", 220.0),
            ("minecraft:armor", 10.0),
            ("minecraft:movement_speed", 0.28),
            ("minecraft:attack_damage", 8.0),
            ("minecraft:knockback_resistance", 0.5),
            ("minecraft:follow_range", 32.0),
        ]
    )
};

fn forget(id: u32) {
    BRAINS.forget(id);
    ALLIES.forget(id);
    matron::forget(id);
}

pub struct DrowPart(Kind);

#[mod_api::horizon_part]
impl EntityPart for DrowPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        match self.0 {
            Kind::Warrior | Kind::Elite => {
                if self.0 == Kind::Elite {
                    goals.add_goal(1, AnswerCallGoal);
                }
                goals.add_goal(2, CrossbowGoal);
                let speed = if self.0 == Kind::Elite { 1.2 } else { 1.15 };
                let mut melee = MeleeGoal::new("DrowMelee", speed, true);
                melee.can_fight = |id| BRAINS.read(id, |d| !d.ranged && !d.en_route);
                goals.add_goal(3, melee);
            }
            Kind::Mage => goals.add_goal(2, KeepDistanceGoal),
            Kind::Priestess => goals.add_goal(2, MeleeGoal::new("DrowMelee", 1.0, true)),
            Kind::Matron => {
                let mut melee = MeleeGoal::new("DrowMelee", 1.1, true);
                melee.can_fight = |id| !matron::is_storming(id);
                goals.add_goal(2, melee);
            }
        }
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if self.0 == Kind::Matron {
            matron::FIGHT.tick(host, me);
        }
        if !c::is_alive(host, me) {
            return;
        }
        tick(host, me, self.0);
    }
}

/// `HandCrossbowGoal`'s controls while the target is out of sword reach; the part's tick aims and shoots.
struct CrossbowGoal;

impl Goal for CrossbowGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "DrowCrossbow"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |d| d.ranged && !d.en_route)
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        BRAINS.with(cx.mob().entity().id(), |d| d.seen_ticks = 0);
        cx.stop_navigation();
    }
}

/// `DrowMageEntity.KeepDistanceGoal`'s controls while the mage has a target; the part's tick moves and stabs.
struct KeepDistanceGoal;

impl Goal for KeepDistanceGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "DrowKeepDistance"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        mob.target(host)
            .is_some_and(|t| t.health(host).is_some_and(|h| h > 0.0))
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
}

/// `DrowEliteEntity.AnswerCallGoal`: an elite on its way to the Matron's Sanctum goes nowhere else.
struct AnswerCallGoal;

impl Goal for AnswerCallGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
    }
    fn name(&self) -> &'static str {
        "DrowAnswerCall"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |d| d.en_route)
    }
}

// ---- Joining: `initialize` and `readCustomDataFromNbt` ----

fn item(host: &dyn mod_api::Host, id: &str) -> Option<ItemStack> {
    let key = host.item_key(&Identifier::parse(id).ok()?)?;
    Some(ItemStack::of(key))
}

fn equip(host: &mut dyn ServerHost, me: EntityRef, slot: EquipmentSlot, id: &str) {
    if let Some(stack) = item(host, id) {
        let _ = LivingRef::new(me).set_equipment(host, slot, Some(stack));
    }
}

/// A random House name.
pub fn house() -> &'static str {
    HOUSES[c::rand_int(HOUSES.len() as i32) as usize]
}

/// A random "First House" name (`DrowEntity.drowName`).
pub fn random_name() -> String {
    format!(
        "{} {}",
        FIRST_NAMES[c::rand_int(FIRST_NAMES.len() as i32) as usize],
        house()
    )
}

fn on_join(host: &mut dyn ServerHost, me: EntityRef, _fresh: bool) {
    let Some(kind) = me.kind(host).and_then(|k| Kind::of(&k.id(host))) else {
        return;
    };
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    if !saved.initialised {
        saved.initialised = true;
        saved.variant = c::rand_int(VARIANTS);
        initialise(host, me, kind);
        let _ = SAVED.set(host, Holder::Entity(me.id()), saved.clone());
    }
    let shield = kind == Kind::Warrior
        && LivingRef::new(me)
            .equipment(host, EquipmentSlot::OffHand)
            .is_some_and(|s| crate::items::stack::item_id(host, &s) == "minecraft:shield");
    if let Some(p) = saved.called_to
        && let Some(mob) = host.mob(me)
    {
        mob.restrict_to(host, p, 8);
    }
    // Structure drow (`SpawnReason.STRUCTURE`) and the Matron stay; the template's zombie despawning applies
    // to the rest.
    if (kind == Kind::Matron || placed_by_structure(host, me))
        && let Some(mob) = host.mob(me)
    {
        mob.set_persistence_required(host);
    }
    BRAINS.with(me.id(), |d| {
        d.loaded = true;
        d.kind = kind;
        d.shield = shield;
        d.summons = saved.summons.clone();
        d.called_to = saved.called_to;
        // `DrowMageEntity` and `DrowPriestessEntity` field defaults.
        d.darkness_cooldown = 40;
        d.faerie_cooldown = 20;
        d.missile_cooldown = MISSILE_COOLDOWN;
        d.summon_cooldown = 20;
        d.heal_cooldown = HEAL_COOLDOWN / 2;
        d.dread_cooldown = 60;
    });
    ALLIES.with(me.id(), |_| ());
    if kind == Kind::Matron {
        matron::load(host, me);
    }
}

fn placed_by_structure(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    host.mob(me)
        .is_some_and(|m| m.has_restriction(host).unwrap_or(false))
        || crate::entities::common::placed::home(host, me)
            .pos
            .is_some()
}

fn initialise(host: &mut dyn ServerHost, me: EntityRef, kind: Kind) {
    let name = if kind == Kind::Matron {
        matron::random_name()
    } else {
        Text::literal(random_name())
    };
    let _ = me.set_custom_name(host, Some(name));
    // TODO(horizon-api): no `setEquipmentDropChance` (Java 0% for every slot), no charged crossbow
    // (`CrossbowItem.setCharged`) and no way to strip a blade's attribute modifiers; blows are dealt by the
    // part at the Java damage, so the held item only shows.
    match kind {
        Kind::Warrior => {
            equip(host, me, EquipmentSlot::MainHand, "minecraft:crossbow");
            if c::rand_f32() < SHIELD_CHANCE {
                equip(host, me, EquipmentSlot::OffHand, "minecraft:shield");
            }
        }
        Kind::Mage => equip(
            host,
            me,
            EquipmentSlot::MainHand,
            "minecraft:amethyst_shard",
        ),
        Kind::Priestess | Kind::Matron => {
            equip(host, me, EquipmentSlot::MainHand, "minecraft:chain")
        }
        Kind::Elite => {
            equip(host, me, EquipmentSlot::MainHand, "minecraft:crossbow");
            equip(host, me, EquipmentSlot::OffHand, "minecraft:iron_sword");
            equip(
                host,
                me,
                EquipmentSlot::Chest,
                "minecraft:chainmail_chestplate",
            );
        }
    }
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    let (summons, called_to) = BRAINS.read(me.id(), |d| (d.summons.clone(), d.called_to));
    saved.summons = summons;
    saved.called_to = called_to;
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

// ---- Damage (`DrowEntity.damage`, `DrowEliteEntity.parries`, `FaerieFire.modify`, `DrowPoison`'s wake) ----

/// `DrowEntity.isInFront`: `from` lies within about 72° of where the victim looks, on the flat.
pub fn in_front(view: [f64; 3], at: [f64; 3], from: [f64; 3]) -> bool {
    let (fx, fz) = (view[0], view[2]);
    let fl = (fx * fx + fz * fz).sqrt();
    let (tx, tz) = (from[0] - at[0], from[2] - at[2]);
    let tl2 = tx * tx + tz * tz;
    if fl < 1.0e-9 || tl2 <= 1.0e-4 {
        return false;
    }
    (tx * fx + tz * fz) / (tl2.sqrt() * fl) > 0.3
}

fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    if e.entity <= 0 {
        return;
    }
    let victim = e.entity as u32;
    let causing = e.source.causing.max(0) as u32;
    let direct = e.source.direct.max(0) as u32;
    if let Some(kind) = kind_of(victim) {
        // No friendly fire from drow or spiders.
        if causing != 0 && causing != victim && is_ally(causing) {
            e.cancelled = true;
            return;
        }
        let front = e
            .source
            .position
            .is_some_and(|from| in_front(e.victim.view, e.victim.position, from));
        let shield = BRAINS.read(victim, |d| d.shield);
        if shield
            && direct != 0
            && direct != causing
            && front
            && c::rand_f32() < SHIELD_BLOCK_CHANCE
        {
            BRAINS.with(victim, |d| d.blocked = Some(0.9 + c::rand_f32() * 0.2));
            e.cancelled = true;
            return;
        }
        if kind == Kind::Elite
            && causing != 0
            && direct == causing
            && front
            && c::rand_f32() < PARRY_CHANCE
        {
            BRAINS.with(victim, |d| d.blocked = Some(1.4));
            e.cancelled = true;
            return;
        }
    }
    if e.container.new_damage() > 0.0
        && SLEEPERS.contains(victim)
        && let Ok(mut w) = WAKE.lock()
    {
        w.push(victim);
    }
    if causing != 0
        && e.container.new_damage() > 0.0
        && FAERIE.contains(victim)
        && FAERIE.read(victim, |until| *until) > crate::classes::server_tick_count()
    {
        e.container
            .set_new_damage(e.container.new_damage() + FAERIE_BONUS);
    }
}

fn on_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && is_drow(hit.victim) {
        BRAINS.with(hit.victim, |d| d.struck_by.push(hit.attacker));
    }
}

fn on_death(host: &mut dyn ServerHost, me: EntityRef) {
    let kind = kind_of(me.id()).unwrap_or_default();
    if kind == Kind::Matron {
        matron::on_death(host, me);
    }
    if matches!(kind, Kind::Priestess | Kind::Matron) {
        dismiss_summons(host, me);
    }
}

// ---- Hostility (`DrowHostility`, `DrowEntity.mayTarget`) ----

fn is_peaceful(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    me.level(host)
        .and_then(|l| l.difficulty(host))
        .is_some_and(|d| d == "peaceful")
}

/// `DrowHostility.targets`: below Neutral with the drow.
pub fn targets_player(host: &mut dyn ServerHost, drow: EntityRef, player: PlayerRef) -> bool {
    if c::is_untouchable_player(host, player.entity()) || is_peaceful(host, drow) {
        return false;
    }
    !crate::faction::effects::tier_with_entity(host, player.uuid(), drow)
        .at_least(ReputationTier::Neutral)
}

/// `DrowHostility.mayFight`: the player struck it, or it targets them anyway.
pub fn may_fight(host: &mut dyn ServerHost, drow: EntityRef, player: PlayerRef) -> bool {
    if c::is_untouchable_player(host, player.entity()) {
        return false;
    }
    LivingRef::new(drow)
        .last_attacker(host)
        .is_some_and(|a| a.id() == player.entity().id())
        || targets_player(host, drow, player)
}

pub fn is_captive(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    CAPTIVE.get(host, Holder::Entity(e.id())).unwrap_or(false)
}

/// `DrowEntity.mayTarget`.
pub fn may_target(host: &mut dyn ServerHost, drow: EntityRef, target: EntityRef) -> bool {
    if is_ally(target.id()) || is_captive(host, target) {
        return false;
    }
    match c::as_player(host, target) {
        Some(player) => may_fight(host, drow, player),
        None => true,
    }
}

fn target_of(host: &mut dyn ServerHost, me: EntityRef) -> Option<EntityRef> {
    host.mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t))
}

fn set_target(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, target.map(LivingRef::new));
    }
}

/// Every drow within [`RALLY_RANGE`] without a target turns on `player` (`DrowEntity.damage`).
fn rally(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) {
    let (min, max) = c::box_grown(host, me, RALLY_RANGE);
    for other in c::living_in(host, me, min, max) {
        if other.id() == me.id()
            || !is_drow(other.id())
            || !c::is_alive(host, other)
            || target_of(host, other).is_some()
        {
            continue;
        }
        if may_target(host, other, player.entity()) {
            set_target(host, other, Some(player.entity()));
        }
    }
}

// ---- The tick (`mobTick`) ----

fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: Kind) {
    if !BRAINS.read(me.id(), |d| d.loaded) {
        on_join(host, me, false);
    }
    let age = me.tick_count(host).unwrap_or(0) as i64;

    if let Some(pitch) = BRAINS.with(me.id(), |d| d.blocked.take()) {
        c::sound(host, me, "minecraft:item.shield.block", 1.0, pitch);
        c::log_action(
            host,
            me,
            if pitch > 1.2 { "parry" } else { "shield block" },
            None,
        );
    }

    let struck = BRAINS.with(me.id(), |d| std::mem::take(&mut d.struck_by));
    for attacker in struck {
        if let Some(player) = host.entity(attacker).and_then(|a| c::as_player(host, a))
            && !c::is_untouchable_player(host, player.entity())
        {
            rally(host, me, player);
        }
    }

    // `setTarget`'s `mayTarget` for a new target, and the stand-down check every second.
    let target = target_of(host, me);
    let last = BRAINS.with(me.id(), |d| {
        std::mem::replace(&mut d.last_target, target.map(|t| t.id()))
    });
    let mut target = target;
    if let Some(t) = target {
        let new = last != Some(t.id());
        if (new || age % 20 == 0) && !may_target(host, me, t) {
            set_target(host, me, None);
            BRAINS.with(me.id(), |d| d.last_target = None);
            target = None;
        } else if new && kind == Kind::Matron && c::as_player(host, t).is_some() {
            matron::greet(host, me);
        }
    }

    if age % 20 == 0 && crate::entities::kobolds::is_sunlit(host, me) {
        c::effect(host, me, "minecraft:weakness", 40, 0, false, false);
        c::effect(host, me, "minecraft:slowness", 40, 0, false, false);
    }

    if kind.has_crossbow() {
        swap_weapon(host, me, target);
    }

    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        strike(host, me, kind, victim);
    }

    match kind {
        Kind::Warrior => crossbow_tick(host, me, target),
        Kind::Elite => {
            elite_tick(host, me, target, age);
            if !BRAINS.read(me.id(), |d| d.en_route) {
                crossbow_tick(host, me, target);
            }
        }
        Kind::Mage => mage_tick(host, me, target),
        Kind::Priestess => priestess_tick(host, me, target, age),
        Kind::Matron => matron::tick(host, me, target, age),
    }
}

/// The attack damage with Strength and Weakness (`GENERIC_ATTACK_DAMAGE` without the stripped blade).
fn blow_damage(host: &mut dyn ServerHost, me: EntityRef, kind: Kind) -> f32 {
    let mut damage = kind.attack_damage();
    let (strength, weakness) = (
        host.effect_key("minecraft:strength"),
        host.effect_key("minecraft:weakness"),
    );
    for effect in LivingRef::new(me).effects(host).unwrap_or_default() {
        if Some(effect.id) == strength {
            damage += 3.0 * (effect.amplifier + 1) as f32;
        } else if Some(effect.id) == weakness {
            damage -= 4.0 * (effect.amplifier + 1) as f32;
        }
    }
    damage.max(0.0)
}

/// `tryAttack`: the blow, and Drow Poison from a priestess's or the Matron's scourge.
pub(super) fn strike(host: &mut dyn ServerHost, me: EntityRef, kind: Kind, victim: EntityRef) {
    let damage = blow_damage(host, me, kind);
    LivingRef::new(me).swing(host, Hand::Main, false);
    let hurt = victim.hurt(host, "minecraft:mob_attack", damage, Some(me), Some(me)) == Some(true);
    if hurt && matches!(kind, Kind::Priestess | Kind::Matron) && host.living(victim).is_some() {
        afflict(host, victim, Some(me), kind.poison_dc());
    }
}

/// `DrowEntity.swapWeapon`: a sword within reach, the hand crossbow beyond.
fn swap_weapon(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    let close = target.is_some_and(|t| {
        c::dist_sq(c::pos(host, me), c::pos(host, t)) <= (MELEE_RANGE + 0.5) * (MELEE_RANGE + 0.5)
    });
    let mainhand = LivingRef::new(me)
        .equipment(host, EquipmentSlot::MainHand)
        .map(|s| crate::items::stack::item_id(host, &s));
    let crossbow_in_hand = mainhand.as_deref() == Some("minecraft:crossbow");
    if close && crossbow_in_hand {
        equip(host, me, EquipmentSlot::MainHand, "minecraft:iron_sword");
    } else if !close && target.is_some() && !crossbow_in_hand {
        equip(host, me, EquipmentSlot::MainHand, "minecraft:crossbow");
    }
    let ranged = target
        .is_some_and(|t| c::dist_sq(c::pos(host, me), c::pos(host, t)) > MELEE_RANGE * MELEE_RANGE);
    BRAINS.with(me.id(), |d| {
        if ranged && !d.ranged {
            // `HandCrossbowGoal.start`: never a bolt the moment it starts.
            d.bolt_cooldown = d.bolt_cooldown.max(20);
        }
        d.ranged = ranged;
    });
}

/// `HandCrossbowGoal.tick`.
fn crossbow_tick(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    let Some(target) = target else {
        return;
    };
    if !BRAINS.read(me.id(), |d| d.ranged) {
        return;
    }
    let Some(mob) = host.mob(me) else {
        return;
    };
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);
    let (cooldown, seen, repath) = BRAINS.with(me.id(), |d| {
        if d.bolt_cooldown > 0 {
            d.bolt_cooldown -= 1;
        }
        d.seen_ticks = if sees { d.seen_ticks + 1 } else { 0 };
        d.repath -= 1;
        (d.bolt_cooldown, d.seen_ticks, d.repath)
    });
    let t = c::pos(host, target);
    let distance = c::dist_sq(c::pos(host, me), t).sqrt();
    if !sees || distance > BOLT_MAX_RANGE - 2.0 || distance < BOLT_MIN_RANGE {
        if repath <= 0 {
            mob.move_to(host, t, 1.0);
            BRAINS.with(me.id(), |d| d.repath = 5);
        }
    } else {
        mob.stop(host);
    }
    if let Some(eye) = target.eye_position(host) {
        mob.look_at(host, eye);
    }
    if sees && seen >= 5 && cooldown <= 0 && distance <= BOLT_MAX_RANGE {
        shoot_bolt(host, me, target);
        BRAINS.with(me.id(), |d| d.bolt_cooldown = BOLT_INTERVAL);
    }
}

fn gaussian() -> f64 {
    let u1 = (c::rand_f32() as f64).max(1.0e-7);
    let u2 = c::rand_f32() as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// `Difficulty.getId`.
fn difficulty_id(host: &mut dyn ServerHost, me: EntityRef) -> i32 {
    match me.level(host).and_then(|l| l.difficulty(host)) {
        Some("easy") => 1,
        Some("normal") => 2,
        Some("hard") => 3,
        _ => 0,
    }
}

/// `DrowEntity.shootBolt`: an arrow stand-in for the `drow_bolt` entity (3 damage and Drow Poison on a hit,
/// through other drow and spiders; see [`projectile_impact`]).
pub fn shoot_bolt(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let Some(dimension) = me.level(host).and_then(|l| l.dimension().id(host)) else {
        return;
    };
    let p = c::pos(host, me);
    let from = [p[0], c::eye_y(host, me) - 0.1, p[2]];
    let t = c::pos(host, target);
    let (dx, dz) = (t[0] - p[0], t[2] - p[2]);
    let dy = c::body_y(host, target, 0.5) - from[1];
    let horizontal = (dx * dx + dz * dz).sqrt();
    let mut divergence = (14 - difficulty_id(host, me) * 4) as f64;
    if crate::entities::kobolds::is_sunlit(host, me) {
        divergence += 10.0;
    }
    let dir = [dx, dy + horizontal * 0.12, dz];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
        .sqrt()
        .max(1.0e-9);
    let motion: Vec<Tag> = dir
        .iter()
        .map(|d| Tag::Double(((d / len + gaussian() * 0.0075 * divergence) * BOLT_SPEED).to_bits()))
        .collect();
    let mut nbt = Compound::new();
    nbt.insert("Motion".into(), Tag::List(motion));
    nbt.insert("pickup".into(), Tag::Byte(0));
    nbt.insert("ShotFromCrossbow".into(), Tag::Byte(1));
    if let Some(id) = host.summon(&dimension, "minecraft:arrow", from, nbt)
        && let Some(bolt) = host.entity(id)
    {
        if let Some(proj) = host.projectile(bolt) {
            proj.set_owner(host, Some(me));
        }
        BOLTS.with(id, |o| *o = me.id());
    }
    c::sound(
        host,
        me,
        "minecraft:item.crossbow.shoot",
        1.0,
        1.3 + c::rand_f32() * 0.2,
    );
    c::log_action(host, me, "hand crossbow", Some(target));
}

/// `Hooks::projectile_impact` for a hand-crossbow bolt (`DrowBoltEntity.canHit` / `onEntityHit`). True to cancel
/// vanilla's impact.
pub fn projectile_impact(
    host: &mut dyn ServerHost,
    event: &mod_api::ProjectileImpactEvent<'_>,
) -> bool {
    if !BOLTS.contains(event.projectile) {
        return false;
    }
    let Some(hit) = event.entity else {
        return false;
    };
    // Bolts pass through the drow's own.
    if is_ally(hit) {
        return true;
    }
    let owner_id = BOLTS.read(event.projectile, |o| *o);
    BOLTS.forget(event.projectile);
    let Some(bolt) = host.entity(event.projectile) else {
        return false;
    };
    let owner = host.entity(owner_id);
    if let Some(victim) = host.entity(hit)
        && victim.hurt(host, "minecraft:arrow", BOLT_DAMAGE, Some(bolt), owner) == Some(true)
        && host.living(victim).is_some()
    {
        c::sound(
            host,
            bolt,
            "minecraft:item.crossbow.hit",
            1.0,
            1.2 / (c::rand_f32() * 0.2 + 0.9),
        );
        let dc = kind_of(owner_id).map_or(POISON_DC, Kind::poison_dc);
        afflict(host, victim, owner, dc);
    }
    bolt.discard(host);
    true
}

// ---- Mage ----

fn mage_tick(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    BRAINS.with(me.id(), |d| {
        for cd in [
            &mut d.darkness_cooldown,
            &mut d.faerie_cooldown,
            &mut d.missile_cooldown,
            &mut d.global_cooldown,
        ] {
            if *cd > 0 {
                *cd -= 1;
            }
        }
    });
    let Some(target) = target else {
        return;
    };
    keep_distance(host, me, target);
    let distance_sq = c::dist_sq(c::pos(host, me), c::pos(host, target));
    if BRAINS.read(me.id(), |d| d.global_cooldown > 0)
        || distance_sq > CAST_RANGE * CAST_RANGE
        || !LivingRef::new(me)
            .has_line_of_sight(host, target)
            .unwrap_or(false)
    {
        return;
    }
    let (darkness, faerie, missile) = BRAINS.read(me.id(), |d| {
        (d.darkness_cooldown, d.faerie_cooldown, d.missile_cooldown)
    });
    if darkness <= 0 {
        let from = c::pos(host, me);
        let to = c::pos(host, target);
        let d = c::dist_sq(from, to).sqrt();
        let f = if d < 1.0e-3 {
            1.0
        } else {
            ((d - 2.0) / d).max(0.5)
        };
        let center = [
            from[0] + (to[0] - from[0]) * f,
            from[1] + (to[1] - from[1]) * f + 1.0,
            from[2] + (to[2] - from[2]) * f,
        ];
        c::log_action(host, me, "darkness", Some(target));
        c::sound(host, me, "minecraft:entity.illusioner.cast_spell", 1.0, 0.8);
        cast_darkness(host, me, center, DARKNESS_RADIUS);
        BRAINS.with(me.id(), |d| {
            d.darkness_cooldown = MAGE_DARKNESS_COOLDOWN;
            d.global_cooldown = GLOBAL_COOLDOWN;
        });
    } else if faerie <= 0 && !has_faerie_fire(host, target) {
        c::log_action(host, me, "faerie fire", Some(target));
        let at = c::pos(host, target);
        if let Some(level) = target.level(host) {
            level.play_sound(
                host,
                "minecraft:block.amethyst_block.chime",
                at,
                mod_api::SoundSource::Hostile,
                1.5,
                0.7,
            );
        }
        let t = c::pos(host, target);
        let y = c::body_y(host, target, 0.5);
        c::particles(
            host,
            target,
            "minecraft:witch",
            [t[0], y, t[2]],
            30,
            [0.4, 0.8, 0.4],
            0.02,
        );
        faerie_fire(host, target, FAERIE_FIRE_TICKS);
        BRAINS.with(me.id(), |d| {
            d.faerie_cooldown = FAERIE_FIRE_COOLDOWN;
            d.global_cooldown = GLOBAL_COOLDOWN;
        });
    } else if missile <= 0 {
        c::log_action(host, me, "magic missile", Some(target));
        LivingRef::new(me).swing(host, Hand::Main, false);
        magic_missiles(host, me, target, MISSILE_DARTS, MISSILE_DAMAGE);
        BRAINS.with(me.id(), |d| {
            d.missile_cooldown = MISSILE_COOLDOWN;
            d.global_cooldown = GLOBAL_COOLDOWN;
        });
    }
}

/// `KeepDistanceGoal.tick`: 8-12 blocks off, a stab at anyone within 2.2.
fn keep_distance(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let (stab, repath) = BRAINS.with(me.id(), |d| {
        if d.stab_cooldown > 0 {
            d.stab_cooldown -= 1;
        }
        if d.repath > 0 {
            d.repath -= 1;
        }
        (d.stab_cooldown, d.repath)
    });
    if let Some(eye) = target.eye_position(host) {
        mob.look_at(host, eye);
    }
    let t = c::pos(host, target);
    let distance = c::dist_sq(c::pos(host, me), t).sqrt();
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);
    if distance <= 2.2 && stab <= 0 {
        strike(host, me, Kind::Mage, target);
        BRAINS.with(me.id(), |d| d.stab_cooldown = 20);
    }
    if !sees || distance > MAGE_MAX_RANGE {
        if repath <= 0 {
            mob.move_to(host, t, 1.0);
            BRAINS.with(me.id(), |d| d.repath = 10);
        }
    } else if distance < MAGE_MIN_RANGE {
        if repath <= 0 || mob.is_done(host).unwrap_or(true) {
            if let Some(away) = crate::entities::medusa::spot_away(host, me, t) {
                mob.move_to(host, away, 1.2);
            }
            BRAINS.with(me.id(), |d| d.repath = 20);
        }
    } else {
        mob.stop(host);
    }
}

// ---- Priestess ----

fn priestess_tick(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>, age: i64) {
    BRAINS.with(me.id(), |d| {
        for cd in [
            &mut d.summon_cooldown,
            &mut d.heal_cooldown,
            &mut d.dread_cooldown,
        ] {
            if *cd > 0 {
                *cd -= 1;
            }
        }
    });
    if age % 20 == 0 {
        direct_summons(host, me, target);
    }
    if BRAINS.read(me.id(), |d| d.heal_cooldown <= 0) {
        healing_word(host, me);
    }
    let Some(target) = target else {
        return;
    };
    let d2 = c::dist_sq(c::pos(host, me), c::pos(host, target));
    if BRAINS.read(me.id(), |d| d.summon_cooldown <= 0) && d2 <= 24.0 * 24.0 {
        BRAINS.with(me.id(), |d| d.summon_cooldown = SUMMON_COOLDOWN);
        summon_spiders(host, me, target, SUMMON_COUNT, MAX_SUMMONS, false);
    }
    if BRAINS.read(me.id(), |d| d.dread_cooldown <= 0) && d2 <= DREAD_RANGE * DREAD_RANGE {
        dread(host, me);
    }
}

/// The summoner's cave spiders still alive (dropping the dead and the lost).
pub(super) fn living_summons(host: &mut dyn ServerHost, me: EntityRef) -> Vec<EntityRef> {
    let uuids = BRAINS.read(me.id(), |d| d.summons.clone());
    let mut alive = Vec::new();
    let mut kept = Vec::new();
    for u in uuids {
        if let Some(e) = host.entity_by_uuid(mod_api::EntityUuid(u))
            && c::is_alive(host, e)
            && e.kind(host)
                .is_some_and(|k| k.id(host) == "minecraft:cave_spider")
        {
            alive.push(e);
            kept.push(u);
        }
    }
    let changed = BRAINS.with(me.id(), |d| {
        let changed = d.summons.len() != kept.len();
        d.summons = kept;
        changed
    });
    if changed {
        save(host, me);
    }
    alive
}

/// Up to `count` cave spiders round `me`, at most `max` alive. Boss summons (the Matron's) are boss minions.
pub(super) fn summon_spiders(
    host: &mut dyn ServerHost,
    me: EntityRef,
    target: EntityRef,
    count: usize,
    max: usize,
    boss: bool,
) -> usize {
    let room = max.saturating_sub(living_summons(host, me).len());
    if room == 0 {
        return 0;
    }
    let Some(level) = me.level(host) else {
        return 0;
    };
    let at = c::pos(host, me);
    let label = if boss {
        "spider swarm"
    } else {
        "summon spiders"
    };
    c::log_action(host, me, label, Some(target));
    let (volume, pitch) = if boss { (1.2, 0.9) } else { (1.0, 1.2) };
    c::sound(
        host,
        me,
        "minecraft:entity.evoker.prepare_summon",
        volume,
        pitch,
    );
    let mut spawned = 0;
    for _ in 0..count.min(room) {
        let spot = if boss {
            c::standing_room(host, level, at, 1.5, 3.5, 8, 2, 2, 0.35, 0.5)
        } else {
            spider_spot(host, level, at)
        }
        .unwrap_or(at);
        let Some(spider) = level.spawn_mob(
            host,
            "minecraft:cave_spider",
            spot,
            SpawnReason::MobSummoned,
        ) else {
            continue;
        };
        spider.add_tag(host, SUMMON_TAG);
        ALLIES.with(spider.id(), |_| ());
        if boss {
            crate::entities::boss::minions::mark(host, spider);
        }
        set_target(host, spider, Some(target));
        c::particles(
            host,
            spider,
            "minecraft:squid_ink",
            [spot[0], spot[1] + 0.3, spot[2]],
            8,
            [0.3, 0.2, 0.3],
            0.01,
        );
        if let Some(u) = spider.known_uuid(host) {
            BRAINS.with(me.id(), |d| d.summons.push(u));
        }
        spawned += 1;
    }
    save(host, me);
    log::info!(
        "[Drow] {} summons spiders ({} alive)",
        me.name(host).unwrap_or_default(),
        BRAINS.read(me.id(), |d| d.summons.len())
    );
    spawned
}

/// `DrowPriestessEntity.summonSpiders`' spot: a block up to 2 off on her level, if there's room, else her own.
fn spider_spot(host: &mut dyn ServerHost, level: LevelRef, at: [f64; 3]) -> Option<[f64; 3]> {
    let (x, y, z) = (
        at[0].floor() + (c::rand_int(5) - 2) as f64 + 0.5,
        at[1].floor(),
        at[2].floor() + (c::rand_int(5) - 2) as f64 + 0.5,
    );
    let space = [x - 0.35, y + 0.01, z - 0.35, x + 0.35, y + 0.5, z + 0.35];
    (level.has_collisions(host, space) == Some(false)).then_some([x, y, z])
}

/// Her spiders fight what she fights.
pub(super) fn direct_summons(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    let spiders = living_summons(host, me);
    let Some(target) = target else {
        return;
    };
    for spider in spiders {
        if target_of(host, spider).map(|t| t.id()) != Some(target.id()) {
            set_target(host, spider, Some(target));
        }
    }
}

/// On the summoner's death her spiders vanish.
fn dismiss_summons(host: &mut dyn ServerHost, me: EntityRef) {
    for spider in living_summons(host, me) {
        let p = c::pos(host, spider);
        c::particles(
            host,
            spider,
            "minecraft:smoke",
            [p[0], p[1] + 0.3, p[2]],
            8,
            [0.3, 0.2, 0.3],
            0.01,
        );
        spider.discard(host);
    }
    BRAINS.with(me.id(), |d| d.summons.clear());
    save(host, me);
}

/// Healing Word: the most hurt drow within [`HEAL_RANGE`] she can see (herself included) heals [`HEAL_AMOUNT`].
fn healing_word(host: &mut dyn ServerHost, me: EntityRef) {
    let (min, max) = c::box_grown(host, me, HEAL_RANGE);
    let mut best: Option<(EntityRef, f32)> = None;
    for e in c::living_in(host, me, min, max) {
        if !is_drow(e.id()) || !c::is_alive(host, e) {
            continue;
        }
        let l = LivingRef::new(e);
        let (Some(health), Some(max_health)) = (l.health(host), l.max_health(host)) else {
            continue;
        };
        if health > max_health - 3.0
            || (e.id() != me.id()
                && !LivingRef::new(me)
                    .has_line_of_sight(host, e)
                    .unwrap_or(false))
        {
            continue;
        }
        let ratio = health / max_health;
        if best.is_none_or(|(_, r)| ratio < r) {
            best = Some((e, ratio));
        }
    }
    let Some((hurt, _)) = best else {
        return;
    };
    BRAINS.with(me.id(), |d| d.heal_cooldown = HEAL_COOLDOWN);
    LivingRef::new(hurt).heal(host, HEAL_AMOUNT);
    c::log_action(host, me, "healing word", Some(hurt));
    c::sound(
        host,
        hurt,
        "minecraft:entity.illusioner.prepare_mirror",
        0.8,
        1.4,
    );
    let p = c::pos(host, hurt);
    let y = c::body_y(host, hurt, 0.6);
    c::particles(
        host,
        hurt,
        "minecraft:happy_villager",
        [p[0], y, p[2]],
        8,
        [0.4, 0.5, 0.4],
        0.0,
    );
}

/// Players within `range` of `me` who can be hurt.
pub(super) fn players_within(
    host: &mut dyn ServerHost,
    me: EntityRef,
    range: f64,
) -> Vec<PlayerRef> {
    let p = c::pos(host, me);
    let players = me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default();
    players
        .into_iter()
        .filter(|pl| {
            let e = pl.entity();
            c::is_alive(host, e)
                && !c::is_untouchable_player(host, e)
                && c::dist_sq(c::pos(host, e), p) <= range * range
        })
        .collect()
}

/// Dread: every player within [`DREAD_RANGE`] makes a WIS save or is Frightened.
fn dread(host: &mut dyn ServerHost, me: EntityRef) {
    BRAINS.with(me.id(), |d| d.dread_cooldown = DREAD_COOLDOWN);
    let players = players_within(host, me, DREAD_RANGE);
    if players.is_empty() {
        return;
    }
    let target = target_of(host, me);
    c::log_action(host, me, "dread", target);
    c::sound(host, me, "minecraft:entity.spider.ambient", 1.5, 0.5);
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:squid_ink",
        [p[0], y, p[2]],
        30,
        [DREAD_RANGE * 0.3, 0.4, DREAD_RANGE * 0.3],
        0.05,
    );
    frighten(
        host,
        me,
        &players,
        DREAD_DC,
        DREAD_SAVE,
        "save.dndclasses.effect.drow_dread.failed",
        DREAD_TICKS,
    );
}

/// A WIS save against fear for each of `players`; a failure is Frightened of `me` for `ticks`.
pub(super) fn frighten(
    host: &mut dyn ServerHost,
    me: EntityRef,
    players: &[PlayerRef],
    dc: i32,
    label: &str,
    failure: &str,
    ticks: i32,
) {
    for player in players {
        let creature = Creature::player(*player);
        if conditions::is_immune(host, creature, Condition::Frightened, Some(me)) {
            continue;
        }
        let save = crate::d20::saves::of(creature, Ability::Wis, dc)
            .label(label)
            .source(Some(me))
            .tags(&["fear"])
            .on_failure(failure)
            .roll(host);
        if save.failed() {
            conditions::of(creature, Condition::Frightened)
                .source(host, Some(me))
                .ticks(ticks)
                .apply(host);
        }
    }
}

// ---- Elite ----

fn elite_tick(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>, _age: i64) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    // `AnswerCallGoal`: on the way until within CALL_ARRIVED of the Sanctum.
    if let Some(to) = BRAINS.read(me.id(), |d| d.called_to) {
        let center = [to[0] as f64 + 0.5, to[1] as f64, to[2] as f64 + 0.5];
        let p = c::pos(host, me);
        let en_route = c::dist_sq(
            p,
            [to[0] as f64 + 0.5, to[1] as f64 + 0.5, to[2] as f64 + 0.5],
        ) >= CALL_ARRIVED * CALL_ARRIVED;
        let repath = BRAINS.with(me.id(), |d| {
            d.en_route = en_route;
            d.repath -= 1;
            d.repath
        });
        if en_route && (repath <= 0 || mob.is_done(host).unwrap_or(true)) {
            mob.move_to(host, center, 1.3);
            BRAINS.with(me.id(), |d| d.repath = 20);
        }
    }
    let cooldown = BRAINS.with(me.id(), |d| {
        if d.levitate_cooldown > 0 {
            d.levitate_cooldown -= 1;
        }
        d.levitate_cooldown
    });
    let Some(target) = target else {
        return;
    };
    if cooldown > 0 || !me.on_ground(host).unwrap_or(false) {
        return;
    }
    let (p, t) = (c::pos(host, me), c::pos(host, target));
    let up = t[1] - p[1];
    let (dx, dz) = (t[0] - p[0], t[2] - p[2]);
    if (2.0..=4.5).contains(&up) && dx * dx + dz * dz <= 36.0 && mob.is_done(host).unwrap_or(true) {
        c::effect(host, me, "minecraft:levitation", 20, 3, false, false);
        BRAINS.with(me.id(), |d| d.levitate_cooldown = LEVITATE_COOLDOWN);
        c::log_action(host, me, "levitate", Some(target));
    }
}

/// `DrowEliteEntity.answerCall`: Strength I, a longer reach for targets, and off to the Sanctum.
pub fn answer_call(
    host: &mut dyn ServerHost,
    elite: EntityRef,
    sanctum: [i32; 3],
    target: Option<EntityRef>,
) {
    BRAINS.with(elite.id(), |d| {
        d.called_to = Some(sanctum);
        d.en_route = true;
        d.repath = 0;
    });
    save(host, elite);
    c::effect(
        host,
        elite,
        "minecraft:strength",
        CALL_STRENGTH_TICKS,
        0,
        false,
        true,
    );
    let l = LivingRef::new(elite);
    if let Ok(id) = Identifier::parse(CALL_FOLLOW_ID)
        && !l
            .attribute_modifiers(host, "minecraft:follow_range")
            .is_some_and(|m| m.iter().any(|m| m.id == id))
    {
        l.add_attribute_modifier(
            host,
            "minecraft:follow_range",
            AttributeModifier::new(id, CALL_FOLLOW_BONUS, AttributeOperation::AddValue),
            ModifierLifetime::Permanent,
        );
    }
    if let Some(mob) = host.mob(elite) {
        mob.restrict_to(host, sanctum, 8);
        if let Some(t) = target.filter(|t| c::is_alive(host, *t))
            && may_target(host, elite, t)
        {
            mob.set_target(host, Some(LivingRef::new(t)));
        }
        mob.move_to(
            host,
            [
                sanctum[0] as f64 + 0.5,
                sanctum[1] as f64,
                sanctum[2] as f64 + 0.5,
            ],
            1.3,
        );
    }
    c::log_action(host, elite, "answer the call", target);
}

// ---- Drow Poison ----

fn is_asleep(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    conditions::all(Creature::of(host, e))
        .iter()
        .any(|i| i.condition == Condition::Incapacitated && i.key == SLEEP_KEY)
}

/// Whether the mob-effect applicability checks (class features, gear) would deny poison to `target`.
fn poison_blocked(host: &mut dyn ServerHost, target: EntityRef) -> bool {
    let (Some(living), Some(poison)) = (host.living(target), host.effect_key("minecraft:poison"))
    else {
        return false;
    };
    let deny = Some(mod_api::EffectApplicable::Deny);
    crate::classes::effect_applicable(host, living, poison) == deny
        || crate::magic::effects::effect_applicable(host, living, poison) == deny
}

/// `DrowPoison.afflict`: a CON save; poisoned either way (half as long on a success), Poisoned on a failure, and
/// a fresh failure counts towards sleep. Returns whether it failed.
pub fn afflict(
    host: &mut dyn ServerHost,
    target: EntityRef,
    source: Option<EntityRef>,
    dc: i32,
) -> bool {
    if !c::is_alive(host, target) || c::is_untouchable_player(host, target) || is_ally(target.id())
    {
        return false;
    }
    let creature = Creature::of(host, target);
    // `SaveRules.immune(player, poison)`: no save when the poison wouldn't land anyway.
    if poison_blocked(host, target)
        || conditions::is_immune(host, creature, Condition::Poisoned, source)
    {
        return false;
    }
    let result = crate::d20::saves::of(creature, Ability::Con, dc)
        .label(POISON_SAVE)
        .source(source)
        .exposure_entity(source, "drow_poison", EXPOSURE_TICKS)
        .tags(&["poison"])
        .on_success("save.dndclasses.effect.drow_poison.saved")
        .on_failure("save.dndclasses.effect.drow_poison.failed")
        .roll(host);
    if result.succeeded() {
        c::effect(host, target, POISON_EFFECT_ID, SAVED_TICKS, 0, false, true);
        return false;
    }
    c::effect(host, target, POISON_EFFECT_ID, FAIL_TICKS, 0, false, true);
    conditions::of(creature, Condition::Poisoned)
        .source(host, source)
        .key("drow_poison")
        .ticks(FAIL_TICKS)
        .apply(host);
    if result.fresh {
        add_stack(host, target, source);
    }
    true
}

/// The stacks still within [`STACK_WINDOW`] of `now`, with `now` added.
pub fn push_stack(stacks: &mut Vec<i64>, now: i64) -> usize {
    stacks.retain(|&t| now - t <= STACK_WINDOW && t <= now);
    stacks.push(now);
    stacks.len()
}

fn add_stack(host: &mut dyn ServerHost, target: EntityRef, source: Option<EntityRef>) {
    let now = c::game_time(host, target);
    let count = STACKS.with(target.id(), |s| push_stack(s, now));
    log::info!(
        "[Drow] {} drow poison stack {}/{}",
        target.name(host).unwrap_or_default(),
        count,
        SLEEP_STACKS
    );
    if count >= SLEEP_STACKS {
        STACKS.forget(target.id());
        sleep(host, target, source);
    } else if let Some(player) = c::as_player(host, target) {
        let text = Text::translate(
            "message.dndclasses.drow_poison.stack",
            vec![
                Text::literal(count.to_string()),
                Text::literal(SLEEP_STACKS.to_string()),
            ],
        );
        let _ = player.action_bar(host, crate::items::colored(text, "dark_green"));
    }
}

/// `DrowPoison.sleep`: Incapacitated (and slowed to a halt) until hurt or [`SLEEP_TICKS`] pass.
pub fn sleep(host: &mut dyn ServerHost, target: EntityRef, source: Option<EntityRef>) {
    let creature = Creature::of(host, target);
    conditions::of(creature, Condition::Incapacitated)
        .source(host, source)
        .key(SLEEP_KEY)
        .ticks(SLEEP_TICKS)
        .apply(host);
    c::effect(
        host,
        target,
        "minecraft:slowness",
        SLEEP_TICKS,
        5,
        false,
        false,
    );
    c::effect(
        host,
        target,
        "minecraft:mining_fatigue",
        SLEEP_TICKS,
        2,
        false,
        false,
    );
    SLEEPERS.with(target.id(), |_| ());
    log::info!(
        "[Drow] {} falls asleep from drow poison",
        target.name(host).unwrap_or_default()
    );
    if let Some(player) = c::as_player(host, target) {
        let text = Text::translate("message.dndclasses.drow_poison.sleep", vec![]);
        let _ = player.action_bar(host, crate::items::colored(text, "dark_green"));
    }
}

/// `DrowPoison.wake`.
pub fn wake(host: &mut dyn ServerHost, target: EntityRef) {
    SLEEPERS.forget(target.id());
    if !is_asleep(host, target) {
        return;
    }
    let creature = Creature::of(host, target);
    conditions::remove_key(host, creature, Condition::Incapacitated, SLEEP_KEY);
    let l = LivingRef::new(target);
    for (id, amplifier) in [("minecraft:slowness", 5), ("minecraft:mining_fatigue", 2)] {
        if let Some(key) = host.effect_key(id)
            && l.effects(host)
                .unwrap_or_default()
                .iter()
                .any(|e| e.id == key && e.amplifier == amplifier)
        {
            l.remove_effect(host, key);
        }
    }
    log::info!("[Drow] {} wakes up", target.name(host).unwrap_or_default());
    if let Some(player) = c::as_player(host, target) {
        let text = Text::translate("message.dndclasses.drow_poison.wake", vec![]);
        let _ = player.action_bar(host, crate::items::colored(text, "gray"));
    }
}

// ---- Faerie Fire ----

/// `FaerieFire.apply`: outlined (Glowing) and hit for [`FAERIE_BONUS`] more by anyone for `ticks`.
pub fn faerie_fire(host: &mut dyn ServerHost, target: EntityRef, ticks: i32) {
    if let Some(key) = host.effect_key(FAERIE_FIRE_ID) {
        LivingRef::new(target).add_effect(
            host,
            &mod_api::ActiveEffect::new(key, ticks, 0, false, true, true),
        );
    }
    c::effect(host, target, "minecraft:glowing", ticks, 0, false, false);
    FAERIE.with(target.id(), |until| {
        *until = crate::classes::server_tick_count() + ticks.max(0) as u64
    });
}

fn has_faerie_fire(host: &mut dyn ServerHost, target: EntityRef) -> bool {
    host.effect_key(FAERIE_FIRE_ID).is_some_and(|k| {
        LivingRef::new(target)
            .effects(host)
            .unwrap_or_default()
            .iter()
            .any(|e| e.id == k)
    })
}

// ---- Darkness ----

/// `DrowDarkness.cast`: a sphere of magical darkness for [`DARKNESS_DURATION`] ticks that blinds everyone but the
/// drow and spiders inside it.
pub fn cast_darkness(host: &mut dyn ServerHost, caster: EntityRef, center: [f64; 3], radius: f64) {
    let Some(level) = caster.level(host) else {
        return;
    };
    let Some(dimension) = level.dimension().id(host) else {
        return;
    };
    let now = level.game_time(host).unwrap_or(0);
    if let Ok(mut zones) = ZONES.lock() {
        zones.push(Zone {
            dimension,
            center,
            radius,
            ends_at: now + DARKNESS_DURATION,
            caster: Some(caster.id()),
        });
    }
    log::info!(
        "[Drow] Darkness at {} {} {}",
        center[0].round(),
        center[1].round(),
        center[2].round()
    );
}

/// `DrowDarkness.isInside`.
pub fn in_darkness(dimension: &str, pos: [f64; 3]) -> bool {
    ZONES.lock().is_ok_and(|z| {
        z.iter().any(|zone| {
            zone.dimension == dimension && c::dist_sq(zone.center, pos) <= zone.radius * zone.radius
        })
    })
}

fn level_particles(
    host: &mut dyn ServerHost,
    level: LevelRef,
    id: &str,
    at: [f64; 3],
    count: i32,
    spread: [f64; 3],
    speed: f64,
) {
    if let Some(key) = c::particle(id) {
        level.send_particles(
            host,
            &ParticleOptions::simple(key),
            None,
            at,
            spread,
            speed,
            count,
        );
    }
}

fn darkness_tick(host: &mut dyn ServerHost) {
    let zones: Vec<Zone> = match ZONES.lock() {
        Ok(z) if !z.is_empty() => z.clone(),
        _ => return,
    };
    let mut expired = Vec::new();
    for (i, zone) in zones.iter().enumerate() {
        let Some(level) = host.level(&zone.dimension) else {
            expired.push(i);
            continue;
        };
        let now = level.game_time(host).unwrap_or(0);
        if now >= zone.ends_at {
            expired.push(i);
            continue;
        }
        if now % 4 == 0 {
            darkness_edge(host, level, zone);
        }
        if now % DARKNESS_PULSE == 0 {
            darkness_pulse(host, level, zone);
        }
    }
    if !expired.is_empty()
        && let Ok(mut z) = ZONES.lock()
    {
        // Zones only get pushed meanwhile, so the indexes still hold.
        for i in expired.into_iter().rev() {
            if i < z.len() {
                z.remove(i);
            }
        }
    }
}

fn darkness_pulse(host: &mut dyn ServerHost, level: LevelRef, zone: &Zone) {
    let r = zone.radius;
    let min = [zone.center[0] - r, zone.center[1] - r, zone.center[2] - r];
    let max = [zone.center[0] + r, zone.center[1] + r, zone.center[2] + r];
    let caster = zone.caster.and_then(|id| host.entity(id));
    let ticks = (DARKNESS_PULSE + 15) as i32;
    for e in level.entities_in(host, min, max).unwrap_or_default() {
        if host.living(e).is_none()
            || is_ally(e.id())
            || !c::is_alive(host, e)
            || c::is_untouchable_player(host, e)
        {
            continue;
        }
        let center = e.bounding_box(host).map_or_else(
            || c::pos(host, e),
            |b| {
                [
                    (b[0][0] + b[1][0]) / 2.0,
                    (b[0][1] + b[1][1]) / 2.0,
                    (b[0][2] + b[1][2]) / 2.0,
                ]
            },
        );
        if c::dist_sq(center, zone.center) > r * r {
            continue;
        }
        let creature = Creature::of(host, e);
        conditions::of(creature, Condition::Blinded)
            .source(host, caster)
            .key(DARKNESS_KEY)
            .ticks(ticks)
            .silent()
            .apply(host);
        c::effect(host, e, "minecraft:darkness", ticks + 20, 0, false, false);
        c::effect(host, e, "minecraft:blindness", ticks, 0, false, false);
    }
}

fn darkness_edge(host: &mut dyn ServerHost, level: LevelRef, zone: &Zone) {
    let count = (24.0 * zone.radius / DARKNESS_RADIUS) as i32;
    for _ in 0..count {
        let u = c::rand_f32() as f64 * 2.0 - 1.0;
        let theta = c::rand_f32() as f64 * std::f64::consts::TAU;
        let s = (1.0 - u * u).sqrt();
        let at = [
            zone.center[0] + zone.radius * s * theta.cos(),
            zone.center[1] + zone.radius * u,
            zone.center[2] + zone.radius * s * theta.sin(),
        ];
        level_particles(host, level, "minecraft:large_smoke", at, 1, [0.0; 3], 0.0);
    }
    let spread = zone.radius * 0.4;
    level_particles(
        host,
        level,
        "minecraft:squid_ink",
        zone.center,
        6,
        [spread; 3],
        0.0,
    );
}

/// `Hooks::server_tick`: sleepers hurt since the last tick wake, and the Darkness zones pulse.
pub fn server_tick(host: &mut dyn ServerHost) {
    let woken: Vec<u32> = WAKE
        .lock()
        .map(|mut w| std::mem::take(&mut *w))
        .unwrap_or_default();
    for id in woken {
        if let Some(e) = host.entity(id) {
            log::info!(
                "[Drow] {} hurt while asleep",
                e.name(host).unwrap_or_default()
            );
            wake(host, e);
        }
    }
    darkness_tick(host);
}

// ---- Magic Missile (Java `magic/MagicMissiles`) ----

/// `MagicMissiles.fire`: `darts` glowing darts that curve onto `target` and always hit, dealt as one hit of magic
/// damage (which ignores armour). Returns whether it hurt.
pub fn magic_missiles(
    host: &mut dyn ServerHost,
    caster: EntityRef,
    target: EntityRef,
    darts: i32,
    dart_damage: f32,
) -> bool {
    let Some(level) = caster.level(host) else {
        return false;
    };
    let rot = caster.rotation(host).unwrap_or([0.0; 2]);
    let look = crate::entities::medusa::polar(rot[1], rot[0]);
    let eye = caster
        .eye_position(host)
        .unwrap_or_else(|| c::pos(host, caster));
    let from = [
        eye[0] + look[0] * 0.6,
        eye[1] + look[1] * 0.6 - 0.2,
        eye[2] + look[2] * 0.6,
    ];
    let to = target.bounding_box(host).map_or_else(
        || c::pos(host, target),
        |b| {
            [
                (b[0][0] + b[1][0]) / 2.0,
                (b[0][1] + b[1][1]) / 2.0,
                (b[0][2] + b[1][2]) / 2.0,
            ]
        },
    );
    for p in missile_path(from, to, darts) {
        level_particles(
            host,
            level,
            "minecraft:enchanted_hit",
            p.0,
            1,
            [0.0; 3],
            0.0,
        );
        if p.1 {
            level_particles(host, level, "minecraft:end_rod", p.0, 1, [0.0; 3], 0.0);
        }
    }
    let source = if c::as_player(host, caster).is_some() {
        mod_api::SoundSource::Players
    } else {
        mod_api::SoundSource::Hostile
    };
    let (at_caster, at_target) = (c::pos(host, caster), c::pos(host, target));
    level.play_sound(
        host,
        "minecraft:entity.evoker.cast_spell",
        at_caster,
        source,
        0.8,
        1.6,
    );
    level.play_sound(
        host,
        "minecraft:block.amethyst_block.hit",
        at_target,
        source,
        1.0,
        1.2,
    );
    target.hurt(
        host,
        "minecraft:indirect_magic",
        dart_damage * darts as f32,
        Some(caster),
        Some(caster),
    ) == Some(true)
}

/// The particle points of `darts` darts from `from` to `to`, each bowed a different way; true on every third step
/// (an end rod spark too).
pub fn missile_path(from: [f64; 3], to: [f64; 3], darts: i32) -> Vec<([f64; 3], bool)> {
    let dir = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    // side = dir x up, up' = side x dir.
    let mut side = [-dir[2], 0.0, dir[0]];
    let sl = (side[0] * side[0] + side[2] * side[2]).sqrt();
    side = if sl * sl < 1.0e-4 {
        [1.0, 0.0, 0.0]
    } else {
        [side[0] / sl, 0.0, side[2] / sl]
    };
    let up = [
        side[1] * dir[2] - side[2] * dir[1],
        side[2] * dir[0] - side[0] * dir[2],
        side[0] * dir[1] - side[1] * dir[0],
    ];
    let ul = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2])
        .sqrt()
        .max(1.0e-9);
    let up = [up[0] / ul, up[1] / ul, up[2] / ul];
    let bow = (len * 0.2).min(2.0);
    let scale = |v: [f64; 3], k: f64| [v[0] * k, v[1] * k, v[2] * k];
    let bends = [
        scale(side, bow),
        scale(side, -bow),
        scale(up, bow),
        scale(up, -bow),
        scale(
            [side[0] + up[0], side[1] + up[1], side[2] + up[2]],
            bow * 0.7,
        ),
    ];
    let steps = 8.max((len * 3.0) as i32);
    let mut points = Vec::new();
    for d in 0..darts.max(0) {
        let bend = bends[d as usize % bends.len()];
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let k = 4.0 * t * (1.0 - t);
            let p = [
                from[0] + dir[0] * t + bend[0] * k,
                from[1] + dir[1] * t + bend[1] * k,
                from[2] + dir[2] * t + bend[2] * k,
            ];
            points.push((p, i % 3 == 0));
        }
    }
    points
}

// ---- Registration ----

/// The drow saves for creature study (`DrowSaves`) and their weaknesses (`Drow.register`).
pub fn register() {
    use crate::d20::label::Label;
    use crate::d20::saves::register_mob_save;
    use crate::d20::study::register_weakness;
    for kind in [WARRIOR, ELITE, PRIESTESS] {
        register_mob_save(
            kind,
            POISON_SAVE,
            Ability::Con,
            POISON_DC,
            false,
            POISON_EFFECT,
        );
    }
    register_mob_save(
        PRIESTESS,
        DREAD_SAVE,
        Ability::Wis,
        DREAD_DC,
        false,
        DREAD_EFFECT,
    );
    register_mob_save(
        MATRON,
        POISON_SAVE,
        Ability::Con,
        MATRON_POISON_DC,
        false,
        POISON_EFFECT,
    );
    matron::register_saves();
    for kind in [WARRIOR, MAGE, PRIESTESS, ELITE] {
        register_weakness(kind, Label::tr("study.dndclasses.weakness.drow_sunlight"));
    }
    register_weakness(
        PRIESTESS,
        Label::tr("study.dndclasses.weakness.drow_priestess"),
    );
    register_weakness(MATRON, Label::tr("study.dndclasses.weakness.drow_matron"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        for id in KINDS {
            assert!(Kind::of(id).is_some());
        }
        assert!(
            Kind::Warrior.has_crossbow()
                && Kind::Elite.has_crossbow()
                && !Kind::Mage.has_crossbow()
        );
        assert_eq!(Kind::Matron.poison_dc(), 14);
        assert_eq!(Kind::Priestess.poison_dc(), 13);
    }

    #[test]
    fn names() {
        let n = random_name();
        assert!(n.contains(' '));
        assert!(HOUSES.iter().any(|h| n.ends_with(h)));
    }

    #[test]
    fn front() {
        // Looking south (+z): something at +z is in front, at -z or straight off to the side isn't.
        assert!(in_front([0.0, 0.0, 1.0], [0.0; 3], [0.0, 0.0, 3.0]));
        assert!(!in_front([0.0, 0.0, 1.0], [0.0; 3], [0.0, 0.0, -3.0]));
        assert!(!in_front([0.0, 0.0, 1.0], [0.0; 3], [3.0, 0.0, 0.0]));
    }

    #[test]
    fn poison_stacks_expire() {
        let mut s = Vec::new();
        assert_eq!(push_stack(&mut s, 0), 1);
        assert_eq!(push_stack(&mut s, 100), 2);
        assert_eq!(push_stack(&mut s, 200), 3);
        let mut s = vec![0, 100];
        assert_eq!(push_stack(&mut s, 201), 2);
    }

    #[test]
    fn missiles_reach_the_target() {
        let path = missile_path([0.0; 3], [9.0, 0.0, 0.0], 3);
        // 27 steps per dart, both ends included.
        assert_eq!(path.len(), 3 * 28);
        let last = path[27].0;
        assert!((last[0] - 9.0).abs() < 1.0e-9 && last[1].abs() < 1.0e-9 && last[2].abs() < 1.0e-9);
        // The middle of the first dart bows off the line.
        assert!(path[13].0[2].abs() > 0.5);
    }
}
