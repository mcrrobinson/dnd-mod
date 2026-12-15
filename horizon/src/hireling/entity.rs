//! The hireling mob (Java `HirelingEntity`, `HirelingGoals`): its runtime table, setup and gear, the tick
//! (wages, knock-outs, leaving, following, guarding, stabilising a Downed owner), loyalty, and the goals.
//!
//! The goals only get a read-only host, so each hireling's tick (which has the server host) works out what its
//! goals need (the owner's position, a Downed ally to reach, whether to hold still) into [`Brain`]; the goals
//! just walk. Targets are picked in the tick too (Java's target goals: revenge, defend the owner, guard allies,
//! guard the post).

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    EntityPart, EntityRef, EquipmentSlot, GeneralEntityTickEvent, Goal, GoalContext, GoalFlags,
    GoalRegistrar, Identifier, ItemStack, MobCategory, PlayerRef, ServerHost,
};

use super::model::{self, Race, Role};
use super::state::{self, HIRELING, Hireling, Record};
use crate::quest::host as qh;
use crate::quest::util::{self, Color, TextExt, tr};

pub const ID: &str = "dndclasses:hireling";

pub const LOYALTY_PAID_DAY: i32 = 5;
pub const LOYALTY_KILL: i32 = 1;
pub const LOYALTY_KILLS_PER_DAY: i32 = 5;
pub const LOYALTY_UNPAID_DAY: i32 = -25;
pub const LOYALTY_KNOCKED_OUT: i32 = -10;
pub const LOYALTY_HIT_BY_OWNER: i32 = -20;
pub const LOYALTY_KIN_KILLED: i32 = -50;
/// Unpaid days in a row before it leaves.
pub const UNPAID_DAYS_TO_LEAVE: i32 = 2;
pub const KNOCKED_OUT_TICKS: i32 = 600;
/// Gets up from a knock-out with this share of its health.
pub const WAKE_HEALTH: f32 = 0.25;
/// Dies for good if knocked out with its owner further than this the whole time.
pub const OWNER_NEAR: f64 = 64.0;
pub const DEPART_TICKS: i32 = 200;
/// A Wait-mode hireling fights hostiles this close, then walks back to its spot.
pub const WAIT_GUARD_RANGE: f64 = 8.0;
/// Engages a monster this close that targets its owner, a party member or a hireling.
pub const GUARD_RANGE: f64 = 10.0;
/// Starts after its owner beyond this.
pub const FOLLOW_START: f64 = 6.0;
/// Teleports to its owner beyond this.
pub const TELEPORT_RANGE: f64 = 24.0;
/// Walks to a Downed owner or party member this close and stabilises them.
pub const HELP_RANGE: f64 = 24.0;
pub const STABILISE_TICKS: i32 = 60;
pub const HEALER_STABILISE_TICKS: i32 = 20;

/// What the goals read, worked out each tick.
#[derive(Clone, Debug, Default)]
pub struct Brain {
    pub state: Hireling,
    pub loaded: bool,
    pub dirty: bool,
    pub owner_entity: Option<u32>,
    pub owner_pos: Option<[f64; 3]>,
    /// A Downed ally it is walking to, and how long it has stood beside them.
    pub help: Option<(u128, [f64; 3])>,
    pub help_ticks: i32,
    pub age: u64,
    pub position: [f64; 3],
    /// Tanks of its side (Tank hirelings, and players whose role is Tank), for Opportunist.
    pub side_tanks: Vec<u32>,
}

static BRAINS: Mutex<Option<HashMap<u32, Brain>>> = Mutex::new(None);

pub fn with<R>(id: u32, f: impl FnOnce(&mut Brain) -> R) -> R {
    let mut guard = BRAINS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard
        .get_or_insert_with(HashMap::new)
        .entry(id)
        .or_default())
}

pub fn read<R>(id: u32, f: impl FnOnce(&Brain) -> R) -> Option<R> {
    let guard = BRAINS.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().and_then(|m| m.get(&id)).map(f)
}

/// Every loaded hireling: id, state and position.
pub fn all() -> Vec<(u32, Hireling, [f64; 3])> {
    let guard = BRAINS.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().map_or_else(Vec::new, |m| {
        m.iter()
            .filter(|(_, b)| b.loaded)
            .map(|(id, b)| (*id, b.state.clone(), b.position))
            .collect()
    })
}

pub fn forget(id: u32) {
    if let Some(m) = BRAINS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(&id);
    }
}

