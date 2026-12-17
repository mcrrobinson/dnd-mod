//! The flying dragons (Java `FlyingDragonEntity`, `WyvernEntity`, `EmberWyvernEntity`, `BoneWyvernEntity`,
//! `LairDragonEntity`, `LightningChaserEntity`, `FrostDrakeEntity`, `DragonAttackGoal`, `DragonFlyRandomlyGoal`,
//! `TamedDragons`, `DragonSaves`, `LairRespawns`), the River Pikehorn ([`pikehorn`]) and the Ancient Red Dragon
//! ([`ancient`]).
//!
//! - **Flight**: the `wolf` template walks; a dragon flies by steering its own velocity with gravity off towards a
//!   spot ([`fly_to`]), and glides down (falls at 60%) when it has nowhere to fly. It takes off now and then to
//!   wander, keeps near its lair, and lands again.
//! - **Attacks** (`DragonAttackGoal`): bites inside its bite range, breathes ([`breath`]) further out; a lair
//!   dragon calls its storm (lightning or hail) in turn with the breath, and instead of it out of the breath's
//!   reach.
//! - **Boss bar** while wild (not the Ember or Bone Wyvern), with the dragon fight music.
//!
//! The Java gave each dragon extra hit shapes over its wings, neck and tail (`DragonPart`, `DragonPartLayout`);
//! Horizon has no multipart hit shapes, so only the declared box can be hit (GAPS.md).

pub mod ancient;
pub mod breath;
mod lair_actions;
pub mod lair_guards;
pub mod pikehorn;

use mod_api::{
    AttachmentCodec, AttachmentType, BossBarColor, BossBarOverlay, Compound, EntityPart, EntityRef,
    GeneralEntityTickEvent, Goal, GoalContext, GoalFlags, GoalRegistrar, Holder, LevelRandomHost,
    LevelRef, LivingIncomingDamageEvent, LivingRef, ServerHost,
};

use crate::core::nbt;
use crate::entities::boss::BossFight;
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains, placed};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use breath::{Element, Spec};

pub const WYVERN: &str = "dndclasses:wyvern";
pub const EMBER_WYVERN: &str = "dndclasses:ember_wyvern";
pub const BONE_WYVERN: &str = "dndclasses:bone_wyvern";
pub const LIGHTNING_CHASER: &str = "dndclasses:lightning_chaser";
pub const FROST_DRAKE: &str = "dndclasses:frost_drake";
pub const ANCIENT_RED_DRAGON: &str = "dndclasses:ancient_red_dragon";

/// `WyvernEntity.BREATH_SAVE_DC` (Wyvern, Ember and Bone Wyvern) and `LairDragonEntity.BREATH_SAVE_DC`.
pub const WYVERN_BREATH_DC: i32 = 12;
pub const LAIR_BREATH_DC: i32 = 14;
/// `DragonSaves.STORM_DC` / `STORM_WINDOW`.
pub const STORM_DC: i32 = 14;
pub const STORM_WINDOW: i64 = 40;
/// `LairDragonEntity.STORM_SPREAD`: the extra strikes land 1.5 blocks plus up to this from the target.
pub const STORM_SPREAD: f64 = 3.0;
/// `LightningChaserEntity`: 5 damage within 3 blocks (and 6 above), 8 s alight; half on a DEX save.
pub const STRIKE_DAMAGE: f32 = 5.0;
pub const STRIKE_RADIUS: f64 = 3.0;
pub const STRIKE_BURN_SECONDS: i32 = 8;
/// `FrostDrakeEntity`: 5 damage within 3 blocks (and 3 above) and Freeze for 2 s; half and no Freeze on a save.
pub const HAIL_DAMAGE: f32 = 5.0;
pub const HAIL_RADIUS: f64 = 3.0;
pub const HAIL_FREEZE_TICKS: i32 = 40;
/// `FrostDrakeEntity.FIRE_WEAKNESS`.
pub const FIRE_WEAKNESS: f32 = 1.5;
/// `BoneWyvernEntity`: the model's size against the Wyvern's, and its bite's Wither.
pub const BONE_SCALE: f32 = 0.35;
pub const BITE_WITHER_TICKS: i32 = 60;
/// `DragonFlyRandomlyGoal.LAIR_RANGE`.
pub const LAIR_RANGE: f64 = 24.0;
/// `DragonAttackGoal.maxAttackDistance`: 22 blocks, squared.
const MAX_ATTACK_DISTANCE_SQ: f64 = 512.0;
/// `LairRespawns.RESPAWN_COOLDOWN`: three in-game days.
pub const RESPAWN_COOLDOWN: i64 = 3 * 24000;
/// Flight: blocks per tick at flying speed 1 (`FlightMoveControl` on a 0.91 air drag), and how fast the velocity
/// turns towards where it wants to go.
const FLIGHT_FACTOR: f64 = 0.5;
const STEER: f64 = 0.2;
/// Gives up on a flight spot it couldn't reach in this many ticks.
const FLIGHT_TIMEOUT: i32 = 200;

const LIGHTNING_STORM: &str = "save.dndclasses.lightning_storm";
const HAILSTORM: &str = "save.dndclasses.hailstorm";
const LIGHTNING_STORM_EFFECT: &str = "save.dndclasses.effect.lightning_storm";
const HAILSTORM_EFFECT: &str = "save.dndclasses.effect.hailstorm";

