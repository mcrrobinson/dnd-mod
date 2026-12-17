//! Kobolds (Java `entity/kobold`: `KoboldEntity` and its four kinds, `KoboldCourage`,
//! `KoboldHostility`, `KoboldPacks`, `KoboldVolleys`, `KoboldSnares`, `KoboldTribute`, the `ai`
//! goals, `SlingStoneEntity`, and the client's `KoboldModel`/`KoboldRenderer`).
//!
//! Small, scaly, cowardly and clever. What all four share:
//! - A skin variant (0-4) and the shared geo model, with only the gear each kind carries shown.
//! - **Courage**: a brave kobold fights in melee; a craven one keeps [`KEEP_MIN`]-[`KEEP_MAX`]
//!   blocks from its target and runs from a player who hits it; below [`LOW_HEALTH`] of its
//!   health any kobold runs for its pack.
//! - **Who it fights**: by the player's standing with the Kobold Tribes, and anyone who strikes a
//!   kobold (every kobold within [`RALLY_RANGE`] holds the grudge for [`GRUDGE_TICKS`]).
//! - Kobolds never hurt each other, and their sling stones fly through the pack.
//!
//! The kinds: the Kobold (spear), the Slinger (volleys of sling stones), the Trapmaker (hides
//! snares in a fight) and the Dragonshield (a pack leader that makes kobolds near it brave).

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, GeneralEntityTickEvent, Goal,
    GoalContext, GoalFlags, GoalRegistrar, Hand, Holder, LevelRandomHost,
    LivingIncomingDamageEvent, LivingRef, PlayerRef, ServerHost, SpawnReason, Tag, Text,
};

use crate::core::{Ability, nbt};
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains, placed};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::interop::d20::{self, Condition, SaveContext};
use crate::faction::model::{ReputationTier, ids};

pub const KOBOLD: &str = "dndclasses:kobold";
pub const SLINGER: &str = "dndclasses:kobold_slinger";
pub const TRAPMAKER: &str = "dndclasses:kobold_trapmaker";
pub const DRAGONSHIELD: &str = "dndclasses:kobold_dragonshield";
pub const SLING_STONE: &str = crate::items::weapons::SLING_STONE;
pub const SNARE_BLOCK: &str = "dndclasses:kobold_snare";

pub const VARIANTS: i32 = 5;
pub const RALLY_RANGE: f64 = 16.0;
pub const GRUDGE_TICKS: i64 = 20 * 30;
pub const SCARED_TICKS: i64 = 100;
pub const LOW_HEALTH: f32 = 0.3;
pub const WARN_COOLDOWN: i64 = 20 * 30;
const COURAGE_CACHE_TICKS: i64 = 10;
// `KoboldCourage`
pub const LEADER_RANGE: f64 = 12.0;
pub const PACK_RANGE: f64 = 8.0;
pub const PACK: usize = 2;
pub const DREAD_PACK: usize = 4;
pub const PACK_TACTICS_RANGE: f64 = 2.0;
pub const SUNLIGHT_LEVEL: i32 = 12;
// `KoboldHostility`
pub const LAIR_GUARD_TAG: &str = "dndclasses.lair_guard";
pub const ALLY_RANGE: f64 = 16.0;
pub const SIGHT_RANGE: f64 = 16.0;
// `KoboldPacks`
pub const PACK_MIN_EXTRA: i32 = 2;
pub const PACK_MAX_EXTRA: i32 = 4;
pub const LEADER_CHANCE: f32 = 0.10;
// `KoboldFleeGoal`, `KoboldKeepDistanceGoal`
pub const FLEE_SPEED: f64 = 1.3;
pub const SAFE_DISTANCE: f64 = 12.0;
pub const KEEP_MIN: f64 = 10.0;
pub const KEEP_MAX: f64 = 14.0;
// Slinger (`KoboldSlingerEntity`, `KoboldSlingGoal`, `KoboldVolleys`)
pub const SLING_COOLDOWN: i32 = 30;
pub const SLING_COOLDOWN_JITTER: i32 = 5;
pub const SUN_MISS_CHANCE: f32 = 0.3;
const SLING_SPEED: f64 = 1.6;
const SLING_SPREAD: f64 = 2.0;
pub const SLING_DAMAGE: f32 = 3.0;
pub const BRAVE_MIN: f64 = 6.0;
pub const BACK_OFF: f64 = 8.0;
pub const SLING_RANGE: f64 = 16.0;
pub const VOLLEY_CALL_RANGE: f64 = 12.0;
pub const VOLLEY_READY_WINDOW: i32 = 15;
pub const VOLLEY_MAX_DELAY: i32 = 6;
// Trapmaker (`KoboldSnares`, `KoboldSaves`)
pub const SNARE_INTERVAL: i64 = 20 * 20;
pub const SNARE_MAX_ACTIVE: usize = 3;
pub const SNARE_LIFETIME: i64 = 20 * 60;
pub const SNARE_MIN_DISTANCE: i32 = 3;
pub const SNARE_MAX_DISTANCE: i32 = 6;
pub const SNARE_DAMAGE: f32 = 2.0;
pub const SNARE_RESTRAIN_TICKS: i32 = 100;
pub const SNARE_REPEAT_TICKS: i32 = 20;
pub const SNARE_DC: i32 = 12;
// Dragonshield
/// `KoboldRearmGoal`: how far a Trapmaker looks for a trap to fix, how long it tinkers, its reach, how often it looks
/// and when it gives up on one it can't reach.
pub const REARM_RANGE: f64 = 24.0;
pub const REARM_WORK_TICKS: i32 = 60;
const REARM_REACH: f64 = 2.5;
const REARM_SCAN_INTERVAL: i64 = 40;
const REARM_GIVE_UP_TICKS: i32 = 600;

pub const SHIELD_BLOCK_CHANCE: f32 = 0.5;
const RALLY_INTERVAL: i64 = 20;
// `KoboldTribute`
pub const TRIBUTE_INGOT: i32 = 2;
pub const TRIBUTE_BLOCK: i32 = 18;
pub const TRIBUTE_TRINKET: i32 = 1;
pub const TRIBUTE_DAILY_CAP: i32 = 40;
pub const DREAD_TICKS: i64 = 72000;
/// Killing one of these makes kobolds dread you (Java tag `#dndclasses:kobold_dread`).
pub const DREAD: &[&str] = &[
    "dndclasses:lightning_chaser",
    "dndclasses:frost_drake",
    "dndclasses:ancient_red_dragon",
];

const SNARE_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.kobold_snare",
    effect_key: "save.dndclasses.effect.kobold_snare",
    source: None,
    tags: &["trap"],
};

const FLAG_COWER: u32 = 1;
/// The skin variant rides in the synced flags, bits 4-6.
const VARIANT_SHIFT: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Kobold,
    Slinger,
    Trapmaker,
    Dragonshield,
}

impl Kind {
    pub fn of(kind: &str) -> Option<Kind> {
        match kind {
            KOBOLD => Some(Kind::Kobold),
            SLINGER => Some(Kind::Slinger),
            TRAPMAKER => Some(Kind::Trapmaker),
            DRAGONSHIELD => Some(Kind::Dragonshield),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Kobold {
    loaded: bool,
    /// A player who wronged the pack: (uuid, until age).
    grudge: Option<(u128, i64)>,
    /// The player it's running from: (entity id, until age).
    scared: Option<(u32, i64)>,
    last_warn: i64,
    courage_at: i64,
    courage_against: Option<u128>,
    brave: bool,
    wants_melee: bool,
    /// Where it's running to while it flees.
    flee_to: Option<[f64; 3]>,
    last_target: Option<u32>,
    /// Who hit it since the last tick.
    hits: Vec<u32>,
    // Slinger
    sling_cooldown: i32,
    volley: Option<(i64, u32)>,
    stab_cooldown: i32,
    // Trapmaker
    snares: Vec<[i32; 3]>,
    next_snare_at: i64,
    /// The kobold trap it's walking over to fix (`KoboldRearmGoal`).
    rearm: Option<Rearm>,
    next_rearm_scan: i64,
    /// The target Pack Tactics gives advantage against, as of the last tick (the d20 attack mode reads it).
    pack_vs: Option<u32>,
    /// In bright Overworld daylight (Sunlight Sensitivity), refreshed every 10 ticks.
    sunlit: bool,
}

/// A Trapmaker's repair job: the trap, where it stands to work, ticks since it set off, ticks spent working.
#[derive(Clone, Debug)]
struct Rearm {
    trap: crate::world::traps::TrapRef,
    spot: [f64; 3],
    ticks: i32,
    working: i32,
}

static BRAINS: Brains<Kobold> = Brains::new();

/// Every kobold in a loaded level, with its kind: the damage and projectile hooks can't look
/// an entity's type up.
static KOBOLDS: Brains<Option<Kind>> = Brains::new();

/// Java NBT `Variant`; the home is the world package's `home` attachment.
static VARIANT: AttachmentType<i32> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "kobold",
    default: || 0,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let mut c = Compound::new();
            nbt::put_int(&mut c, "Variant", *v);
            Ok(c)
        },
        decode: |c| Ok(nbt::int_or(c, "Variant", 0)),
    }),
    copy_on_death: false,
    sync: false,
};

/// When the player last slew a dread dragon (Java `dndKobold.SlewAt` in the player's data).
static SLEW_AT: AttachmentType<Option<i64>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "kobold_slew_at",
    default: || None,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let mut c = Compound::new();
            if let Some(t) = v {
                c.insert("SlewAt".into(), Tag::Long(*t));
            }
            Ok(c)
        },
        decode: |c| {
            Ok(match c.get(&"SlewAt".into()) {
                Some(Tag::Long(t)) => Some(*t),
                _ => None,
            })
        },
    }),
    copy_on_death: true,
    sync: false,
};

// ---- Specs ----