pub fn clear() {
    *BRAINS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn get(id: u32) -> Option<Hireling> {
    read(id, |b| b.state.clone())
}

/// Changes the hireling's state; saved at its next tick.
pub fn edit(id: u32, f: impl FnOnce(&mut Hireling)) {
    with(id, |b| {
        f(&mut b.state);
        b.dirty = true;
    });
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

fn centre(p: [i32; 3]) -> [f64; 3] {
    [
        f64::from(p[0]) + 0.5,
        f64::from(p[1]),
        f64::from(p[2]) + 0.5,
    ]
}

fn block(p: [f64; 3]) -> [i32; 3] {
    [
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ]
}

// ---- Setup ----

/// Sets up a new hireling: role, race, skin, name, health and the role's gear (Java `setup`).
pub fn setup(
    host: &mut dyn ServerHost,
    me: EntityRef,
    role: Role,
    race: Race,
    variant: i32,
    name: &str,
) {
    with(me.id(), |b| b.loaded = true);
    edit(me.id(), |s| {
        s.role = role;
        s.race = race;
        s.variant = variant.rem_euclid(race.skins());
        s.name = name.to_owned();
    });
    if let Some(living) = host.living(me) {
        living.set_attribute_base(host, "minecraft:max_health", f64::from(role.health()));
        living.set_attribute_base(host, "minecraft:attack_damage", f64::from(role.melee()));
        living.set_attribute_base(host, "minecraft:movement_speed", 0.3);
        living.set_health(host, role.health());
        let slots = [
            EquipmentSlot::Head,
            EquipmentSlot::Chest,
            EquipmentSlot::MainHand,
            EquipmentSlot::OffHand,
        ];
        for (slot, item) in slots.into_iter().zip(role.gear()) {
            let stack = item
                .and_then(|id| Identifier::parse(id).ok())
                .and_then(|id| host.item_key(&id))
                .and_then(|k| ItemStack::new(k, 1));
            let _ = living.set_equipment(host, slot, stack);
        }
        // TODO(horizon-api): no equipment drop chances; the entity type's loot table drops nothing and gear
        // isn't dropped on a knock-out, which never kills.
    }
    if let Some(mob) = host.mob(me) {
        mob.set_persistence_required(host);
    }
    refresh_name(host, me);
}

fn refresh_name(host: &mut dyn ServerHost, me: EntityRef) {
    if let Some(s) = get(me.id()) {
        let _ = me.set_custom_name(host, Some(s.display_name()));
    }
}

/// A spawn egg or `/summon`: a random candidate with no inn, so it stays until hired.
fn setup_random(host: &mut dyn ServerHost, me: EntityRef) {
    let role = Role::by_ordinal(util::random_int(Role::ALL.len() as i32));
    let race = Race::pick(util::random_int(Race::total_weight()));
    let variant = util::random_int(race.skins());
    let name = model::pick_name(race, util::random_int);
    setup(host, me, role, race, variant, &name);
}

/// The entity joined a level: its state is read and the template's goals swapped for the hireling's.
pub fn on_join(host: &mut dyn ServerHost, me: EntityRef) {
    load(host, me);
    if let Some(mob) = host.mob(me) {
        let goals = vec![
            (0, crate::entities::common::spec::swim()),
            (2, crate::entities::common::spec::melee(1.0, true)),
            (5, crate::entities::common::spec::wander(0.6)),
            (6, crate::entities::common::spec::look_at_player(8.0)),
            (7, crate::entities::common::spec::look_around()),
        ];
        let targets = vec![(1, crate::entities::common::spec::revenge(false))];
        crate::entities::common::spec::replace_goals(
            host,
            mob,
            &[
                "HirelingKnockedOut",
                "HirelingStabilise",
                "HirelingFollow",
                "HirelingReturnToPost",
            ],
            &goals,
            &targets,
        );
    }
}

fn load(host: &mut dyn ServerHost, me: EntityRef) {
    if read(me.id(), |b| b.loaded).unwrap_or(false) {
        return;
    }
    let saved = HIRELING
        .get(host, mod_api::Holder::Entity(me.id()))
        .unwrap_or_default();
    with(me.id(), |b| {
        b.state = saved;
        b.loaded = true;
    });
    if !get(me.id()).is_some_and(|s| s.is_set_up()) {
        setup_random(host, me);
    }
}

/// Writes the state to the entity now (after a setup outside its tick).
pub fn save_now(host: &mut dyn ServerHost, me: EntityRef) {
    with(me.id(), |b| b.dirty = true);
    save(host, me);
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let dirty = with(me.id(), |b| std::mem::replace(&mut b.dirty, false));
    if dirty && let Some(s) = get(me.id()) {
        let _ = HIRELING.set(host, mod_api::Holder::Entity(me.id()), s);
    }
}

// ---- Owner ----

pub fn owner_player(host: &dyn ServerHost, s: &Hireling) -> Option<PlayerRef> {
    s.owner.and_then(|o| host.player(o))
}

/// The owner if they're online in the hireling's level.
fn owner_here(host: &dyn ServerHost, me: EntityRef, s: &Hireling) -> Option<PlayerRef> {
    let p = owner_player(host, s)?;
    (p.entity().level(host) == me.level(host)).then_some(p)
}

fn tell_owner(host: &mut dyn ServerHost, s: &Hireling, text: mod_api::Text) {
    if let Some(o) = s.owner.filter(|o| host.player(*o).is_some()) {
        qh::tell(host, o, text);
    }
}

pub fn wage_for(host: &mut dyn ServerHost, role: Role, player: u128) -> i32 {
    model::adjust(role.wage(), hobbit_tier(host, player))
}

pub fn hobbit_tier(host: &mut dyn ServerHost, player: u128) -> crate::faction::ReputationTier {
    crate::faction::effects::tier_with_id(host, player, "dndclasses:hobbits")
}

/// Days of wages left in the purse.
pub fn days_paid(host: &mut dyn ServerHost, s: &Hireling) -> i32 {
    let wage = s
        .owner
        .filter(|o| host.player(*o).is_some())
        .map_or(s.role.wage(), |o| wage_for(host, s.role, o));
    s.purse / wage.max(1)
}

// ---- Registry ----

pub fn record_of(host: &dyn ServerHost, me: EntityRef, s: &Hireling) -> Option<Record> {
    Some(Record {
        uuid: me.known_uuid(host)?,
        dimension: me
            .level(host)
            .map(|l| crate::dungeon::dim_of(host, l))
            .unwrap_or_default(),
        pos: block(me.position(host)?),
        waiting: s.waiting,
        generation: s.generation,
        name: s.name.clone(),
    })
}

/// Refreshes the hireling's record from it (no-op if it has none, or is a stale copy).
pub fn refresh_record(host: &dyn ServerHost, me: EntityRef) {
    let Some(s) = get(me.id()).filter(|s| s.is_hired()) else {
        return;
    };
    let (Some(owner), Some(record)) = (s.owner, record_of(host, me, &s)) else {
        return;
    };
    state::with_registry(|r| {
        if r.find(owner, record.uuid)
            .is_some_and(|old| old.generation == s.generation)
        {
            r.update(owner, record);
        }
    });
}

fn forget_record(host: &dyn ServerHost, me: EntityRef, s: &Hireling) {
    if let (Some(owner), Some(uuid)) = (s.owner, me.known_uuid(host)) {
        state::with_registry(|r| r.remove(owner, uuid));
    }
}

// ---- Hiring, loyalty, wages ----

/// A candidate at an inn, for one day (Java `makeCandidate`).
pub fn make_candidate(
    host: &mut dyn ServerHost,
    me: EntityRef,
    inn: u128,
    day: i64,
    spot: [i32; 3],
) {
    edit(me.id(), |s| {
        s.for_hire = true;
        s.roster_inn = Some(inn);
        s.roster_day = day;
        s.roster_spot = Some(spot);
    });
    if let Some(mob) = host.mob(me) {
        mob.restrict_to(host, spot, 5);
    }
}

/// Hired by `player`, with `purse` nuggets already paid in (Java `hireBy`).
pub fn hire_by(host: &mut dyn ServerHost, me: EntityRef, player: u128, purse: i32) {
    let today = qh::day(host);
    edit(me.id(), |s| {
        s.owner = Some(player);
        s.for_hire = false;
        s.waiting = false;
        s.roster_inn = None;
        s.roster_day = -1;
        s.roster_spot = None;
        s.purse = purse;
        s.loyalty = state::START_LOYALTY;
        s.unpaid_streak = 0;
        s.paid_through = today;
    });
    if let Some(mob) = host.mob(me) {
        // Java `setPositionTarget(BlockPos.ORIGIN, -1)`: no home.
        mob.restrict_to(host, [0, 0, 0], -1);
        mob.set_target(host, None);
        mob.set_persistence_required(host);
    }
}

pub fn set_waiting(host: &mut dyn ServerHost, me: EntityRef, waiting: bool) {
    let post = me.position(host).map(block);
    edit(me.id(), |s| {
        s.waiting = waiting;
        s.post = if waiting { post } else { None };
    });
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, None);
    }
    refresh_record(host, me);
}