/// The kinds that share the flying dragon's flight, attacks and boss bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wyvern,
    Ember,
    Bone,
    Chaser,
    Frost,
    Ancient,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Wyvern,
        Kind::Ember,
        Kind::Bone,
        Kind::Chaser,
        Kind::Frost,
        Kind::Ancient,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Kind::Wyvern => WYVERN,
            Kind::Ember => EMBER_WYVERN,
            Kind::Bone => BONE_WYVERN,
            Kind::Chaser => LIGHTNING_CHASER,
            Kind::Frost => FROST_DRAKE,
            Kind::Ancient => ANCIENT_RED_DRAGON,
        }
    }

    pub fn of(id: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == id)
    }

    /// The breath (`createBreath`, `getBreathRange`, `getBreathDamage`, `getBreathSaveDc`).
    pub fn breath(self) -> Spec {
        match self {
            Kind::Wyvern | Kind::Ember => Spec::fire(12.0, 4.0, WYVERN_BREATH_DC, [3.4, 2.0]),
            Kind::Bone => Spec::fire(8.0, 3.0, WYVERN_BREATH_DC, [1.2, 0.7]),
            Kind::Chaser => Spec::fire(12.0, 4.0, LAIR_BREATH_DC, [4.0, 1.9]),
            Kind::Frost => Spec {
                element: Element::Frost,
                ..Spec::fire(12.0, 4.0, LAIR_BREATH_DC, [4.0, 1.9])
            },
            Kind::Ancient => ancient::BREATH,
        }
    }

    /// `getMeleeCooldown`.
    pub fn melee_cooldown(self) -> i32 {
        match self {
            Kind::Ember => 10,
            Kind::Ancient => ancient::BITE_COOLDOWN,
            _ => 20,
        }
    }

    /// `getBiteRange`.
    pub fn bite_range(self) -> f64 {
        match self {
            Kind::Bone => 2.5,
            Kind::Ancient => ancient::BITE_RANGE,
            _ => 5.0,
        }
    }

    /// `getBreathCooldown`.
    pub fn breath_cooldown(self) -> i32 {
        if self == Kind::Ember { 40 } else { 60 }
    }

    /// `hasStorm`.
    pub fn has_storm(self) -> bool {
        matches!(self, Kind::Chaser | Kind::Frost)
    }

    /// `GENERIC_FLYING_SPEED`.
    pub fn fly_speed(self) -> f64 {
        match self {
            Kind::Ember | Kind::Bone => 0.75,
            Kind::Ancient => ancient::FLY_SPEED,
            _ => 0.6,
        }
    }

    pub fn has_lair(self) -> bool {
        matches!(self, Kind::Chaser | Kind::Frost | Kind::Ancient)
    }

    /// The Wyvern's and lair dragons' boss bars (the Ancient has its own fight).
    fn fight(self) -> Option<&'static BossFight> {
        match self {
            Kind::Wyvern => Some(&WYVERN_FIGHT),
            Kind::Chaser => Some(&CHASER_FIGHT),
            Kind::Frost => Some(&FROST_FIGHT),
            _ => None,
        }
    }

    /// `ember`, `frost_drake`... the save lane's entries register under the type.
    fn breath_label(self) -> (&'static str, &'static str) {
        match self.breath().element {
            Element::Frost => (breath::FROST_BREATH, breath::FROST_BREATH_EFFECT),
            _ => (breath::FIRE_BREATH, breath::FIRE_BREATH_EFFECT),
        }
    }
}

/// Wild only: a tamed dragon's fight isn't a boss fight (`isBossFightActive`).
fn wild(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    owner_of(host, me).is_none() && LivingRef::new(me).is_tamed(host) != Some(true)
}

const DRAGON_MUSIC: Option<&str> = Some("dndclasses:music.dragon_fight");

pub static WYVERN_FIGHT: BossFight = BossFight {
    music: DRAGON_MUSIC,
    active_when: Some(wild),
    ..BossFight::new(BossBarColor::Red, BossBarOverlay::Progress)
};
pub static CHASER_FIGHT: BossFight = BossFight {
    music: DRAGON_MUSIC,
    active_when: Some(wild),
    ..BossFight::new(BossBarColor::Yellow, BossBarOverlay::Progress)
};
pub static FROST_FIGHT: BossFight = BossFight {
    music: DRAGON_MUSIC,
    active_when: Some(wild),
    ..BossFight::new(BossBarColor::Blue, BossBarOverlay::Progress)
};

// ---- Runtime state ----

#[derive(Clone, Debug, Default)]
struct Dragon {
    loaded: bool,
    ticks_off_ground: i32,
    fly_to: Option<[f64; 3]>,
    fly_mod: f64,
    fly_ticks: i32,
    cooldown: i32,
    see_time: i32,
    repath: i32,
    /// `!breatheNext`: the storm goes next.
    storm_next: bool,
    lair: Option<[i32; 3]>,
}

static BRAINS: Brains<Dragon> = Brains::new();

fn forget(id: u32) {
    BRAINS.forget(id);
    breath::forget(id);
    ancient::forget(id);
}

fn clear() {
    BRAINS.clear();
    breath::clear();
    ancient::clear();
    lair_guards::clear();
}

/// The lair it keeps circling back to (`getLair`).
pub fn lair(id: u32) -> Option<[i32; 3]> {
    BRAINS.read(id, |b| b.lair)
}

/// `isFlying`: off the ground for more than 5 ticks.
pub fn is_flying(id: u32) -> bool {
    BRAINS.read(id, |b| b.ticks_off_ground > 5)
}

/// Flies towards `to` at `speed` times its flying speed until it gets there (None: stop flying and glide down).
pub fn fly_to(id: u32, to: Option<[f64; 3]>, speed: f64) {
    BRAINS.with(id, |b| {
        if b.fly_to.is_none() || to.is_none() {
            b.fly_ticks = 0;
        }
        b.fly_to = to;
        b.fly_mod = speed;
    });
}

/// `LairDragonEntity` lair: the world package writes `dndclasses:lair {pos}` on the lair's first dragons.
pub static LAIR: AttachmentType<Option<[i32; 3]>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "lair",
    default: || None,
    codec: Some(AttachmentCodec {
        encode: |p| {
            let mut c = Compound::new();
            if let Some(p) = p {
                placed::put_pos(&mut c, "pos", *p);
            }
            Ok(c)
        },
        decode: |c| Ok(placed::get_pos(c, "pos")),
    }),
    copy_on_death: false,
    sync: false,
};

// ---- Lairs' memory (Java `LairRespawns`, `AncientLairs.slainAt`) ----

fn encode_times(list: &[([i32; 3], i64)]) -> String {
    list.iter()
        .map(|(p, t)| format!("{},{},{},{}", p[0], p[1], p[2], t))
        .collect::<Vec<_>>()
        .join(";")
}

fn decode_times(s: &str) -> Vec<([i32; 3], i64)> {
    s.split(';')
        .filter_map(|e| {
            let v: Vec<&str> = e.split(',').collect();
            if v.len() != 4 {
                return None;
            }
            Some((
                [v[0].parse().ok()?, v[1].parse().ok()?, v[2].parse().ok()?],
                v[3].parse().ok()?,
            ))
        })
        .collect()
}

