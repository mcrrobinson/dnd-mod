//! The orcs of the Orc Strongholds, the Bloodtusk Horde (Java `OrcEntity`, `OrcHostility`, `OrcWarriorEntity`,
//! `OrcArcherEntity`, `OrcChampionEntity`, `OrcQuartermasterEntity`, `OrcWarChiefEntity`).
//!
//! Every orc has a skin variant, a name, a home spot it keeps near and the hold it belongs to. It fights
//! players Hostile with the horde on sight (16 blocks, 8 for Barbarians), anyone who strikes an orc (every orc
//! within 16 blocks joins in), and hobbits, dwarves, elves and villagers near home. Never goblins: the horde and
//! the goblins are allies, and neither hurts the other.
//!
//! The War Chief is the hold's boss ([`WAR_CHIEF_FIGHT`]): a Ground Slam round him every 8 s and a War Cry
//! (Strength I to every orc near) on dropping below half health.

use mod_api::{
    AttachmentCodec, AttachmentType, BossBarColor, BossBarOverlay, Compound, EntityPart, EntityRef,
    EquipmentSlot, GeneralEntityTickEvent, Goal, GoalContext, GoalFlags, GoalRegistrar, Hand,
    Holder, Identifier, ItemStack, LevelRandomHost, LivingIncomingDamageEvent, LivingRef,
    PlayerRef, ServerHost, Tag, Text,
};

use super::anger::{self, Anger, AngerOutcome};
use crate::core::{DndClass, DndRace};
use crate::entities::boss::{BossFight, Phase};
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains, placed};
use crate::faction::model::ReputationTier;

pub const WARRIOR: &str = "dndclasses:orc_warrior";
pub const ARCHER: &str = "dndclasses:orc_archer";
pub const CHAMPION: &str = "dndclasses:orc_champion";
pub const QUARTERMASTER: &str = "dndclasses:orc_quartermaster";
pub const WAR_CHIEF: &str = "dndclasses:orc_war_chief";
pub const KINDS: [&str; 5] = [WARRIOR, ARCHER, CHAMPION, QUARTERMASTER, WAR_CHIEF];

pub const VARIANTS: i32 = 6;
/// Orcs this close to a struck orc join the fight.
pub const RALLY_RANGE: f64 = 16.0;
/// Orcs go for the horde's enemies this close to home.
pub const HUNT_RANGE: i32 = 24;
/// Hold key for an orc that doesn't know its hold yet.
pub const NO_HOLD: i64 = i64::MIN;
pub const DEFAULT_HOME_RANGE: i32 = 16;

/// `OrcHostility`.
pub const SIGHT_RANGE: f64 = 16.0;
pub const BARBARIAN_RANGE: f64 = 8.0;
pub const PARTY_RANGE: f64 = 8.0;

/// `OrcArcherEntity`.
pub const ARCHER_RANGE: f64 = 16.0;
pub const POST_RANGE: i32 = 4;
const FIRING_SPOT_RADIUS: i32 = 3;
const SPOT_STEP: f64 = 0.3;
const SPOT_SLACK: f64 = 0.12;
/// `CrossbowItem.getPullTime` without Quick Charge.
const CROSSBOW_PULL: i32 = 25;
const BOLT_SPEED: f64 = 1.6;

/// `OrcWarChiefEntity`.
pub const SLAM_DAMAGE: f32 = 6.0;
pub const SLAM_RADIUS: f64 = 4.0;
pub const SLAM_COOLDOWN: i64 = 8 * 20;
pub const WAR_CRY_RANGE: f64 = 16.0;
pub const WAR_CRY_DURATION: i32 = 10 * 20;
pub const WAR_CHIEF_TAG: &str = "dndclasses.role.orc_war_chief";
pub const QUARTERMASTER_TAG: &str = "dndclasses.role.orc_quartermaster";

/// `OrcTrial.FLOOR`: a duellist yields at this health.
pub const DUEL_FLOOR: f32 = 3.0;

const FIRST_NAMES: &[&str] = &[
    "Dench", "Feng", "Gell", "Henk", "Holg", "Imsh", "Keth", "Krusk", "Mhurren", "Ront", "Shump",
    "Thokk", "Grukk", "Mazg", "Urzul", "Rogash", "Baggi", "Emen", "Engong", "Kansif", "Myev",
    "Neega", "Ovak", "Ownka", "Shautha", "Sutha", "Vola", "Volen", "Yevelda", "Brakka", "Gorza",
];
const EPITHETS: &[&str] = &[
    "Bloodtusk",
    "Skullsplitter",
    "Ironjaw",
    "Bonegnawer",
    "Redhand",
    "Gutripper",
    "Stonefist",
    "Ashmaw",
    "Wolfbane",
    "Blackscar",
    "Halfear",
    "Dustborn",
    "Gorefang",
    "Rockhide",
];

/// `OrcHostility.isHordeEnemy`: hobbits, mountain dwarves, elves and villagers (`MerchantEntity`).
pub const HORDE_ENEMIES: &[&str] = &[
    "dndclasses:hobbit",
    "dndclasses:innkeeper",
    "dndclasses:mountain_dwarf",
    "dndclasses:wood_elf",
    "dndclasses:elf_warden",
    "dndclasses:elf_speaker",
    "dndclasses:elf_fletcher",
    "minecraft:villager",
    "minecraft:wandering_trader",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Warrior,
    Archer,
    Champion,
    Quartermaster,
    WarChief,
}

impl Kind {
    pub fn of(kind: &str) -> Option<Kind> {
        Some(match kind {
            WARRIOR => Kind::Warrior,
            ARCHER => Kind::Archer,
            CHAMPION => Kind::Champion,
            QUARTERMASTER => Kind::Quartermaster,
            WAR_CHIEF => Kind::WarChief,
            _ => return None,
        })
    }