/// Changes loyalty; at 0 it leaves (once it's back on its feet).
pub fn change_loyalty(host: &mut dyn ServerHost, me: EntityRef, delta: i32, why: &str) {
    let Some(mut s) = get(me.id()) else { return };
    let before = s.loyalty;
    s.loyalty = (s.loyalty + delta).clamp(if s.sworn { state::DEVOTED_LOYALTY } else { 0 }, 100);
    log::info!(
        "[Hireling] {} loyalty {before} -> {} ({why})",
        s.first_name(),
        s.loyalty
    );
    let leave_now = s.loyalty <= 0 && s.is_hired();
    if leave_now && s.knocked_out {
        s.leave_when_up = true;
    }
    let knocked = s.knocked_out;
    edit(me.id(), |t| *t = s);
    if leave_now && !knocked {
        leave(host, me, true);
    }
}

/// A kill it made or helped with: +1 loyalty, at most +5 a day.
pub fn credit_kill(host: &mut dyn ServerHost, me: EntityRef, victim: &str) {
    let Some(s) = get(me.id()).filter(|s| s.is_hired()) else {
        return;
    };
    let today = qh::day(host);
    let mut credit = false;
    edit(me.id(), |t| {
        if t.kill_loyalty_day != today {
            t.kill_loyalty_day = today;
            t.kill_loyalty = 0;
        }
        if t.kill_loyalty < LOYALTY_KILLS_PER_DAY {
            t.kill_loyalty += 1;
            credit = true;
        }
    });
    if credit {
        change_loyalty(host, me, LOYALTY_KILL, &format!("kill: {victim}"));
    }
    let _ = s;
}