macro_rules! lair_times {
    ($name:ident, $id:literal) => {
        static $name: AttachmentType<LairTimes> = AttachmentType {
            namespace: crate::core::MOD_ID,
            name: $id,
            default: Vec::new,
            codec: Some(AttachmentCodec {
                encode: |list| {
                    let mut c = Compound::new();
                    nbt::put_string(&mut c, "Lairs", &encode_times(list));
                    Ok(c)
                },
                decode: |c| Ok(decode_times(&nbt::string(c, "Lairs").unwrap_or_default())),
            }),
            copy_on_death: false,
            sync: false,
        };
    };
}

lair_times!(LAIR_RESPAWNS, "lair_respawns");
lair_times!(ANCIENT_SLAIN, "ancient_lairs_slain");

fn remember(
    host: &mut dyn ServerHost,
    kind: &AttachmentType<LairTimes>,
    lair: [i32; 3],
    time: i64,
) {
    let mut list = kind.get(host, Holder::Level).unwrap_or_default();
    list.retain(|(p, _)| *p != lair);
    list.push((lair, time));
    let _ = kind.set(host, Holder::Level, list);
}

fn recalled(
    host: &mut dyn ServerHost,
    kind: &AttachmentType<LairTimes>,
    lair: [i32; 3],
) -> Option<i64> {
    kind.get(host, Holder::Level)
        .unwrap_or_default()
        .into_iter()
        .find(|(p, _)| *p == lair)
        .map(|(_, t)| t)
}

/// A copy of [`LAIR_RESPAWNS`] for the spawn checks, which get a read-only host (None until loaded).
/// Lair centres and when their dragon died.
type LairTimes = Vec<([i32; 3], i64)>;

static RESPAWN_CACHE: std::sync::Mutex<Option<LairTimes>> = std::sync::Mutex::new(None);

fn cache_respawns(host: &mut dyn ServerHost) {
    let list = LAIR_RESPAWNS.get(host, Holder::Level).unwrap_or_default();
    if let Ok(mut c) = RESPAWN_CACHE.lock() {
        *c = Some(list);
    }
}

/// `Hooks::server_tick`: loads the lairs' memory for the spawn checks once a world is open.
pub fn server_tick(host: &mut dyn ServerHost) {
    if RESPAWN_CACHE.lock().is_ok_and(|c| c.is_none()) {
        cache_respawns(host);
    }
}

/// `LairRespawns.canRespawn`: false while the lair at `lair` still waits after its last dragon was killed.
pub fn lair_can_respawn(host: &mut dyn ServerHost, lair: [i32; 3], time: i64) -> bool {
    recalled(host, &LAIR_RESPAWNS, lair).is_none_or(|killed| respawn_ready(killed, time))
}

/// For the world package's lair spawn overrides (Java `ModSpawns.canLairDragonSpawn`): false while a lair within
/// `radius` blocks of `pos` still waits after its dragon was killed. The Java looked the lair's centre up from
/// the structure; Horizon's structure read has no centre, so any waiting lair nearby counts.
pub fn lair_waiting_near(pos: [i32; 3], time: i64, radius: f64) -> bool {
    RESPAWN_CACHE
        .lock()
        .ok()
        .and_then(|c| c.clone())
        .unwrap_or_default()
        .iter()
        .any(|(lair, killed)| {
            let (dx, dz) = ((lair[0] - pos[0]) as f64, (lair[2] - pos[2]) as f64);
            dx * dx + dz * dz <= radius * radius && !respawn_ready(*killed, time)
        })
}

pub fn respawn_ready(killed: i64, time: i64) -> bool {
    time - killed >= RESPAWN_COOLDOWN || time < killed
}

/// `AncientLairs.isSlain`: the lair's Ancient is dead and never comes back.
pub fn ancient_lair_slain(host: &mut dyn ServerHost, lair: [i32; 3]) -> bool {
    recalled(host, &ANCIENT_SLAIN, lair).is_some()
}

/// `AncientLairs.markSlain` (the `AncientDragonEvents.SLAIN` listener).
fn mark_ancient_slain(host: &mut dyn ServerHost, lair: [i32; 3], time: i64) {
    remember(host, &ANCIENT_SLAIN, lair, time);
    log::info!(
        "[Lair] an Ancient is slain: its lair at {} {} {} is empty for good",
        lair[0],
        lair[1],
        lair[2]
    );
}

// ---- Friends and foes (`TamedDragons`, `FireBreath.isAlly`) ----

fn kind_id(host: &mut dyn ServerHost, e: EntityRef) -> String {
    e.kind(host).map(|k| k.id(host)).unwrap_or_default()
}

/// Whose it is: a tamed mob's owner, the Necromancer who raised a Bone Wyvern, a tamed Pikehorn's.
pub fn owner_of(host: &mut dyn ServerHost, e: EntityRef) -> Option<u128> {
    crate::classes::necromancer::owner_of_servant(e)
        .or_else(|| pikehorn::owner(host, e))
        .or_else(|| LivingRef::new(e).owner(host))
}

fn uuid_of(host: &mut dyn ServerHost, e: EntityRef) -> Option<u128> {
    c::as_player(host, e).map(|p| p.uuid())
}

/// `TamedDragons.isFriend`: a tamed dragon never turns on its owner or the owner's party.
pub fn is_friend(host: &mut dyn ServerHost, me: EntityRef, other: EntityRef) -> bool {
    let Some(owner) = owner_of(host, me) else {
        return false;
    };
    uuid_of(host, other)
        .is_some_and(|u| u == owner || crate::systems::party::same_party(host, owner, u))
}

/// `FireBreath.isAlly`: its owner, its owner's other pets, (for the Ancient) its own kind and its kobolds, and
/// for a wild dragon the other wild dragons.
pub fn is_ally(host: &mut dyn ServerHost, me: EntityRef, other: EntityRef) -> bool {
    if me.id() == other.id() || is_friend(host, me, other) {
        return true;
    }
    let owner = owner_of(host, me);
    if owner.is_some() && owner_of(host, other) == owner {
        return true;
    }
    let my_kind = kind_id(host, me);
    if my_kind == ANCIENT_RED_DRAGON && ancient::is_ally_kind(host, other) {
        return true;
    }
    let theirs = kind_id(host, other);
    owner.is_none()
        && (Kind::of(&theirs).is_some() || theirs == pikehorn::ID)
        && owner_of(host, other).is_none()
}

