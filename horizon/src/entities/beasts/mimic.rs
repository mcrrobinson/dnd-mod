//! Mimic (Java `MimicEntity`, `MimicModel`, `MimicRenderer`, `MimicTexture`): a chest that isn't.
//! A dormant mimic sits on the block grid facing a cardinal direction, looks exactly like a chest
//! (drawn with the real chest texture), makes no sound and doesn't move. Opening it (right-click)
//! or hitting it wakes it: it bites, grabs the player in its jaws for a moment, and hops after
//! them. If nobody is around for a while it settles back onto the grid and goes dormant again.
//! When it dies it drops the loot it was guarding (the loot table of the chest it replaced) plus
//! its own magic.

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, GeneralEntityTickEvent,
    GoalRegistrar, Holder, ItemDrop, LivingRef, ServerHost, Text,
};

use crate::core::{Ability, nbt};
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::entities::interop::d20::{self, PerceptionMark};

pub const ID: &str = "dndclasses:mimic";

/// Ticks without a target before an awake mimic shuts its lid and pretends again.
const SETTLE_DELAY: i32 = 200;
/// How long a bite holds the target in the mimic's jaws.
const GRAB_TICKS: i32 = 30;
/// Pause after a grab ends before the next bite can grab again.
const GRAB_COOLDOWN: i32 = 60;
/// Passive Perception that notices a dormant mimic breathing, and the DC a Search must beat.
pub const TELL_DC: i32 = 13;
/// How close a player must be for the passive tell.
pub const TELL_RANGE: f64 = 6.0;
/// `ObstacleAuras.PASSIVE_INTERVAL`.
const PASSIVE_INTERVAL: i32 = 20;
// `GrabSaves`
pub const MIMIC_GRAB_DC: i32 = 12;
const GRAB_SAVE: d20::SaveContext<'static> = d20::SaveContext {
    key: "save.dndclasses.mimic_grab",
    effect_key: "save.dndclasses.effect.mimic_grab",
    source: None,
    tags: &["grapple"],
};
/// Every mimic's own magic on top of the chest loot (25% Uncommon, 10% Bag of Holding).
pub const MAGIC_LOOT: &str = "dndclasses:entities/mimic_magic";

const FLAG_DORMANT: u32 = 1;

#[derive(Clone, Debug, Default)]
struct Mimic {
    loaded: bool,
    idle_ticks: i32,
    grab_ticks: i32,
    grab_cooldown: i32,
    grabbed: Option<u32>,
    /// Players who got the passive tell (not saved).
    noticed: Vec<u128>,
    /// Woken by a hit since the last tick: the attacker (0 for none).
    hit_by: Option<u32>,
    broke_free: bool,
}

static BRAINS: Brains<Mimic> = Brains::new();

/// Java NBT `Dormant`, `RestYaw`, `MimicLoot`, as the world package writes them (`dndclasses:mimic`
/// `{loot, rest_yaw}`) for its chest mimics.
#[derive(Clone, Debug, PartialEq)]
struct Saved {
    dormant: bool,
    rest_yaw: f32,
    loot: Option<String>,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "mimic",
    default: || Saved {
        dormant: true,
        rest_yaw: f32::NAN,
        loot: None,
    },
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            nbt::put_int(&mut c, "dormant", s.dormant as i32);
            c.insert("rest_yaw".into(), mod_api::Tag::Float(s.rest_yaw.to_bits()));
            if let Some(loot) = &s.loot {
                nbt::put_string(&mut c, "loot", loot);
            }
            Ok(c)
        },
        decode: |c| {
            let rest_yaw = match c.get(&"rest_yaw".into()) {
                Some(mod_api::Tag::Float(f)) => f32::from_bits(*f),
                _ => f32::NAN,
            };
            Ok(Saved {
                dormant: nbt::int_or(c, "dormant", 1) != 0,
                rest_yaw,
                loot: nbt::string(c, "loot"),
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

fn saved(host: &mut dyn ServerHost, me: EntityRef) -> Saved {
    SAVED.get(host, Holder::Entity(me.id())).unwrap_or(Saved {
        dormant: true,
        rest_yaw: f32::NAN,
        loot: None,
    })
}

fn goals() -> GoalList {
    vec![(1, spec::swim())]
}

fn targets() -> GoalList {
    // The player target only runs awake: the tick drops any target while dormant.
    vec![(1, spec::revenge(false)), (2, spec::target_players(true))]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 30.0),
        ("minecraft:movement_speed", 0.28),
        ("minecraft:attack_damage", 6.0),
        ("minecraft:armor", 4.0),
        ("minecraft:knockback_resistance", 0.6),
        ("minecraft:follow_range", 16.0),
    ],
    xp: 10,
    goals,
    targets,
    keep: &["MimicBite"],
    on_join: Some(|host, e, _| {
        // Spawn eggs and /summon: face the way it was put down, squared to the grid.
        let mut s = saved(host, e);
        if s.rest_yaw.is_nan() {
            s.rest_yaw = square_yaw(e.rotation(host).map_or(0.0, |r| r[0]));
            let _ = SAVED.set(host, Holder::Entity(e.id()), s);
        }
        if let Some(mob) = host.mob(e) {
            mob.set_persistence_required(host);
        }
    }),
    forget: Some(|id| {
        BRAINS.forget(id);
        DORMANT.forget(id);
    }),
    clear: Some(|| {
        BRAINS.clear();
        DORMANT.clear();
    }),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, MimicPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, ID, std::sync::Arc::new(MimicVisual))
    }),
    on_hit: Some(on_hit),
    extra_drops: Some(drops),
    ..MobSpec::BASE
};

