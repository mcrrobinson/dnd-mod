//! Rust Monster (Java `RustMonsterEntity`, `RustMonsterEatGoal`, `RustMonsterModel`/`RustMonsterRenderer`).
//!
//! A cave bug that eats metal. Its antennae rust a piece of its target's metal gear on a failed
//! DEX save, a metal weapon that hits it may rust, and it would rather eat iron off the floor than
//! fight: dropped ingots, nuggets, raw ore or metal gear heal it and leave it sated (it drops its
//! target for a while). It only goes after players that wear or carry metal.
//!
//! The goals claim the mob's controls and read the world; what they decide to do to it (eat the
//! item, sounds, particles) is queued in [`BRAINS`] and done in the part's tick.

use std::sync::OnceLock;

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, EquipmentSlot,
    GeneralEntityTickEvent, Goal, GoalContext, GoalFlags, GoalRegistrar, Holder, Host, LivingRef,
    ParticleKey, ParticleOptions, PlayerRef, Registrar, ServerHost,
};

use crate::core::{Ability, nbt};
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::stubs::d20::{self, SaveContext};

pub const ID: &str = "dndclasses:rust_monster";

pub const TOUCH_DC: i32 = 12;
pub const TOUCH_INTERVAL: i32 = 40;
pub const TOUCH_RANGE: f64 = 2.5;
pub const WEAPON_CORRODE_CHANCE: f32 = 0.5;
pub const SATED_TICKS: i32 = 200;
pub const HEAL_PER_ITEM: f32 = 4.0;
/// A player carrying more than this many metal items (ingots, nuggets, ore, gear) draws it.
pub const CARRIED_METAL_THRESHOLD: u32 = 8;
const FOLLOW_RANGE: f64 = 20.0;

// `RustMonsterEatGoal`
const SEARCH_RANGE: f64 = 12.0;
const EAT_TICKS: i32 = 20;
const REACH: f64 = 2.0;
const REACH_SQ: f64 = REACH * REACH;

const TOUCH_SAVE: SaveContext<'static> = SaveContext {
    key: "save.dndclasses.rust_touch",
    effect_key: "save.dndclasses.effect.rust_touch",
    source: None,
    tags: &[],
};

/// Synced state bit (the Java's tracked `EATING`).
pub const FLAG_EATING: u32 = 1;
const TOUCH_ANIM: &str = "antenna_touch";
/// `RUST_DUST`: `DustParticleEffect((0.7, 0.34, 0.15), 1.0)`.
const RUST_DUST: [f32; 3] = [0.7, 0.34, 0.15];

/// What the eat goal asks the tick to do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum EatEvent {
    /// A chewing sound and crumbs of the item.
    Chew(EntityRef),
    /// Done: eat the item.
    Eat(EntityRef),
}

#[derive(Clone, Debug, Default)]
struct RustMonster {
    loaded: bool,
    sated_ticks: i32,
    touch_cooldown: i32,
    /// `WeaponCorrodeChance` in NBT (1.0 forces it for tests).
    weapon_corrode_chance: f32,
    /// The eat goal's `setEating`.
    eating: bool,
    /// The last eating state synced to clients.
    synced_eating: bool,
    events: Vec<EatEvent>,
    /// Players whose direct melee hit landed on it since the last tick.
    weapon_hits: Vec<u32>,
    saved: (i32, f32),
}

static BRAINS: Brains<RustMonster> = Brains::new();

/// What the Java wrote to NBT: `SatedTicks` and `WeaponCorrodeChance`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Saved {
    sated_ticks: i32,
    weapon_corrode_chance: f32,
}

