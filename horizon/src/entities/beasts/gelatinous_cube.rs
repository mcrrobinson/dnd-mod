//! Gelatinous Cube (Java `GelatinousCubeEntity`, its model and renderer): a slow, translucent cube
//! of acidic jelly that lurks in caves and dungeons. Anything living that it touches is engulfed:
//! pulled towards its middle, slowed and dissolved a little every second. It soaks up items lying
//! in its path (they float about inside it) and drops them all when it dies.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    AttachmentHolder, AttachmentQueries, AttachmentType, BlockEntityDrawContext, ClientHost,
    EntityPart, EntityRef, GameRuleValue, GeneralEntityTickEvent, GoalRegistrar, Holder,
    ItemDisplayContext, ItemDrop, ItemResource, ItemStack, ServerHost,
};

use crate::core::Ability;
use crate::entities::common::melee::MeleeGoal;
use crate::entities::common::spec::{self, GoalList, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::interop::{d20, systems};

pub const ID: &str = "dndclasses:gelatinous_cube";

/// How many different stacks it can hold (and show) at once.
pub const MAX_ABSORBED: usize = 6;
/// Junk it may already have inside when it spawns.
pub const CONTENTS_LOOT: &str = "dndclasses:gameplay/gelatinous_cube_contents";
/// Ticks between acid hits on something engulfed; the first lands on contact.
const DIGEST_INTERVAL: i32 = 20;
const SLOWNESS_AMPLIFIER: i32 = 2;
/// Horizontal pull towards the cube's middle, per tick.
const PULL: f64 = 0.04;
/// A Downed player is spat out after this many ticks inside, so allies can still revive them.
pub const SPIT_DOWNED_AFTER: i32 = 60;
/// Ticks a spat-out player can't be engulfed again.
const SPIT_IMMUNITY: i32 = 40;
// `GrabSaves`
pub const CUBE_ENGULF_DC: i32 = 12;
pub const CUBE_SPURN_TICKS: i32 = 20;
const ENGULF_SAVE: d20::SaveContext<'static> = d20::SaveContext {
    key: "save.dndclasses.cube_engulf",
    effect_key: "save.dndclasses.effect.cube_engulf",
    source: None,
    tags: &["grapple"],
};
/// The cube's acid (`ModDamageTypes.GELATINOUS_CUBE_DAMAGE_SOURCE`).
pub const ACID: &str = "dndclasses:gelatinous_cube";

#[derive(Clone, Debug, Default)]
struct Cube {
    /// Entity id of everything engulfed → ticks it has been inside.
    engulfed: Vec<(u32, i32)>,
    /// Entity id of each spat-out player or slipped-out victim → the age until which it's spared.
    spat_out: Vec<(u32, i32)>,
    /// Victims that struggled free (the grapple callback has no host).
    broke_free: Vec<u32>,
}

static BRAINS: Brains<Cube> = Brains::new();

/// The absorbed stacks (Java tracked `ABSORBED` slots and NBT `AbsorbedItems`), synced so the
/// renderer can draw them.
static ABSORBED: AttachmentType<mod_api::StackList<ItemResource>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "cube_absorbed",
    default: Vec::new,
    codec: Some(mod_api::ITEM_STACKS),
    copy_on_death: false,
    sync: true,
};

fn goals() -> GoalList {
    // No swim goal: it sinks and crawls along the bottom.
    vec![
        (5, spec::wander(0.8)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        (1, spec::revenge(false)),
        (2, spec::target_players(true)),
        (
            3,
            spec::target_species(&["minecraft:iron_golem"], 10, true, false),
        ),
    ]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 50.0),
        ("minecraft:movement_speed", 0.17),
        // Acid damage per second to whatever it has engulfed.
        ("minecraft:attack_damage", 3.0),
        ("minecraft:knockback_resistance", 1.0),
        ("minecraft:follow_range", 16.0),
    ],
    xp: 10,
    goals,
    targets,
    keep: &["CubeEngulfTarget"],
    on_join: Some(|host, e, fresh| {
        if fresh {
            fill_with_junk(host, e);
        }
    }),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, CubePart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(CubeVisual))
    }),
    extra_drops: Some(absorbed_drops),
    ..MobSpec::BASE
};

pub struct CubePart;

#[mod_api::horizon_part]
impl EntityPart for CubePart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        // Oozes straight into its target; the acid does the damage once it's inside, so the
        // queued strike is ignored.
        goals.add_goal(2, MeleeGoal::new("CubeEngulfTarget", 1.0, true));
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
    }
}