fn goals() -> GoalList {
    vec![
        (0, spec::swim()),
        (5, spec::wander_far(0.8)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        // TODO(horizon-api): `RevengeGoal(this, KoboldEntity.class)` exclusion; kobolds are dropped as
        // targets in the tick instead.
        (1, spec::revenge(false)),
        // The faction predicate is applied in the tick (a player it may not target is dropped).
        (2, spec::target_players(true)),
        // `FactionAllyGoal(ALLY_RANGE, fightsBeside)` (priority 3) runs in the tick: `ally_tick`.
    ]
}

/// `FactionAllyGoal(ALLY_RANGE, fightsBeside)`: with no target of its own, a kobold joins an Exalted friend's
/// fight against whoever hurt them or a mob going for them (never a player, a kobold, a creeper or the friend's
/// pet).
fn ally_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let p = c::pos(host, me);
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        let pe = player.entity();
        if !c::is_alive(host, pe)
            || player.is_spectator(host).unwrap_or(false)
            || c::dist_sq(c::pos(host, pe), p) > ALLY_RANGE * ALLY_RANGE
            || tier(host, me, player) != ReputationTier::Exalted
        {
            continue;
        }
        if let Some(foe) = ally_foe(host, me, player) {
            if let Some(mob) = host.mob(me) {
                mob.set_target(host, Some(LivingRef::new(foe)));
            }
            c::log_action(host, me, "fights at a friend's side", Some(foe));
            return;
        }
    }
}

fn ally_foe(host: &mut dyn ServerHost, me: EntityRef, friend: PlayerRef) -> Option<EntityRef> {
    // TODO(horizon-api): no last-hurt time for a player, so a past attacker counts while it's alive and near.
    if let Some(attacker) = LivingRef::new(friend.entity()).last_attacker(host)
        && is_ally_foe(host, me, attacker, friend)
    {
        return Some(attacker);
    }
    let (min, max) = c::box_grown(host, me, ALLY_RANGE);
    c::living_in(host, me, min, max)
        .into_iter()
        .find(|&m| is_ally_foe(host, me, m, friend))
}

fn is_ally_foe(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef, friend: PlayerRef) -> bool {
    let targets_friend = host
        .mob(e)
        .and_then(|mob| mob.target(host))
        .is_some_and(|t| t.entity().id() == friend.entity().id());
    c::is_alive(host, e)
        && e.id() != me.id()
        && c::as_player(host, e).is_none()
        && !is_kobold(e.id())
        && e.kind(host)
            .is_none_or(|k| k.id(host) != "minecraft:creeper")
        && LivingRef::new(e).owner(host) != Some(friend.uuid())
        && c::dist_sq(c::pos(host, me), c::pos(host, e)) <= ALLY_RANGE * ALLY_RANGE
        && (c::is_monster(host, e) || targets_friend)
}

const KEEP: &[&str] = &[
    "KoboldFlee",
    "KoboldMelee",
    "KoboldSling",
    "KoboldKeepDistance",
];

const fn attributes_of(
    health: f64,
    armor: f64,
    speed: f64,
    damage: f64,
) -> [(&'static str, f64); 5] {
    [
        ("minecraft:max_health", health),
        ("minecraft:armor", armor),
        ("minecraft:movement_speed", speed),
        ("minecraft:attack_damage", damage),
        ("minecraft:follow_range", 24.0),
    ]
}

static KOBOLD_ATTRIBUTES: [(&str, f64); 5] = attributes_of(8.0, 2.0, 0.33, 3.0);
static SLINGER_ATTRIBUTES: [(&str, f64); 5] = attributes_of(7.0, 1.0, 0.33, 2.0);
static TRAPMAKER_ATTRIBUTES: [(&str, f64); 5] = attributes_of(9.0, 2.0, 0.30, 2.0);
static DRAGONSHIELD_ATTRIBUTES: [(&str, f64); 6] = [
    ("minecraft:max_health", 30.0),
    ("minecraft:armor", 7.0),
    ("minecraft:movement_speed", 0.30),
    ("minecraft:attack_damage", 5.0),
    ("minecraft:follow_range", 24.0),
    ("minecraft:knockback_resistance", 0.3),
];

fn on_join(host: &mut dyn ServerHost, e: EntityRef, fresh: bool) {
    if fresh {
        let _ = VARIANT.set(host, Holder::Entity(e.id()), c::rand_int(VARIANTS));
    }
}

fn forget(id: u32) {
    BRAINS.forget(id);
}

fn clear() {
    BRAINS.clear();
    KOBOLDS.clear();
    super::kobold_snare::clear();
}

macro_rules! kobold_spec {
    ($name:ident, $id:expr, $attrs:expr, $xp:expr, $kind:expr, $visual:expr) => {
        pub static $name: MobSpec = MobSpec {
            id: $id,
            attributes: &$attrs,
            xp: $xp,
            goals,
            targets,
            keep: KEEP,
            on_join: Some(on_join),
            forget: Some(forget),
            clear: Some(clear),
            register: Some(|_r| {
                #[cfg(not(target_arch = "wasm32"))]
                _r.entity_part($id, KoboldPart($kind));
            }),
            renderer: Some(|e| {
                crate::entities::geo::renderer::register(e, $id, std::sync::Arc::new($visual))
            }),
            on_hit: Some(on_hit),
            on_incoming: Some(on_incoming),
            ..MobSpec::BASE
        };
    };
}

kobold_spec!(
    KOBOLD_SPEC,
    KOBOLD,
    KOBOLD_ATTRIBUTES,
    4,
    Kind::Kobold,
    KoboldVisual(Kind::Kobold)
);
kobold_spec!(
    SLINGER_SPEC,
    SLINGER,
    SLINGER_ATTRIBUTES,
    4,
    Kind::Slinger,
    KoboldVisual(Kind::Slinger)
);
kobold_spec!(
    TRAPMAKER_SPEC,
    TRAPMAKER,
    TRAPMAKER_ATTRIBUTES,
    4,
    Kind::Trapmaker,
    KoboldVisual(Kind::Trapmaker)
);
kobold_spec!(
    DRAGONSHIELD_SPEC,
    DRAGONSHIELD,
    DRAGONSHIELD_ATTRIBUTES,
    12,
    Kind::Dragonshield,
    KoboldVisual(Kind::Dragonshield)
);

/// `entity_join_level` / `entity_leave_level` of any entity: keeps [`KOBOLDS`].
pub fn note_entity(id: u32, kind: &str, joined: bool) {
    if let Some(k) = Kind::of(kind) {
        if joined {
            KOBOLDS.with(id, |v| *v = Some(k));
        } else {
            KOBOLDS.forget(id);
        }
    }
}

/// Java `Kobolds.isKobold` (by entity id, for kobolds in loaded levels).
/// TODO(horizon-api): other members of `#dndclasses:faction/kobolds` aren't counted.
pub fn is_kobold(id: u32) -> bool {
    id != 0 && KOBOLDS.contains(id)
}

fn kind_of(id: u32) -> Option<Kind> {
    if KOBOLDS.contains(id) {
        KOBOLDS.read(id, |k| *k)
    } else {
        None
    }
}

/// Kobolds never hurt each other.
fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    if e.entity > 0
        && is_kobold(e.entity as u32)
        && e.source.causing > 0
        && is_kobold(e.source.causing as u32)
    {
        e.cancelled = true;
    }
}

fn on_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && BRAINS.contains(hit.victim) {
        BRAINS.with(hit.victim, |b| b.hits.push(hit.attacker));
    }
}

// ---- Goals ----

/// `KoboldFleeGoal`: runs to where the tick picked, at [`FLEE_SPEED`].
struct Flee {
    repath: i32,
}

impl Goal for Flee {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "KoboldFlee"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |b| b.flee_to.is_some())
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        self.repath -= 1;
        if self.repath > 0 {
            return;
        }
        self.repath = 10;
        if let Some(to) = BRAINS.read(cx.mob().entity().id(), |b| b.flee_to)
            && !cx.move_to(to, FLEE_SPEED)
        {
            self.repath = 2; // try again shortly rather than standing still
        }
    }
}

/// Keeps `min`-`max` blocks from the target (`KoboldKeepDistanceGoal`, and the movement half of
/// `KoboldSlingGoal`).
struct KeepDistance {
    name: &'static str,
    slinger: bool,
    repath: i32,
}

impl KeepDistance {
    fn range(&self, brave: bool) -> (f64, f64, f64) {
        if self.slinger && brave {
            (BRAVE_MIN, SLING_RANGE, BACK_OFF + 4.0)
        } else {
            (KEEP_MIN, KEEP_MAX, 16.0)
        }
    }
}

impl Goal for KeepDistance {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        self.name
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        let alive = mob
            .target(host)
            .is_some_and(|t| t.alive(host).unwrap_or(false));
        let (wants_melee, scared) =
            BRAINS.read(mob.entity().id(), |b| (b.wants_melee, b.scared.is_some()));
        alive && if self.slinger { !scared } else { !wants_melee }
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let mob = cx.mob();
        let host = cx.host();
        let Some(target) = mob.target(host) else {
            return;
        };
        let t = target.entity();
        let (Some(a), Some(b)) = (mob.entity().position(host), t.position(host)) else {
            return;
        };
        let sees = mob.living().has_line_of_sight(host, t).unwrap_or(false);
        let brave = BRAINS.read(mob.entity().id(), |k| k.wants_melee);
        let yaw = mob.entity().rotation(host).map_or(0.0, |r| r[0]);
        if let Some(eye) = t.eye_position(host) {
            cx.look_at(eye);
        }
        self.repath -= 1;
        if self.repath > 0 {
            return;
        }
        self.repath = 10;
        let (min, max, away) = self.range(brave);
        let d = c::dist_sq(a, b).sqrt();
        if d < min {
            cx.move_to(away_point(a, b, away, yaw), 1.2);
        } else if d > max || (self.slinger && !sees) {
            cx.move_to(b, 1.0);
        } else {
            cx.stop_navigation();
        }
    }
}