/// Charges the wages for every day since the last one paid, while its owner is online.
fn wage_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(s) = get(me.id()) else { return };
    let Some(owner) = s.owner.filter(|o| host.player(*o).is_some()) else {
        return;
    };
    let today = qh::day(host);
    let joined = state::with_registry(|r| r.join_day(owner));
    if s.paid_through < joined {
        // Days the owner spent offline are free.
        edit(me.id(), |t| t.paid_through = joined);
    }
    while get(me.id()).is_some_and(|t| t.paid_through < today && t.is_hired()) {
        edit(me.id(), |t| t.paid_through += 1);
        pay_day(host, me, owner);
    }
}

/// One wage day: paid from the purse (+5 loyalty), or unpaid (-25, and it leaves after two in a row).
pub fn pay_day(host: &mut dyn ServerHost, me: EntityRef, owner: u128) {
    let Some(s) = get(me.id()) else { return };
    if s.sworn {
        edit(me.id(), |t| t.unpaid_streak = 0);
        return;
    }
    let wage = wage_for(host, s.role, owner);
    if s.purse >= wage {
        edit(me.id(), |t| {
            t.purse -= wage;
            t.unpaid_streak = 0;
        });
        log::info!(
            "[Hireling] {} paid {wage} (purse {})",
            s.first_name(),
            s.purse - wage
        );
        change_loyalty(host, me, LOYALTY_PAID_DAY, "paid day");
    } else {
        let streak = s.unpaid_streak + 1;
        edit(me.id(), |t| t.unpaid_streak = streak);
        qh::tell(
            host,
            owner,
            tr(
                "hireling.dndclasses.unpaid",
                vec![util::lit(s.first_name()), util::lit(streak.to_string())],
            )
            .color(Color::Red),
        );
        log::info!(
            "[Hireling] {} unpaid day {streak} (purse {})",
            s.first_name(),
            s.purse
        );
        change_loyalty(host, me, LOYALTY_UNPAID_DAY, "unpaid day");
        if streak >= UNPAID_DAYS_TO_LEAVE && get(me.id()).is_some_and(|t| t.is_hired()) {
            leave(host, me, true);
        }
    }
    refresh_record(host, me);
}