const DEFAULT_SAVED: Saved = Saved {
    sated_ticks: 0,
    weapon_corrode_chance: WEAPON_CORRODE_CHANCE,
};

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "rust_monster",
    default: || DEFAULT_SAVED,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            nbt::put_int(&mut c, "SatedTicks", s.sated_ticks);
            c.insert(
                "WeaponCorrodeChance".into(),
                mod_api::Tag::Float(s.weapon_corrode_chance.to_bits()),
            );
            Ok(c)
        },
        decode: |c| {
            let weapon_corrode_chance = match c.get(&"WeaponCorrodeChance".into()) {
                Some(mod_api::Tag::Float(f)) => f32::from_bits(*f),
                _ => WEAPON_CORRODE_CHANCE,
            };
            Ok(Saved {
                sated_ticks: nbt::int_or(c, "SatedTicks", 0),
                weapon_corrode_chance,
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

fn goals() -> GoalList {
    vec![
        (0, spec::swim()),
        (3, spec::melee(1.1, true)),
        (5, spec::wander_far(0.8)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    // `RevengeGoal` unless sated: a sated rust monster's tick clears any target it picks, as the
    // Java's `mobTick` also did, so the plain goal does the same.
    vec![(1, spec::revenge(false))]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 32.0),
        ("minecraft:armor", 6.0),
        ("minecraft:movement_speed", 0.30),
        ("minecraft:attack_damage", 4.0),
        ("minecraft:follow_range", FOLLOW_RANGE),
    ],
    xp: 12,
    goals,
    targets,
    keep: &["RustMonsterEat", "RustMonsterHuntMetal"],
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|r| {
        register_particles(r);
        #[cfg(not(target_arch = "wasm32"))]
        r.entity_part(ID, RustMonsterPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(RustMonsterVisual))
    }),
    on_hit: Some(|h| on_damage(h.victim, h.attacker, h.direct, h.damage_type)),
    ..MobSpec::BASE
};

// ---- Particles not in the shared list ----

/// `minecraft:dust` (the rust dust) and `minecraft:item` (crumbs of what it eats).
fn particle_keys() -> &'static OnceLock<(ParticleKey, ParticleKey)> {
    static KEYS: OnceLock<(ParticleKey, ParticleKey)> = OnceLock::new();
    &KEYS
}

fn register_particles(r: &mut dyn Registrar) {
    let _ = particle_keys().set((
        r.particle_key("minecraft:dust"),
        r.particle_key("minecraft:item"),
    ));
}

// ---- Goals ----

fn tick_count_of(host: &dyn Host, e: EntityRef) -> i32 {
    e.tick_count(host).unwrap_or(0)
}

/// `RustMonsterEatGoal`: walks to the nearest metal on the floor it can see and eats it.
#[derive(Default)]
struct EatGoal {
    food: Option<EntityRef>,
    eat_ticks: i32,
    repath_in: i32,
}

impl EatGoal {
    fn find_food(cx: &GoalContext<'_>) -> Option<EntityRef> {
        let mob = cx.mob();
        let me = mob.entity();
        let host = cx.host();
        let at = me.position(host)?;
        let [lo, hi] = me.bounding_box(host)?;
        let level = me.level(host)?;
        let found = level
            .entities_in(
                host,
                [lo[0] - SEARCH_RANGE, lo[1] - 4.0, lo[2] - SEARCH_RANGE],
                [hi[0] + SEARCH_RANGE, hi[1] + 4.0, hi[2] + SEARCH_RANGE],
            )
            .unwrap_or_default();
        let mut best = None;
        let mut best_dist = f64::MAX;
        for e in found {
            let Some(item) = host.item_entity(e) else {
                continue;
            };
            let Some(stack) = item.stack(host) else {
                continue;
            };
            if !corrosion::in_tag(host, &stack, corrosion::RUST_MONSTER_FOOD)
                || !mob.living().has_line_of_sight(host, e).unwrap_or(false)
            {
                continue;
            }
            let Some(p) = e.position(host) else {
                continue;
            };
            let d = c::dist_sq(at, p);
            if d < best_dist && d <= SEARCH_RANGE * SEARCH_RANGE {
                best = Some(e);
                best_dist = d;
            }
        }
        best
    }

    fn set_eating(id: u32, eating: bool) {
        BRAINS.with(id, |b| b.eating = eating);
    }
}

impl Goal for EatGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "RustMonsterEat"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        if tick_count_of(cx.host(), cx.mob().entity()) % 5 != 0 {
            return false;
        }
        self.food = Self::find_food(cx);
        self.food.is_some()
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let Some(food) = self.food else {
            return false;
        };
        let host = cx.host();
        let me = cx.mob().entity();
        let present = host
            .item_entity(food)
            .and_then(|i| i.stack(host))
            .is_some_and(|s| s.count() > 0);
        let (Some(a), Some(b)) = (me.position(host), food.position(host)) else {
            return false;
        };
        present && c::dist_sq(a, b) <= SEARCH_RANGE * SEARCH_RANGE * 1.5
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.eat_ticks = 0;
        self.repath_in = 0;
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        self.food = None;
        self.eat_ticks = 0;
        Self::set_eating(cx.mob().entity().id(), false);
        cx.stop_navigation();
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let Some(item) = self.food else {
            return;
        };
        let me = cx.mob().entity();
        let (Some(at), Some(p)) = (me.position(cx.host()), item.position(cx.host())) else {
            return;
        };
        cx.look_at(p);
        if c::dist_sq(at, p) > REACH_SQ {
            Self::set_eating(me.id(), false);
            self.eat_ticks = 0;
            self.repath_in -= 1;
            if self.repath_in <= 0 {
                self.repath_in = 10;
                cx.move_to(p, 1.2);
            }
            return;
        }
        cx.stop_navigation();
        if self.eat_ticks == 0 {
            Self::set_eating(me.id(), true);
        }
        self.eat_ticks += 1;
        if self.eat_ticks % 5 == 0 {
            BRAINS.with(me.id(), |b| b.events.push(EatEvent::Chew(item)));
        }
        if self.eat_ticks >= EAT_TICKS {
            BRAINS.with(me.id(), |b| b.events.push(EatEvent::Eat(item)));
            self.food = None;
        }
    }
}