/// Mob griefing on.
pub fn griefing(host: &mut dyn ServerHost, level: LevelRef) -> bool {
    rule_on(host, level, "mob_griefing")
}

fn rule_on(host: &mut dyn ServerHost, level: LevelRef, id: &str) -> bool {
    level
        .game_rule(host, id)
        .ok()
        .flatten()
        .is_none_or(|v| match v {
            mod_api::GameRuleValue::Bool(b) => b,
            mod_api::GameRuleValue::Int(i) => i != 0,
            _ => true,
        })
}

// ---- Specs ----

fn wyvern_goals() -> GoalList {
    vec![
        (1, spec::swim()),
        (5, spec::wander(1.0)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

fn lair_goals() -> GoalList {
    vec![
        (1, spec::swim()),
        (4, spec::wander(1.0)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

/// `RevengeGoal` and the wild ones' `UntamedActiveTargetGoal<PlayerEntity>`; the template's owner goals stay.
fn hunter_targets() -> GoalList {
    vec![(3, spec::revenge(false)), (4, spec::target_players(true))]
}

/// The Bone Wyvern hunts monsters itself (in the tick) and leaves players be.
fn bone_targets() -> GoalList {
    vec![(3, spec::revenge(false))]
}

/// The wolf's owner goals (`FollowOwner`, `OwnerHurtBy`, `OwnerHurt`) are kept for a tamed dragon.
const KEEP: &[&str] = &[
    "DragonCombat",
    "DragonFly",
    "FollowOwner",
    "OwnerHurtBy",
    "OwnerHurt",
];

macro_rules! dragon_spec {
    ($name:ident, $kind:expr, $attrs:expr, $xp:expr, $goals:expr, $targets:expr) => {
        pub static $name: MobSpec = MobSpec {
            id: $kind.id(),
            attributes: $attrs,
            xp: $xp,
            goals: $goals,
            targets: $targets,
            keep: KEEP,
            on_join: Some(|host, e, fresh| on_join(host, e, fresh, $kind)),
            forget: Some(forget),
            clear: Some(clear),
            register: Some(|_r| {
                #[cfg(not(target_arch = "wasm32"))]
                _r.entity_part($kind.id(), DragonPart($kind));
            }),
            renderer: Some(|e| {
                crate::entities::geo::renderer::register(
                    e,
                    $kind.id(),
                    std::sync::Arc::new(DragonVisual($kind)),
                )
            }),
            on_incoming: Some(on_incoming),
            on_death: Some(|host, e| on_death(host, e, $kind)),
            ..MobSpec::BASE
        };
    };
}

const LAIR_ATTRIBUTES: &[(&str, f64)] = &[
    ("minecraft:max_health", 200.0),
    ("minecraft:movement_speed", 0.35),
    ("minecraft:attack_damage", 14.0),
    ("minecraft:armor", 12.0),
    ("minecraft:armor_toughness", 6.0),
    ("minecraft:knockback_resistance", 0.8),
    ("minecraft:follow_range", 48.0),
];

dragon_spec!(
    WYVERN_SPEC,
    Kind::Wyvern,
    &[
        ("minecraft:max_health", 40.0),
        ("minecraft:movement_speed", 0.3),
        ("minecraft:attack_damage", 6.0)
    ],
    20,
    wyvern_goals,
    hunter_targets
);
dragon_spec!(
    EMBER_SPEC,
    Kind::Ember,
    &[
        ("minecraft:max_health", 26.0),
        ("minecraft:movement_speed", 0.35),
        ("minecraft:attack_damage", 7.0),
        ("minecraft:follow_range", 32.0),
    ],
    10,
    wyvern_goals,
    hunter_targets
);
dragon_spec!(
    BONE_SPEC,
    Kind::Bone,
    &[
        ("minecraft:max_health", 30.0),
        ("minecraft:movement_speed", 0.35),
        ("minecraft:attack_damage", 5.0),
        ("minecraft:follow_range", 32.0),
    ],
    0,
    wyvern_goals,
    bone_targets
);
dragon_spec!(
    CHASER_SPEC,
    Kind::Chaser,
    LAIR_ATTRIBUTES,
    80,
    lair_goals,
    hunter_targets
);
dragon_spec!(
    FROST_SPEC,
    Kind::Frost,
    LAIR_ATTRIBUTES,
    80,
    lair_goals,
    hunter_targets
);
dragon_spec!(
    ANCIENT_SPEC,
    Kind::Ancient,
    ancient::ATTRIBUTES,
    ancient::XP,
    ancient::goals,
    ancient::targets
);

fn on_join(host: &mut dyn ServerHost, me: EntityRef, fresh: bool, kind: Kind) {
    let mut lair = LAIR.get(host, Holder::Entity(me.id())).ok().flatten();
    if kind == Kind::Ancient {
        lair = lair.or_else(|| crate::entities::boss::structures::extra_spot(host, me));
    }
    // The lair's spawn overrides send its later dragons (Java `findLair`): the structure isn't looked up, so a
    // fresh lair dragon takes the spot it spawned on.
    // TODO(horizon-api): no `getStructureContaining` read to find the lair piece's centre.
    if lair.is_none() && fresh && matches!(kind, Kind::Chaser | Kind::Frost) {
        lair = me.block_position(host);
    }
    if let Some(l) = lair {
        let _ = LAIR.set(host, Holder::Entity(me.id()), Some(l));
    }
    BRAINS.with(me.id(), |b| {
        b.loaded = true;
        b.lair = lair;
        b.fly_mod = 1.0;
    });
    if kind == Kind::Ancient {
        ancient::on_join(host, me, fresh);
    }
}

pub struct DragonPart(Kind);

#[mod_api::horizon_part]
impl EntityPart for DragonPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, CombatGoal);
        goals.add_goal(4, FlyGoal);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        match self.0.fight() {
            Some(fight) => fight.tick(host, me),
            None if self.0 == Kind::Ancient => ancient::FIGHT.tick(host, me),
            None => {}
        }
        if !c::is_alive(host, me) {
            if self.0 == Kind::Ancient {
                ancient::dying(host, me);
            }
            return;
        }
        tick(host, me, self.0);
    }
}

/// Holds the move and look controls while it has a target; the tick fights.
struct CombatGoal;

impl Goal for CombatGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "DragonCombat"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        mob.target(host)
            .is_some_and(|t| t.health(host).is_some_and(|h| h > 0.0))
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        BRAINS.with(cx.mob().entity().id(), |b| b.see_time = 0);
    }
}

/// Holds the move control while it flies somewhere, so the walking goals keep out of the way.
struct FlyGoal;

impl Goal for FlyGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
    }
    fn name(&self) -> &'static str {
        "DragonFly"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |b| b.fly_to.is_some())
    }
}

fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: Kind) {
    if !BRAINS.read(me.id(), |b| b.loaded) {
        on_join(host, me, false, kind);
    }
    let on_ground = me.on_ground(host).unwrap_or(true);
    let flying = BRAINS.with(me.id(), |b| {
        b.ticks_off_ground = if on_ground { 0 } else { b.ticks_off_ground + 1 };
        b.ticks_off_ground > 5
    });
    let _ = sync::set_flag(host, me, FLAG_FLYING, flying);
    let age = me.tick_count(host).unwrap_or(0);
    // Wild ones leave in peaceful, like monsters (a lair sends a new one when you switch back).
    if age % 20 == 0
        && kind != Kind::Bone
        && me.level(host).and_then(|l| l.difficulty(host)) == Some("peaceful")
        && wild(host, me)
    {
        me.discard(host);
        return;
    }
    let fury = kind == Kind::Ancient && ancient::is_molten_fury(me.id());
    breath::tick(host, me, &kind.breath(), fury);
    if kind == Kind::Bone {
        bone_tick(host, me, age);
    }
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t));
    // `canTarget`: a tamed dragon never turns on its owner or their party.
    if let Some(t) = target
        && is_friend(host, me, t)
    {
        if let Some(mob) = host.mob(me) {
            mob.set_target(host, None);
        }
    } else if kind == Kind::Ancient {
        ancient::tick(host, me, target);
    } else if let Some(t) = target {
        combat(host, me, kind, t);
    } else {
        wander(host, me, on_ground);
    }
    steer(host, me, kind, on_ground);
}

/// `FlightMoveControl` with `BirdNavigation`, by hand: gravity off and the velocity turned towards the spot.
fn steer(host: &mut dyn ServerHost, me: EntityRef, kind: Kind, on_ground: bool) {
    let p = c::pos(host, me);
    let (to, speed_mod, timed_out) = BRAINS.with(me.id(), |b| {
        b.fly_ticks += 1;
        (b.fly_to, b.fly_mod, b.fly_ticks > FLIGHT_TIMEOUT)
    });
    let v = me.velocity(host).unwrap_or([0.0; 3]);
    let Some(to) = to else {
        if me.no_gravity(host) == Some(true) {
            me.set_no_gravity(host, false);
        }
        // Gliding: it falls at 60% while off the ground.
        if !on_ground && v[1] < 0.0 {
            me.set_velocity(host, [v[0], v[1] * 0.6, v[2]]);
        }
        return;
    };
    let d = [to[0] - p[0], to[1] - p[1], to[2] - p[2]];
    let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if dist < 1.0 || timed_out || (on_ground && d[1] < 0.5 && dist < 3.0) {
        fly_to(me.id(), None, 1.0);
        return;
    }
    if me.no_gravity(host) != Some(true) {
        me.set_no_gravity(host, true);
    }
    let speed = (kind.fly_speed() * FLIGHT_FACTOR * speed_mod).min(dist * 0.5);
    let want = [
        d[0] / dist * speed,
        d[1] / dist * speed,
        d[2] / dist * speed,
    ];
    let next = [
        v[0] + (want[0] - v[0]) * STEER,
        v[1] + (want[1] - v[1]) * STEER,
        v[2] + (want[2] - v[2]) * STEER,
    ];
    me.set_velocity(host, next);
    if d[0] * d[0] + d[2] * d[2] > 0.25 && !breath::is_breathing(me.id()) {
        c::face_towards(host, me, [p[0] + next[0], p[1], p[2] + next[2]]);
    }
}

/// `DragonFlyRandomlyGoal`: takes off now and then, flies about, sometimes lands, keeps near its lair.
fn wander(host: &mut dyn ServerHost, me: EntityRef, on_ground: bool) {
    if BRAINS.read(me.id(), |b| b.fly_to.is_some()) {
        return;
    }
    let start = if on_ground {
        c::rand_int(100) == 0
    } else {
        c::rand_int(50) == 0
    };
    if !start {
        return;
    }
    if let Some(spot) = random_spot(host, me, on_ground) {
        if let Some(mob) = host.mob(me) {
            mob.stop(host);
        }
        fly_to(me.id(), Some(spot), 1.0);
    }
}

fn random_spot(host: &mut dyn ServerHost, me: EntityRef, on_ground: bool) -> Option<[f64; 3]> {
    let p = c::pos(host, me);
    let r = || c::rand_f32() as f64;
    if let Some(lair) = lair(me.id()) {
        let home = [lair[0] as f64 + 0.5, lair[1] as f64, lair[2] as f64 + 0.5];
        if (home[0] - p[0]).powi(2) + (home[2] - p[2]).powi(2) > LAIR_RANGE * LAIR_RANGE {
            return Some([
                home[0] + r() * 16.0 - 8.0,
                home[1] + 8.0 + r() * 6.0,
                home[2] + r() * 16.0 - 8.0,
            ]);
        }
    }
    let try_land = !on_ground && c::rand_int(5) == 0;
    let level = me.level(host)?;
    for _ in 0..10 {
        let x = p[0] + r() * 32.0 - 16.0;
        let z = p[2] + r() * 32.0 - 16.0;
        let y = if on_ground {
            p[1] + r() * 6.0 + 4.0
        } else if try_land {
            p[1] - r() * 8.0 - 2.0
        } else {
            p[1] + r() * 10.0 - 5.0
        };
        let at = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
        let air = level
            .block_state(host, at)
            .and_then(|s| host.block_state_string(s))
            .is_some_and(|s| s.starts_with("minecraft:air") || s.starts_with("minecraft:cave_air"));
        if air {
            return Some([x, y, z]);
        }
    }
    None
}