/// Leaves its owner's service: walks off and is gone after 10 s. `unhappy`: "has had enough"; otherwise it was
/// dismissed. The purse isn't refunded.
pub fn leave(host: &mut dyn ServerHost, me: EntityRef, unhappy: bool) {
    let Some(s) = get(me.id()).filter(|s| s.is_hired()) else {
        return;
    };
    let here = me.position(host).unwrap_or_default();
    let mut depart_to = None;
    if let Some(p) = owner_player(host, &s) {
        let key = if unhappy {
            "hireling.dndclasses.leaves"
        } else {
            "hireling.dndclasses.dismissed"
        };
        qh::tell(
            host,
            p.uuid(),
            tr(key, vec![util::lit(s.first_name())]).color(if unhappy {
                Color::Red
            } else {
                Color::Yellow
            }),
        );
        let at = p.entity().position(host).unwrap_or(here);
        let mut away = [here[0] - at[0], 0.0, here[2] - at[2]];
        let len = (away[0] * away[0] + away[2] * away[2]).sqrt();
        if len < 0.1 {
            away = [1.0, 0.0, 0.0];
        } else {
            away = [away[0] / len, 0.0, away[2] / len];
        }
        depart_to = Some([here[0] + away[0] * 24.0, here[1], here[2] + away[2] * 24.0]);
    }
    log::info!(
        "[Hireling] {} leaves {}'s service ({})",
        s.first_name(),
        s.owner.map(|o| qh::name(host, o)).unwrap_or_default(),
        if unhappy { "unhappy" } else { "dismissed" }
    );
    forget_record(host, me, &s);
    edit(me.id(), |t| {
        t.departing = true;
        t.waiting = false;
        t.depart_ticks = DEPART_TICKS;
        t.depart_to = depart_to;
    });
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, None);
    }
}

// ---- Knocked out ----

/// A blow that would have killed it: down at 1 HP for 30 s (Java `knockOut`).
pub fn knock_out(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(s) = get(me.id()) else { return };
    if let Some(living) = host.living(me) {
        living.set_health(host, 1.0);
    }
    if s.knocked_out {
        return;
    }
    edit(me.id(), |t| {
        t.knocked_out = true;
        t.knocked_out_ticks = KNOCKED_OUT_TICKS;
        t.owner_away_all_knockout = true;
    });
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, None);
    }
    // Mobs leave a knocked-out hireling alone.
    me.set_targetable(host, false);
    me.set_remaining_fire_ticks(host, 0);
    if let Some(p) = owner_player(host, &s) {
        qh::action_bar(
            host,
            p.uuid(),
            tr(
                "hireling.dndclasses.knocked_out",
                vec![util::lit(s.first_name())],
            )
            .color(Color::Red),
        );
    }
    log::info!("[Hireling] {} knocked out", s.first_name());
    change_loyalty(host, me, LOYALTY_KNOCKED_OUT, "knocked out");
}

/// Back on its feet with a quarter of its health.
pub fn wake_up(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(s) = get(me.id()).filter(|s| s.knocked_out) else {
        return;
    };
    edit(me.id(), |t| {
        t.knocked_out = false;
        t.knocked_out_ticks = 0;
    });
    me.set_targetable(host, true);
    if let Some(living) = host.living(me) {
        let max = living.max_health(host).unwrap_or(s.role.health());
        living.set_health(host, (max * WAKE_HEALTH).max(1.0));
    }
    log::info!("[Hireling] {} is back up", s.first_name());
    if s.leave_when_up || s.loyalty <= 0 {
        edit(me.id(), |t| t.leave_when_up = false);
        leave(host, me, true);
    }
}

fn knocked_out_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(s) = get(me.id()) else { return };
    let player = owner_player(host, &s);
    // An offline owner doesn't count as away: they can't come back in time.
    let near = match player {
        None => true,
        Some(p) => {
            p.entity().level(host) == me.level(host)
                && matches!((p.entity().position(host), me.position(host)), (Some(a), Some(b)) if dist_sq(a, b) <= OWNER_NEAR * OWNER_NEAR)
        }
    };
    let ticks = s.knocked_out_ticks - 1;
    edit(me.id(), |t| {
        if near {
            t.owner_away_all_knockout = false;
        }
        t.knocked_out_ticks = ticks;
    });
    if ticks > 0 {
        return;
    }
    if get(me.id()).is_some_and(|t| t.owner_away_all_knockout && t.is_hired()) {
        if let Some(p) = player {
            qh::tell(
                host,
                p.uuid(),
                tr("hireling.dndclasses.died", vec![util::lit(s.first_name())])
                    .color(Color::DarkRed),
            );
        }
        log::info!("[Hireling] {} didn't make it (owner away)", s.first_name());
        forget_record(host, me, &s);
        me.discard(host);
        return;
    }
    wake_up(host, me);
}

