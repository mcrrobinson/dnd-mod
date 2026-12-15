//! The Clockwork Sentinel, Cogsdeep's guard (Java `ClockworkSentinelEntity`): a copper golem with a clock in its
//! chest. It walks the burrow within its home range and hunts monsters (not creepers) within [`HUNT_RANGE`] blocks
//! of home, swinging them into the air like an iron golem. Neutral to players: it turns on one who strikes a gnome
//! or a Sentinel, and on anyone Hostile with the Tinkers' Guild. A copper ingot mends it by [`HEALTH_PER_INGOT`].
//!
//! A struck gnome calls the Sentinels within [`DEFENCE_RANGE`] through [`defend`] (`settlement::folk`), and
//! `TinkersLaw` and the settlement forgiveness reach [`provoke`] and [`forgive`] as a settlement guard
//! (`settlement::grudges`); striking a Sentinel calls the Sentinels near it here.
//!
//! TODO(horizon-api): the Java renderer draws the iron golem's model in copper at 0.75 scale with crack overlays;
//! `bake_layer("minecraft:iron_golem#main")` needs a `ClientHost`, which renderer registration doesn't get, so the
//! `wandering_trader` template's look stands.

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, GeneralEntityTickEvent,
    GoalRegistrar, Hand, Holder, ItemStack, LivingRef, PlayerRef, ServerHost,
};

use super::common::melee::{self, MeleeGoal};
use super::common::spec::{self, GoalList, Hit, MobSpec};
use super::common::{self as c, Brains, placed};
use super::settlement::anger::{self, Anger, AngerOutcome};
use crate::faction::effects as tiers;

pub const ID: &str = "dndclasses:clockwork_sentinel";
pub const HEALTH: f64 = 40.0;
pub const HUNT_RANGE: i32 = 20;
pub const HOME_RANGE: i32 = 12;
pub const HEALTH_PER_INGOT: f32 = 10.0;
/// `SettlementNpcEntity.DEFENCE_RANGE`.
pub const DEFENCE_RANGE: f64 = 16.0;
/// `GENERIC_ATTACK_DAMAGE` (the `wandering_trader` template has none, so the blow is rolled here).
pub const ATTACK_DAMAGE: i32 = 8;
/// `getSoundPitch`: 1.3 of a golem's.
pub const PITCH: f32 = 1.3;

#[derive(Clone, Debug, Default)]
struct Sentinel {
    loaded: bool,
    anger: Anger,
    home: Option<[i32; 3]>,
    struck_by: Vec<u32>,
    last_target: Option<u32>,
}

static BRAINS: Brains<Sentinel> = Brains::new();

/// The grudge (Java `Angerable` NBT); the home comes from the burrow's `placed::home`.
static SAVED: AttachmentType<Anger> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "clockwork_sentinel",
    default: Anger::default,
    codec: Some(AttachmentCodec {
        encode: |a| {
            let mut c = Compound::new();
            a.write(&mut c);
            Ok(c)
        },
        decode: |c| Ok(Anger::read(c)),
    }),
    copy_on_death: false,
    sync: false,
};

pub fn is_sentinel(id: u32) -> bool {
    BRAINS.read(id, |s| s.loaded)
}

fn goals() -> GoalList {
    vec![
        (5, spec::wander_far(0.6)),
        (7, spec::look_at_player(6.0)),
        (8, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        (1, spec::revenge(true)),
        // `shouldAngerAt` is checked in the tick.
        (2, spec::target_players(true)),
        // `hunts(entity) && nearHome(entity)`: the range is checked in the tick.
        (
            3,
            spec::target_species(super::settlement::dwarves::MONSTERS, 5, true, false),
        ),
    ]
}

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", HEALTH),
        ("minecraft:armor", 6.0),
        ("minecraft:movement_speed", 0.27),
        ("minecraft:knockback_resistance", 0.6),
        ("minecraft:follow_range", HUNT_RANGE as f64),
    ],
    xp: 6,
    goals,
    targets,
    keep: &["SentinelMelee"],
    on_join: Some(on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(|| BRAINS.clear()),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, SentinelPart);
    }),
    on_hit: Some(on_hit),
    ..MobSpec::BASE
};

pub struct SentinelPart;