    /// The attack damage attribute the Java gave it (the template has none; added to the weapon's).
    fn base_damage(self) -> f32 {
        match self {
            Kind::Warrior | Kind::Quartermaster => 7.0,
            Kind::Archer => 3.0,
            Kind::Champion => 0.0,
            Kind::WarChief => 2.0,
        }
    }
}

/// What the mainhand adds to a blow (the vanilla axes' and the Orcish Greataxe's attack damage modifier).
pub fn weapon_bonus(item: &str) -> f32 {
    match item {
        "minecraft:wooden_axe" | "minecraft:golden_axe" => 6.0,
        "minecraft:stone_axe" | "minecraft:iron_axe" | "minecraft:diamond_axe" => 8.0,
        "minecraft:netherite_axe" => 9.0,
        crate::items::weapons::ORCISH_GREATAXE => 10.0,
        _ => 0.0,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Uncharged,
    Charging(i32),
    Charged(i32),
    Ready,
}

#[derive(Clone, Debug, Default)]
struct Orc {
    loaded: bool,
    kind: Kind,
    home: Option<([i32; 3], i32)>,
    hold: i64,
    anger: Anger,
    last_target: Option<u32>,
    /// Players who struck it since the last tick.
    struck_by: Vec<u32>,
    slam_ready_age: i64,
    duelist: Option<u128>,
    stage: Stage,
    /// Where a posted archer steps to shoot from.
    firing_spot: Option<[f64; 3]>,
}

static ORCS: Brains<Orc> = Brains::new();
/// Orcs and goblin warriors in loaded levels: the horde's allies (`OrcHostility.isAlly`), by id since the damage
/// hook can't read an attacker's kind.
static ALLIES: Brains<()> = Brains::new();

// ---- Saved state ----

#[derive(Clone, Debug, Default)]
struct Saved {
    initialised: bool,
    variant: i32,
    anger: Anger,
    duelist: Option<u128>,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "orc",
    default: Saved::default,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            c.insert("Init".into(), Tag::Byte(s.initialised as i8));
            c.insert("Variant".into(), Tag::Int(s.variant));
            s.anger.write(&mut c);
            if let Some(u) = s.duelist {
                c.insert(
                    "Duelist".into(),
                    Tag::IntArray(anger::uuid_ints(u).to_vec()),
                );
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
                anger: Anger::read(c),
                duelist: match c.get(&"Duelist".into()) {
                    Some(Tag::IntArray(v)) if v.len() == 4 => {
                        Some(anger::ints_uuid([v[0], v[1], v[2], v[3]]))
                    }
                    _ => None,
                },
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// The world package's `orc_home` attachment (`{pos, range, hold}`, Java `setHome` / `setHold`), written by the
/// stronghold's pieces; the orc keeps it as its home.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrcHome {
    pub pos: Option<[i32; 3]>,
    pub range: i32,
    pub hold: i64,
}

impl Default for OrcHome {
    fn default() -> Self {
        OrcHome {
            pos: None,
            range: DEFAULT_HOME_RANGE,
            hold: NO_HOLD,
        }
    }
}

pub static ORC_HOME: AttachmentType<OrcHome> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "orc_home",
    default: OrcHome::default,
    codec: Some(AttachmentCodec {
        encode: |h| {
            let mut c = Compound::new();
            if let Some(p) = h.pos {
                placed::put_pos(&mut c, "pos", p);
            }
            c.insert("range".into(), Tag::Int(h.range));
            c.insert("hold".into(), Tag::Long(h.hold));
            Ok(c)
        },
        decode: |c| {
            Ok(OrcHome {
                pos: placed::get_pos(c, "pos"),
                range: match c.get(&"range".into()) {
                    Some(Tag::Int(r)) => *r,
                    _ => DEFAULT_HOME_RANGE,
                },
                hold: match c.get(&"hold".into()) {
                    Some(Tag::Long(h)) => *h,
                    _ => NO_HOLD,
                },
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    let (a, d) = ORCS.read(me.id(), |o| (o.anger, o.duelist));
    saved.anger = a;
    saved.duelist = d;
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

// ---- Who's who ----

pub fn is_orc(id: u32) -> bool {
    id != 0 && ORCS.contains(id)
}

/// `OrcHostility.isAlly`: orcs and goblin warriors (and warlords).
pub fn is_ally(id: u32) -> bool {
    id != 0 && ALLIES.contains(id)
}

/// `entity_join_level` / `entity_leave_level` of any entity: keeps [`ALLIES`] and the orc table.
pub fn note_entity(id: u32, kind: &str, joined: bool) {
    let orc = Kind::of(kind);
    if orc.is_none() && !crate::entities::goblins::is_goblin(kind) {
        return;
    }
    if joined {
        ALLIES.with(id, |_| ());
        if let Some(k) = orc {
            ORCS.with(id, |o| {
                o.kind = k;
                o.hold = NO_HOLD;
                o.slam_ready_age = SLAM_COOLDOWN;
            });
        }
    } else {
        ALLIES.forget(id);
        ORCS.forget(id);
    }
}

fn kind_of(id: u32) -> Option<Kind> {
    ORCS.get(id).map(|o| o.kind)
}

// ---- Specs ----

fn goals() -> GoalList {
    vec![
        (0, spec::swim()),
        // TODO(horizon-api): `LongDoorInteractGoal` (priority 3) has no goal spec; orcs path round doors.
        (5, spec::wander_far(0.6)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        // `RevengeGoal(this, OrcEntity.class).setGroupRevenge()`: the other kinds are rallied in the tick.
        (1, spec::revenge(true)),
        // Who it may fight (`OrcHostility.attacksOnSight`) is checked in the tick.
        (2, spec::target_players(true)),
        (3, spec::target_species(HORDE_ENEMIES, 10, true, false)),
    ]
}

const KEEP: &[&str] = &["OrcMelee", "OrcCrossbow"];

macro_rules! orc_spec {
    ($id:expr, $xp:expr, [$($attr:expr),* $(,)?]) => {
        MobSpec {
            id: $id,
            attributes: &[$($attr),*],
            xp: $xp,
            goals,
            targets,
            keep: KEEP,
            on_join: Some(on_join),
            register: Some(|_r| {
                #[cfg(not(target_arch = "wasm32"))]
                _r.entity_part($id, OrcPart);
            }),
            on_hit: Some(on_hit),
            on_incoming: Some(on_incoming),
            ..MobSpec::BASE
        }
    };
}

// Attack damage lives in [`Kind::base_damage`]: the `wandering_trader` template has no attribute for it.
pub static WARRIOR_SPEC: MobSpec = orc_spec!(
    WARRIOR,
    8,
    [
        ("minecraft:max_health", 30.0),
        ("minecraft:armor", 4.0),
        ("minecraft:movement_speed", 0.28),
        ("minecraft:knockback_resistance", 0.2),
        ("minecraft:follow_range", 24.0),
    ]
);

pub static ARCHER_SPEC: MobSpec = orc_spec!(
    ARCHER,
    8,
    [
        ("minecraft:max_health", 22.0),
        ("minecraft:armor", 2.0),
        ("minecraft:movement_speed", 0.27),
        ("minecraft:follow_range", 24.0),
    ]
);

pub static CHAMPION_SPEC: MobSpec = orc_spec!(
    CHAMPION,
    0,
    [
        ("minecraft:max_health", 40.0),
        ("minecraft:armor", 6.0),
        ("minecraft:movement_speed", 0.3),
        ("minecraft:knockback_resistance", 0.4),
        ("minecraft:follow_range", 24.0),
    ]
);

pub static QUARTERMASTER_SPEC: MobSpec = orc_spec!(
    QUARTERMASTER,
    8,
    [
        ("minecraft:max_health", 30.0),
        ("minecraft:armor", 4.0),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:follow_range", 16.0),
    ]
);

pub static WAR_CHIEF_FIGHT: BossFight = BossFight {
    range: 48.0,
    music: Some("dndclasses:music.dragon_fight"),
    phases: &[Phase {
        below: 0.5,
        color: BossBarColor::Purple,
        on_enter: war_cry,
    }],
    ..BossFight::new(BossBarColor::Red, BossBarOverlay::Notched10)
};

pub static WAR_CHIEF_SPEC: MobSpec = MobSpec {
    on_death: Some(|host, e| WAR_CHIEF_FIGHT.on_death(host, e)),
    ..orc_spec!(
        WAR_CHIEF,
        60,
        [
            ("minecraft:max_health", 90.0),
            ("minecraft:armor", 8.0),
            ("minecraft:movement_speed", 0.3),
            ("minecraft:knockback_resistance", 0.8),
            ("minecraft:follow_range", 24.0),
        ]
    )
};

pub struct OrcPart;

#[mod_api::horizon_part]
impl EntityPart for OrcPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        // The fighting goal (priority 2): an axe, or for archers the crossbow (`initCombatGoals`).
        let mut melee = MeleeGoal::new("OrcMelee", 1.1, true);
        melee.can_fight = |id| kind_of(id) != Some(Kind::Archer);
        goals.add_goal(2, melee);
        goals.add_goal(2, CrossbowGoal);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if !c::is_alive(host, me) {
            return;
        }
        tick(host, me);
        if kind_of(me.id()) == Some(Kind::Quartermaster) {
            let age = me.tick_count(host).unwrap_or(0) as i64;
            super::merchant::tick(host, me, QUARTERMASTER, age);
        }
        if kind_of(me.id()) == Some(Kind::WarChief) {
            WAR_CHIEF_FIGHT.tick(host, me);
        }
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

/// A random "First Epithet" name (`OrcEntity.initialize`).
pub fn random_name() -> String {
    format!(
        "{} {}",
        FIRST_NAMES[c::rand_int(FIRST_NAMES.len() as i32) as usize],
        EPITHETS[c::rand_int(EPITHETS.len() as i32) as usize]
    )
}

fn on_join(host: &mut dyn ServerHost, me: EntityRef, _fresh: bool) {
    let Some(kind) = me.kind(host).and_then(|k| Kind::of(&k.id(host))) else {
        return;
    };
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    // Structure orcs arrive in the chunk's NBT, so the first join (not `fresh`) is the Java `initialize`.
    if !saved.initialised {
        saved.initialised = true;
        saved.variant = c::rand_int(VARIANTS);
        initialise(host, me, kind);
        let _ = SAVED.set(host, Holder::Entity(me.id()), saved.clone());
    }
    let mut home = ORC_HOME
        .get(host, Holder::Entity(me.id()))
        .unwrap_or_default();
    if home.pos.is_none() {
        // A home from the shared `home` attachment, else where it stands now.
        let shared = placed::home(host, me);
        home.pos = shared.pos.or_else(|| me.block_position(host));
        home.range = shared.range.unwrap_or(DEFAULT_HOME_RANGE);
        let _ = ORC_HOME.set(host, Holder::Entity(me.id()), home);
    }
    if let Some(p) = home.pos {
        placed::restrict(host, me, p, home.range);
    }
    if let Some(mob) = host.mob(me) {
        mob.set_persistence_required(host);
    }
    ORCS.with(me.id(), |o| {
        o.loaded = true;
        o.kind = kind;
        o.home = home.pos.map(|p| (p, home.range));
        o.hold = home.hold;
        o.anger = saved.anger;
        o.duelist = saved.duelist;
    });
}

fn initialise(host: &mut dyn ServerHost, me: EntityRef, kind: Kind) {
    let name = random_name();
    let named = |key: &str| Text::translate(key, vec![Text::literal(name.clone())]);
    let display = match kind {
        Kind::WarChief => named("entity.dndclasses.orc_war_chief.named"),
        Kind::Champion => named("entity.dndclasses.orc_champion.named"),
        Kind::Quartermaster => named("entity.dndclasses.orc_quartermaster.named"),
        _ => Text::literal(name.clone()),
    };
    let _ = me.set_custom_name(host, Some(display));
    // TODO(horizon-api): no `setEquipmentDropChance`: the template's default chances apply (Java 0% for the
    // chief, champion and quartermaster, 5% for warriors, 8% for an archer's crossbow).
    match kind {
        Kind::Warrior => {
            let axe = if c::rand_int(2) == 0 {
                "minecraft:iron_axe"
            } else {
                "minecraft:stone_axe"
            };
            equip(host, me, EquipmentSlot::MainHand, axe);
            if c::rand_f32() < 0.4 {
                equip(host, me, EquipmentSlot::Head, "minecraft:iron_helmet");
            }
        }
        Kind::Archer => equip(host, me, EquipmentSlot::MainHand, "minecraft:crossbow"),
        Kind::Champion => {
            equip(host, me, EquipmentSlot::MainHand, "minecraft:iron_axe");
            equip(host, me, EquipmentSlot::Head, "minecraft:iron_helmet");
        }
        Kind::Quartermaster => {
            me.add_tag(host, QUARTERMASTER_TAG);
            equip(host, me, EquipmentSlot::MainHand, "minecraft:iron_ingot");
        }
        Kind::WarChief => {
            me.add_tag(host, WAR_CHIEF_TAG);
            equip(
                host,
                me,
                EquipmentSlot::MainHand,
                crate::items::weapons::ORCISH_GREATAXE,
            );
            equip(host, me, EquipmentSlot::Head, "minecraft:golden_helmet");
        }
    }
}

// ---- Damage ----

/// No friendly fire between the horde and its goblin allies.
fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    if e.entity > 0
        && is_orc(e.entity as u32)
        && e.source.causing > 0
        && is_ally(e.source.causing as u32)
    {
        e.cancelled = true;
    }
}

fn on_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && is_orc(hit.victim) {
        ORCS.with(hit.victim, |o| o.struck_by.push(hit.attacker));
    }
}

// ---- Hostility (`OrcHostility`) ----

fn is_dueling(player: u128) -> bool {
    super::orc_trial::is_dueling(player)
}

fn is_peaceful(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    me.level(host)
        .and_then(|l| l.difficulty(host))
        .is_some_and(|d| d == "peaceful")
}

fn is_barbarian(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::classes::common::class_of(host, player.uuid()) == DndClass::Barbarian
}

/// `OrcHostility.tolerated`: Unfriendly or better with the horde, Blood-Sworn at this hold, or near a Blood-Sworn
/// party member.
pub fn tolerated(host: &mut dyn ServerHost, orc: EntityRef, player: PlayerRef) -> bool {
    if crate::faction::effects::tier_with_entity(host, player.uuid(), orc)
        != ReputationTier::Hostile
    {
        return true;
    }
    let hold = ORCS.read(orc.id(), |o| o.hold);
    if hold == NO_HOLD {
        return false;
    }
    if super::orc_trial::is_sworn(host, hold, player.uuid()) {
        return true;
    }
    crate::systems::party::nearby_members(host, player, PARTY_RANGE)
        .into_iter()
        .any(|m| super::orc_trial::is_sworn(host, hold, m.uuid()))
}

/// `OrcHostility.attacksOnSight`.
pub fn attacks_on_sight(host: &mut dyn ServerHost, orc: EntityRef, player: PlayerRef) -> bool {
    if c::is_untouchable_player(host, player.entity()) || is_peaceful(host, orc) {
        return false;
    }
    let kind = kind_of(orc.id()).unwrap_or_default();
    if kind == Kind::Champion {
        return ORCS.read(orc.id(), |o| o.duelist == Some(player.uuid()));
    }
    if kind == Kind::Quartermaster || is_dueling(player.uuid()) || tolerated(host, orc, player) {
        return false;
    }
    let range = if is_barbarian(host, player) {
        BARBARIAN_RANGE
    } else {
        SIGHT_RANGE
    };
    c::dist_sq(c::pos(host, orc), c::pos(host, player.entity())) <= range * range
}

fn struck_by(host: &mut dyn ServerHost, orc: EntityRef, player: PlayerRef) -> bool {
    LivingRef::new(orc)
        .last_attacker(host)
        .is_some_and(|a| a.id() == player.entity().id())
}

/// `OrcHostility.mayFight`; `engaged` when the orc is already fighting the player.
pub fn may_fight(
    host: &mut dyn ServerHost,
    orc: EntityRef,
    player: PlayerRef,
    engaged: bool,
) -> bool {
    let (kind, anger, duelist) = ORCS.read(orc.id(), |o| (o.kind, o.anger, o.duelist));
    let wronged = struck_by(host, orc, player) || anger.at(player.uuid());
    if kind == Kind::Champion {
        return duelist == Some(player.uuid()) || duelist.is_none() && wronged;
    }
    if is_dueling(player.uuid()) {
        return false;
    }
    if wronged {
        return true;
    }
    if engaged
        && !c::is_untouchable_player(host, player.entity())
        && kind != Kind::Quartermaster
        && !is_peaceful(host, orc)
    {
        return !tolerated(host, orc, player);
    }
    attacks_on_sight(host, orc, player)
}

/// `OrcEntity.mayTarget`.
fn may_target(host: &mut dyn ServerHost, orc: EntityRef, target: EntityRef, engaged: bool) -> bool {
    match c::as_player(host, target) {
        Some(player) => may_fight(host, orc, player, engaged),
        None => !is_ally(target.id()),
    }
}

fn near_home(host: &mut dyn ServerHost, orc: EntityRef, e: EntityRef) -> bool {
    let Some((home, _)) = ORCS.read(orc.id(), |o| o.home) else {
        return true;
    };
    let p = e.block_position(host).unwrap_or(home);
    let d = [
        (p[0] - home[0]) as f64,
        (p[1] - home[1]) as f64,
        (p[2] - home[2]) as f64,
    ];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < (HUNT_RANGE * HUNT_RANGE) as f64
}

fn sound_pitch(kind: Kind) -> f32 {
    let base = 1.0 + (c::rand_f32() - c::rand_f32()) * 0.2;
    base * if kind == Kind::WarChief {
        0.8 * 0.85
    } else {
        0.8
    }
}

/// `OrcEntity.provoke`: turns on `player`, with a piglin brute's angry shout if it wasn't angry at them already.
pub fn provoke(host: &mut dyn ServerHost, orc: EntityRef, player: PlayerRef) {
    let Some(kind) = kind_of(orc.id()) else {
        return;
    };
    if is_dueling(player.uuid()) && kind != Kind::Champion {
        return;
    }
    let mut a = ORCS.read(orc.id(), |o| o.anger);
    if anger::provoke(host, orc, &mut a, player) {
        c::sound(
            host,
            orc,
            "minecraft:entity.piglin_brute.angry",
            1.0,
            sound_pitch(kind),
        );
    }
    ORCS.with(orc.id(), |o| o.anger = a);
    save(host, orc);
}

/// `SettlementGrudges.forgive` for an orc: drops its grudge against `player`. True if it held one.
pub fn forgive(host: &mut dyn ServerHost, orc: EntityRef, player: u128) -> bool {
    let a = ORCS.read(orc.id(), |o| o.anger);
    let targeting = host
        .mob(orc)
        .and_then(|m| m.target(host))
        .and_then(|t| t.entity().known_uuid(host))
        == Some(player);
    if !a.at(player) && !targeting {
        return false;
    }
    let mut a = a;
    anger::stop(host, orc, &mut a);
    ORCS.with(orc.id(), |o| o.anger = a);
    save(host, orc);
    true
}

/// `OrcEntity.rally`: every orc near `orc` but the Champion turns on `player`, who struck it.
fn rally(host: &mut dyn ServerHost, orc: EntityRef, player: PlayerRef) {
    let Some(bp) = orc.block_position(host) else {
        return;
    };
    let min = [
        bp[0] as f64 - RALLY_RANGE,
        bp[1] as f64 - RALLY_RANGE,
        bp[2] as f64 - RALLY_RANGE,
    ];
    let max = [
        bp[0] as f64 + 1.0 + RALLY_RANGE,
        bp[1] as f64 + 1.0 + RALLY_RANGE,
        bp[2] as f64 + 1.0 + RALLY_RANGE,
    ];
    for other in c::living_in(host, orc, min, max) {
        if other.id() != orc.id()
            && is_orc(other.id())
            && kind_of(other.id()) != Some(Kind::Champion)
            && c::is_alive(host, other)
        {
            provoke(host, other, player);
        }
    }
}

// ---- The tick (`mobTick`) ----

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !ORCS.read(me.id(), |o| o.loaded) {
        on_join(host, me, false);
    }
    let kind = kind_of(me.id()).unwrap_or_default();
    let age = me.tick_count(host).unwrap_or(0) as i64;

    // Struck by a player: provoke and rally (`OrcEntity.damage`).
    let struck = ORCS.with(me.id(), |o| std::mem::take(&mut o.struck_by));
    for attacker in struck {
        let Some(player) = host.entity(attacker).and_then(|a| c::as_player(host, a)) else {
            continue;
        };
        let duel_blow =
            kind == Kind::Champion && ORCS.read(me.id(), |o| o.duelist == Some(player.uuid()));
        if !c::is_untouchable_player(host, player.entity()) && !duel_blow {
            provoke(host, me, player);
            rally(host, me, player);
        }
    }

    // The grudge (`tickAngerLogic(world, true)`).
    let mut a = ORCS.read(me.id(), |o| o.anger);
    let before = a;
    if anger::tick(host, me, &mut a) == AngerOutcome::Stopped
        && let Some(mob) = host.mob(me)
    {
        mob.set_target(host, None);
    }
    ORCS.with(me.id(), |o| o.anger = a);
    if a.angry_at != before.angry_at || (a.time == 0) != (before.time == 0) {
        save(host, me);
    }

    // Who it may fight: the Java `setTarget` override for a new target, and a stand-down check every second.
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    let last = ORCS.with(me.id(), |o| {
        std::mem::replace(&mut o.last_target, target.map(|t| t.id()))
    });
    if let Some(t) = target {
        let new = last != Some(t.id());
        let mut keep = true;
        if new || age % 20 == 0 {
            keep = may_target(host, me, t, !new);
        }
        if keep && new && c::as_player(host, t).is_none() {
            let horde_enemy = t
                .kind(host)
                .is_some_and(|k| HORDE_ENEMIES.contains(&k.id(host).as_str()));
            keep = !horde_enemy || near_home(host, me, t);
        }
        if !keep {
            if let Some(mob) = host.mob(me) {
                mob.set_target(host, None);
            }
            ORCS.with(me.id(), |o| o.last_target = None);
        }
    }

    // The axe blow the melee goal queued.
    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        strike(host, me, kind, victim);
    }

    match kind {
        Kind::Archer => archer_tick(host, me),
        Kind::WarChief => chief_tick(host, me, age),
        Kind::Champion => {
            // A Champion whose duel is gone (no duel survives a restart) climbs back out of the pit.
            if age % 20 == 0
                && ORCS.read(me.id(), |o| o.duelist.is_some())
                && !super::orc_trial::is_champion(me.id())
            {
                me.discard(host);
            }
        }
        _ => {}
    }
}

fn mainhand_id(host: &mut dyn ServerHost, me: EntityRef) -> String {
    LivingRef::new(me)
        .equipment(host, EquipmentSlot::MainHand)
        .map(|s| crate::items::stack::item_id(host, &s))
        .unwrap_or_default()
}

/// `Mob.tryAttack` with the Java attack damage (base attribute plus the weapon's modifier).
fn strike(host: &mut dyn ServerHost, me: EntityRef, kind: Kind, victim: EntityRef) {
    let damage = kind.base_damage() + weapon_bonus(&mainhand_id(host, me));
    LivingRef::new(me).swing(host, Hand::Main, false);
    let _ = victim.hurt(host, "minecraft:mob_attack", damage, Some(me), Some(me));
}

// ---- The War Chief ----

fn chief_tick(host: &mut dyn ServerHost, me: EntityRef, age: i64) {
    let Some(target) = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
    else {
        return;
    };
    if c::is_alive(host, target)
        && age >= ORCS.read(me.id(), |o| o.slam_ready_age)
        && c::dist_sq(c::pos(host, me), c::pos(host, target)) <= SLAM_RADIUS * SLAM_RADIUS
    {
        slam(host, me, age);
    }
}

fn slam_hits(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef) -> bool {
    if is_ally(e.id()) {
        return false;
    }
    match c::as_player(host, e) {
        Some(p) => !p.is_creative(host).unwrap_or(false) && may_fight(host, me, p, true),
        None => true,
    }
}

/// Ground Slam: everything he'd fight within [`SLAM_RADIUS`] takes [`SLAM_DAMAGE`] and is thrown back.
pub fn slam(host: &mut dyn ServerHost, me: EntityRef, age: i64) {
    ORCS.with(me.id(), |o| o.slam_ready_age = age + SLAM_COOLDOWN);
    LivingRef::new(me).swing(host, Hand::Main, false);
    let Some(bp) = me.block_position(host) else {
        return;
    };
    let at = c::pos(host, me);
    let min = [
        bp[0] as f64 - SLAM_RADIUS,
        bp[1] as f64 - SLAM_RADIUS,
        bp[2] as f64 - SLAM_RADIUS,
    ];
    let max = [
        bp[0] as f64 + 1.0 + SLAM_RADIUS,
        bp[1] as f64 + 1.0 + SLAM_RADIUS,
        bp[2] as f64 + 1.0 + SLAM_RADIUS,
    ];
    let mut hit = Vec::new();
    for e in c::living_in(host, me, min, max) {
        if e.id() != me.id()
            && c::is_alive(host, e)
            && c::dist_sq(at, c::pos(host, e)) <= SLAM_RADIUS * SLAM_RADIUS
            && slam_hits(host, me, e)
        {
            hit.push(e);
        }
    }
    for &victim in &hit {
        if victim.hurt(
            host,
            "minecraft:mob_attack",
            SLAM_DAMAGE,
            Some(me),
            Some(me),
        ) == Some(true)
        {
            let p = c::pos(host, victim);
            let (mut x, mut z) = (p[0] - at[0], p[2] - at[2]);
            if x * x + z * z < 1.0e-4 {
                (x, z) = (1.0, 0.0);
            }
            let len = (x * x + z * z).sqrt();
            c::knockback(host, victim, 1.5, -x / len, -z / len);
            c::add_velocity(host, victim, [0.0, 0.4, 0.0]);
        }
    }
    c::particles(
        host,
        me,
        "minecraft:explosion",
        [at[0], at[1] + 0.2, at[2]],
        6,
        [1.5, 0.1, 1.5],
        0.0,
    );
    c::particles(
        host,
        me,
        "minecraft:campfire_cosy_smoke",
        [at[0], at[1] + 0.1, at[2]],
        12,
        [2.0, 0.1, 2.0],
        0.01,
    );
    c::sound(host, me, "minecraft:entity.ravager.stunned", 1.5, 0.7);
    c::log_action(
        host,
        me,
        &format!("slam ({} hit for {SLAM_DAMAGE})", hit.len()),
        None,
    );
}

/// War Cry: Strength I for 10 s to every orc within 16 blocks, himself included.
fn war_cry(host: &mut dyn ServerHost, me: EntityRef) {
    let (min, max) = c::box_grown(host, me, WAR_CRY_RANGE);
    let orcs: Vec<EntityRef> = c::living_in(host, me, min, max)
        .into_iter()
        .filter(|e| is_orc(e.id()))
        .collect();
    for &orc in &orcs {
        if c::is_alive(host, orc) {
            c::effect(
                host,
                orc,
                "minecraft:strength",
                WAR_CRY_DURATION,
                0,
                false,
                true,
            );
        }
    }
    c::sound(host, me, "minecraft:entity.ravager.roar", 2.0, 0.8);
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.9);
    c::particles(
        host,
        me,
        "minecraft:angry_villager",
        [p[0], y, p[2]],
        8,
        [0.6, 0.4, 0.6],
        0.0,
    );
    c::log_action(host, me, &format!("war cry ({} orcs)", orcs.len()), None);
}

// ---- The archer ----

/// Claims movement and looking while the archer has a target and a crossbow; the part's tick does the rest
/// (`OrcArcherEntity.CrossbowGoal`, which needs the world to find a firing spot and shoot).
struct CrossbowGoal;

impl Goal for CrossbowGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "OrcCrossbow"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        kind_of(mob.entity().id()) == Some(Kind::Archer)
            && mob
                .target(host)
                .is_some_and(|t| t.health(host).is_some_and(|h| h > 0.0))
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        ORCS.with(cx.mob().entity().id(), |o| o.stage = Stage::Uncharged);
    }
}

fn is_posted(me: u32) -> bool {
    ORCS.read(me, |o| o.home.is_some_and(|(_, r)| r <= POST_RANGE))
}

fn archer_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let Some(target) = mob
        .target(host)
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t))
    else {
        return;
    };
    if mainhand_id(host, me) != "minecraft:crossbow" {
        return;
    }
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);
    let distance = c::dist_sq(c::pos(host, me), c::pos(host, target));
    let in_range = sees && distance <= ARCHER_RANGE * ARCHER_RANGE;
    let mut spot = None;
    if in_range {
        mob.stop(host);
    } else if is_posted(me.id()) {
        spot = firing_spot(host, me, target);
        match spot {
            Some(s) => step_to(host, me, s),
            None => {
                mob.stop(host);
            }
        }
    } else {
        let tp = c::pos(host, target);
        mob.move_to(host, tp, 1.0);
    }
    if let Some(eye) = target.eye_position(host) {
        mob.look_at(host, eye);
    }
    let stage = ORCS.read(me.id(), |o| o.stage);
    let next = match stage {
        Stage::Uncharged if in_range || spot.is_some() => Stage::Charging(0),
        Stage::Uncharged => Stage::Uncharged,
        Stage::Charging(t) if t + 1 >= CROSSBOW_PULL => {
            c::sound(host, me, "minecraft:item.crossbow.loading_end", 1.0, 1.0);
            Stage::Charged(15 + c::rand_int(20))
        }
        Stage::Charging(t) => Stage::Charging(t + 1),
        Stage::Charged(h) if h <= 1 => Stage::Ready,
        Stage::Charged(h) => Stage::Charged(h - 1),
        Stage::Ready if in_range => {
            shoot(host, me, target);
            Stage::Uncharged
        }
        Stage::Ready => Stage::Ready,
    };
    ORCS.with(me.id(), |o| o.stage = next);
}

