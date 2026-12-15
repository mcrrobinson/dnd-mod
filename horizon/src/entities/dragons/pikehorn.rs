//! The River Pikehorn (Java `RiverPikehornEntity`, `FireBreathGoal`): a small river dragon that never flies. It
//! breathes fire from a few blocks away and bites up close; wild ones keep to themselves, but the group fights
//! back when one is hit. Raw fish tames one (1 in 3) and heals a tamed one by 4; its owner sits it with an empty
//! hand.
//!
//! The SDK can mark a mob tamed but not give it an owner, so the owner is kept in the Pikehorn's own attachment
//! and its following is done here (the wolf template's owner goals never see an owner).

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, GeneralEntityTickEvent, Goal,
    GoalContext, GoalFlags, GoalRegistrar, Hand, Holder, LivingRef, PlayerRef, ServerHost,
};

use super::breath::{self, Spec};
use crate::core::nbt;
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::settlement::anger::{ints_uuid, uuid_ints};

pub const ID: &str = "dndclasses:river_pikehorn";
pub const BREATH_DC: i32 = 10;
/// `FireBreath(this, head, ..., 7.0, 2.0F)`.
pub const BREATH: Spec = Spec::fire(7.0, 2.0, BREATH_DC, [0.7, 0.55]);
/// `FireBreathGoal(this, 3.0)` and its cooldown.
pub const BREATH_MIN_RANGE: f64 = 3.0;
pub const BREATH_COOLDOWN: i64 = 60;
pub const TAME_CHANCE: i32 = 3;
pub const FISH_HEAL: f32 = 4.0;
/// `FollowOwnerGoal(this, 1.0, 10, 2)`, and the wolf's teleport past 12 blocks.
const FOLLOW_START: f64 = 10.0;
const FOLLOW_STOP: f64 = 2.0;
const TELEPORT: f64 = 12.0;
const FISH: &[&str] = &[
    "minecraft:cod",
    "minecraft:salmon",
    "minecraft:tropical_fish",
];

pub const FLAG_SITTING: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tame {
    owner: Option<u128>,
    sitting: bool,
}

static TAME: AttachmentType<Tame> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "river_pikehorn",
    default: Tame::default,
    codec: Some(AttachmentCodec {
        encode: |t| {
            let mut c = Compound::new();
            if let Some(o) = t.owner {
                c.insert(
                    "Owner".into(),
                    mod_api::Tag::IntArray(uuid_ints(o).to_vec()),
                );
            }
            nbt::put_int(&mut c, "Sitting", t.sitting as i32);
            Ok(c)
        },
        decode: |c| {
            let owner = match c.get(&"Owner".into()) {
                Some(mod_api::Tag::IntArray(v)) if v.len() == 4 => {
                    Some(ints_uuid([v[0], v[1], v[2], v[3]]))
                }
                _ => None,
            };
            Ok(Tame {
                owner,
                sitting: nbt::int_or(c, "Sitting", 0) != 0,
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

#[derive(Clone, Debug, Default)]
struct Pikehorn {
    loaded: bool,
    tame: Tame,
    next_breath: i64,
    breathing: bool,
}

static BRAINS: Brains<Pikehorn> = Brains::new();
static LOADED: Brains<bool> = Brains::new();

/// The tamed Pikehorn's owner.
pub fn owner(_host: &mut dyn ServerHost, e: EntityRef) -> Option<u128> {
    BRAINS.read(e.id(), |b| b.tame.owner)
}

pub fn note_entity(id: u32, kind: &str, joined: bool) {
    if kind == ID {
        if joined {
            LOADED.with(id, |v| *v = true);
        } else {
            LOADED.forget(id);
        }
    }
}

fn goals() -> GoalList {
    vec![
        (1, spec::swim()),
        (4, spec::melee(1.0, true)),
        (6, spec::wander_far(1.0)),
        (7, spec::look_at_player(8.0)),
        (8, spec::look_around()),
    ]
}

/// `RevengeGoal(this).setGroupRevenge()`; the wolf's owner goals are kept.
fn targets() -> GoalList {
    vec![(3, spec::revenge(true))]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 20.0),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:attack_damage", 2.0),
    ],
    xp: 3,
    goals,
    targets,
    keep: &["PikehornSit", "PikehornBreath", "OwnerHurtBy", "OwnerHurt"],
    forget: Some(|id| {
        BRAINS.forget(id);
        breath::forget(id);
    }),
    clear: Some(|| {
        BRAINS.clear();
        LOADED.clear();
    }),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, PikehornPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(PikehornVisual))
    }),
    on_hit: Some(|hit| {
        // Stands up to defend itself, like a wolf.
        if LOADED.contains(hit.victim) {
            BRAINS.with(hit.victim, |b| b.tame.sitting = false);
        }
    }),
    ..MobSpec::BASE
};