/// Closes on the target: flying when it's in the air or the target is above it, walking otherwise.
fn approach(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef, speed: f64) {
    let p = c::pos(host, me);
    let t = c::pos(host, target);
    if is_flying(me.id()) || t[1] - p[1] > 3.0 {
        fly_to(me.id(), Some([t[0], t[1] + 1.0, t[2]]), speed);
    } else {
        fly_to(me.id(), None, 1.0);
        if let Some(mob) = host.mob(me) {
            mob.move_to(host, t, speed);
        }
    }
}

/// `DragonAttackGoal.tick`.
fn combat(host: &mut dyn ServerHost, me: EntityRef, kind: Kind, target: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let d2 = c::dist_sq(c::pos(host, me), c::pos(host, target));
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);
    let see_time = BRAINS.with(me.id(), |b| {
        b.see_time = if sees { b.see_time + 1 } else { 0 };
        b.see_time
    });
    let eye = target
        .eye_position(host)
        .unwrap_or_else(|| c::pos(host, target));
    if d2 <= MAX_ATTACK_DISTANCE_SQ && see_time >= 5 {
        mob.look_at(host, eye);
    }
    if breath::is_breathing(me.id()) {
        // Hold position and keep facing the target while breathing.
        mob.stop(host);
        fly_to(me.id(), None, 1.0);
        mob.look_at(host, eye);
        c::face_towards(host, me, eye);
        return;
    }
    let repath = BRAINS.with(me.id(), |b| {
        b.repath -= 1;
        b.repath <= 0
    });
    if repath || (mob.is_done(host) == Some(true) && BRAINS.read(me.id(), |b| b.fly_to.is_none())) {
        BRAINS.with(me.id(), |b| b.repath = 4 + c::rand_int(7));
        approach(host, me, target, 1.0);
    }
    let ready = BRAINS.with(me.id(), |b| {
        if b.cooldown > 0 {
            b.cooldown -= 1;
        }
        b.cooldown <= 0
    });
    if !ready || see_time < 10 || d2 > MAX_ATTACK_DISTANCE_SQ {
        return;
    }
    let bite = kind.bite_range();
    if d2 > bite * bite {
        let spec = kind.breath();
        let reach = spec.range - 2.0;
        let storm_next = BRAINS.read(me.id(), |b| b.storm_next);
        if !storm_next && d2 <= reach * reach {
            breath::start(host, me, &spec, target);
            BRAINS.with(me.id(), |b| {
                b.storm_next = kind.has_storm();
                b.cooldown = kind.breath_cooldown();
            });
        } else if kind.has_storm() {
            storm(host, me, kind, target);
            BRAINS.with(me.id(), |b| {
                b.storm_next = false;
                b.cooldown = kind.breath_cooldown();
            });
        }
    } else {
        let hit = mob.attack(host, LivingRef::new(target));
        let _ = sync::trigger(host, me, "attack.melee1");
        if hit && kind == Kind::Bone {
            c::effect(
                host,
                target,
                "minecraft:wither",
                BITE_WITHER_TICKS,
                0,
                false,
                true,
            );
        }
        BRAINS.with(me.id(), |b| b.cooldown = kind.melee_cooldown());
    }
}

/// `BoneWyvernEntity`'s own hunt: any monster in sight within its follow range (not a creeper, not one of the
/// Necromancer's raised dead).
fn bone_tick(host: &mut dyn ServerHost, me: EntityRef, age: i32) {
    if age % 10 != 0 || host.mob(me).and_then(|m| m.target(host)).is_some() {
        return;
    }
    let p = c::pos(host, me);
    let (min, max) = c::box_grown(host, me, 32.0);
    let mut best: Option<(f64, EntityRef)> = None;
    for e in c::living_in(host, me, min, max) {
        if e.id() == me.id()
            || !c::is_alive(host, e)
            || !c::is_monster(host, e)
            || kind_id(host, e) == "minecraft:creeper"
        {
            continue;
        }
        if crate::classes::necromancer::owner_of_servant(e).is_some() {
            continue;
        }
        let d = c::dist_sq(c::pos(host, e), p);
        if d > 32.0 * 32.0
            || !LivingRef::new(me)
                .has_line_of_sight(host, e)
                .unwrap_or(false)
        {
            continue;
        }
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, e));
        }
    }
    if let (Some((_, e)), Some(mob)) = (best, host.mob(me)) {
        mob.set_target(host, Some(LivingRef::new(e)));
    }
}

// ---- Storms (`LightningChaserEntity.shoot`, `FrostDrakeEntity.shoot`) ----

/// Whether a strike of its storm hurts `e` (`isStormVictim`): never itself, its friends or its own kind.
fn storm_victim(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef) -> bool {
    c::is_alive(host, e)
        && e.id() != me.id()
        && !is_friend(host, me, e)
        && kind_id(host, e) != kind_id(host, me)
        && !c::is_untouchable_player(host, e)
}

/// One strike on the target and two more close by.
fn storm(host: &mut dyn ServerHost, me: EntityRef, kind: Kind, target: EntityRef) {
    let t = c::pos(host, target);
    let mut spots = vec![t];
    for _ in 0..2 {
        let angle = c::rand_f32() as f64 * std::f64::consts::TAU;
        let distance = 1.5 + c::rand_f32() as f64 * STORM_SPREAD;
        spots.push([
            t[0] + angle.cos() * distance,
            t[1],
            t[2] + angle.sin() * distance,
        ]);
    }
    c::log_action(
        host,
        me,
        if kind == Kind::Frost {
            "hail"
        } else {
            "lightning"
        },
        Some(target),
    );
    for at in spots {
        if kind == Kind::Frost {
            hail(host, me, at);
        } else {
            strike(host, me, at);
        }
    }
}

fn victims_in(
    host: &mut dyn ServerHost,
    me: EntityRef,
    at: [f64; 3],
    radius: f64,
    above: f64,
) -> Vec<EntityRef> {
    let min = [at[0] - radius, at[1] - radius, at[2] - radius];
    let max = [at[0] + radius, at[1] + above + radius, at[2] + radius];
    c::living_in(host, me, min, max)
        .into_iter()
        .filter(|e| storm_victim(host, me, *e))
        .collect()
}