/// The walking half of `KoboldRearmGoal`: to the trap the tick picked ([`tick_rearm`] does the work).
struct RearmWalk {
    repath: i32,
}

impl Goal for RearmWalk {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "KoboldRearm"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |b| b.rearm.is_some())
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let mob = cx.mob();
        let Some(spot) = BRAINS.read(mob.entity().id(), |b| b.rearm.as_ref().map(|r| r.spot))
        else {
            return;
        };
        cx.look_at(spot);
        let Some(at) = mob.entity().position(cx.host()) else {
            return;
        };
        if in_reach(at, spot) {
            cx.stop_navigation();
            self.repath = 0;
            return;
        }
        self.repath -= 1;
        if self.repath <= 0 {
            self.repath = 20;
            if !cx.move_to(spot, 1.0) {
                self.repath = 2;
            }
        }
    }
}

/// Close enough to work on a trap (`KoboldRearmGoal.REACH`, and 2.5 up or down).
fn in_reach(at: [f64; 3], spot: [f64; 3]) -> bool {
    let (dx, dz) = (at[0] - spot[0], at[2] - spot[2]);
    dx * dx + dz * dz <= REARM_REACH * REARM_REACH && (at[1] - spot[1]).abs() <= 2.5
}

/// A spot `distance` blocks from `from`, straight away from `threat` (the Java's
/// `NoPenaltyTargeting.findFrom`, which picks a random reachable spot that way, and its
/// straight-away fallback); facing `yaw` when they stand together.
pub fn away_point(from: [f64; 3], threat: [f64; 3], distance: f64, yaw: f32) -> [f64; 3] {
    let (mut dx, mut dz) = (from[0] - threat[0], from[2] - threat[2]);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 1.0e-2 {
        let y = (yaw as f64).to_radians();
        (dx, dz) = (-y.sin(), y.cos());
    } else {
        (dx, dz) = (dx / len, dz / len);
    }
    [from[0] + dx * distance, from[1], from[2] + dz * distance]
}

pub struct KoboldPart(Kind);

#[mod_api::horizon_part]
impl EntityPart for KoboldPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(1, Flee { repath: 0 });
        if self.0 == Kind::Slinger {
            goals.add_goal(
                2,
                KeepDistance {
                    name: "KoboldSling",
                    slinger: true,
                    repath: 0,
                },
            );
        } else {
            let mut jab = MeleeGoal::new("KoboldMelee", 1.2, true);
            jab.can_fight = |id| BRAINS.read(id, |b| b.wants_melee);
            goals.add_goal(2, jab);
        }
        goals.add_goal(
            3,
            KeepDistance {
                name: "KoboldKeepDistance",
                slinger: false,
                repath: 0,
            },
        );
        if self.0 == Kind::Trapmaker {
            goals.add_goal(4, RearmWalk { repath: 0 });
        }
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity, self.0);
    }
}

// ---- Tick ----

fn age(host: &mut dyn ServerHost, e: EntityRef) -> i64 {
    e.tick_count(host).unwrap_or(0) as i64
}

fn target_of(host: &mut dyn ServerHost, me: EntityRef) -> Option<EntityRef> {
    host.mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t))
}

fn low_health(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    let l = LivingRef::new(me);
    l.health(host).unwrap_or(0.0) < l.max_health(host).unwrap_or(0.0) * LOW_HEALTH
}

fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: Kind) {
    if !c::is_alive(host, me) {
        return;
    }
    KOBOLDS.with(me.id(), |k| *k = Some(kind));
    if !BRAINS.read(me.id(), |b| b.loaded) {
        load(host, me);
    }
    let age = age(host, me);
    let hits = BRAINS.with(me.id(), |b| std::mem::take(&mut b.hits));
    for attacker in hits {
        if let Some(player) = host.entity(attacker).and_then(|a| c::as_player(host, a))
            && !c::is_untouchable_player(host, player.entity())
        {
            on_struck_by(host, me, player, age);
        }
    }
    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        jab(host, me, victim);
    }
    // `FactionAllyGoal` looks round every 5 ticks while the kobold has nothing to fight.
    if age % 5 == 0 && target_of(host, me).is_none() {
        ally_tick(host, me);
    }
    check_target(host, me, age);
    let target = target_of(host, me);
    // Pack Tactics and Sunlight Sensitivity for the d20 attack modes, which can't reach the host.
    let pack_vs = target
        .filter(|t| pack_tactics(host, me, *t))
        .map(|t| t.id());
    let sunlit = if age % 10 == 0 {
        Some(sunlight_sensitivity(host, me))
    } else {
        None
    };
    BRAINS.with(me.id(), |b| {
        b.pack_vs = pack_vs;
        if let Some(s) = sunlit {
            b.sunlit = s;
        }
    });
    if let Some(t) = target
        && let Some(player) = c::as_player(host, t)
    {
        // A grudge lasts while the fight does.
        BRAINS.with(me.id(), |b| {
            if let Some((uuid, until)) = b.grudge.as_mut()
                && *uuid == player.uuid()
                && age < *until
            {
                *until = (*until).max(age + 100);
            }
        });
    }
    // Courage, asked of a cached answer by the goals.
    let against = target.and_then(|t| c::as_player(host, t));
    let stale = BRAINS.read(me.id(), |b| {
        age - b.courage_at >= COURAGE_CACHE_TICKS || b.courage_against != against.map(|p| p.uuid())
    });
    if stale {
        let brave = is_brave(host, me, kind, against);
        BRAINS.with(me.id(), |b| {
            b.brave = brave;
            b.courage_at = age;
            b.courage_against = against.map(|p| p.uuid());
        });
    }
    let low = low_health(host, me);
    let wants_melee = target.is_some() && !low && BRAINS.read(me.id(), |b| b.brave);
    BRAINS.with(me.id(), |b| {
        b.wants_melee = wants_melee;
        if b.scared.is_some_and(|(_, until)| age >= until) {
            b.scared = None;
        }
    });
    tick_flee(host, me, target, low, age);
    if age % 20 == 0 {
        warn_of_wyrm_killer(host, me, age);
    }
    match kind {
        Kind::Slinger => tick_slinger(host, me, target, age),
        Kind::Trapmaker => tick_trapmaker(host, me, target, age),
        Kind::Dragonshield => tick_dragonshield(host, me, age),
        Kind::Kobold => {}
    }
}

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    let variant = VARIANT
        .get(host, Holder::Entity(me.id()))
        .unwrap_or(0)
        .rem_euclid(VARIANTS);
    for bit in 0..3 {
        let _ = sync::set_flag(
            host,
            me,
            1 << (VARIANT_SHIFT + bit),
            variant & (1 << bit) != 0,
        );
    }
    // Java NBT `Home`/`HomeRange`: the world package's `home` attachment.
    let home = placed::home(host, me);
    if let Some(pos) = home.pos {
        placed::restrict(host, me, pos, home.range.unwrap_or(16));
    }
    BRAINS.with(me.id(), |b| b.loaded = true);
}

fn jab(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    mob.living().swing(host, Hand::Main, false);
    let _ = sync::trigger(host, me, "attack");
    mob.attack(host, LivingRef::new(victim));
}

/// A player hit it: the pack holds a grudge, and a craven kobold runs.
fn on_struck_by(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef, age: i64) {
    let p = c::pos(host, me);
    let r = RALLY_RANGE + 1.0;
    let pack: Vec<EntityRef> = c::living_in(
        host,
        me,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    )
    .into_iter()
    .filter(|e| BRAINS.contains(e.id()))
    .collect();
    for other in pack {
        let other_age = self::age(host, other);
        provoke(other.id(), player.uuid(), other_age);
    }
    let kind = kind_of(me.id()).unwrap_or(Kind::Kobold);
    if !is_brave(host, me, kind, Some(player)) {
        let was = BRAINS.read(me.id(), |b| b.scared.is_some());
        if !was {
            log::info!(
                "[Kobold] {} loses its nerve and runs from {}",
                me.name(host).unwrap_or_default(),
                player.name(host).unwrap_or_default()
            );
        }
        BRAINS.with(me.id(), |b| {
            b.scared = Some((player.entity().id(), age + SCARED_TICKS))
        });
    }
}

/// `player` wronged the pack: this kobold goes for them, whatever their standing, for 30 s.
pub fn provoke(kobold: u32, player: u128, age: i64) {
    if BRAINS.contains(kobold) {
        BRAINS.with(kobold, |b| b.grudge = Some((player, age + GRUDGE_TICKS)));
    }
}

/// Java `Provokable.provokedBy`, for the faction package.
pub fn provoked_by(host: &mut dyn ServerHost, kobold: EntityRef, player: u128) -> bool {
    let age = age(host, kobold);
    BRAINS.read(kobold.id(), |b| {
        b.grudge
            .is_some_and(|(u, until)| u == player && age < until)
    })
}

/// In place of the Java `setTarget` override: a new target it may not have is dropped at once,
/// and every second it stands down if the player's standing changed mid-fight.
fn check_target(host: &mut dyn ServerHost, me: EntityRef, age: i64) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let target = mob.target(host).map(|t| t.entity());
    let changed = BRAINS.with(me.id(), |b| {
        let changed = b.last_target != target.map(|t| t.id());
        b.last_target = target.map(|t| t.id());
        changed
    });
    let Some(t) = target else {
        return;
    };
    let drop = if is_kobold(t.id()) {
        true
    } else if let Some(player) = c::as_player(host, t) {
        (changed && !may_fight(host, me, player, false))
            || (age % 20 == 0 && !may_fight(host, me, player, true))
    } else {
        false
    };
    if drop {
        mob.set_target(host, None);
        BRAINS.with(me.id(), |b| b.last_target = None);
    }
}