/// Bits and pieces of earlier adventurers (`initialize`).
fn fill_with_junk(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(level) = me.level(host) else {
        return;
    };
    let at = c::pos(host, me);
    if let Ok(Some(loot)) = level.roll_loot(host, CONTENTS_LOOT, at, None, Some(me)) {
        for stack in loot {
            absorb(host, me, stack);
        }
    }
}

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    let _ = crate::entities::common::melee::take_strike(me.id());
    if !c::is_alive(host, me) {
        return;
    }
    let broke = BRAINS.with(me.id(), |b| std::mem::take(&mut b.broke_free));
    let broke: Vec<EntityRef> = broke.into_iter().filter_map(|id| host.entity(id)).collect();
    for victim in broke {
        shove_out(host, me, victim, CUBE_SPURN_TICKS, 0.3);
    }
    engulf_touching(host, me);
    let age = me.tick_count(host).unwrap_or(0);
    if age % 5 == 0 && mob_griefing(host, me) {
        absorb_touching_items(host, me);
    }
}

fn mob_griefing(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    let Some(level) = me.level(host) else {
        return false;
    };
    !matches!(
        level.game_rule(host, "minecraft:mob_griefing"),
        Ok(Some(GameRuleValue::Bool(false)))
    )
}

// ---- Engulfing ----

fn engulf_touching(host: &mut dyn ServerHost, me: EntityRef) {
    let age = me.tick_count(host).unwrap_or(0);
    let Some(bb) = me.bounding_box(host) else {
        return;
    };
    let spat = BRAINS.with(me.id(), |b| {
        b.spat_out.retain(|(_, until)| *until > age);
        b.spat_out.clone()
    });
    let touching: Vec<EntityRef> = c::living_in(host, me, bb[0], bb[1])
        .into_iter()
        .filter(|e| e.id() != me.id() && !spat.iter().any(|(id, _)| *id == e.id()))
        .collect();
    let before = BRAINS.read(me.id(), |b| b.engulfed.clone());
    let mut still = Vec::new();
    for victim in touching {
        let kind = victim.kind(host).map(|k| k.id(host)).unwrap_or_default();
        if kind == ID || kind == "minecraft:armor_stand" || c::is_untouchable_player(host, victim) {
            continue;
        }
        let inside = before
            .iter()
            .find(|(id, _)| *id == victim.id())
            .map(|(_, t)| *t)
            .unwrap_or(0);
        if inside >= SPIT_DOWNED_AFTER
            && let Some(player) = c::as_player(host, victim)
            && systems::is_downed(host, player)
        {
            spit_out(host, me, victim);
            continue;
        }
        if inside == 0 {
            let save = d20::roll_save(
                host,
                victim,
                Ability::Dex,
                CUBE_ENGULF_DC,
                d20::SaveContext {
                    source: Some(me),
                    ..ENGULF_SAVE
                },
            );
            if save.succeeded {
                // Slips aside as it closes in: shoved out, and it won't try again for a moment.
                shove_out(host, me, victim, CUBE_SPURN_TICKS, 0.3);
                log::info!(
                    "[Grapple] {} slips out of the gelatinous cube",
                    victim.name(host).unwrap_or_default()
                );
                continue;
            }
            let _ = sync::trigger(host, me, "engulf");
            c::sound(host, me, "minecraft:entity.slime.attack", 1.0, 0.5);
            // Restrained while engulfed; a player can struggle free with jump.
            d20::grapple_hold(host, victim, me, CUBE_ENGULF_DC, "grapple.dndclasses.cube");
        }
        hold_inside(host, me, victim, inside);
        if inside % DIGEST_INTERVAL == 0 {
            digest(host, me, victim);
        }
        still.push((victim.id(), inside + 1));
    }
    for (id, _) in &before {
        if !still.iter().any(|(s, _)| s == id)
            && let Some(left) = host.entity(*id)
        {
            d20::grapple_release(host, left, me);
        }
    }
    BRAINS.with(me.id(), |b| b.engulfed = still);
}

/// `Grapple.Holder.isHolding`.
pub fn is_holding(holder: u32, victim: u32) -> bool {
    BRAINS.contains(holder)
        && BRAINS.read(holder, |b| b.engulfed.iter().any(|(id, _)| *id == victim))
}

/// Struggled free (Athletics or Acrobatics against the engulf DC): pushed out, not engulfed
/// again at once.
pub fn break_free(holder: u32, victim: u32) {
    if BRAINS.contains(holder) {
        BRAINS.with(holder, |b| {
            b.engulfed.retain(|(id, _)| *id != victim);
            b.broke_free.push(victim);
        });
    }
}