// ---- Fighting ----

/// Java `canTarget`: never players, hirelings, villagers and settlement folk, iron golems, pets or companions;
/// only the Sellsword goes for creepers.
pub fn can_target(host: &dyn ServerHost, role: Role, target: EntityRef) -> bool {
    let kind = target.kind(host).map(|k| k.id(host)).unwrap_or_default();
    if kind == "minecraft:player" || kind == ID || super::NEVER_TARGET.contains(&kind.as_str()) {
        return false;
    }
    let Some(living) = host.living(target) else {
        return false;
    };
    if living.is_tamed(host).unwrap_or(false) {
        return false;
    }
    // TODO(horizon-api): Bard companions aren't marked on the entity; only tamed pets are left alone.
    if kind == "minecraft:creeper" && role != Role::Damage {
        return false;
    }
    living.alive(host).unwrap_or(false)
}

fn is_monster(host: &dyn ServerHost, e: EntityRef) -> bool {
    matches!(e.classification(host), Some(MobCategory::Monster))
}

/// Java's target goals: what hurt it (revenge goal), what hurt or what is hit by its owner, monsters going for
/// an ally within 10, hostiles within 8 of its post.
fn pick_target(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) {
    let Some(mob) = host.mob(me) else { return };
    if mob
        .target(host)
        .and_then(|t| host.living(t.entity()).and_then(|l| l.alive(host)))
        .unwrap_or(false)
    {
        return;
    }
    let Some(at) = me.position(host) else { return };
    let mut choice: Option<EntityRef> = None;
    if let Some(owner) = owner_here(host, me, s) {
        let owner_living = host.living(owner.entity());
        let attacker = owner_living.and_then(|l| l.last_attacker(host));
        let attacking = super::owner_attacking(owner.uuid()).and_then(|id| host.entity(id));
        choice = attacker
            .into_iter()
            .chain(attacking)
            .find(|e| can_target(host, s.role, *e));
    }
    if choice.is_none() {
        let range = if s.waiting {
            WAIT_GUARD_RANGE
        } else {
            GUARD_RANGE
        };
        let centre_at = if s.waiting {
            s.post.map(centre).unwrap_or(at)
        } else {
            at
        };
        let allies = super::ally_entity_ids(host, s.owner);
        let level = me.level(host);
        let found = level
            .and_then(|l| {
                l.entities_in(
                    host,
                    [
                        centre_at[0] - range,
                        centre_at[1] - 4.0,
                        centre_at[2] - range,
                    ],
                    [
                        centre_at[0] + range,
                        centre_at[1] + 4.0,
                        centre_at[2] + range,
                    ],
                )
            })
            .unwrap_or_default();
        let mut best = f64::MAX;
        for e in found {
            if e == me || !is_monster(host, e) || !can_target(host, s.role, e) {
                continue;
            }
            // Waiting: anything hostile near the post; otherwise a monster after an ally.
            let after_ally = host
                .mob(e)
                .and_then(|m| m.target(host))
                .is_some_and(|t| allies.contains(&t.entity().id()));
            if !s.waiting && !after_ally {
                continue;
            }
            let Some(p) = e.position(host) else { continue };
            let d = dist_sq(p, centre_at);
            if d <= range * range && d < best {
                best = d;
                choice = Some(e);
            }
        }
    }
    if let Some(target) = choice.and_then(|e| host.living(e)) {
        mob.set_target(host, Some(target));
    }
}

// ---- Downed allies ----

/// The nearest Downed, unstable owner or party member within `range` of the hireling (Java `downedToHelp`).
fn downed_to_help(
    host: &mut dyn ServerHost,
    me: EntityRef,
    s: &Hireling,
    range: f64,
) -> Option<PlayerRef> {
    let owner = s.owner?;
    let at = me.position(host)?;
    let mut members = crate::systems::party::members(host, owner);
    if members.is_empty() {
        members.push(owner);
    }
    let mut best: Option<(f64, PlayerRef)> = None;
    for m in members {
        if !crate::systems::downed::is_downed_now(m) || crate::systems::downed::is_stable(host, m) {
            continue;
        }
        let Some(p) = host.player(m) else { continue };
        if p.entity().level(host) != me.level(host) {
            continue;
        }
        let Some(pos) = p.entity().position(host) else {
            continue;
        };
        let d = dist_sq(pos, at);
        if d <= range * range && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, p));
        }
    }
    best.map(|(_, p)| p)
}