// ---- Courage (`KoboldCourage`) ----

fn kobolds_near(host: &mut dyn ServerHost, me: EntityRef, range: f64) -> Vec<EntityRef> {
    let p = c::pos(host, me);
    let r = range + 1.0;
    let found = c::living_in(
        host,
        me,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    );
    found
        .into_iter()
        .filter(|e| {
            e.id() != me.id()
                && is_kobold(e.id())
                && c::is_alive(host, *e)
                && c::dist_sq(c::pos(host, *e), p) <= range * range
        })
        .collect()
}

/// Whether `kobold` is brave against `against` (a dragon-slayer needs a bigger pack) or anyone.
pub fn is_brave(
    host: &mut dyn ServerHost,
    kobold: EntityRef,
    kind: Kind,
    against: Option<PlayerRef>,
) -> bool {
    if kind == Kind::Dragonshield || leader_near(host, kobold) {
        return true;
    }
    let needed = if against.is_some_and(|p| is_dreaded(host, p)) {
        DREAD_PACK
    } else {
        PACK
    };
    kobolds_near(host, kobold, PACK_RANGE).len() >= needed || at_home(host, kobold)
}

/// A living Dragonshield within [`LEADER_RANGE`] blocks.
pub fn leader_near(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    kobolds_near(host, e, LEADER_RANGE)
        .iter()
        .any(|k| kind_of(k.id()) == Some(Kind::Dragonshield))
}

/// Java `KoboldCourage.atHome`: the `registerHome` rules, a lair guard (`AncientLairGuards`) or inside a kobold
/// warren's piece (`KoboldWarrens`, `KoboldWarren.contains`); also a kobold the world placed with a home, within
/// its range.
pub fn at_home(host: &mut dyn ServerHost, kobold: EntityRef) -> bool {
    if is_lair_guard(host, kobold) {
        return true;
    }
    if let (Some(level), Some(at)) = (kobold.level(host), kobold.block_position(host))
        && level.structures_at(host, at).is_some_and(|found| {
            found
                .iter()
                .any(|s| s.in_piece && s.structure == "dndclasses:kobold_warren")
        })
    {
        return true;
    }
    let home = placed::home(host, kobold);
    let Some(pos) = home.pos else {
        return false;
    };
    let r = home.range.unwrap_or(16) as f64;
    c::dist_sq(
        c::pos(host, kobold),
        [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
    ) <= r * r
}

/// Pack Tactics: advantage when another living kobold is within [`PACK_TACTICS_RANGE`] blocks of
/// the target. The d20 attack mode (`register_attack_modes`) reads the tick's answer.
pub fn pack_tactics(host: &mut dyn ServerHost, attacker: EntityRef, target: EntityRef) -> bool {
    if !is_kobold(attacker.id()) {
        return false;
    }
    let (lo, hi) = c::box_grown(host, target, PACK_TACTICS_RANGE);
    c::living_in(host, target, lo, hi).into_iter().any(|e| {
        e.id() != attacker.id()
            && e.id() != target.id()
            && is_kobold(e.id())
            && c::is_alive(host, e)
    })
}

/// Sunlight Sensitivity: disadvantage in bright Overworld daylight (read by `register_attack_modes`).
pub fn sunlight_sensitivity(host: &mut dyn ServerHost, attacker: EntityRef) -> bool {
    is_kobold(attacker.id()) && is_sunlit(host, attacker)
}

/// Java `ConditionEffects.registerMobAttackMode("pack tactics" / "sunlight sensitivity")`, from the kobolds'
/// cached answers.
pub fn register_attack_modes() {
    use crate::d20::conditions::effects::register_mob_attack_mode;
    use crate::d20::dice::Advantage;
    register_mob_attack_mode("pack tactics", |attacker, target| {
        if BRAINS.contains(attacker) && BRAINS.read(attacker, |b| b.pack_vs == Some(target)) {
            Advantage::Advantage
        } else {
            Advantage::Normal
        }
    });
    register_mob_attack_mode("sunlight sensitivity", |attacker, _| {
        if BRAINS.contains(attacker) && BRAINS.read(attacker, |b| b.sunlit) {
            Advantage::Disadvantage
        } else {
            Advantage::Normal
        }
    });
}

/// By day in the Overworld with sky light [`SUNLIGHT_LEVEL`]+ at the eyes.
pub fn is_sunlit(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let Some(level) = e.level(host) else {
        return false;
    };
    if level.dimension().id(host).as_deref() != Some("minecraft:overworld") {
        return false;
    }
    if !is_day(level.day_time(host).unwrap_or(0)) {
        return false;
    }
    let p = c::pos(host, e);
    let eyes = [
        p[0].floor() as i32,
        c::eye_y(host, e).floor() as i32,
        p[2].floor() as i32,
    ];
    level
        .brightness(host, mod_api::LightLayer::Sky, eyes)
        .unwrap_or(0)
        >= SUNLIGHT_LEVEL
}

/// `World.isDay` for a clear sky: the sun is up between ticks 23000 and 13000 of the day.
pub fn is_day(day_time: i64) -> bool {
    let t = day_time.rem_euclid(24000);
    !(13000..23000).contains(&t)
}

// ---- Hostility (`KoboldHostility`) ----

pub fn is_lair_guard(host: &mut dyn ServerHost, kobold: EntityRef) -> bool {
    kobold
        .tags(host)
        .is_some_and(|t| t.iter().any(|t| t == LAIR_GUARD_TAG))
}

/// `player`'s standing as `kobold` sees it: a lair guard treats anyone below Exalted as Hostile.
pub fn tier(host: &mut dyn ServerHost, kobold: EntityRef, player: PlayerRef) -> ReputationTier {
    let tier = crate::faction::effects::tier_with_id(host, player.uuid(), ids::KOBOLDS);
    if tier != ReputationTier::Exalted && is_lair_guard(host, kobold) {
        ReputationTier::Hostile
    } else {
        tier
    }
}

fn peaceful(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    e.level(host)
        .and_then(|l| l.difficulty(host))
        .is_some_and(|d| d == "peaceful")
}

/// Whether `kobold` goes for `player` on sight.
pub fn attacks_on_sight(host: &mut dyn ServerHost, kobold: EntityRef, player: PlayerRef) -> bool {
    if c::is_untouchable_player(host, player.entity()) || peaceful(host, kobold) {
        return false;
    }
    let d = c::dist_sq(c::pos(host, kobold), c::pos(host, player.entity()));
    if d > SIGHT_RANGE * SIGHT_RANGE {
        return false;
    }
    match tier(host, kobold, player) {
        ReputationTier::Hostile => true,
        ReputationTier::Unfriendly => {
            at_home(host, kobold)
                || d <= crate::faction::effects::PARLEY_RANGE
                    * crate::faction::effects::PARLEY_RANGE
        }
        _ => false,
    }
}

/// Whether `kobold` may fight `player` at all: provoked (a grudge, or the player struck it), or on
/// sight. `engaged` skips the sight and parley ranges, for a kobold already fighting.
/// The Java's "struck any kobold in the last 10 s" (`TierEffects.provoked`) is the pack grudge here.
pub fn may_fight(
    host: &mut dyn ServerHost,
    kobold: EntityRef,
    player: PlayerRef,
    engaged: bool,
) -> bool {
    if c::is_untouchable_player(host, player.entity()) || peaceful(host, kobold) {
        return false;
    }
    let attacked = LivingRef::new(kobold)
        .last_attacker(host)
        .is_some_and(|a| a.id() == player.entity().id());
    if attacked || provoked_by(host, kobold, player.uuid()) {
        return true;
    }
    if engaged {
        return matches!(
            tier(host, kobold, player),
            ReputationTier::Hostile | ReputationTier::Unfriendly
        );
    }
    attacks_on_sight(host, kobold, player)
}

/// Honored and up: kobold traps don't go off under you (for the items package's trap blocks).
pub fn spared_by_traps(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::faction::effects::tier_with_id(host, player.uuid(), ids::KOBOLDS)
        .at_least(ReputationTier::Honored)
}

/// Friendly and up: Trapmakers trade.
pub fn trades(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::faction::effects::tier_with_id(host, player.uuid(), ids::KOBOLDS)
        .at_least(ReputationTier::Friendly)
}

// ---- Flee ----

fn tick_flee(
    host: &mut dyn ServerHost,
    me: EntityRef,
    target: Option<EntityRef>,
    low: bool,
    age: i64,
) {
    let scared = BRAINS
        .read(me.id(), |b| b.scared)
        .and_then(|(id, _)| host.entity(id))
        .filter(|e| c::is_alive(host, *e));
    let threat = scared.or_else(|| {
        target.filter(|t| {
            low && c::dist_sq(c::pos(host, me), c::pos(host, *t)) < SAFE_DISTANCE * SAFE_DISTANCE
        })
    });
    let Some(threat) = threat else {
        if BRAINS.with(me.id(), |b| b.flee_to.take()).is_some() {
            let _ = sync::set_flag(host, me, FLAG_COWER, false);
        }
        return;
    };
    let fleeing = BRAINS.read(me.id(), |b| b.flee_to.is_some());
    if fleeing && age % 10 != 0 {
        return;
    }
    let p = c::pos(host, me);
    let t = c::pos(host, threat);
    // TODO(horizon-api): `KoboldCourage.refugeOf` (a badly hurt kobold in a warren makes for the nearest 1x1
    // bolt-hole first) needs the warren start's pieces; `structures_at` names no pieces (GAPS.md).
    let mut goal = None;
    if low {
        // Towards the pack: the nearest kobold further from the threat than this one.
        let own = c::dist_sq(p, t);
        let mut best: Option<(f64, [f64; 3])> = None;
        for k in kobolds_near(host, me, 24.0) {
            let kp = c::pos(host, k);
            if c::dist_sq(kp, t) > own + 16.0 {
                let d = c::dist_sq(kp, p);
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, kp));
                }
            }
        }
        goal = best.map(|(_, at)| at);
    }
    let yaw = me.rotation(host).map_or(0.0, |r| r[0]);
    let goal = goal.unwrap_or_else(|| away_point(p, t, 8.0 + c::rand_int(9) as f64, yaw));
    BRAINS.with(me.id(), |b| b.flee_to = Some(goal));
    if !fleeing {
        let _ = sync::set_flag(host, me, FLAG_COWER, true);
    }
}