/// Throws a Downed player out of the jelly, away from the middle, so allies can reach them.
fn spit_out(host: &mut dyn ServerHost, me: EntityRef, player: EntityRef) {
    shove_out(host, me, player, SPIT_IMMUNITY, 0.45);
    c::sound(host, me, "minecraft:entity.slime.jump", 1.0, 0.5);
    log::info!(
        "[Downed] gelatinous cube spat out Downed {}",
        player.name(host).unwrap_or_default()
    );
}

/// Pushes `victim` out of the jelly, away from the middle, and won't engulf it for `immunity` ticks.
fn shove_out(
    host: &mut dyn ServerHost,
    me: EntityRef,
    victim: EntityRef,
    immunity: i32,
    lift: f64,
) {
    let (a, b) = (c::pos(host, me), c::pos(host, victim));
    let (mut dx, mut dz) = (b[0] - a[0], b[2] - a[2]);
    if dx * dx + dz * dz < 0.01 {
        let yaw = c::rand_f32() as f64 * std::f64::consts::TAU;
        (dx, dz) = (yaw.cos(), yaw.sin());
    }
    let len = (dx * dx + dz * dz).sqrt();
    // Enough to clear the cube from its middle (its half width plus a bit).
    let push = 0.25 + c::width(host, me) * 0.35;
    victim.set_velocity(host, [dx / len * push, lift, dz / len * push]);
    let age = me.tick_count(host).unwrap_or(0);
    BRAINS.with(me.id(), |b| {
        b.spat_out.retain(|(id, _)| *id != victim.id());
        b.spat_out.push((victim.id(), age + immunity));
    });
}

/// Slows and gently drags the victim towards the middle, so walking out is a struggle.
fn hold_inside(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef, inside: i32) {
    let slowness = host.effect_key("minecraft:slowness");
    let slowed = mod_api::LivingRef::new(victim)
        .effects(host)
        .unwrap_or_default()
        .iter()
        .any(|fx| Some(fx.id) == slowness);
    if inside % 10 == 0 || !slowed {
        c::effect(
            host,
            victim,
            "minecraft:slowness",
            30,
            SLOWNESS_AMPLIFIER,
            false,
            false,
        );
    }
    let (a, b) = (c::pos(host, me), c::pos(host, victim));
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    let len2 = dx * dx + dz * dz;
    if len2 > 0.01 {
        let len = len2.sqrt();
        c::add_velocity(host, victim, [dx / len * PULL, 0.0, dz / len * PULL]);
    }
}

fn digest(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    // A hurt with an attacker knocks the victim away; it's meant to stay stuck, so undo that.
    let velocity = victim.velocity(host);
    let damage = mod_api::LivingRef::new(me)
        .attribute_value(host, "minecraft:attack_damage")
        .unwrap_or(3.0) as f32;
    if victim
        .hurt(host, ACID, damage, Some(me), Some(me))
        .unwrap_or(false)
    {
        if let Some(v) = velocity {
            victim.set_velocity(host, v);
        }
        c::sound(host, me, "minecraft:entity.slime.squish", 0.6, 0.6);
    }
}

// ---- Absorbed items ----

fn absorb_touching_items(host: &mut dyn ServerHost, me: EntityRef) {
    let (Some(level), Some(bb)) = (me.level(host), me.bounding_box(host)) else {
        return;
    };
    let items = level.entities_in(host, bb[0], bb[1]).unwrap_or_default();
    for e in items {
        let Some(item) = host.item_entity(e) else {
            continue;
        };
        if item.pickup_delay(host).unwrap_or(0) > 0 {
            continue;
        }
        let Some(stack) = item.stack(host) else {
            continue;
        };
        let before = stack.count();
        if before == 0 {
            continue;
        }
        let left = absorb(host, me, stack);
        let left_count = left.as_ref().map_or(0, ItemStack::count);
        if left_count == before {
            continue;
        }
        match left {
            Some(rest) if left_count > 0 => {
                let _ = item.set_stack(host, rest);
            }
            _ => {
                e.discard(host);
            }
        }
        // Like a zombie that picked up loot, it now keeps what it took.
        if let Some(mob) = host.mob(me) {
            mob.set_persistence_required(host);
        }
        c::sound(
            host,
            me,
            "minecraft:entity.slime.squish_small",
            0.8,
            0.6 + c::rand_f32() * 0.2,
        );
    }
}