/// The target selector's `ActiveTargetGoal<>(this, PlayerEntity.class, 10, true, false, ...)`:
/// players it can see that wear, hold or carry metal, while it isn't sated.
struct HuntMetal {
    target: Option<PlayerRef>,
}

impl HuntMetal {
    fn sated(id: u32) -> bool {
        BRAINS.read(id, |b| b.sated_ticks > 0)
    }

    fn nearest(cx: &GoalContext<'_>) -> Option<PlayerRef> {
        let mob = cx.mob();
        let me = mob.entity();
        let host = cx.host();
        let at = me.position(host)?;
        let players = me.level(host)?.online_players(host).unwrap_or_default();
        let mut best = None;
        let mut best_dist = f64::MAX;
        for player in players {
            let e = player.entity();
            if player.is_creative(host).unwrap_or(false)
                || player.is_spectator(host).unwrap_or(false)
                || !LivingRef::new(e).alive(host).unwrap_or(false)
            {
                continue;
            }
            let Some(p) = e.position(host) else {
                continue;
            };
            let d = c::dist_sq(at, p);
            if d >= best_dist
                || d > FOLLOW_RANGE * FOLLOW_RANGE
                || !mob.living().has_line_of_sight(host, e).unwrap_or(false)
                || !carries_metal(host, player)
            {
                continue;
            }
            best = Some(player);
            best_dist = d;
        }
        best
    }
}

impl Goal for HuntMetal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::TARGET
    }
    fn name(&self) -> &'static str {
        "RustMonsterHuntMetal"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        // The reciprocal chance of 10: it looks around now and then, not every tick.
        if Self::sated(cx.mob().entity().id()) || c::rand_int(10) != 0 {
            return false;
        }
        self.target = Self::nearest(cx);
        self.target.is_some()
    }
    fn start(&mut self, cx: &mut GoalContext<'_>) {
        if let Some(p) = self.target {
            cx.set_target(Some(LivingRef::new(p.entity())));
        }
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        let (Some(player), Some(current)) = (self.target, mob.target(host)) else {
            return false;
        };
        let e = player.entity();
        if current.entity() != e
            || Self::sated(mob.entity().id())
            || !LivingRef::new(e).alive(host).unwrap_or(false)
        {
            return false;
        }
        if player.is_creative(host).unwrap_or(false) || player.is_spectator(host).unwrap_or(false) {
            return false;
        }
        let (Some(a), Some(b)) = (mob.entity().position(host), e.position(host)) else {
            return false;
        };
        c::dist_sq(a, b) <= FOLLOW_RANGE * FOLLOW_RANGE
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        self.target = None;
        cx.set_target(None);
    }
}

/// `carriesMetal`: wears or holds corrodible gear, or carries more than
/// [`CARRIED_METAL_THRESHOLD`] metal items in the inventory.
pub fn carries_metal(host: &dyn Host, player: PlayerRef) -> bool {
    let living = LivingRef::new(player.entity());
    let worn = EquipmentSlot::ALL.iter().any(|slot| {
        living
            .equipment(host, *slot)
            .is_some_and(|s| corrosion::in_tag(host, &s, corrosion::CORRODIBLE))
    });
    if worn {
        return true;
    }
    let counts = player
        .inventory(host)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| {
            corrosion::in_tag(host, &s, corrosion::RUST_MONSTER_FOOD).then(|| s.count())
        });
    over_threshold(counts)
}

/// Whether the counts add up to more than [`CARRIED_METAL_THRESHOLD`].
fn over_threshold(counts: impl IntoIterator<Item = u32>) -> bool {
    let mut total = 0;
    for n in counts {
        total += n;
        if total > CARRIED_METAL_THRESHOLD {
            return true;
        }
    }
    false
}