// ---- Wyrm-killer dread (`KoboldTribute`) ----

/// Killed a dread dragon in the last 3 in-game days.
pub fn is_dreaded(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let Some(at) = SLEW_AT
        .get(host, Holder::Player(player.uuid()))
        .ok()
        .flatten()
    else {
        return false;
    };
    let now = player
        .entity()
        .level(host)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0);
    dreaded_at(now, at)
}

pub fn dreaded_at(now: i64, slew_at: i64) -> bool {
    let since = now - slew_at;
    (0..DREAD_TICKS).contains(&since)
}

/// `player` slew `dragon` (a [`DREAD`] kind): kobolds dread them for 3 days. The reputation loss
/// itself comes from the faction file.
pub fn mark_dragon_slayer(host: &mut dyn ServerHost, player: PlayerRef, dragon_kind: &str) {
    let now = player
        .entity()
        .level(host)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0);
    let _ = SLEW_AT.set(host, Holder::Player(player.uuid()), Some(now));
    log::info!(
        "[Kobold] {} slew {dragon_kind}: kobolds dread them for 3 days",
        player.name(host).unwrap_or_default()
    );
}

/// Clears the dread (`/rep <player> dndclasses:kobolds reset`).
pub fn forget_dragon_slayer(host: &mut dyn ServerHost, player: u128) {
    let _ = SLEW_AT.set(host, Holder::Player(player), None);
}

/// `Hooks::living_death` for any entity: a player (or their pet) killing a dread dragon.
pub fn on_any_death(host: &mut dyn ServerHost, kind: &str, killer: i32) {
    if !DREAD.contains(&kind) || killer <= 0 {
        return;
    }
    let Some(k) = host.entity(killer as u32) else {
        return;
    };
    let player = c::as_player(host, k).or_else(|| {
        let owner = LivingRef::new(k).owner(host)?;
        host.player(owner)
    });
    if let Some(player) = player {
        mark_dragon_slayer(host, player, kind);
    }
}

/// Kobolds that see a dragon-slayer chirp a warning, once per 30 s.
fn warn_of_wyrm_killer(host: &mut dyn ServerHost, me: EntityRef, age: i64) {
    if age - BRAINS.read(me.id(), |b| b.last_warn) < WARN_COOLDOWN
        && BRAINS.read(me.id(), |b| b.last_warn) != 0
    {
        return;
    }
    let p = c::pos(host, me);
    let players = me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default();
    for player in players {
        let e = player.entity();
        if !c::is_alive(host, e) || player.is_spectator(host).unwrap_or(false) {
            continue;
        }
        if c::dist_sq(c::pos(host, e), p) > 16.0 * 16.0 || !is_dreaded(host, player) {
            continue;
        }
        if !LivingRef::new(me)
            .has_line_of_sight(host, e)
            .unwrap_or(false)
        {
            continue;
        }
        BRAINS.with(me.id(), |b| b.last_warn = age.max(1));
        c::sound(host, me, "minecraft:entity.fox.screech", 1.0, 1.6);
        let name = Text::literal(me.name(host).unwrap_or_default());
        let line = crate::items::colored(
            Text::translate("entity.dndclasses.kobold.wyrm_killer", vec![name]),
            "gold",
        );
        let _ = player.action_bar(host, line);
        log::info!(
            "[Kobold] {} spots the wyrm-killer {}",
            me.name(host).unwrap_or_default(),
            player.name(host).unwrap_or_default()
        );
        return;
    }
}

/// The Dragon Tribute Bowl's block id.
pub const TRIBUTE_BOWL: &str = "dndclasses:dragon_tribute_bowl";

/// Block parts of the kobolds' own blocks (from `entities::register`).
pub fn register_blocks(r: &mut dyn mod_api::Registrar) {
    crate::blocks::on_block(r, TRIBUTE_BOWL, TributeBowl);
    super::kobold_snare::register(r);
}

/// Java `TributeBowlBlock`: using gold on the bowl is tribute ([`offer_tribute`]); anything else passes.
struct TributeBowl;

#[mod_api::horizon_part]
impl mod_api::BlockPart for TributeBowl {
    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::UseItemOnEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        let click = event.click;
        let held = click.stack?;
        let value = tribute_value(&crate::items::stack::item_id(host, held));
        if value <= 0 {
            return None;
        }
        if click.side == mod_api::LogicalSide::Server
            && let Some(player) = host.player(click.player)
        {
            offer_tribute(host, player, click.hand, held, value, click.pos);
        }
        Some(mod_api::InteractionResult::Success)
    }
}

/// `KoboldTribute.offer`: `player` drops one of `held` (worth `value`) in the bowl at `pos`, for Kobold Tribes
/// standing up to [`TRIBUTE_DAILY_CAP`] a day; at the cap the bowl refuses it and the item stays.
fn offer_tribute(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    held: &mod_api::ItemStack,
    value: i32,
    pos: [i32; 3],
) {
    use crate::faction::{self, Cap, Entry, Source};
    use crate::quest::util::{Color, TextExt};
    let Some(kobolds) = faction::get(ids::KOBOLDS) else {
        return;
    };
    let uuid = player.uuid();
    let name = player.name(host).unwrap_or_default();
    let item = crate::items::stack::item_id(host, held);
    let before = faction::value(host, uuid, &kobolds);
    faction::change(
        host,
        uuid,
        Source::Tribute,
        &[Entry {
            faction: ids::KOBOLDS.to_owned(),
            delta: value,
            cap: Cap::Tribute,
            limit: TRIBUTE_DAILY_CAP,
        }],
    );
    let gained = faction::value(host, uuid, &kobolds) - before;
    if gained <= 0 && !faction::ignored(host, uuid) {
        let line =
            Text::translate("block.dndclasses.dragon_tribute_bowl.full", vec![]).color(Color::Gray);
        let _ = player.action_bar(host, line);
        log::info!(
            "[Kobold] {name} offers {item} at the tribute bowl: the bowl is heaped (daily cap)"
        );
        return;
    }
    if !crate::blocks::is_creative(host, player)
        && let Some(living) = host.living(player.entity())
    {
        let _ = living.set_hand_item(host, hand, held.clone().shrink(1));
    }
    let Some(level) = player.entity().level(host) else {
        return;
    };
    let at = crate::blocks::centre(pos);
    level.play_sound(
        host,
        "minecraft:block.chain.place",
        at,
        mod_api::SoundSource::Blocks,
        1.0,
        1.4,
    );
    if let Some(key) = c::particle("minecraft:wax_on") {
        level.send_particles(
            host,
            &mod_api::ParticleOptions::simple(key),
            None,
            at,
            [0.25, 0.1, 0.25],
            0.0,
            6,
        );
    }
    let line = Text::translate(
        "block.dndclasses.dragon_tribute_bowl.accepted",
        vec![Text::literal(gained.to_string()), kobolds.display_name()],
    )
    .color(Color::Gold);
    let _ = player.action_bar(host, line);
    log::info!("[Kobold] {name} pays tribute ({item}): +{gained} Kobold Tribes");
}

/// What tribute an item is worth in a Dragon Tribute Bowl (0 for none).
pub fn tribute_value(item: &str) -> i32 {
    match item {
        "minecraft:gold_ingot" => TRIBUTE_INGOT,
        "minecraft:gold_block" => TRIBUTE_BLOCK,
        "dndclasses:kobold_trinket" => TRIBUTE_TRINKET,
        _ => 0,
    }
}

// ---- The warren law (Java `KoboldWarrenLaw`) ----

/// `KoboldWarrenLaw.WITNESS_RANGE`: kobolds this close who can see the player witness it.
pub const WARREN_WITNESS_RANGE: f64 = 24.0;
/// Every kobold this close to the witness turns on the offender.
pub const WARREN_RANGE: f64 = 48.0;
/// A broken egg clutch, seen or not: standing with the Kobold Tribes.
pub const EGG_PENALTY: i32 = -30;

/// `KoboldWarrenLaw.witnesses`: living kobolds within [`WARREN_WITNESS_RANGE`] of `pos` that can see `player`.
pub fn warren_witnesses(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    player: PlayerRef,
    pos: [i32; 3],
) -> Vec<EntityRef> {
    let r = WARREN_WITNESS_RANGE;
    let min = [pos[0] as f64 - r, pos[1] as f64 - r, pos[2] as f64 - r];
    let max = [
        pos[0] as f64 + 1.0 + r,
        pos[1] as f64 + 1.0 + r,
        pos[2] as f64 + 1.0 + r,
    ];
    level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| {
            is_kobold(e.id())
                && c::is_alive(host, *e)
                && LivingRef::new(*e)
                    .has_line_of_sight(host, player.entity())
                    .unwrap_or(false)
        })
        .collect()
}

/// `KoboldWarrenLaw.provoke`: every living kobold within [`WARREN_RANGE`] of `witness` goes for `player`, whatever
/// their standing, for the fight and 30 s after.
pub fn warren_provoke(host: &mut dyn ServerHost, witness: EntityRef, player: PlayerRef) {
    let p = c::pos(host, witness);
    let r = WARREN_RANGE;
    let warren: Vec<EntityRef> = c::living_in(
        host,
        witness,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    )
    .into_iter()
    .filter(|e| BRAINS.contains(e.id()) && c::is_alive(host, *e))
    .collect();
    for kobold in warren {
        let age = age(host, kobold);
        provoke(kobold.id(), player.uuid(), age);
        if let Some(mob) = host.mob(kobold) {
            mob.set_target(host, Some(LivingRef::new(player.entity())));
        }
    }
}