/// `Direction.fromRotation(yaw).asRotation()`: the nearest cardinal facing.
pub fn square_yaw(yaw: f32) -> f32 {
    let wrapped = yaw.rem_euclid(360.0);
    ((wrapped / 90.0).round() * 90.0).rem_euclid(360.0)
}

/// A dormant mimic for worldgen, standing in for a chest at `pos` facing `facing_yaw` that would
/// have held `loot_table` (for the world package's dungeons and ruins).
pub fn place_disguised(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: [i32; 3],
    facing_yaw: f32,
    loot_table: &str,
) -> Option<EntityRef> {
    let at = [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5];
    let mimic = level.spawn_mob(host, ID, at, mod_api::SpawnReason::Structure)?;
    let yaw = square_yaw(facing_yaw);
    mimic.set_rotation(host, yaw, 0.0);
    mimic.set_head_yaw(host, yaw);
    let _ = SAVED.set(
        host,
        Holder::Entity(mimic.id()),
        Saved {
            dormant: true,
            rest_yaw: yaw,
            loot: Some(loot_table.into()),
        },
    );
    if let Some(mob) = host.mob(mimic) {
        mob.set_persistence_required(host);
    }
    Some(mimic)
}

pub struct MimicPart;

#[mod_api::horizon_part]
impl EntityPart for MimicPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        let mut bite = MeleeGoal::new("MimicBite", 1.2, false);
        bite.can_fight = |id| !is_dormant_cached(id);
        goals.add_goal(2, bite);
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
    }
}

/// Dormancy as the goals see it (they can't read attachments).
static DORMANT: Brains<bool> = Brains::new();

fn is_dormant_cached(id: u32) -> bool {
    DORMANT.read(id, |d| *d)
}

fn set_dormant(host: &mut dyn ServerHost, me: EntityRef, dormant: bool) {
    let mut s = saved(host, me);
    s.dormant = dormant;
    let _ = SAVED.set(host, Holder::Entity(me.id()), s);
    DORMANT.with(me.id(), |d| *d = dormant);
    let _ = sync::set_flag(host, me, FLAG_DORMANT, dormant);
}

// ---- Waking up ----

fn on_hit(hit: Hit<'_>) {
    if BRAINS.contains(hit.victim) && is_dormant_cached(hit.victim) {
        BRAINS.with(hit.victim, |b| b.hit_by = Some(hit.attacker));
    }
}

/// Right-click on a dormant mimic (`interactMob`): it wakes and bites the player. Called from
/// `entities::interact`; true when it took the click.
pub fn interact(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    if !is_dormant_cached(me.id()) {
        return false;
    }
    let player = host.players().acting_player();
    let culprit = player.map(|p| p.entity());
    wake(host, me, culprit);
    if let Some(p) = culprit {
        bite(host, me, p);
    }
    true
}

/// Wakes it (if it's still pretending), turning on `culprit` if given.
pub fn rouse(host: &mut dyn ServerHost, me: EntityRef, culprit: Option<EntityRef>) {
    if is_dormant_cached(me.id()) && c::is_alive(host, me) {
        wake(host, me, culprit);
    }
}

fn wake(host: &mut dyn ServerHost, me: EntityRef, culprit: Option<EntityRef>) {
    set_dormant(host, me, false);
    BRAINS.with(me.id(), |b| b.idle_ticks = 0);
    if let Some(culprit) = culprit.filter(|e| !c::is_untouchable_player(host, *e))
        && let Some(mob) = host.mob(me)
    {
        mob.set_target(host, Some(LivingRef::new(culprit)));
    }
    c::sound(host, me, "minecraft:block.chest.open", 1.0, 0.7);
    c::sound(host, me, "minecraft:entity.hoglin.angry", 1.0, 0.6);
    let _ = sync::trigger(host, me, "wake");
}