#[mod_api::horizon_part]
impl EntityPart for SentinelPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(1, MeleeGoal::new("SentinelMelee", 1.0, true));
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

fn on_join(host: &mut dyn ServerHost, me: EntityRef, _fresh: bool) {
    let anger = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    let placed = placed::home(host, me);
    let range = placed.range.unwrap_or(HOME_RANGE);
    // `initialize`: a Sentinel without a home keeps to where it arrived.
    let home = placed.pos.or_else(|| {
        let p = me.block_position(host)?;
        placed::set_home(host, me, p, Some(range));
        Some(p)
    });
    if let Some(h) = home {
        placed::restrict(host, me, h, range);
    }
    if let Some(mob) = host.mob(me) {
        mob.set_persistence_required(host);
    }
    BRAINS.with(me.id(), |s| {
        s.loaded = true;
        s.anger = anger;
        s.home = home;
    });
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let a = BRAINS.read(me.id(), |s| s.anger);
    let _ = SAVED.set(host, Holder::Entity(me.id()), a);
}

fn on_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && is_sentinel(hit.victim) {
        BRAINS.with(hit.victim, |s| s.struck_by.push(hit.attacker));
    }
}

/// `shouldAngerAt`: a grudge, or Hostile with the Tinkers' Guild (`SettlementGuard.attacksOnSight`).
pub fn should_anger_at(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) -> bool {
    if c::is_untouchable_player(host, player.entity()) {
        return false;
    }
    if BRAINS.read(me.id(), |s| s.anger.at(player.uuid())) {
        return true;
    }
    let peaceful = me
        .level(host)
        .and_then(|l| l.difficulty(host))
        .is_some_and(|d| d == "peaceful");
    !peaceful && tiers::attacks_on_sight(tiers::tier_with_entity(host, player.uuid(), me))
}

/// `SettlementGuard.provoke`: turns on `player`, ringing its bell if it wasn't angry at them already.
pub fn provoke(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) {
    let shout = !should_anger_at(host, me, player);
    let mut a = BRAINS.read(me.id(), |s| s.anger);
    anger::provoke(host, me, &mut a, player);
    if shout {
        // `provokeShout`: the Sentinel's bell.
        c::sound(host, me, "minecraft:block.bell.use", 0.8, 1.6);
    }
    BRAINS.with(me.id(), |s| s.anger = a);
    save(host, me);
}

/// `GnomeTinkerEntity.defend` / `SettlementNpcEntity.defend`: every Sentinel within [`DEFENCE_RANGE`] of `npc`
/// turns on `player`.
pub fn defend(host: &mut dyn ServerHost, npc: EntityRef, player: PlayerRef) {
    let (min, max) = c::box_grown(host, npc, DEFENCE_RANGE);
    let mut guards: Vec<EntityRef> = c::living_in(host, npc, min, max)
        .into_iter()
        .filter(|e| is_sentinel(e.id()))
        .collect();
    if is_sentinel(npc.id()) && !guards.iter().any(|g| g.id() == npc.id()) {
        guards.push(npc);
    }
    for g in guards {
        if c::is_alive(host, g) {
            provoke(host, g, player);
        }
    }
}

/// `SettlementGrudges.forgive` for a Sentinel: drops its grudge against `player`. True if it held one.
pub fn forgive(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) -> bool {
    if !BRAINS.read(me.id(), |s| s.anger.at(player.uuid())) {
        return false;
    }
    let mut a = BRAINS.read(me.id(), |s| s.anger);
    anger::stop(host, me, &mut a);
    BRAINS.with(me.id(), |s| s.anger = a);
    save(host, me);
    true
}

fn set_target(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, target.map(LivingRef::new));
    }
}

fn target_of(host: &mut dyn ServerHost, me: EntityRef) -> Option<EntityRef> {
    host.mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t))
}

fn near_home(home: Option<[i32; 3]>, at: [f64; 3]) -> bool {
    home.is_none_or(|h| {
        let d = [
            at[0].floor() - h[0] as f64,
            at[1].floor() - h[1] as f64,
            at[2].floor() - h[2] as f64,
        ];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < (HUNT_RANGE * HUNT_RANGE) as f64
    })
}