/// `KoboldWarrenLaw.eggClutchBroken`: [`EGG_PENALTY`] with the Kobold Tribes whether a kobold sees it or not ("the
/// warren will know"), and if one does, the warren comes for the player. Creative, spectators and DMs are let be.
pub fn egg_clutch_broken(host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3]) {
    use crate::quest::util::{Color, TextExt};
    if player.is_creative(host).unwrap_or(false)
        || player.is_spectator(host).unwrap_or(false)
        || crate::dm::is_dm(host, player.uuid())
    {
        return;
    }
    crate::faction::add(
        host,
        player.uuid(),
        ids::KOBOLDS,
        EGG_PENALTY,
        crate::faction::Source::Theft,
    );
    let Some(level) = player.entity().level(host) else {
        return;
    };
    let witnesses = warren_witnesses(host, level, player, pos);
    log::info!(
        "[Grudges] {} broke a kobold egg clutch at {pos:?}: {EGG_PENALTY} Kobold Tribes, {} witness(es)",
        player.name(host).unwrap_or_default(),
        witnesses.len()
    );
    let Some(&first) = witnesses.first() else {
        return;
    };
    c::sound(host, first, "minecraft:entity.fox.screech", 1.5, 1.4);
    let line = Text::translate("message.dndclasses.kobold_warren.eggs", vec![]).color(Color::Red);
    let _ = player.action_bar(host, line);
    warren_provoke(host, first, player);
}

// ---- Natural packs (`KoboldPacks`) ----

/// `Hooks::mob_spawned`: a kobold the world spawned brings 2-4 more round it (50% Kobold, 35%
/// Slinger, 15% Trapmaker), and a 10% chance of a Dragonshield leading them.
pub fn mob_spawned(
    host: &mut dyn ServerHost,
    dimension: &str,
    kind: &str,
    pos: [f64; 3],
    natural: bool,
) {
    if !natural || Kind::of(kind).is_none() {
        return;
    }
    let Some(level) = host.level(dimension) else {
        return;
    };
    let extra = PACK_MIN_EXTRA + c::rand_int(PACK_MAX_EXTRA - PACK_MIN_EXTRA + 1);
    let mut spawned = 0;
    for _ in 0..extra {
        let roll = c::rand_f32();
        let kind = if roll < 0.50 {
            KOBOLD
        } else if roll < 0.85 {
            SLINGER
        } else {
            TRAPMAKER
        };
        spawned += spawn_near(host, level, pos, kind) as i32;
    }
    if c::rand_f32() < LEADER_CHANCE && spawn_near(host, level, pos, DRAGONSHIELD) {
        spawned += 1;
    }
    log::debug!(
        "[Kobold] a pack of {} at {:.0} {:.0} {:.0}",
        spawned + 1,
        pos[0],
        pos[1],
        pos[2]
    );
}

fn spawn_near(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    first: [f64; 3],
    kind: &str,
) -> bool {
    let (w, h) = if kind == DRAGONSHIELD {
        (0.6, 1.1)
    } else {
        (0.5, 0.95)
    };
    let base = [
        first[0].floor() as i32,
        first[1].floor() as i32,
        first[2].floor() as i32,
    ];
    for _ in 0..4 {
        let x = base[0] + c::rand_int(7) - 3;
        let z = base[2] + c::rand_int(7) - 3;
        // Same floor, or the nearest one within a couple of blocks.
        for dy in 0..=2 {
            for y in [base[1] + dy, base[1] - dy] {
                let at = [x as f64 + 0.5, y as f64, z as f64 + 0.5];
                let body = [
                    at[0] - w / 2.0,
                    at[1],
                    at[2] - w / 2.0,
                    at[0] + w / 2.0,
                    at[1] + h,
                    at[2] + w / 2.0,
                ];
                let floor = [
                    x as f64 + 0.25,
                    y as f64 - 0.5,
                    z as f64 + 0.25,
                    x as f64 + 0.75,
                    y as f64 - 0.01,
                    z as f64 + 0.75,
                ];
                if !level.has_collisions(host, body).unwrap_or(true)
                    && level.has_collisions(host, floor).unwrap_or(false)
                {
                    // `SpawnReason.EVENT`, so it doesn't bring a pack of its own.
                    return level
                        .spawn_mob(host, kind, at, SpawnReason::Event)
                        .is_some();
                }
            }
        }
    }
    false
}

// ---- Slinger ----

fn tick_slinger(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>, age: i64) {
    let volley = BRAINS.with(me.id(), |b| {
        if b.sling_cooldown > 0 {
            b.sling_cooldown -= 1;
        }
        if b.stab_cooldown > 0 {
            b.stab_cooldown -= 1;
        }
        match b.volley {
            Some((at, t)) if age >= at => {
                b.volley = None;
                Some(t)
            }
            _ => None,
        }
    });
    if let Some(t) = volley
        .and_then(|id| host.entity(id))
        .filter(|t| c::is_alive(host, *t))
    {
        sling(host, me, t);
    }
    let Some(t) = target else {
        return;
    };
    if BRAINS.read(me.id(), |b| b.scared.is_some()) {
        return;
    }
    let d = c::dist_sq(c::pos(host, me), c::pos(host, t)).sqrt();
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, t)
        .unwrap_or(false);
    let (brave, stab_ready) = BRAINS.read(me.id(), |b| (b.wants_melee, b.stab_cooldown <= 0));
    // Cornered and brave, it stabs with its dagger.
    if stab_ready && brave && d < 2.0 {
        BRAINS.with(me.id(), |b| b.stab_cooldown = 20);
        jab(host, me, t);
    }
    let ready = BRAINS.read(me.id(), |b| b.sling_cooldown <= 0 && b.volley.is_none());
    if sees && d <= SLING_RANGE && ready {
        call_volley(host, me, t, age);
    }
}

/// `KoboldVolleys.call`: `caller` slings now, and every other slinger within
/// [`VOLLEY_CALL_RANGE`] that sees the target and is nearly ready joins in a few ticks later.
fn call_volley(host: &mut dyn ServerHost, caller: EntityRef, target: EntityRef, age: i64) {
    let joining: Vec<EntityRef> = kobolds_near(host, caller, VOLLEY_CALL_RANGE)
        .into_iter()
        .filter(|o| kind_of(o.id()) == Some(Kind::Slinger) && BRAINS.contains(o.id()))
        .filter(|o| {
            BRAINS.read(o.id(), |b| {
                b.sling_cooldown <= VOLLEY_READY_WINDOW && b.volley.is_none() && b.scared.is_none()
            })
        })
        .filter(|o| {
            LivingRef::new(*o)
                .has_line_of_sight(host, target)
                .unwrap_or(false)
        })
        .collect();
    if !joining.is_empty() {
        c::sound(host, caller, "minecraft:entity.fox.screech", 1.2, 1.8);
    }
    sling(host, caller, target);
    for other in &joining {
        let other_age = self::age(host, *other);
        let delay = c::rand_int(VOLLEY_MAX_DELAY + 1) as i64;
        BRAINS.with(other.id(), |b| {
            b.volley = Some((other_age + delay, target.id()))
        });
    }
    if !joining.is_empty() {
        let what = format!("volley ({} slingers)", joining.len() + 1);
        c::log_action(host, caller, &what, Some(target));
        log::info!(
            "[Kobold] {} calls a volley at {} ({} slingers, t={age})",
            caller.name(host).unwrap_or_default(),
            target.name(host).unwrap_or_default(),
            joining.len() + 1
        );
    }
}

/// `ThrownEntity.setVelocity(x, y, z, speed, divergence)`: along the direction with a gaussian
/// wobble of 0.0075 × divergence, times speed.
pub fn throw_velocity(dir: [f64; 3], speed: f64, divergence: f64, gauss: [f64; 3]) -> [f64; 3] {
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
        .sqrt()
        .max(1.0e-9);
    let mut v = [0.0; 3];
    for i in 0..3 {
        v[i] = (dir[i] / len + gauss[i] * 0.0075 * divergence) * speed;
    }
    v
}