/// Back on the grid, square to it, lid shut: just a chest again.
fn settle(host: &mut dyn ServerHost, me: EntityRef) {
    set_dormant(host, me, true);
    BRAINS.with(me.id(), |b| b.idle_ticks = 0);
    let_go(host, me);
    if let Some(mob) = host.mob(me) {
        mob.stop(host);
    }
    let yaw = square_yaw(me.rotation(host).map_or(0.0, |r| r[0]));
    let mut s = saved(host, me);
    s.rest_yaw = yaw;
    let _ = SAVED.set(host, Holder::Entity(me.id()), s);
    if let (Some(block), Some(level), Some(bb)) = (
        me.block_position(host),
        me.level(host),
        me.bounding_box(host),
    ) {
        let p = c::pos(host, me);
        let (x, z) = (block[0] as f64 + 0.5, block[2] as f64 + 0.5);
        let (dx, dz) = (x - p[0], z - p[2]);
        let snapped = [
            bb[0][0] + dx,
            bb[0][1],
            bb[0][2] + dz,
            bb[1][0] + dx,
            bb[1][1],
            bb[1][2] + dz,
        ];
        if level.has_collisions(host, snapped) == Some(false) {
            me.teleport_to(host, [x, p[1], z], Some([yaw, 0.0]));
        }
    }
    me.set_rotation(host, yaw, 0.0);
    me.set_head_yaw(host, yaw);
    c::sound(host, me, "minecraft:block.chest.close", 1.0, 0.8);
}

// ---- Biting and grabbing ----

fn bite(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let hit = mob.attack(host, LivingRef::new(target));
    let _ = sync::trigger(host, me, "bite");
    c::sound(host, me, "minecraft:block.chest.close", 1.0, 0.6);
    if !hit {
        return;
    }
    c::sound(host, me, "minecraft:entity.evoker_fangs.attack", 1.0, 0.8);
    if !c::is_alive(host, target) || BRAINS.read(me.id(), |b| b.grab_cooldown > 0) {
        return;
    }
    let save = d20::roll_save(
        host,
        target,
        Ability::Str,
        MIMIC_GRAB_DC,
        d20::SaveContext {
            source: Some(me),
            ..GRAB_SAVE
        },
    );
    let name = target.name(host).unwrap_or_default();
    if save.succeeded {
        // Bitten but pulls free of the jaws; it tries again after the cooldown.
        log::info!("[Grapple] {name} resists the mimic's grab");
        BRAINS.with(me.id(), |b| b.grab_cooldown = GRAB_COOLDOWN);
    } else {
        log::info!("[Grapple] the mimic grabs {name}");
        BRAINS.with(me.id(), |b| {
            b.grabbed = Some(target.id());
            b.grab_ticks = GRAB_TICKS;
            b.grab_cooldown = GRAB_TICKS + GRAB_COOLDOWN;
        });
        d20::grapple_hold(host, target, me, MIMIC_GRAB_DC, "grapple.dndclasses.mimic");
    }
}

fn let_go(host: &mut dyn ServerHost, me: EntityRef) {
    if let Some(victim) = BRAINS
        .with(me.id(), |b| b.grabbed.take())
        .and_then(|id| host.entity(id))
    {
        d20::grapple_release(host, victim, me);
    }
}

/// `Grapple.Holder.isHolding`.
pub fn is_holding(holder: u32, victim: u32) -> bool {
    BRAINS.contains(holder) && BRAINS.read(holder, |b| b.grabbed == Some(victim))
}

/// The victim struggled free (Athletics or Acrobatics against the grab DC).
pub fn break_free(holder: u32, victim: u32) {
    if is_holding(holder, victim) {
        BRAINS.with(holder, |b| b.broke_free = true);
    }
}