/// `CrossbowUser.shoot` at 1.6: an arrow (orcs carry plenty) aimed a little above the target's body.
fn shoot(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let Some(dimension) = me.level(host).and_then(|l| l.dimension().id(host)) else {
        return;
    };
    let p = c::pos(host, me);
    let from = [p[0], c::eye_y(host, me) - 0.1, p[2]];
    let t = c::pos(host, target);
    let ty = c::body_y(host, target, 1.0 / 3.0);
    let (dx, dz) = (t[0] - from[0], t[2] - from[2]);
    let horizontal = (dx * dx + dz * dz).sqrt();
    let dy = ty - from[1] + horizontal * 0.2;
    let difficulty = match me.level(host).and_then(|l| l.difficulty(host)) {
        Some("easy") => 1.0,
        Some("normal") => 2.0,
        Some("hard") => 3.0,
        _ => 0.0,
    };
    let divergence = 14.0 - difficulty * 4.0;
    let len = (dx * dx + dy * dy + dz * dz).sqrt().max(1.0e-9);
    let motion: Vec<Tag> = [dx, dy, dz]
        .iter()
        .map(|d| Tag::Double(((d / len + gaussian() * 0.0075 * divergence) * BOLT_SPEED).to_bits()))
        .collect();
    let mut nbt = Compound::new();
    nbt.insert("Motion".into(), Tag::List(motion));
    nbt.insert("pickup".into(), Tag::Byte(0));
    nbt.insert("ShotFromCrossbow".into(), Tag::Byte(1));
    if let Some(id) = host.summon(&dimension, "minecraft:arrow", from, nbt)
        && let Some(arrow) = host.entity(id).and_then(|e| host.projectile(e))
    {
        arrow.set_owner(host, Some(me));
    }
    c::sound(
        host,
        me,
        "minecraft:item.crossbow.shoot",
        1.0,
        1.0 / (c::rand_f32() * 0.5 + 1.0) + 0.2,
    );
}