fn help_tick(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) {
    let target = downed_to_help(host, me, s, HELP_RANGE);
    let Some(p) = target else {
        with(me.id(), |b| {
            b.help = None;
            b.help_ticks = 0;
        });
        return;
    };
    let (Some(at), Some(pos)) = (me.position(host), p.entity().position(host)) else {
        return;
    };
    let close = dist_sq(at, pos) <= 2.5 * 2.5;
    let ticks = with(me.id(), |b| {
        b.help = Some((p.uuid(), pos));
        b.help_ticks = if close { b.help_ticks + 1 } else { 0 };
        b.help_ticks
    });
    let needed = if s.role == Role::Healer {
        HEALER_STABILISE_TICKS
    } else {
        STABILISE_TICKS
    };
    if ticks >= needed {
        crate::systems::downed::stabilise(host, p);
        log::info!(
            "[Hireling] {} stabilised {}",
            s.first_name(),
            qh::name(host, p.uuid())
        );
        super::abilities::revivify(host, me, p);
        with(me.id(), |b| {
            b.help = None;
            b.help_ticks = 0;
        });
    }
}

// ---- The tick ----

pub fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    load(host, me);
    let age = with(me.id(), |b| {
        b.age += 1;
        b.position = me.position(host).unwrap_or(b.position);
        b.age
    });
    for (delta, why) in super::take_loyalty_events(me.id()) {
        change_loyalty(host, me, delta, why);
    }
    let Some(s) = get(me.id()) else { return };
    if s.departing {
        departing_tick(host, me, &s, age);
        save(host, me);
        return;
    }
    if s.for_hire {
        if s.roster_day >= 0 && age.is_multiple_of(100) && qh::day(host) != s.roster_day {
            // Yesterday's candidate, unhired: gone (the innkeeper calls new ones).
            me.discard(host);
        }
        save(host, me);
        return;
    }
    if s.knocked_out {
        knocked_out_tick(host, me);
    }
    let Some(s) = get(me.id()) else { return };
    // Owner's whereabouts for the goals; a follower far away or stuck comes to its owner.
    let owner = owner_here(host, me, &s);
    let owner_pos = owner.and_then(|p| p.entity().position(host));
    with(me.id(), |b| {
        b.owner_entity = owner.map(|p| p.entity().id());
        b.owner_pos = owner_pos;
    });
    if s.is_active() {
        if !s.waiting
            && let (Some(p), Some(at), Some(op)) = (owner, me.position(host), owner_pos)
            && dist_sq(at, op) > TELEPORT_RANGE * TELEPORT_RANGE
        {
            super::teleport_near(host, me, p);
        }
        if age.is_multiple_of(10) {
            pick_target(host, me, &s);
        }
        if age.is_multiple_of(20) {
            let tanks = side_tanks(host, me, &s);
            with(me.id(), |b| b.side_tanks = tanks);
        }
        for mob in super::take_glows(me.id()) {
            if let Some(e) = host.entity(mob) {
                crate::entities::common::effect(
                    host,
                    e,
                    "minecraft:glowing",
                    super::abilities::MARK_GLOW_TICKS,
                    0,
                    false,
                    false,
                );
            }
        }
        help_tick(host, me, &s);
        super::abilities::tick(host, me, &s);
    }
    if age.is_multiple_of(20) {
        wage_tick(host, me);
    }
    if age.is_multiple_of(100) {
        refresh_record(host, me);
    }
    save(host, me);
}

/// Tanks on the hireling's side: other Tank hirelings of its side, and its owner or party members with the
/// Tank role who are on their feet (Java `isSideTank`).
fn side_tanks(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) -> Vec<u32> {
    let mut out = Vec::new();
    for (id, other, _) in all() {
        if id != me.id()
            && other.is_active()
            && other.role == Role::Tank
            && super::same_side(host, &other, s)
        {
            out.push(id);
        }
    }
    let Some(owner) = s.owner else { return out };
    let mut people = crate::systems::party::members(host, owner);
    if people.is_empty() {
        people.push(owner);
    }
    for p in people {
        if crate::systems::downed::is_downed_now(p) || crate::dm::is_dm(host, p) {
            continue;
        }
        if crate::systems::party::synergies::role_of(host, p)
            == Some(crate::systems::class_info::PartyRole::Tank)
            && let Some(player) = host.player(p)
        {
            out.push(player.entity().id());
        }
    }
    out
}