/// Drags the victim back to the mimic's mouth and keeps them there.
fn hold_grabbed(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef) {
    let yaw = (me.body_yaw(host).unwrap_or(0.0) as f64).to_radians();
    let facing = [-yaw.sin(), yaw.cos()];
    let reach = c::width(host, me) * 0.5 + c::width(host, victim) * 0.5 + 0.1;
    let p = c::pos(host, me);
    let v = c::pos(host, victim);
    let mouth = [p[0] + facing[0] * reach, p[2] + facing[1] * reach];
    let (mut px, mut pz) = ((mouth[0] - v[0]) * 0.4, (mouth[1] - v[2]) * 0.4);
    if px * px + pz * pz > 0.25 {
        let len = (px * px + pz * pz).sqrt();
        (px, pz) = (px / len * 0.5, pz / len * 0.5);
    }
    let vy = victim.velocity(host).map_or(0.0, |v| v[1].min(0.0));
    victim.set_velocity(host, [px, vy, pz]);
    c::effect(host, victim, "minecraft:slowness", 10, 3, false, false);
    if let (Some(mob), Some(eye)) = (host.mob(me), victim.eye_position(host)) {
        mob.look_at(host, eye);
    }
}

// ---- Being noticed ----

/// The DC a Search must beat (Java `Perceivable.perceptionDc`).
pub fn perception_dc() -> i32 {
    TELL_DC
}

/// A dormant mimic can always be Searched (`Perceivable.hiddenFrom`).
pub fn hidden(me: u32) -> bool {
    is_dormant_cached(me)
}

/// `Perceivable.perceive`: the passive tell comes once; each Search outlines it again.
pub fn perceive(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: mod_api::PlayerRef,
    searched: bool,
) {
    let first = BRAINS.with(me.id(), |b| {
        if b.noticed.contains(&player.uuid()) {
            false
        } else {
            b.noticed.push(player.uuid());
            true
        }
    });
    if first {
        d20::perception_mark(host, player, me, PerceptionMark::Breath, 0);
        if !searched {
            let _ = player.action_bar(
                host,
                Text::translate("perception.dndclasses.mimic_tell", Vec::new()),
            );
        }
    }
    if searched {
        // `Perception.OUTLINE_TICKS`.
        d20::perception_mark(host, player, me, PerceptionMark::Outline, 100);
        let _ = player.action_bar(
            host,
            Text::translate("perception.dndclasses.mimic_found", Vec::new()),
        );
    }
}

/// A mimic as a d20 `Perceivable` (Java `MimicEntity implements Perceivable`), so a Search finds it.
struct Disguised(EntityRef);

impl crate::d20::perception::Perceivable for Disguised {
    fn perception_dc(&self) -> i32 {
        perception_dc()
    }

    fn perception_pos(&self, host: &mut dyn ServerHost) -> Option<[f64; 3]> {
        c::is_alive(host, self.0).then(|| c::pos(host, self.0))
    }

    fn hidden_from(&self, _host: &mut dyn ServerHost, _player: mod_api::PlayerRef) -> bool {
        hidden(self.0.id())
    }

    fn perceive(&self, host: &mut dyn ServerHost, player: mod_api::PlayerRef, searched: bool) {
        perceive(host, self.0, player, searched);
    }

    fn describe(&self) -> String {
        format!("mimic #{}", self.0.id())
    }

    fn entity_id(&self) -> Option<u32> {
        Some(self.0.id())
    }
}

/// The mimics within `range` of a point, for `d20::perception::register_provider`.
pub fn perceivables(
    host: &mut dyn ServerHost,
    at: [f64; 3],
    range: f64,
) -> Vec<std::sync::Arc<dyn crate::d20::perception::Perceivable>> {
    let mut out: Vec<std::sync::Arc<dyn crate::d20::perception::Perceivable>> = Vec::new();
    for id in BRAINS.ids() {
        let Some(e) = host.entity(id) else {
            continue;
        };
        if c::is_alive(host, e) && c::dist_sq(c::pos(host, e), at) <= range * range {
            out.push(std::sync::Arc::new(Disguised(e)));
        }
    }
    out
}

fn passive_tell(host: &mut dyn ServerHost, me: EntityRef) {
    let at = c::pos(host, me);
    let players = me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default();
    for player in players {
        let pe = player.entity();
        if !c::is_alive(host, pe)
            || player.is_spectator(host).unwrap_or(false)
            || BRAINS.read(me.id(), |b| b.noticed.contains(&player.uuid()))
            || c::dist_sq(c::pos(host, pe), at) > TELL_RANGE * TELL_RANGE
        {
            continue;
        }
        if d20::notices_passively(host, player, TELL_DC) {
            log::info!(
                "[Perception] {} notices the mimic breathing (DC {TELL_DC})",
                player.name(host).unwrap_or_default()
            );
            perceive(host, me, player, false);
        }
    }
}