fn gaussian() -> f64 {
    let u1 = (c::rand_f32() as f64).max(1.0e-7);
    let u2 = c::rand_f32() as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

fn can_stand_at(host: &mut dyn ServerHost, level: mod_api::LevelRef, p: [i32; 3]) -> bool {
    let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
    // A full top face below (approximated by a solid sliver at its top), nothing in the feet or head blocks.
    level
        .has_collisions(
            host,
            [x + 0.05, y - 0.05, z + 0.05, x + 0.95, y - 0.01, z + 0.95],
        )
        .unwrap_or(false)
        && !level
            .has_collisions(host, [x + 0.01, y, z + 0.01, x + 0.99, y + 1.99, z + 0.99])
            .unwrap_or(true)
}

fn clear_around(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    from: [f64; 3],
    eyes: [f64; 3],
) -> bool {
    let offsets = [
        [0.0, 0.0],
        [SPOT_SLACK, 0.0],
        [-SPOT_SLACK, 0.0],
        [0.0, SPOT_SLACK],
        [0.0, -SPOT_SLACK],
    ];
    offsets.iter().all(|o| {
        let start = [from[0] + o[0], from[1], from[2] + o[1]];
        level
            .clip(
                host,
                start,
                eyes,
                mod_api::ClipBlock::Collider,
                mod_api::ClipFluid::None,
            )
            .is_none_or(|hit| hit.miss)
    })
}

/// For a posted archer: the nearest point within [`FIRING_SPOT_RADIUS`] blocks of its post, on the post's level,
/// where it could stand and see `target` within [`ARCHER_RANGE`] blocks.
fn firing_spot(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) -> Option<[f64; 3]> {
    let (home, _) = ORCS.read(me.id(), |o| o.home)?;
    let level = me.level(host)?;
    let eyes = target.eye_position(host)?;
    let reach = ARCHER_RANGE + FIRING_SPOT_RADIUS as f64 + 1.0;
    let bottom = [home[0] as f64 + 0.5, home[1] as f64, home[2] as f64 + 0.5];
    if c::dist_sq(bottom, eyes) > reach * reach {
        ORCS.with(me.id(), |o| o.firing_spot = None);
        return None;
    }
    let at = c::pos(host, me);
    let eye_height = c::eye_y(host, me) - at[1];
    let mut best = None;
    let mut best_distance = f64::MAX;
    for dx in -FIRING_SPOT_RADIUS..=FIRING_SPOT_RADIUS {
        for dz in -FIRING_SPOT_RADIUS..=FIRING_SPOT_RADIUS {
            let block = [home[0] + dx, home[1], home[2] + dz];
            if !can_stand_at(host, level, block) {
                continue;
            }
            for ox in -1..=1 {
                for oz in -1..=1 {
                    let feet = [
                        block[0] as f64 + 0.5 + ox as f64 * SPOT_STEP,
                        block[1] as f64,
                        block[2] as f64 + 0.5 + oz as f64 * SPOT_STEP,
                    ];
                    let distance = c::dist_sq(at, feet);
                    if distance >= best_distance {
                        continue;
                    }
                    let from = [feet[0], feet[1] + eye_height, feet[2]];
                    if c::dist_sq(from, eyes) <= ARCHER_RANGE * ARCHER_RANGE
                        && clear_around(host, level, from, eyes)
                    {
                        best = Some(feet);
                        best_distance = distance;
                    }
                }
            }
        }
    }
    ORCS.with(me.id(), |o| o.firing_spot = best);
    best
}

/// Walks to `spot`: by path while it's more than a block and a half away, then straight at it, slowing near it.
fn step_to(host: &mut dyn ServerHost, me: EntityRef, spot: [f64; 3]) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let p = c::pos(host, me);
    let (dx, dz) = (spot[0] - p[0], spot[2] - p[2]);
    let distance = (dx * dx + dz * dz).sqrt();
    if distance > 1.5 {
        mob.move_to(host, spot, 1.0);
    } else {
        mob.stop(host);
        if distance > 0.05 {
            let _ = mob.set_wanted_position(host, spot, (distance * 1.5).clamp(0.15, 0.8));
        }
    }
}