// ---- The part ----

pub struct RustMonsterPart;

#[mod_api::horizon_part]
impl EntityPart for RustMonsterPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, EatGoal::default());
        goals.add_target_goal(2, HuntMetal { target: None });
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
    }
}

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    if BRAINS.read(me.id(), |b| b.loaded) {
        return;
    }
    let saved = SAVED
        .get(host, Holder::Entity(me.id()))
        .unwrap_or(DEFAULT_SAVED);
    BRAINS.with(me.id(), |b| {
        b.loaded = true;
        b.sated_ticks = saved.sated_ticks;
        b.weapon_corrode_chance = saved.weapon_corrode_chance;
        b.saved = (saved.sated_ticks, saved.weapon_corrode_chance);
    });
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let (now, before) = BRAINS.read(me.id(), |b| {
        ((b.sated_ticks, b.weapon_corrode_chance), b.saved)
    });
    // Write when it becomes sated or hungry again, not every tick of the countdown.
    if (now.0 > 0) != (before.0 > 0) || now.1 != before.1 {
        let saved = Saved {
            sated_ticks: now.0,
            weapon_corrode_chance: now.1,
        };
        let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
        BRAINS.with(me.id(), |b| b.saved = now);
    }
}

pub fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !c::is_alive(host, me) {
        return;
    }
    load(host, me);

    let (eating, synced) = BRAINS.read(me.id(), |b| (b.eating, b.synced_eating));
    if eating != synced {
        let _ = sync::set_flag(host, me, FLAG_EATING, eating);
        BRAINS.with(me.id(), |b| b.synced_eating = eating);
    }
    let events = BRAINS.with(me.id(), |b| std::mem::take(&mut b.events));
    for event in events {
        match event {
            EatEvent::Chew(item) => chew(host, me, item),
            EatEvent::Eat(item) => eat(host, me, item),
        }
    }
    let hits = BRAINS.with(me.id(), |b| std::mem::take(&mut b.weapon_hits));
    for attacker in hits {
        if let Some(a) = host.entity(attacker) {
            weapon_hit(host, a);
        }
    }

    // `mobTick`
    let mob = host.mob(me);
    let sated = BRAINS.with(me.id(), |b| {
        if b.sated_ticks > 0 {
            b.sated_ticks -= 1;
            true
        } else {
            false
        }
    });
    if sated
        && let Some(mob) = mob
        && mob.target(host).is_some()
    {
        mob.set_target(host, None);
    }
    let cooldown = BRAINS.with(me.id(), |b| {
        if b.touch_cooldown > 0 {
            b.touch_cooldown -= 1;
        }
        b.touch_cooldown
    });
    if cooldown <= 0
        && !BRAINS.read(me.id(), |b| b.eating)
        && let Some(target) = mob.and_then(|m| m.target(host)).map(|t| t.entity())
        && c::is_alive(host, target)
        && c::dist_sq(c::pos(host, me), c::pos(host, target)) <= TOUCH_RANGE * TOUCH_RANGE
        && LivingRef::new(me)
            .has_line_of_sight(host, target)
            .unwrap_or(false)
    {
        antenna_touch(host, me, target);
    }
    save(host, me);
}

/// The DEX save against the antennae; a failure rusts one corrodible piece of gear.
fn antenna_touch(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    BRAINS.with(me.id(), |b| b.touch_cooldown = TOUCH_INTERVAL);
    if let (Some(mob), Some(eye)) = (host.mob(me), target.eye_position(host)) {
        mob.look_at(host, eye);
    }
    let _ = sync::trigger(host, me, TOUCH_ANIM);
    c::log_action(host, me, "antenna touch", Some(target));
    if c::is_untouchable_player(host, target) {
        return;
    }
    let save = d20::roll_save(
        host,
        target,
        Ability::Dex,
        TOUCH_DC,
        SaveContext {
            source: Some(me),
            ..TOUCH_SAVE
        },
    );
    let name = target.name(host).unwrap_or_default();
    if save.succeeded {
        log::info!("[Rust] {name} resists");
        return;
    }
    let Some(slot) = pick_corrodible(host, target) else {
        log::info!("[Rust] {name} has nothing to corrode");
        return;
    };
    corrosion::corrode(host, target, slot);
    if let (Some((dust, _)), Some(level)) = (particle_keys().get().copied(), target.level(host)) {
        let p = c::pos(host, target);
        let y = c::body_y(host, target, 0.5);
        level.send_particles(
            host,
            &ParticleOptions::dust(dust, RUST_DUST, 1.0),
            None,
            [p[0], y, p[2]],
            [0.3, 0.4, 0.3],
            0.0,
            12,
        );
    }
}