// ---- Ticking ----

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |b| b.loaded) {
        let s = saved(host, me);
        BRAINS.with(me.id(), |b| b.loaded = true);
        DORMANT.with(me.id(), |d| *d = s.dormant);
        let _ = sync::set_flag(host, me, FLAG_DORMANT, s.dormant);
    }
    if !c::is_alive(host, me) {
        return;
    }
    let (hit_by, broke) = BRAINS.with(me.id(), |b| {
        (b.hit_by.take(), std::mem::take(&mut b.broke_free))
    });
    if let Some(attacker) = hit_by {
        let culprit = host.entity(attacker).filter(|e| host.living(*e).is_some());
        rouse(host, me, culprit);
    }
    if broke {
        let_go(host, me);
        c::sound(host, me, "minecraft:block.chest.close", 1.0, 0.9);
    }
    let Some(mob) = host.mob(me) else {
        return;
    };
    if is_dormant_cached(me.id()) {
        if me.tick_count(host).unwrap_or(0) % PASSIVE_INTERVAL == 0 {
            passive_tell(host, me);
        }
        // A chest doesn't turn round, walk or get shoved about.
        mob.stop(host);
        mob.set_target(host, None);
        let yaw = saved(host, me).rest_yaw;
        if !yaw.is_nan() {
            me.set_rotation(host, yaw, 0.0);
            me.set_head_yaw(host, yaw);
        }
        if let Some(v) = me.velocity(host) {
            me.set_velocity(host, [0.0, v[1], 0.0]);
        }
        let _ = melee::take_strike(me.id());
        return;
    }
    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        bite(host, me, victim);
    }
    BRAINS.with(me.id(), |b| b.grab_cooldown = (b.grab_cooldown - 1).max(0));
    if let Some(victim) = BRAINS
        .read(me.id(), |b| b.grabbed)
        .map(|id| host.entity(id))
    {
        let left = BRAINS.with(me.id(), |b| {
            b.grab_ticks -= 1;
            b.grab_ticks
        });
        let free = match victim {
            None => true,
            Some(v) => {
                left <= 0
                    || !c::is_alive(host, v)
                    || c::dist_sq(c::pos(host, me), c::pos(host, v)) > 16.0
                    || c::is_untouchable_player(host, v)
            }
        };
        if free {
            let_go(host, me);
        } else if let Some(v) = victim {
            mob.stop(host);
            hold_grabbed(host, me, v);
        }
    }
    let fighting = mob
        .target(host)
        .is_some_and(|t| t.alive(host).unwrap_or(false));
    if fighting {
        BRAINS.with(me.id(), |b| b.idle_ticks = 0);
    } else {
        let idle = BRAINS.with(me.id(), |b| {
            b.idle_ticks += 1;
            b.idle_ticks
        });
        if idle >= SETTLE_DELAY && me.on_ground(host).unwrap_or(false) {
            settle(host, me);
        }
    }
}

// ---- Loot ----

/// The loot of the chest it replaced (instead of `entities/mimic`), plus its own magic.
fn drops(host: &mut dyn ServerHost, me: EntityRef, drops: &mut Vec<ItemDrop>) {
    let Some(level) = me.level(host) else {
        return;
    };
    let at = c::pos(host, me);
    let drop_at = [at[0], at[1] + 0.5, at[2]];
    if let Some(table) = saved(host, me).loot {
        drops.clear();
        if let Ok(Some(loot)) = level.roll_loot(host, &table, at, None, Some(me)) {
            drops.extend(
                loot.into_iter()
                    .map(|s| ItemDrop::new(s, drop_at, [0.0, 0.2, 0.0], 10)),
            );
        }
    }
    if let Ok(Some(loot)) = level.roll_loot(host, MAGIC_LOOT, at, None, Some(me)) {
        drops.extend(
            loot.into_iter()
                .map(|s| ItemDrop::new(s, drop_at, [0.0, 0.2, 0.0], 10)),
        );
    }
}

// ---- Client ----

pub struct MimicVisual;

impl GeoVisual for MimicVisual {
    fn asset(&self) -> &'static str {
        "mimic"
    }
    /// The real chest texture, so a dormant mimic is a chest.
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "minecraft:entity/chest/normal"
    }
    /// Java `MimicTexture` composites the mouth over the chest; drawn as a second pass here.
    fn overlay(&self, _: &AnimView<'_>) -> Option<&'static str> {
        Some("dndclasses:entity/mimic/mouth")
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(FLAG_DORMANT) {
            "dormant"
        } else if view.moving {
            "walk"
        } else {
            "awake"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squares_to_the_grid() {
        assert_eq!(square_yaw(10.0), 0.0);
        assert_eq!(square_yaw(-100.0), 270.0);
        assert_eq!(square_yaw(134.0), 90.0);
        assert_eq!(square_yaw(359.0), 0.0);
    }
}