pub struct PikehornPart;

#[mod_api::horizon_part]
impl EntityPart for PikehornPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, SitGoal);
        goals.add_goal(3, BreathGoal);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if c::is_alive(host, me) {
            tick(host, me);
        }
    }
}

/// `SitGoal`: a sitting Pikehorn holds still.
struct SitGoal;

impl Goal for SitGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::JUMP)
    }
    fn name(&self) -> &'static str {
        "PikehornSit"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |b| b.tame.sitting)
    }
    fn start(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
}

/// `FireBreathGoal`'s controls while it breathes; the tick starts the breath.
struct BreathGoal;

impl Goal for BreathGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "PikehornBreath"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        breath::is_breathing(cx.mob().entity().id())
    }
}

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    let tame = TAME.get(host, Holder::Entity(me.id())).unwrap_or_default();
    BRAINS.with(me.id(), |b| {
        b.loaded = true;
        b.tame = tame;
    });
    if tame.owner.is_some()
        && let Some(mob) = host.mob(me)
    {
        mob.set_persistence_required(host);
    }
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let tame = BRAINS.read(me.id(), |b| b.tame);
    let _ = TAME.set(host, Holder::Entity(me.id()), tame);
}

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |b| b.loaded) {
        load(host, me);
    }
    let tame = BRAINS.read(me.id(), |b| b.tame);
    let _ = sync::set_flag(host, me, FLAG_SITTING, tame.sitting);
    breath::tick(host, me, &BREATH, false);
    let Some(mob) = host.mob(me) else {
        return;
    };
    let target = mob
        .target(host)
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t));
    // `canTarget`: never turns on its owner, even when the owner hits it.
    if let (Some(t), Some(o)) = (target, tame.owner)
        && c::as_player(host, t).is_some_and(|p| p.uuid() == o)
    {
        mob.set_target(host, None);
        return;
    }
    let now = c::game_time(host, me);
    let breathing = breath::is_breathing(me.id());
    if BRAINS.with(me.id(), |b| std::mem::replace(&mut b.breathing, breathing)) && !breathing {
        BRAINS.with(me.id(), |b| b.next_breath = now + BREATH_COOLDOWN);
    }
    if let Some(t) = target {
        if breathing {
            if let Some(eye) = t.eye_position(host) {
                mob.look_at(host, eye);
            }
            mob.stop(host);
        } else if !tame.sitting && now >= BRAINS.read(me.id(), |b| b.next_breath) {
            // `FireBreathGoal.canStart`: in sight, beyond 3 blocks, a bit inside the flame's reach.
            let d2 = c::dist_sq(c::pos(host, me), c::pos(host, t));
            let reach = BREATH.range - 2.0;
            if LivingRef::new(me)
                .has_line_of_sight(host, t)
                .unwrap_or(false)
                && d2 > BREATH_MIN_RANGE * BREATH_MIN_RANGE
                && d2 <= reach * reach
            {
                mob.stop(host);
                breath::start(host, me, &BREATH, t);
            }
        }
        return;
    }
    if !tame.sitting
        && let Some(owner) = tame.owner
    {
        follow(host, me, owner);
    }
}