fn departing_tick(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling, age: u64) {
    if s.knocked_out {
        edit(me.id(), |t| t.knocked_out = false);
    }
    if let Some(to) = s.depart_to
        && age.is_multiple_of(20)
        && let Some(mob) = host.mob(me)
    {
        mob.move_to(host, to, 1.0);
    }
    let left = s.depart_ticks - 1;
    edit(me.id(), |t| t.depart_ticks = left);
    if left <= 0 {
        me.discard(host);
    }
}

// ---- The part and goals ----

pub struct HirelingPart;

#[mod_api::horizon_part]
impl EntityPart for HirelingPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(0, KnockedOutGoal);
        goals.add_goal(1, StabiliseGoal { repath: 0 });
        goals.add_goal(3, FollowGoal { repath: 0 });
        goals.add_goal(3, ReturnToPostGoal { repath: 0 });
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
    }
}

fn brain(cx: &GoalContext<'_>) -> Option<Brain> {
    read(cx.mob().entity().id(), Brain::clone)
}

/// Holds a knocked-out hireling still (Java `KnockedOutGoal`).
struct KnockedOutGoal;

impl Goal for KnockedOutGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
            .union(GoalFlags::LOOK)
            .union(GoalFlags::JUMP)
    }
    fn name(&self) -> &'static str {
        "HirelingKnockedOut"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        brain(cx).is_some_and(|b| b.state.knocked_out)
    }
    fn start(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
}

/// Walks to a Downed owner or party member (Java `StabiliseGoal`; the tick counts the time beside them).
struct StabiliseGoal {
    repath: i32,
}

impl Goal for StabiliseGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "HirelingStabilise"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        brain(cx).is_some_and(|b| b.help.is_some() && b.state.is_active())
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let Some((_, at)) = brain(cx).and_then(|b| b.help) else {
            return;
        };
        cx.look_at(at);
        self.repath -= 1;
        if self.repath <= 0 {
            self.repath = 10;
            cx.move_to(at, 1.2);
        }
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
}

/// Follows its owner beyond 6 blocks until within its keep distance (Java `FollowOwnerGoal`).
struct FollowGoal {
    repath: i32,
}

fn owner_dist_sq(cx: &GoalContext<'_>, b: &Brain) -> Option<f64> {
    let at = cx.mob().entity().position(cx.host())?;
    b.owner_pos.map(|o| dist_sq(at, o))
}

impl Goal for FollowGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "HirelingFollow"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let Some(b) = brain(cx) else { return false };
        b.state.is_active()
            && !b.state.waiting
            && owner_dist_sq(cx, &b).is_some_and(|d| d > FOLLOW_START * FOLLOW_START)
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let Some(b) = brain(cx) else { return false };
        let keep = b.state.role.keep_distance();
        b.state.is_active()
            && !b.state.waiting
            && owner_dist_sq(cx, &b).is_some_and(|d| d > keep * keep)
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let Some(at) = brain(cx).and_then(|b| b.owner_pos) else {
            return;
        };
        cx.look_at([at[0], at[1] + 1.6, at[2]]);
        self.repath -= 1;
        if self.repath <= 0 {
            self.repath = 10;
            cx.move_to(at, 1.0);
        }
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
}

/// A waiting hireling walks back to its spot (Java `ReturnToPostGoal`).
struct ReturnToPostGoal {
    repath: i32,
}

impl Goal for ReturnToPostGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
    }
    fn name(&self) -> &'static str {
        "HirelingReturnToPost"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let Some(b) = brain(cx) else { return false };
        let Some(post) = b
            .state
            .post
            .filter(|_| b.state.waiting && b.state.is_active())
        else {
            return false;
        };
        let has_target = cx.mob().target(cx.host()).is_some();
        let at = cx.mob().entity().position(cx.host()).unwrap_or(b.position);
        !has_target && dist_sq(at, centre(post)) > 2.0 * 2.0
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let Some(post) = brain(cx).and_then(|b| b.state.post) else {
            return;
        };
        self.repath -= 1;
        if self.repath <= 0 {
            self.repath = 20;
            cx.move_to(centre(post), 1.0);
        }
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
}