/// `IronGolemEntity.tryAttack`: half the damage plus a roll up to the whole, and a toss into the air.
pub fn blow(roll: i32) -> f32 {
    ATTACK_DAMAGE as f32 / 2.0 + roll as f32
}

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |s| s.loaded) {
        on_join(host, me, false);
    }
    let age = me.tick_count(host).unwrap_or(0) as i64;

    // Struck by a player: it and the Sentinels near it turn on them (`damage` -> `GnomeTinkerEntity.defend`).
    for attacker in BRAINS.with(me.id(), |s| std::mem::take(&mut s.struck_by)) {
        if let Some(player) = host.entity(attacker).and_then(|a| c::as_player(host, a))
            && !c::is_untouchable_player(host, player.entity())
        {
            defend(host, me, player);
        }
    }

    let mut a = BRAINS.read(me.id(), |s| s.anger);
    let before = a;
    if anger::tick(host, me, &mut a) == AngerOutcome::Stopped {
        set_target(host, me, None);
    }
    BRAINS.with(me.id(), |s| s.anger = a);
    if a.angry_at != before.angry_at || (a.time == 0) != (before.time == 0) {
        save(host, me);
    }

    // `setTarget`: a player only with a grudge (or who struck it), never a Sentinel or gnome, and a monster only
    // near home.
    let target = target_of(host, me);
    let last = BRAINS.with(me.id(), |s| {
        std::mem::replace(&mut s.last_target, target.map(|t| t.id()))
    });
    if let Some(t) = target
        && (last != Some(t.id()) || age % 20 == 0)
    {
        let attacker = LivingRef::new(me).last_attacker(host).map(|e| e.id());
        let keep = match c::as_player(host, t) {
            Some(player) => attacker == Some(t.id()) || should_anger_at(host, me, player),
            None => {
                let kind = t.kind(host).map(|k| k.id(host)).unwrap_or_default();
                let home = BRAINS.read(me.id(), |s| s.home);
                !is_sentinel(t.id())
                    && kind != "dndclasses:gnome_tinker"
                    && near_home(home, c::pos(host, t))
            }
        };
        if !keep {
            set_target(host, me, None);
            BRAINS.with(me.id(), |s| s.last_target = None);
        }
    }

    if age % 100 == 0
        && let Some(h) = BRAINS.read(me.id(), |s| s.home)
    {
        let range = placed::home(host, me).range.unwrap_or(HOME_RANGE);
        placed::restrict(host, me, h, range);
    }

    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        LivingRef::new(me).swing(host, Hand::Main, false);
        let damage = blow(c::rand_int(ATTACK_DAMAGE));
        if victim.hurt(host, "minecraft:mob_attack", damage, Some(me), Some(me)) == Some(true) {
            c::add_velocity(host, victim, [0.0, 0.4, 0.0]);
        }
        c::sound(host, me, "minecraft:entity.iron_golem.attack", 1.0, PITCH);
    }
}

/// Right-clicking a Sentinel: a copper ingot mends it. The `wandering_trader` template's trades never open.
pub fn interact(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: PlayerRef,
    hand: Hand,
    stack: Option<&ItemStack>,
) -> bool {
    let held = stack
        .map(|s| crate::items::stack::item_id(host, s))
        .unwrap_or_default();
    if held != "minecraft:copper_ingot" {
        return false;
    }
    let l = LivingRef::new(me);
    let before = l.health(host).unwrap_or(0.0);
    let max = l.max_health(host).unwrap_or(HEALTH as f32);
    if before >= max {
        return false;
    }
    l.set_health(host, (before + HEALTH_PER_INGOT).min(max));
    c::sound(host, me, "minecraft:entity.iron_golem.repair", 1.0, PITCH);
    if !player.is_creative(host).unwrap_or(false) {
        let pl = LivingRef::new(player.entity());
        if let Some(stack) = pl.hand_item(host, hand) {
            let _ = pl.set_hand_item(host, hand, stack.shrink(1));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blow_range() {
        assert_eq!(blow(0), 4.0);
        assert_eq!(blow(ATTACK_DAMAGE - 1), 11.0);
    }

    #[test]
    fn hunts_near_home() {
        assert!(near_home(None, [500.0, 0.0, 0.0]));
        assert!(near_home(Some([0, 64, 0]), [19.0, 64.0, 0.0]));
        assert!(!near_home(Some([0, 64, 0]), [20.5, 64.0, 0.0]));
    }
}