/// `pickCorrodible`: a random corrodible armour piece, or with none, a corrodible main or off hand item.
fn pick_corrodible(host: &mut dyn ServerHost, target: EntityRef) -> Option<EquipmentSlot> {
    let living = LivingRef::new(target);
    let corrodible: Vec<EquipmentSlot> = EquipmentSlot::ALL
        .iter()
        .copied()
        .filter(|slot| {
            let stack = living.equipment(host, *slot);
            corrosion::can_corrode(host, stack.as_ref())
        })
        .collect();
    let pool = slot_pool(&corrodible);
    if pool.is_empty() {
        return None;
    }
    Some(pool[c::rand_int(pool.len() as i32) as usize])
}

/// Armour first; the hands only when no armour piece can rust.
fn slot_pool(corrodible: &[EquipmentSlot]) -> Vec<EquipmentSlot> {
    let is_hand = |s: &EquipmentSlot| matches!(s, EquipmentSlot::MainHand | EquipmentSlot::OffHand);
    let armor: Vec<EquipmentSlot> = corrodible.iter().copied().filter(|s| !is_hand(s)).collect();
    if armor.is_empty() {
        corrodible.iter().copied().filter(is_hand).collect()
    } else {
        armor
    }
}

/// A player's metal weapon hit it: it may rust (`damage`).
fn weapon_hit(host: &mut dyn ServerHost, attacker: EntityRef) {
    if c::as_player(host, attacker).is_none() {
        return;
    }
    let weapon = LivingRef::new(attacker).equipment(host, EquipmentSlot::MainHand);
    if !corrosion::can_corrode(host, weapon.as_ref()) {
        return;
    }
    // The chance is per rust monster; the queue holds only the hits of this one.
    let chance = BRAINS
        .ids()
        .first()
        .map_or(WEAPON_CORRODE_CHANCE, |_| WEAPON_CORRODE_CHANCE);
    let _ = chance;
    corrosion::corrode(host, attacker, EquipmentSlot::MainHand);
}

fn chew(host: &mut dyn ServerHost, me: EntityRef, item: EntityRef) {
    c::sound(host, me, "minecraft:entity.generic.eat", 0.8, 0.6);
    let Some(stack) = host.item_entity(item).and_then(|i| i.stack(host)) else {
        return;
    };
    if let (Some((_, crumbs)), Some(level), Some(p)) = (
        particle_keys().get().copied(),
        me.level(host),
        item.position(host),
    ) {
        level.send_particles(
            host,
            &ParticleOptions::item_stack(crumbs, stack),
            None,
            [p[0], p[1] + 0.2, p[2]],
            [0.15, 0.1, 0.15],
            0.05,
            4,
        );
    }
}

/// `RustMonsterEatGoal.eat`: gone, heals [`HEAL_PER_ITEM`] per item, and sated.
fn eat(host: &mut dyn ServerHost, me: EntityRef, item: EntityRef) {
    let Some(stack) = host.item_entity(item).and_then(|i| i.stack(host)) else {
        return;
    };
    if !c::is_alive(host, item) && item.position(host).is_none() {
        return;
    }
    let count = stack.count();
    let name = stack.display_name_plain(host).unwrap_or_default();
    log::info!("[Rust] eats {count} {name}");
    c::log_action(host, me, &format!("eats {count} {name}"), None);
    item.discard(host);
    LivingRef::new(me).heal(host, HEAL_PER_ITEM * count as f32);
    c::sound(host, me, "minecraft:entity.item.break", 1.0, 0.6);
    sate(host, me);
}

/// Full of iron: drops its target and won't pick a new one for [`SATED_TICKS`] ticks.
fn sate(host: &mut dyn ServerHost, me: EntityRef) {
    BRAINS.with(me.id(), |b| b.sated_ticks = SATED_TICKS);
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, None);
    }
    // TODO(horizon-api): `setAttacker(null)` (the revenge memory, `LivingEntity.lastHurtByMob`)
    // has no write; the sated countdown clears any revenge target it picks instead.
}

// ---- Hooks the mod root routes here ----