// ---- The Quartermaster ----

/// `OrcQuartermasterEntity.servesPlayer`: a Half-Orc, or Blood-Sworn at his hold.
pub fn serves(host: &mut dyn ServerHost, quartermaster: EntityRef, player: PlayerRef) -> bool {
    if crate::systems::lifecycle::active_race_of(host, player) == DndRace::HalfOrc {
        return true;
    }
    let hold = ORCS.read(quartermaster.id(), |o| o.hold);
    super::orc_trial::is_sworn(host, hold, player.uuid())
}

/// The Trial of Strength's Champion: its home is the pit (`setHome(middle, radius)`), its hold the pit's, and it
/// fights only `duelist` (`setDuelist`).
pub fn enter_duel(
    host: &mut dyn ServerHost,
    champion: EntityRef,
    duelist: u128,
    middle: [i32; 3],
    radius: i32,
    hold: i64,
) {
    let home = OrcHome {
        pos: Some(middle),
        range: radius,
        hold,
    };
    let _ = ORC_HOME.set(host, Holder::Entity(champion.id()), home);
    placed::restrict(host, champion, middle, radius);
    ORCS.with(champion.id(), |o| {
        o.home = Some((middle, radius));
        o.hold = hold;
        o.duelist = Some(duelist);
    });
    save(host, champion);
}