/// Soaks up as much of the stack as fits (topping up matching stacks, then free slots); returns
/// what didn't fit (None when all of it did).
pub fn absorb(host: &mut dyn ServerHost, me: EntityRef, stack: ItemStack) -> Option<ItemStack> {
    let holder = Holder::Entity(me.id());
    let mut slots = ABSORBED.get(host, holder).unwrap_or_default();
    slots.resize(MAX_ABSORBED, None);
    let resource = ItemResource::of(&stack);
    let max = mod_api::StackedResource::limit(&resource, host, 99);
    let mut count = stack.count();
    for (held, n) in slots.iter_mut().flatten() {
        if count == 0 {
            break;
        }
        if *held == resource && *n < max {
            let moved = count.min(max - *n);
            *n += moved;
            count -= moved;
        }
    }
    for slot in slots.iter_mut() {
        if count == 0 {
            break;
        }
        if slot.is_none() {
            let moved = count.min(max);
            *slot = Some((resource.clone(), moved));
            count -= moved;
        }
    }
    let _ = ABSORBED.set(host, holder, slots);
    if count == 0 {
        return None;
    }
    resource.to_stack(count)
}

/// `dropInventory`: everything it soaked up falls out where it dies (added to its drops).
pub fn absorbed_drops(host: &mut dyn ServerHost, me: EntityRef, drops: &mut Vec<ItemDrop>) {
    let holder = Holder::Entity(me.id());
    let slots = ABSORBED.get(host, holder).unwrap_or_default();
    let _ = ABSORBED.set(host, holder, Vec::new());
    let at = c::pos(host, me);
    drops.extend(
        slots
            .into_iter()
            .flatten()
            .filter_map(|(r, n)| r.to_stack(n))
            .map(|s| ItemDrop::new(s, [at[0], at[1] + 1.0, at[2]], [0.0, 0.2, 0.0], 10)),
    );
}

// ---- Client ----

fn client_table() -> &'static Mutex<HashMap<u32, Vec<Option<ItemStack>>>> {
    static TABLE: OnceLock<Mutex<HashMap<u32, Vec<Option<ItemStack>>>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

/// Copies the absorbed stacks of the cubes this client sees (called from `client_tick_post`).
pub fn client_tick(host: &dyn ClientHost) {
    let Ok(query) = host.query(&ABSORBED) else {
        return;
    };
    let mut next = HashMap::new();
    for row in query.iter().flatten() {
        if let AttachmentHolder::Entity(e) = row.holder {
            let stacks = row
                .value
                .iter()
                .map(|s| s.as_ref().and_then(|(r, n)| r.to_stack(*n)))
                .collect();
            next.insert(e.id(), stacks);
        }
    }
    if let Ok(mut table) = client_table().lock() {
        *table = next;
    }
}

/// Where each absorbed stack floats, in blocks from the cube's bottom centre (x, y, z).
const SLOTS: [[f32; 3]; MAX_ABSORBED] = [
    [-0.45, 0.45, -0.35],
    [0.45, 0.75, 0.3],
    [0.1, 1.25, -0.45],
    [-0.35, 1.1, 0.45],
    [0.5, 0.35, -0.5],
    [-0.05, 0.6, 0.05],
];

pub struct CubeVisual;

impl GeoVisual for CubeVisual {
    fn asset(&self) -> &'static str {
        "gelatinous_cube"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/gelatinous_cube"
    }
    fn base_transition(&self) -> f32 {
        5.0
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.moving { "walk" } else { "idle" })
    }
    /// It slumps where it is rather than toppling over.
    fn death_rotation(&self) -> f32 {
        0.0
    }
    /// The items slowly turning inside it, drawn before the jelly.
    /// TODO(horizon-api): `model_part` has no translucent entity material, so the jelly hides them
    /// unless its texture is cut out.
    fn draw_extra(&self, view: &AnimView<'_>, draw: &mut dyn BlockEntityDrawContext) {
        let stacks = client_table()
            .lock()
            .ok()
            .and_then(|t| t.get(&view.entity.id).cloned())
            .unwrap_or_default();
        let body_yaw = view.living.map_or(view.entity.yaw, |l| l.body_rot);
        let time = view.entity.age;
        for (i, stack) in stacks.iter().enumerate().take(MAX_ABSORBED) {
            let Some(stack) = stack else {
                continue;
            };
            let slot = SLOTS[i];
            let fi = i as f32;
            draw.push();
            draw.rotate_about([0.0, 1.0, 0.0], 180.0 - body_yaw, [0.0; 3]);
            let drift = (time * 0.05 + fi * 1.7).sin() * 0.06;
            draw.translate([slot[0], slot[1] + drift, slot[2]]);
            draw.rotate_about([0.0, 1.0, 0.0], time * 0.8 + fi * 60.0, [0.0; 3]);
            draw.rotate_about([0.0, 0.0, 1.0], 15.0 * (time * 0.03 + fi).sin(), [0.0; 3]);
            draw.scale([1.3, 1.3, 1.3]);
            draw.item(
                stack,
                ItemDisplayContext::Ground,
                None,
                view.entity.id as i32 * 31 + i as i32,
            );
            draw.pop();
        }
    }
}