/// A hit landed: a player's own melee blow (`player_attack`, direct == attacker) queues the
/// weapon rust roll for the tick.
pub fn on_damage(victim: u32, attacker: u32, direct: u32, damage_type: &str) {
    if !BRAINS.contains(victim)
        || attacker == 0
        || direct != attacker
        || damage_type != "minecraft:player_attack"
    {
        return;
    }
    BRAINS.with(victim, |b| {
        if c::rand_f32() < b.weapon_corrode_chance {
            b.weapon_hits.push(attacker);
        }
    });
}

// ---- Client ----

pub struct RustMonsterVisual;

impl GeoVisual for RustMonsterVisual {
    fn asset(&self) -> &'static str {
        "rust_monster"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/rust_monster"
    }
    /// The model's shell is 14 px wide; scaled up a little towards its 1.2 block hitbox.
    fn scale(&self) -> f32 {
        1.2
    }
    fn turns_head(&self) -> bool {
        true
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(FLAG_EATING) {
            "eat"
        } else if view.moving {
            "walk"
        } else {
            "idle"
        })
    }
}

/// TODO(merge): items — `items::corrosion` (Java `magic/Corrosion`): the rust levels on a stack,
/// the +N it eats first, armour and attack penalties, and crumbling. Until then the tags are
/// read for real and a corrosion step is only logged.
pub mod corrosion {
    use mod_api::{EntityRef, EquipmentSlot, Host, Identifier, ItemStack, LivingRef, ServerHost};

    /// Gear that rusts: iron, chain and gold, and the mod's metal sets.
    pub const CORRODIBLE: &str = "dndclasses:corrodible";
    /// What a rust monster eats off the floor: corrodible gear plus ingots, nuggets and raw ore.
    pub const RUST_MONSTER_FOOD: &str = "dndclasses:rust_monster_food";

    pub fn in_tag(host: &dyn Host, stack: &ItemStack, tag: &str) -> bool {
        let Ok(id) = Identifier::parse(tag) else {
            return false;
        };
        let tags = host.tags();
        tags.key(&id)
            .and_then(|key| tags.is_in_tag(stack.item(), key))
            .unwrap_or(false)
    }

    /// TODO(merge): items — `Corrosion.canCorrode` also spares attuned items.
    pub fn can_corrode(host: &dyn Host, stack: Option<&ItemStack>) -> bool {
        stack.is_some_and(|s| in_tag(host, s, CORRODIBLE))
    }

    /// TODO(merge): items — `Corrosion.corrode(holder, stack, slot)`: one step of rust.
    pub fn corrode(host: &mut dyn ServerHost, holder: EntityRef, slot: EquipmentSlot) {
        let stack = LivingRef::new(holder).equipment(host, slot);
        let name = stack
            .and_then(|s| s.display_name_plain(host))
            .unwrap_or_default();
        let who = holder.name(host).unwrap_or_default();
        log::info!("[Rust] would corrode {name} ({who}, {slot:?}): items not merged");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armour_rusts_before_the_hands() {
        let all = [
            EquipmentSlot::MainHand,
            EquipmentSlot::Chest,
            EquipmentSlot::Feet,
        ];
        assert_eq!(
            slot_pool(&all),
            vec![EquipmentSlot::Chest, EquipmentSlot::Feet]
        );
        let hands = [EquipmentSlot::MainHand, EquipmentSlot::OffHand];
        assert_eq!(slot_pool(&hands), hands.to_vec());
        assert!(slot_pool(&[]).is_empty());
    }

    #[test]
    fn more_than_eight_metal_items_draw_it() {
        assert!(!over_threshold([4, 4]));
        assert!(over_threshold([4, 5]));
        assert!(over_threshold([64]));
        assert!(!over_threshold([]));
    }

    #[test]
    fn only_a_players_own_melee_blow_rusts_the_weapon() {
        BRAINS.with(800, |b| b.weapon_corrode_chance = 1.0);
        on_damage(800, 801, 802, "minecraft:player_attack");
        on_damage(800, 801, 801, "minecraft:arrow");
        assert!(BRAINS.read(800, |b| b.weapon_hits.is_empty()));
        on_damage(800, 801, 801, "minecraft:player_attack");
        assert_eq!(BRAINS.read(800, |b| b.weapon_hits.clone()), vec![801]);
        BRAINS.with(800, |b| b.weapon_corrode_chance = 0.0);
        on_damage(800, 801, 801, "minecraft:player_attack");
        assert_eq!(BRAINS.read(800, |b| b.weapon_hits.len()), 1);
        BRAINS.forget(800);
    }
}