/// A cosmetic bolt plus damage the chaser deals itself (credited to it); fire on the ground only with mob
/// griefing and fire spread on.
fn strike(host: &mut dyn ServerHost, me: EntityRef, at: [f64; 3]) {
    let Some(level) = me.level(host) else {
        return;
    };
    level.strike_lightning(host, at, true);
    let dt = "minecraft:lightning_bolt";
    for victim in victims_in(host, me, at, STRIKE_RADIUS, 6.0) {
        if breath::is_unaffected(host, victim, dt) {
            continue;
        }
        // One DEX save for the whole storm: the three bolts land in the same tick.
        let save = breath::dex_save(
            host,
            victim,
            me,
            LIGHTNING_STORM,
            STORM_DC,
            LIGHTNING_STORM_EFFECT,
            "storm",
            STORM_WINDOW,
        );
        if victim.hurt(host, dt, save.damage(STRIKE_DAMAGE), Some(me), Some(me)) == Some(true) {
            let now = victim.fire_ticks(host).unwrap_or(0);
            victim.set_remaining_fire_ticks(host, now.max(save.duration(STRIKE_BURN_SECONDS) * 20));
        }
    }
    if griefing(host, level) && rule_on(host, level, "do_fire_tick") {
        let pos = [
            at[0].floor() as i32,
            at[1].floor() as i32,
            at[2].floor() as i32,
        ];
        let air = level
            .block_state(host, pos)
            .and_then(|s| host.block_state_string(s))
            .is_some_and(|s| s.starts_with("minecraft:air"));
        let floor = level
            .block_state(host, [pos[0], pos[1] - 1, pos[2]])
            .and_then(|s| host.block_state_string(s))
            .is_some_and(|s| !s.starts_with("minecraft:air"));
        if air
            && floor
            && let Some(fire) = host.block_state_id("minecraft:fire")
        {
            let _ = level.set_block(
                host,
                pos,
                fire,
                mod_api::BlockUpdateFlags::NEIGHBORS | mod_api::BlockUpdateFlags::CLIENTS,
            );
        }
    }
}

/// A hailstone: damage the drake deals itself, shards of ice and snow, the sound of breaking ice.
fn hail(host: &mut dyn ServerHost, me: EntityRef, at: [f64; 3]) {
    let dt = "dndclasses:hailstone";
    for victim in victims_in(host, me, at, HAIL_RADIUS, 3.0) {
        if breath::is_unaffected(host, victim, dt) {
            continue;
        }
        let save = breath::dex_save(
            host,
            victim,
            me,
            HAILSTORM,
            STORM_DC,
            HAILSTORM_EFFECT,
            "storm",
            STORM_WINDOW,
        );
        if victim.hurt(host, dt, save.damage(HAIL_DAMAGE), Some(me), Some(me)) == Some(true)
            && save.failed()
        {
            c::effect(
                host,
                victim,
                "dndclasses:freeze",
                HAIL_FREEZE_TICKS,
                0,
                false,
                true,
            );
        }
    }
    for i in 0..12 {
        c::particles(
            host,
            me,
            "minecraft:snowflake",
            [at[0], at[1] + 1.0 + i as f64 * 0.6, at[2]],
            2,
            [0.15, 0.2, 0.15],
            0.0,
        );
    }
    // TODO(horizon-api): block-state particles take a `BlockState`; packed ice and snow need the state id.
    if let (Some(key), Some(level), Some(ice), Some(snow)) = (
        c::particle("minecraft:block"),
        me.level(host),
        host.block_state_id("minecraft:packed_ice"),
        host.block_state_id("minecraft:snow_block"),
    ) {
        let options = mod_api::ParticleOptions::simple(key);
        level.send_particles(
            host,
            &options,
            Some(ice),
            [at[0], at[1] + 0.2, at[2]],
            [0.8, 0.3, 0.8],
            0.15,
            60,
        );
        level.send_particles(
            host,
            &options,
            Some(snow),
            [at[0], at[1] + 0.2, at[2]],
            [1.2, 0.2, 1.2],
            0.1,
            30,
        );
    }
    c::particles(
        host,
        me,
        "minecraft:item_snowball",
        [at[0], at[1] + 0.3, at[2]],
        20,
        [1.0, 0.3, 1.0],
        0.1,
    );
    c::sound(
        host,
        me,
        "minecraft:block.glass.break",
        2.0,
        0.6 + c::rand_f32() * 0.3,
    );
    c::sound(
        host,
        me,
        "minecraft:block.amethyst_cluster.break",
        1.5,
        0.5 + c::rand_f32() * 0.2,
    );
}

// ---- Hooks ----

/// Fire on the fire-proof kinds (`fireImmune` types: the Ember Wyvern and the Ancient Red).
// TODO(horizon-api): the entity type declaration has no `fire_immune`; the fire damage types are refused here.
fn fire_proof(kind: Kind) -> bool {
    matches!(kind, Kind::Ember | Kind::Ancient)
}

fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    if e.entity <= 0 {
        return;
    }
    let Some(kind) = KINDS.read(e.entity as u32, |k| *k) else {
        return;
    };
    let dt = e.source.damage_type;
    // A flying creature: landing after a flight (or a dive) doesn't hurt it.
    if dt == "minecraft:fall"
        || (fire_proof(kind)
            && (crate::items::armor::is_fire(dt)
                || dt == "minecraft:lava"
                || dt == "minecraft:hot_floor"))
        || (kind == Kind::Frost && matches!(dt, "minecraft:freeze" | "dndclasses:frost_breath"))
        || (kind == Kind::Chaser && dt == "minecraft:lightning_bolt" && e.source.causing <= 0)
    {
        e.cancelled = true;
        return;
    }
    if kind == Kind::Frost && crate::items::armor::is_fire(dt) {
        let d = e.container.new_damage();
        e.container.set_new_damage(d * FIRE_WEAKNESS);
    }
}

/// The kind of each loaded dragon, for the damage hook (which can't look entities up).
static KINDS: Brains<Option<Kind>> = Brains::new();