/// `FollowOwnerGoal`: walks after its owner past 10 blocks, and teleports to them past 12.
fn follow(host: &mut dyn ServerHost, me: EntityRef, owner: u128) {
    let Some(player) = host.player(owner) else {
        return;
    };
    let e = player.entity();
    if e.level(host) != me.level(host) || player.is_spectator(host).unwrap_or(false) {
        return;
    }
    let (p, o) = (c::pos(host, me), c::pos(host, e));
    let d = c::dist_sq(p, o).sqrt();
    let Some(mob) = host.mob(me) else {
        return;
    };
    if d >= TELEPORT {
        me.teleport_to(host, o, None);
        mob.stop(host);
    } else if d > FOLLOW_START {
        mob.move_to(host, o, 1.0);
    } else if d < FOLLOW_STOP {
        mob.stop(host);
    }
}

fn is_fish(host: &dyn mod_api::Host, stack: Option<&mod_api::ItemStack>) -> bool {
    stack.is_some_and(|s| FISH.iter().any(|f| crate::items::stack::is(host, s, f)))
}

fn use_one(host: &mut dyn ServerHost, player: PlayerRef, hand: Hand) {
    if player.is_creative(host).unwrap_or(false) {
        return;
    }
    let l = LivingRef::new(player.entity());
    if let Some(stack) = l.hand_item(host, hand) {
        let _ = l.set_hand_item(host, hand, stack.shrink(1));
    }
}

/// `interactMob`: whether the click is handled (the wolf template's bone taming and sitting never run).
pub fn interact(
    host: mod_api::HostSide<'_>,
    event: &mod_api::EntityInteractEvent<'_>,
) -> Option<mod_api::InteractionResult> {
    let mod_api::HostSide::Server(host) = host else {
        return Some(mod_api::InteractionResult::Consume);
    };
    let me = host.entity(event.entity as u32)?;
    let player = host.players().acting_player()?;
    if !BRAINS.read(me.id(), |b| b.loaded) {
        load(host, me);
    }
    let tame = BRAINS.read(me.id(), |b| b.tame);
    let fish = is_fish(&*host, event.stack);
    let living = LivingRef::new(me);
    if tame.owner.is_some() {
        if fish && living.health(host) < living.max_health(host) {
            use_one(host, player, event.hand);
            living.heal(host, FISH_HEAL);
            return Some(mod_api::InteractionResult::SuccessServer);
        }
        if tame.owner == Some(player.uuid()) && event.stack.is_none() {
            BRAINS.with(me.id(), |b| b.tame.sitting = !b.tame.sitting);
            if let Some(mob) = host.mob(me) {
                mob.stop(host);
                mob.set_target(host, None);
            }
            save(host, me);
            return Some(mod_api::InteractionResult::SuccessServer);
        }
        return Some(mod_api::InteractionResult::Consume);
    }
    if fish {
        use_one(host, player, event.hand);
        let p = c::pos(host, me);
        let y = c::body_y(host, me, 0.8);
        if c::rand_int(TAME_CHANCE) == 0 {
            living.set_tamed(host, true);
            BRAINS.with(me.id(), |b| {
                b.tame = Tame {
                    owner: Some(player.uuid()),
                    sitting: true,
                }
            });
            if let Some(mob) = host.mob(me) {
                mob.stop(host);
                mob.set_target(host, None);
                mob.set_persistence_required(host);
            }
            save(host, me);
            c::particles(
                host,
                me,
                "minecraft:heart",
                [p[0], y, p[2]],
                7,
                [0.4, 0.4, 0.4],
                0.02,
            );
        } else {
            c::particles(
                host,
                me,
                "minecraft:smoke",
                [p[0], y, p[2]],
                7,
                [0.4, 0.4, 0.4],
                0.02,
            );
        }
        return Some(mod_api::InteractionResult::SuccessServer);
    }
    Some(mod_api::InteractionResult::Consume)
}

pub struct PikehornVisual;

impl GeoVisual for PikehornVisual {
    fn asset(&self) -> &'static str {
        "river_pikehorn"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/river_pikehorn/green"
    }
    fn base_transition(&self) -> f32 {
        0.0
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(FLAG_SITTING) {
            "sit"
        } else if view.moving {
            "walk"
        } else {
            "idle"
        })
    }
}