/// The duel is over (`setDuelist(null)`).
pub fn leave_duel(host: &mut dyn ServerHost, champion: EntityRef) {
    ORCS.with(champion.id(), |o| o.duelist = None);
    save(host, champion);
}

/// Right-click on an orc. The `wandering_trader` template would open its own trades, so the click is consumed;
/// the Quartermaster's goes to `merchant::interact` (`NpcMerchant.interact`: he refuses players he won't serve,
/// and sets his offers for the rest).
pub fn interact(
    host: &mut dyn ServerHost,
    orc: EntityRef,
    player: PlayerRef,
    hand: mod_api::Hand,
    held: Option<&mod_api::ItemStack>,
) -> Option<mod_api::InteractionResult> {
    if kind_of(orc.id()) != Some(Kind::Quartermaster) {
        return Some(mod_api::InteractionResult::Consume);
    }
    super::merchant::interact(host, orc, player, QUARTERMASTER, hand, held)
}

pub fn clear() {
    ORCS.clear();
    ALLIES.clear();
    super::orc_trial::clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        for k in KINDS {
            assert!(Kind::of(k).is_some());
        }
        assert_eq!(Kind::of("dndclasses:goblin_warrior"), None);
    }

    #[test]
    fn blows() {
        // "7 damage plus its stone or iron axe"; the War Chief's 2 + the Greataxe's 10 = 12.
        assert_eq!(
            Kind::Warrior.base_damage() + weapon_bonus("minecraft:iron_axe"),
            15.0
        );
        assert_eq!(
            Kind::WarChief.base_damage() + weapon_bonus(crate::items::weapons::ORCISH_GREATAXE),
            12.0
        );
        assert_eq!(
            Kind::Champion.base_damage() + weapon_bonus("minecraft:iron_axe"),
            8.0
        );
        assert_eq!(
            Kind::Quartermaster.base_damage() + weapon_bonus("minecraft:iron_ingot"),
            7.0
        );
    }

    #[test]
    fn names() {
        let n = random_name();
        let mut parts = n.split(' ');
        assert!(FIRST_NAMES.contains(&parts.next().unwrap()));
        assert!(EPITHETS.contains(&parts.next().unwrap()));
    }
}