/// `entity_join_level` / `entity_leave_level`.
pub fn note_entity(id: u32, kind: &str, joined: bool) {
    if let Some(k) = Kind::of(kind) {
        if joined {
            KINDS.with(id, |v| *v = Some(k));
        } else {
            KINDS.forget(id);
        }
    }
    pikehorn::note_entity(id, kind, joined);
}

pub fn server_stopped() {
    KINDS.clear();
    if let Ok(mut c) = RESPAWN_CACHE.lock() {
        *c = None;
    }
}

fn on_death(host: &mut dyn ServerHost, me: EntityRef, kind: Kind) {
    if let Some(fight) = kind.fight() {
        fight.on_death(host, me);
    }
    if kind == Kind::Ancient {
        if let Some(lair) = lair(me.id()) {
            let now = c::game_time(host, me);
            mark_ancient_slain(host, lair, now);
        }
        ancient::on_death(host, me);
        return;
    }
    // The lair waits a while before it sends a new one.
    if matches!(kind, Kind::Chaser | Kind::Frost)
        && let Some(lair) = lair(me.id())
        && wild(host, me)
    {
        let now = c::game_time(host, me);
        remember(host, &LAIR_RESPAWNS, lair, now);
        cache_respawns(host);
    }
}

/// `Hooks::entity_interact` on a dragon: the wolf template would tame it with a bone, sit it or put armour on it;
/// none of that is the Java's, so the click is used up.
pub fn refuses_interact(kind: &str) -> bool {
    Kind::of(kind).is_some()
}

/// The saves and weaknesses Study shows (`DragonSaves`, `Study.register`).
pub fn register() {
    use crate::core::Ability;
    use crate::d20::saves::register_mob_save;
    for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Ancient) {
        let (label, effect) = kind.breath_label();
        register_mob_save(
            kind.id(),
            label,
            Ability::Dex,
            kind.breath().dc,
            true,
            effect,
        );
    }
    register_mob_save(
        LIGHTNING_CHASER,
        LIGHTNING_STORM,
        Ability::Dex,
        STORM_DC,
        true,
        LIGHTNING_STORM_EFFECT,
    );
    register_mob_save(
        FROST_DRAKE,
        HAILSTORM,
        Ability::Dex,
        STORM_DC,
        true,
        HAILSTORM_EFFECT,
    );
    register_mob_save(
        pikehorn::ID,
        breath::FIRE_BREATH,
        Ability::Dex,
        pikehorn::BREATH_DC,
        true,
        breath::FIRE_BREATH_EFFECT,
    );
    crate::d20::study::register_weakness(
        FROST_DRAKE,
        crate::d20::label::Label::tr_args(
            "study.dndclasses.weakness.fire",
            vec![crate::d20::label::Label::literal(
                (((FIRE_WEAKNESS - 1.0) * 100.0).round() as i32).to_string(),
            )],
        ),
    );
    crate::entities::boss::structures::set_slain_check(|host, pending| {
        pending.kind.contains("ancient_")
            && pending
                .extra
                .is_some_and(|lair| ancient_lair_slain(host, lair))
    });
    ancient::register();
}

// ---- Client ----

/// Synced: off the ground for more than 5 ticks (`DragonFlightAnimation`'s fly animations).
pub const FLAG_FLYING: u32 = 1;

pub struct DragonVisual(pub Kind);

impl GeoVisual for DragonVisual {
    fn asset(&self) -> &'static str {
        match self.0 {
            Kind::Wyvern | Kind::Ember | Kind::Bone => "wyvern",
            Kind::Chaser | Kind::Frost => "lightning_chaser",
            Kind::Ancient => "ancient_dragon",
        }
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        match self.0 {
            Kind::Wyvern => "dndclasses:entity/wyvern/green",
            Kind::Ember => "dndclasses:entity/wyvern/ember",
            Kind::Bone => "dndclasses:entity/wyvern/bone",
            Kind::Chaser => "dndclasses:entity/lightning_chaser/blue",
            Kind::Frost => "dndclasses:entity/frost_drake/frost_drake",
            Kind::Ancient => "dndclasses:entity/ancient_dragon/red",
        }
    }
    fn scale(&self) -> f32 {
        match self.0 {
            Kind::Bone => BONE_SCALE,
            Kind::Ancient => ancient::SCALE,
            _ => 1.0,
        }
    }
    fn turns_head(&self) -> bool {
        false
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(match (view.has(FLAG_FLYING), view.moving) {
            (true, true) => "fly.straight",
            (true, false) => "fly.idle",
            (false, true) => "walk",
            (false, false) => "idle",
        })
    }
    fn glowmask(&self) -> Option<&'static str> {
        match self.0 {
            Kind::Ember => Some("dndclasses:entity/wyvern/ember_glowmask"),
            Kind::Frost => Some("dndclasses:entity/frost_drake/frost_drake_glowmask"),
            Kind::Ancient => Some("dndclasses:entity/ancient_dragon/red_glowmask"),
            _ => None,
        }
    }
    fn death_rotation(&self) -> f32 {
        if self.0 == Kind::Ancient { 0.0 } else { 90.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_round_trip() {
        for k in Kind::ALL {
            assert_eq!(Kind::of(k.id()), Some(k));
        }
        assert_eq!(Kind::of("dndclasses:owlbear"), None);
    }

    #[test]
    fn lair_times_encode() {
        let list = vec![([1, -2, 3], 100), ([40, 64, -9], 72_000)];
        assert_eq!(decode_times(&encode_times(&list)), list);
        assert!(decode_times("").is_empty());
    }

    #[test]
    fn respawn_waits_three_days() {
        assert!(!respawn_ready(1000, 1000 + RESPAWN_COOLDOWN - 1));
        assert!(respawn_ready(1000, 1000 + RESPAWN_COOLDOWN));
        // A time before the kill (a reset clock) lets it come back.
        assert!(respawn_ready(1000, 10));
    }

    #[test]
    fn storms_belong_to_lair_dragons() {
        assert!(Kind::Chaser.has_storm() && Kind::Frost.has_storm());
        assert!(!Kind::Wyvern.has_storm() && !Kind::Ancient.has_storm());
        assert_eq!(Kind::Ember.melee_cooldown(), 10);
        assert_eq!(Kind::Bone.breath().range, 8.0);
    }
}