fn gaussian() -> f64 {
    // Box-Muller from two uniforms.
    let u1 = (c::rand_f32() as f64).max(1.0e-7);
    let u2 = c::rand_f32() as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// Slings one stone at `target` and restarts the cooldown.
pub fn sling(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let cooldown =
        SLING_COOLDOWN - SLING_COOLDOWN_JITTER + c::rand_int(SLING_COOLDOWN_JITTER * 2 + 1);
    BRAINS.with(me.id(), |b| b.sling_cooldown = cooldown);
    let Some(level) = me.level(host) else {
        return;
    };
    let Some(dimension) = level.dimension().id(host) else {
        return;
    };
    let p = c::pos(host, me);
    let start = [p[0], c::eye_y(host, me) - 0.1, p[2]];
    let t = c::pos(host, target);
    let (dx, dz) = (t[0] - p[0], t[2] - p[2]);
    let dy = c::body_y(host, target, 0.5) - start[1];
    let flat = (dx * dx + dz * dz).sqrt();
    let wide = is_sunlit(host, me) && c::rand_f32() < SUN_MISS_CHANCE;
    let spread = if wide {
        SLING_SPREAD * 4.0
    } else {
        SLING_SPREAD
    };
    let v = throw_velocity(
        [dx, dy + flat * 0.13, dz],
        SLING_SPEED,
        spread,
        [gaussian(), gaussian(), gaussian()],
    );
    let mut nbt = Compound::new();
    nbt.insert(
        "Motion".into(),
        Tag::List(v.iter().map(|m| Tag::Double(m.to_bits())).collect()),
    );
    if let Some(id) = host.summon(&dimension, SLING_STONE, start, nbt) {
        let _ = crate::items::weapons::SLING_DAMAGE.set(host, Holder::Entity(id), SLING_DAMAGE);
        if let Some(stone) = host.entity(id).and_then(|e| host.projectile(e)) {
            stone.set_owner(host, Some(me));
        }
    }
    let _ = sync::trigger(host, me, "sling");
    c::sound(
        host,
        me,
        "minecraft:entity.snowball.throw",
        0.8,
        0.6 + c::rand_f32() * 0.2,
    );
    c::log_action(
        host,
        me,
        if wide { "sling (wide)" } else { "sling" },
        Some(target),
    );
    log::info!(
        "[Kobold] {} slings at {} (t={}{})",
        me.name(host).unwrap_or_default(),
        target.name(host).unwrap_or_default(),
        c::game_time(host, me),
        if wide { ", wide" } else { "" }
    );
    c::face_towards(host, me, t);
}

/// `Hooks::projectile_impact`: a sling stone (any sling's: this package owns
/// `SlingStoneEntity`) and a Dragonshield's shield. Returns true to cancel the impact.
pub fn projectile_impact(
    host: &mut dyn ServerHost,
    event: &mod_api::ProjectileImpactEvent<'_>,
) -> bool {
    if let Some(hit) = event.entity
        && kind_of(hit) == Some(Kind::Dragonshield)
        && shield_blocks(host, event.projectile, hit)
    {
        return true;
    }
    if event.kind != SLING_STONE {
        return false;
    }
    let Some(stone) = host.entity(event.projectile) else {
        return false;
    };
    if let Some(hit) = event.entity {
        // Kobolds never hurt each other: their stones pass through the pack.
        if is_kobold(event.owner) && is_kobold(hit) {
            return true;
        }
        let damage = crate::items::weapons::SLING_DAMAGE
            .get(host, Holder::Entity(stone.id()))
            .unwrap_or(4.0);
        let owner = if event.owner != 0 {
            host.entity(event.owner)
        } else {
            None
        };
        if let Some(victim) = host.entity(hit) {
            victim.hurt(host, "minecraft:thrown", damage, Some(stone), owner);
        }
    }
    c::particles(
        host,
        stone,
        "minecraft:smoke",
        event.at,
        8,
        [0.1, 0.1, 0.1],
        0.05,
    );
    stone.discard(host);
    true
}

/// A Dragonshield's shield stops half the projectiles that come at it from the front.
fn shield_blocks(host: &mut dyn ServerHost, projectile: u32, shield: u32) -> bool {
    let (Some(p), Some(me)) = (host.entity(projectile), host.entity(shield)) else {
        return false;
    };
    let yaw = (me.rotation(host).map_or(0.0, |r| r[0]) as f64).to_radians();
    let facing = [-yaw.sin(), yaw.cos()];
    let (a, b) = (c::pos(host, me), c::pos(host, p));
    if !in_front(facing, [b[0] - a[0], b[2] - a[2]]) || c::rand_f32() >= SHIELD_BLOCK_CHANCE {
        return false;
    }
    c::sound(host, me, "minecraft:item.shield.block", 1.0, 1.0);
    if let Some(proj) = host.projectile(p) {
        proj.deflect(
            host,
            mod_api::Deflection::Reverse,
            Some(me),
            None,
            false,
            [0.2, 0.2, 0.2],
        );
    }
    log::info!(
        "[Kobold] {} blocks a projectile with its shield",
        me.name(host).unwrap_or_default()
    );
    true
}

/// Whether `towards` (flat) is in front of `facing` (flat).
pub fn in_front(facing: [f64; 2], towards: [f64; 2]) -> bool {
    facing[0] * towards[0] + facing[1] * towards[1] > 0.0
}

// ---- Dragonshield ----

fn tick_dragonshield(host: &mut dyn ServerHost, me: EntityRef, age: i64) {
    if age % RALLY_INTERVAL != 0 {
        return;
    }
    // The dragon's blessing: immune to fire.
    c::effect(host, me, "minecraft:fire_resistance", 400, 0, true, false);
    for kobold in kobolds_near(host, me, LEADER_RANGE) {
        c::effect(host, kobold, "minecraft:speed", 40, 0, true, false);
    }
}

// ---- Trapmaker and snares (`KoboldSnares`) ----

fn tick_trapmaker(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>, age: i64) {
    // TODO(horizon-api): the Trapmaker is a `zombie` template, which the merchants API doesn't reach (it narrows
    // villagers and wandering traders only), and there's no way to open a trade screen without a trader. So its
    // trades (`KoboldTrades`, Friendly and up, else "entity.dndclasses.kobold_trapmaker.refuses") aren't offered.
    tick_rearm(host, me, target.is_some(), age);
    let Some(t) = target else {
        return;
    };
    if age < BRAINS.read(me.id(), |b| b.next_snare_at) {
        return;
    }
    let next = if place_near(host, me, t) {
        SNARE_INTERVAL
    } else {
        20
    };
    BRAINS.with(me.id(), |b| b.next_snare_at = age + next);
}

/// `KoboldRearmGoal`: out of a fight, a Trapmaker picks the nearest spent or disarmed kobold trap within
/// [`REARM_RANGE`] (every [`REARM_SCAN_INTERVAL`] ticks), walks there ([`RearmWalk`]), tinkers for
/// [`REARM_WORK_TICKS`] ("tink tink", sparks) and re-arms it. It gives up after [`REARM_GIVE_UP_TICKS`] or a fight,
/// and then looks again three scans later.
fn tick_rearm(host: &mut dyn ServerHost, me: EntityRef, fighting: bool, age: i64) {
    let job = BRAINS.read(me.id(), |b| b.rearm.clone());
    let Some(mut job) = job else {
        if fighting || age < BRAINS.read(me.id(), |b| b.next_rearm_scan) {
            return;
        }
        BRAINS.with(me.id(), |b| b.next_rearm_scan = age + REARM_SCAN_INTERVAL);
        let Some(level) = me.level(host) else { return };
        let at = c::pos(host, me);
        let from = [
            at[0].floor() as i32,
            at[1].floor() as i32,
            at[2].floor() as i32,
        ];
        let found = crate::world::traps::needing_repair(host, level, from, REARM_RANGE)
            .into_iter()
            .find_map(|t| t.load(host).map(|d| (t.work_spot(host, &d), t)));
        if let Some((spot, trap)) = found {
            BRAINS.with(me.id(), |b| {
                b.rearm = Some(Rearm {
                    trap,
                    spot,
                    ticks: 0,
                    working: 0,
                })
            });
        }
        return;
    };
    if fighting || job.ticks >= REARM_GIVE_UP_TICKS || !job.trap.needs_repair(host) {
        BRAINS.with(me.id(), |b| {
            b.rearm = None;
            b.next_rearm_scan = age + REARM_SCAN_INTERVAL * 3;
        });
        return;
    }
    job.ticks += 1;
    if !in_reach(c::pos(host, me), job.spot) {
        job.working = 0;
        BRAINS.with(me.id(), |b| b.rearm = Some(job));
        return;
    }
    let spot = job.spot;
    if job.working % 10 == 0 {
        job.trap.level.play_sound(
            host,
            "minecraft:block.anvil.land",
            [
                spot[0].floor() + 0.5,
                spot[1].floor() + 0.5,
                spot[2].floor() + 0.5,
            ],
            mod_api::SoundSource::Hostile,
            0.25,
            2.0,
        );
        c::particles(
            host,
            me,
            "minecraft:electric_spark",
            [spot[0], spot[1] + 0.2, spot[2]],
            4,
            [0.3, 0.1, 0.3],
            0.05,
        );
    }
    job.working += 1;
    if job.working < REARM_WORK_TICKS {
        BRAINS.with(me.id(), |b| b.rearm = Some(job));
        return;
    }
    let name = me.name(host).unwrap_or_else(|| "Kobold Trapmaker".into());
    let kind = job.trap.load(host).map(|d| d.kind.id()).unwrap_or("?");
    log::info!("[Trap] kobold rearm {kind} at {:?} ({name})", job.trap.pos);
    job.trap
        .rearm_saved(host, &format!("kobold rearm by {name}"));
    // Java's goal stops once the trap is armed again, which waits the longer rescan.
    BRAINS.with(me.id(), |b| {
        b.rearm = None;
        b.next_rearm_scan = age + REARM_SCAN_INTERVAL * 3;
    });
}

fn is_snare(host: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3]) -> bool {
    level
        .block_state(host, pos)
        .and_then(|s| host.block_state_string(s))
        .is_some_and(|s| s.starts_with(SNARE_BLOCK))
}

/// The positions to try, nearest first from a random start: `MIN..=MAX` blocks from the target
/// back towards the trapmaker.
pub fn snare_distances(first: i32) -> Vec<i32> {
    let span = SNARE_MAX_DISTANCE - SNARE_MIN_DISTANCE + 1;
    (0..span)
        .map(|i| SNARE_MIN_DISTANCE + (first - SNARE_MIN_DISTANCE + i).rem_euclid(span))
        .collect()
}

/// `trapmaker` hides a snare in `target`'s path; false if there's nowhere to put one.
fn place_near(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) -> bool {
    let Some(level) = me.level(host) else {
        return false;
    };
    let mut mine = BRAINS.read(me.id(), |b| b.snares.clone());
    mine.retain(|p| is_snare(host, level, *p));
    let full = mine.len() >= SNARE_MAX_ACTIVE;
    BRAINS.with(me.id(), |b| b.snares = mine);
    if full {
        return false;
    }
    let from = c::pos(host, target);
    let to = c::pos(host, me);
    let (mut dx, mut dz) = (to[0] - from[0], to[2] - from[2]);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 1.0e-2 {
        return false;
    }
    (dx, dz) = (dx / len, dz / len);
    let first = SNARE_MIN_DISTANCE + c::rand_int(SNARE_MAX_DISTANCE - SNARE_MIN_DISTANCE + 1);
    for d in snare_distances(first) {
        let column = [
            (from[0] + dx * d as f64).floor() as i32,
            from[1].floor() as i32,
            (from[2] + dz * d as f64).floor() as i32,
        ];
        for dy in [0, 1, -1] {
            let pos = [column[0], column[1] + dy, column[2]];
            if let Some(water) = can_set_at(host, level, pos) {
                place(host, level, pos, me, water);
                BRAINS.with(me.id(), |b| b.snares.push(pos));
                return true;
            }
        }
    }
    false
}

/// Air or still water above a full solid floor: Some(waterlogged).
fn can_set_at(host: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3]) -> Option<bool> {
    let state = level
        .block_state(host, pos)
        .and_then(|s| host.block_state_string(s))?;
    let water = state == "minecraft:water[level=0]";
    let air = matches!(state.as_str(), "minecraft:air" | "minecraft:cave_air");
    if !air && !water {
        return None;
    }
    // `isSideSolidFullSquare(UP)` of the block below, as a full-box collision test.
    let below = [
        pos[0] as f64 + 0.05,
        pos[1] as f64 - 0.95,
        pos[2] as f64 + 0.05,
        pos[0] as f64 + 0.95,
        pos[1] as f64 - 0.05,
        pos[2] as f64 + 0.95,
    ];
    level
        .has_collisions(host, below)
        .unwrap_or(false)
        .then_some(water)
}

/// Sets a kobold's snare at `pos` (also for the world's warrens and commands).
pub fn place(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: [i32; 3],
    kobold: EntityRef,
    water: bool,
) {
    let Some(state) = host.block_state_id(&format!("{SNARE_BLOCK}[waterlogged={water}]")) else {
        return;
    };
    if !level
        .set_block(host, pos, state, crate::blocks::notify_all())
        .unwrap_or(false)
    {
        return;
    }
    let now = c::game_time(host, kobold);
    if let Some(uuid) = kobold.known_uuid(host) {
        super::kobold_snare::set_kobold_owner(host, level, pos, uuid, now + SNARE_LIFETIME);
    }
    let at = [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5];
    level.play_sound(
        host,
        "minecraft:block.azalea_leaves.place",
        at,
        mod_api::SoundSource::Hostile,
        0.6,
        1.2,
    );
    let target = host
        .mob(kobold)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    c::log_action(
        host,
        kobold,
        &format!("snare at {} {} {}", pos[0], pos[1], pos[2]),
        target,
    );
    log::info!(
        "[Kobold] {} sets a snare at {} {} {}",
        kobold.name(host).unwrap_or_default(),
        pos[0],
        pos[1],
        pos[2]
    );
}

/// `victim` stepped into the snare at `pos` (`KoboldSnares.spring`, from the snare block's
/// `entity_inside`): trap damage and a DEX save, or Restrained. Spared victims
/// ([`super::kobold_snare::spares`]) leave it be.
pub fn spring(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: [i32; 3],
    victim: EntityRef,
) {
    if !is_snare(host, level, pos) {
        return;
    }
    let Some(data) = super::kobold_snare::load(host, level, pos) else {
        return;
    };
    if super::kobold_snare::spares(host, data, victim) {
        return;
    }
    let state = level
        .block_state(host, pos)
        .and_then(|s| host.block_state_string(s));
    clear_snare(host, level, pos);
    if let (Some(key), Some(state)) = (c::particle("minecraft:block"), state)
        && let Some(id) = host.block_state_id(&state)
    {
        level.send_particles(
            host,
            &mod_api::ParticleOptions::simple(key),
            Some(id),
            [
                pos[0] as f64 + 0.5,
                pos[1] as f64 + 0.1,
                pos[2] as f64 + 0.5,
            ],
            [0.3, 0.05, 0.3],
            0.05,
            12,
        );
    }
    let at = [
        pos[0] as f64 + 0.5,
        pos[1] as f64 + 0.1,
        pos[2] as f64 + 0.5,
    ];
    level.play_sound(
        host,
        "minecraft:block.tripwire.click_on",
        at,
        mod_api::SoundSource::Blocks,
        1.0,
        0.8,
    );
    log::info!(
        "[Kobold] {} steps in the snare at {} {} {}",
        victim.name(host).unwrap_or_default(),
        pos[0],
        pos[1],
        pos[2]
    );
    victim.hurt(host, "dndclasses:trap", SNARE_DAMAGE, None, None);
    let save = d20::roll_save(host, victim, Ability::Dex, SNARE_DC, SNARE_SAVE);
    if let Some(player) = c::as_player(host, victim) {
        let key = if save.succeeded {
            "save.dndclasses.kobold_snare.success"
        } else {
            "save.dndclasses.kobold_snare.failure"
        };
        let _ = player.action_bar(host, Text::translate(key, vec![]));
    }
    if !save.succeeded && c::is_alive(host, victim) {
        d20::apply_with_repeat_save(
            host,
            victim,
            Condition::Restrained,
            None,
            SNARE_RESTRAIN_TICKS,
            Ability::Str,
            SNARE_DC,
            SNARE_REPEAT_TICKS,
        );
    }
}

fn clear_snare(host: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3]) {
    let water = level
        .block_state(host, pos)
        .and_then(|s| host.block_state_string(s))
        .is_some_and(|s| s.contains("waterlogged=true"));
    let to = if water {
        "minecraft:water"
    } else {
        "minecraft:air"
    };
    if let Some(state) = host.block_state_id(to) {
        let _ = level.set_block(host, pos, state, crate::blocks::notify_all());
    }
    if let Some(dimension) = level.dimension().id(host) {
        super::kobold_snare::forget(&dimension, pos);
    }
}

// ---- Client ----

pub struct KoboldVisual(Kind);

impl GeoVisual for KoboldVisual {
    fn asset(&self) -> &'static str {
        "kobold"
    }
    fn texture(&self, view: &AnimView<'_>) -> &'static str {
        const SKINS: [&str; 5] = [
            "dndclasses:entity/kobold/kobold_0",
            "dndclasses:entity/kobold/kobold_1",
            "dndclasses:entity/kobold/kobold_2",
            "dndclasses:entity/kobold/kobold_3",
            "dndclasses:entity/kobold/kobold_4",
        ];
        SKINS[((view.flags >> VARIANT_SHIFT) & 7) as usize % SKINS.len()]
    }
    fn scale(&self) -> f32 {
        if self.0 == Kind::Dragonshield {
            1.15
        } else {
            1.0
        }
    }
    fn turns_head(&self) -> bool {
        true
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(FLAG_COWER) {
            "cower"
        } else if view.moving {
            "walk"
        } else {
            "idle"
        })
    }
    /// Only the gear it carries: a Kobold's spear, a Slinger's sling, a Trapmaker's hook-knife, a
    /// Dragonshield's spear, shield and crest.
    fn adjust(
        &self,
        asset: &crate::entities::geo::GeoAsset,
        _view: &AnimView<'_>,
        pose: &mut [crate::entities::geo::controller::BonePose],
    ) {
        let k = self.0;
        let hidden = [
            ("spear", matches!(k, Kind::Slinger | Kind::Trapmaker)),
            ("sling", k != Kind::Slinger),
            ("knife", k != Kind::Trapmaker),
            ("shield", k != Kind::Dragonshield),
            ("crest", k != Kind::Dragonshield),
        ];
        for (bone, hide) in hidden {
            if hide
                && let Some(i) = asset.model.bone(bone)
                && let Some(p) = pose.get_mut(i)
            {
                p.scale = [0.0; 3];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn away_point_runs_straight_off() {
        let p = away_point([0.0, 64.0, 0.0], [3.0, 64.0, 0.0], 8.0, 0.0);
        assert!((p[0] + 8.0).abs() < 1e-9 && p[2].abs() < 1e-9);
        // Standing together: along its facing (yaw 0 faces +z).
        let q = away_point([0.0, 64.0, 0.0], [0.0, 64.0, 0.0], 8.0, 0.0);
        assert!((q[2] - 8.0).abs() < 1e-9);
    }

    #[test]
    fn snare_distances_cover_three_to_six_from_a_random_start() {
        assert_eq!(snare_distances(5), vec![5, 6, 3, 4]);
        assert_eq!(snare_distances(3), vec![3, 4, 5, 6]);
    }

    #[test]
    fn dread_lasts_three_days() {
        assert!(dreaded_at(1000, 1000));
        assert!(dreaded_at(1000 + DREAD_TICKS - 1, 1000));
        assert!(!dreaded_at(1000 + DREAD_TICKS, 1000));
        assert!(!dreaded_at(500, 1000));
    }

    #[test]
    fn day_matches_vanilla_clear_sky() {
        assert!(is_day(1000));
        assert!(is_day(12999));
        assert!(!is_day(18000));
        assert!(is_day(23500));
    }

    #[test]
    fn shield_covers_the_front_half() {
        assert!(in_front([0.0, 1.0], [0.2, 3.0]));
        assert!(!in_front([0.0, 1.0], [0.2, -3.0]));
    }

    #[test]
    fn tribute_values() {
        assert_eq!(tribute_value("minecraft:gold_ingot"), 2);
        assert_eq!(tribute_value("minecraft:gold_block"), 18);
        assert_eq!(tribute_value("dndclasses:kobold_trinket"), 1);
        assert_eq!(tribute_value("minecraft:diamond"), 0);
    }

    #[test]
    fn throw_velocity_without_wobble_is_unit_times_speed() {
        let v = throw_velocity([3.0, 0.0, 4.0], 1.6, 2.0, [0.0; 3]);
        assert!((v[0] - 0.96).abs() < 1e-9 && (v[2] - 1.28).abs() < 1e-9);
    }
}
