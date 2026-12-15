//! What the settlement folk share (Java `SettlementNpcEntity`, `SettlementGuard`, `GuardAnger`): elves,
//! hobbits, Tieflings, Gnome Tinkers, Dragonborn and duergar. A skin variant and a name rolled on first join, a
//! home they keep near (one range, or a day and a night range), persistence, a villager's voice at the race's
//! pitch, no picking fights; striking one brings the race's guards within [`DEFENCE_RANGE`] down on the player.
//!
//! The guards among them (Elf Warden, Dragonborn Templar, Tiefling Exile, the duergar) also hold a grudge
//! ([`super::anger`]) and fight monsters near home. Every kind shares one [`Npc`] brain and the [`FolkPart`];
//! the races' own rules live in their files and are called from [`tick`].

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, EquipmentSlot,
    GeneralEntityTickEvent, Goal, GoalContext, GoalFlags, GoalRegistrar, GoalSpec, Hand, Holder,
    Identifier, ItemStack, LevelRandomHost, LivingIncomingDamageEvent, LivingRef, MobFilter,
    PlayerRef, ServerHost, Tag, Text,
};

use super::anger::{self, Anger, AngerOutcome};
use super::{dragonborn, duergar, elves, hobbits, tieflings};
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, Hit};
use crate::entities::common::{self as c, Brains, placed};
use crate::faction::effects as tiers;

/// `SettlementNpcEntity.DEFENCE_RANGE`: guards this close to a struck NPC come to its defence.
pub const DEFENCE_RANGE: f64 = 16.0;
/// Ticks between the checks that move the home range between its day and night size.
const RANGE_CHECK_TICKS: i64 = 100;
/// `FleeEntityGoal(npc, PlayerEntity.class, 8.0F, 0.9D, fast, fleesFrom)`.
const PLAYER_FLEE_DISTANCE: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Race {
    Elf,
    Hobbit,
    Tiefling,
    Gnome,
    Dragonborn,
    Duergar,
}

impl Race {
    pub fn variants(self) -> i32 {
        match self {
            Race::Elf | Race::Hobbit | Race::Duergar => 6,
            Race::Tiefling | Race::Gnome | Race::Dragonborn => 5,
        }
    }

    /// `getSoundPitch`'s multiplier on a villager's.
    pub fn pitch(self) -> f32 {
        match self {
            Race::Elf => 1.2,
            Race::Hobbit | Race::Gnome => 1.35,
            Race::Tiefling => 0.85,
            Race::Dragonborn | Race::Duergar => 0.75,
        }
    }

    /// The faction whose standing the race's folk read (`TierEffects.tierWith(player, npc)`).
    pub fn faction(self) -> &'static str {
        use crate::faction::model::ids;
        match self {
            Race::Elf => ids::SYLVAN_COURT,
            Race::Hobbit => ids::HOBBITS,
            Race::Tiefling => ids::BRIMSTONE_COVENANT,
            Race::Gnome => ids::TINKERS_GUILD,
            Race::Dragonborn => ids::DRAGONSWORN,
            Race::Duergar => duergar::FACTION,
        }
    }

    /// `callGuards`: the kinds that come when one of the race is struck.
    pub fn guards(self) -> &'static [&'static str] {
        match self {
            Race::Elf => &[elves::WARDEN],
            Race::Hobbit => &[],
            Race::Tiefling => &[tieflings::EXILE],
            Race::Gnome => &[crate::entities::settlement::grudges::SENTINEL],
            Race::Dragonborn => &[dragonborn::TEMPLAR],
            Race::Duergar => duergar::KINDS,
        }
    }
}

/// One settlement NPC type.
#[derive(Debug)]
pub struct Kind {
    pub id: &'static str,
    pub race: Race,
    /// How far from home it roams by day and by night (`dayRange`, `nightRange`; the same for one fixed range).
    pub day_range: i32,
    pub night_range: i32,
    /// Guards: hunts monsters this close to home and holds grudges. 0 for folk who never fight.
    pub hunt_range: i32,
    /// The guard's own attack damage attribute (blows are dealt in code: the `wandering_trader` template has none).
    pub attack: f32,
}

impl Kind {
    pub fn is_guard(&self) -> bool {
        self.hunt_range > 0
    }
}

/// Every kind this module gives behaviour to.
pub const KINDS: &[&Kind] = &[
    &elves::WOOD_ELF_KIND,
    &elves::FLETCHER_KIND,
    &elves::SPEAKER_KIND,
    &elves::WARDEN_KIND,
    &hobbits::KIND,
    &tieflings::EXILE_KIND,
    &tieflings::PACTBROKER_KIND,
    &GNOME_KIND,
    &dragonborn::ELDER_KIND,
    &dragonborn::TEMPLAR_KIND,
    &duergar::SOLDIER_KIND,
    &duergar::ARBALESTER_KIND,
    &duergar::FACTOR_KIND,
    &duergar::TASKMASTER_KIND,
];

pub fn kind_of(id: &str) -> Option<&'static Kind> {
    KINDS.iter().copied().find(|k| k.id == id)
}

/// The settlement NPC's runtime state (everything any of the kinds keeps).
#[derive(Clone, Debug, Default)]
pub struct Npc {
    pub kind: Option<&'static Kind>,
    pub loaded: bool,
    pub variant: i32,
    pub home: Option<[i32; 3]>,
    /// `HomeRange`: one range day and night (set by a structure, or the kind's).
    pub fixed_range: Option<i32>,
    pub anger: Anger,
    pub struck_by: Vec<u32>,
    pub last_target: Option<u32>,
    pub flee_from: Option<([f64; 3], bool)>,
    /// Age at which a guard's special (breath, fireball, Drive) is ready again.
    pub special_ready: i64,
    /// A guard's next blow age.
    pub next_blow: i64,
    pub hobbit: hobbits::State,
    pub duergar: duergar::State,
    pub warden: elves::WardenState,
    /// The Duergar Factor has looked for his maps' destinations this load.
    pub maps_checked: bool,
}

pub static BRAINS: Brains<Npc> = Brains::new();

/// The saved custom data (Java `Variant`, `Home`/`HomeRange` live in the `home` attachment), the grudge and the
/// races' fields, with the first-join flag (structure folk arrive in chunk NBT).
pub static SAVED: AttachmentType<Compound> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "settlement_npc",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok(c.clone()),
    }),
    copy_on_death: false,
    sync: false,
};

pub fn int(c: &Compound, key: &str) -> i32 {
    match c.get(&key.into()) {
        Some(Tag::Int(v)) => *v,
        _ => 0,
    }
}

pub fn flag(c: &Compound, key: &str) -> bool {
    matches!(c.get(&key.into()), Some(Tag::Byte(1)))
}

pub fn is_npc(id: u32) -> bool {
    BRAINS.read(id, |n| n.kind.is_some())
}

pub fn race_of(id: u32) -> Option<Race> {
    BRAINS.read(id, |n| n.kind.map(|k| k.race))
}

pub fn kind_id(id: u32) -> Option<&'static str> {
    BRAINS.read(id, |n| n.kind.map(|k| k.id))
}

pub fn note_entity(id: u32, kind: &str, joined: bool) {
    let Some(k) = kind_of(kind) else {
        return;
    };
    if joined {
        BRAINS.with(id, |n| n.kind = Some(k));
    } else {
        BRAINS.forget(id);
    }
}

pub fn clear() {
    BRAINS.clear();
}

// ---- Goals ----

/// `FolkGoals`: swim, run from danger (and monsters, for folk who do), wander, look at players and kin. Fleeing
/// players Hostile with the faction is the part's [`FleePlayers`] goal.
pub fn folk_goals(
    escape: f64,
    flee_monsters: Option<(f32, f64)>,
    wander: f64,
    kin: Option<&str>,
) -> GoalList {
    let mut g = vec![
        (0, spec::swim()),
        (
            1,
            GoalSpec::Panic {
                speed: escape,
                water_range: None,
            },
        ),
    ];
    if let Some((distance, fast)) = flee_monsters {
        g.push((
            2,
            GoalSpec::AvoidEntity {
                what: MobFilter::Species(
                    super::dwarves::MONSTERS
                        .iter()
                        .map(|s| (*s).to_owned())
                        .collect(),
                ),
                max_dist: distance,
                walk: 0.9,
                sprint: fast,
            },
        ));
    }
    // TODO(horizon-api): `LongDoorInteractGoal` (3) and `GoToWalkTargetGoal` (4) have no goal spec; doors open
    // through the navigation.
    g.push((5, spec::wander_far(wander)));
    g.push((6, spec::look_at_player(6.0)));
    if let Some(kin) = kin {
        g.push((
            6,
            GoalSpec::LookAtPlayer {
                range: 6.0,
                probability: 0.02,
                only_horizontal: false,
                mobs: true,
                only: Some(kin.to_owned()),
            },
        ));
    }
    g.push((7, spec::look_around()));
    g
}

/// A guard's everyday goals: swim, wander, look round (the fighting goals are the part's).
pub fn guard_goals(wander: f64) -> GoalList {
    vec![
        (0, spec::swim()),
        (5, spec::wander_far(wander)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

/// `SettlementGuard.addTargetGoals`: whoever strikes it (the group joins in), players (only those it's angry at
/// are kept, in the tick) and `prey`.
pub fn guard_targets(prey: &[&str]) -> GoalList {
    vec![
        (1, spec::revenge(true)),
        (2, spec::target_players(true)),
        (3, spec::target_species(prey, 5, true, false)),
    ]
}

/// `instanceof Monster` but creepers (and dormant mimics, left out): the dwarves' list.
pub fn monsters() -> Vec<&'static str> {
    super::dwarves::MONSTERS.to_vec()
}

/// Runs from a player Hostile with the NPC's faction (`FleeEntityGoal`); the tick finds them.
pub struct FleePlayers {
    pub fast: f64,
    repath: i32,
}

impl FleePlayers {
    pub const fn new(fast: f64) -> Self {
        Self { fast, repath: 0 }
    }
}

impl Goal for FleePlayers {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
    }
    fn name(&self) -> &'static str {
        "SettlementFleePlayers"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        BRAINS.read(cx.mob().entity().id(), |n| n.flee_from.is_some())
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
        let me = cx.mob().entity();
        let Some((from, close)) = BRAINS.read(me.id(), |n| n.flee_from) else {
            return;
        };
        let Some(at) = me.position(cx.host()) else {
            return;
        };
        let (dx, dz) = (at[0] - from[0], at[2] - from[2]);
        let len = (dx * dx + dz * dz).sqrt().max(1.0e-3);
        let to = [at[0] + dx / len * 8.0, at[1], at[2] + dz / len * 8.0];
        if !cx.move_to(to, if close { self.fast } else { 0.9 }) {
            self.repath = 2;
        }
    }
}

/// The settlement NPCs' part: the goals of the kind, and [`tick`].
pub struct FolkPart(pub &'static Kind);

#[mod_api::horizon_part]
impl EntityPart for FolkPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        let k = self.0;
        match k.race {
            Race::Elf if k.is_guard() => goals.add_goal(1, elves::WardenAttack),
            Race::Duergar if k.id == duergar::ARBALESTER => {
                goals.add_goal(2, duergar::CrossbowGoal)
            }
            Race::Duergar | Race::Tiefling | Race::Dragonborn if k.is_guard() => {
                let mut swing = MeleeGoal::new(melee_name(k.race), 1.1, true);
                if k.race == Race::Duergar {
                    swing.reach = duergar::reach_of(k.id);
                }
                goals.add_goal(2, swing)
            }
            _ => {}
        }
        if !k.is_guard() && k.race != Race::Duergar {
            let fast = match k.race {
                Race::Elf | Race::Hobbit => 1.3,
                _ => 1.2,
            };
            goals.add_goal(2, FleePlayers::new(fast));
        }
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if c::is_alive(host, me) {
            tick(host, me, self.0);
        }
    }
}

fn melee_name(race: Race) -> &'static str {
    match race {
        Race::Duergar => "DuergarMelee",
        Race::Tiefling => "TieflingMelee",
        _ => "DragonbornMelee",
    }
}

/// Registers the part for `kind` (from a [`spec::MobSpec`]'s `register`).
pub fn register_part(_r: &mut dyn mod_api::Registrar, _kind: &'static Kind) {
    #[cfg(not(target_arch = "wasm32"))]
    _r.entity_part(_kind.id, FolkPart(_kind));
}

// ---- Joining (`initialize`, `readCustomDataFromNbt`) ----

pub fn item(host: &dyn mod_api::Host, id: &str) -> Option<ItemStack> {
    let key = host.item_key(&Identifier::parse(id).ok()?)?;
    Some(ItemStack::of(key))
}

pub fn equip(host: &mut dyn ServerHost, me: EntityRef, slot: EquipmentSlot, id: &str) {
    if let Some(stack) = item(host, id) {
        let _ = LivingRef::new(me).set_equipment(host, slot, Some(stack));
    }
}

pub fn pick<'a>(list: &[&'a str]) -> &'a str {
    list[c::rand_int(list.len() as i32) as usize]
}

/// `MobSpec::on_join` for every settlement kind: the first-join roll (variant, name, gear, role) once, then the
/// home, persistence and doors.
pub fn on_join(host: &mut dyn ServerHost, me: EntityRef, fresh: bool) {
    let Some(kind) = me.kind(host).and_then(|k| kind_of(&k.id(host))) else {
        return;
    };
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    let persistent = kind.race != Race::Duergar || !duergar::defer_home(host, me, fresh, &saved);
    if !flag(&saved, "Init") {
        saved.insert("Init".into(), Tag::Byte(1));
        let variant = c::rand_int(kind.race.variants());
        saved.insert("Variant".into(), Tag::Int(variant));
        let name = match kind.race {
            Race::Elf => elves::random_name(),
            Race::Hobbit => hobbits::random_name(),
            Race::Tiefling => tieflings::random_name(),
            Race::Gnome => format!("{} {}", pick(GNOME_NAMES), pick(GNOME_CLANS)),
            Race::Dragonborn => dragonborn::random_name(),
            Race::Duergar => duergar::random_name(),
        };
        let _ = me.set_custom_name(host, Some(Text::literal(name.clone())));
        match kind.race {
            Race::Elf => elves::initialize(host, me, kind, &name),
            Race::Hobbit => hobbits::initialize(host, me, &name),
            Race::Tiefling => tieflings::initialize(host, me, kind, &name),
            Race::Gnome => {
                let _ = me.set_custom_name(
                    host,
                    Some(Text::translate(
                        "entity.dndclasses.gnome_tinker.named",
                        vec![Text::literal(name)],
                    )),
                );
                let _ = me.add_tag(host, GNOME_ROLE_TAG);
                let tool = if c::rand_int(2) == 0 {
                    "minecraft:clock"
                } else if c::rand_int(2) == 0 {
                    "minecraft:compass"
                } else {
                    "minecraft:spyglass"
                };
                equip(host, me, EquipmentSlot::MainHand, tool);
            }
            Race::Dragonborn => dragonborn::initialize(host, me, kind, &name),
            Race::Duergar => duergar::initialize(host, me, kind, &name),
        }
        // TODO(horizon-api): no `setEquipmentDropChance`; the template's chances apply.
        let _ = SAVED.set(host, Holder::Entity(me.id()), saved.clone());
    }
    // `setHome(getBlockPos())` on first spawn, or the structure's `home {pos, range?}`.
    let mut home = placed::home(host, me);
    if home.pos.is_none() && persistent {
        home.pos = me.block_position(host);
        if let Some(p) = home.pos {
            placed::set_home(host, me, p, home.range);
        }
    }
    let fixed = home
        .range
        .or_else(|| (kind.day_range == kind.night_range).then_some(kind.day_range));
    if let Some(mob) = host.mob(me) {
        if persistent {
            mob.set_persistence_required(host);
        }
        mob.set_can_open_doors(host, true);
        mob.set_can_pass_doors(host, true);
    }
    hobbits::on_join(me, kind, &saved);
    duergar::on_join(host, me, kind, &saved);
    BRAINS.with(me.id(), |n| {
        n.kind = Some(kind);
        n.loaded = true;
        n.variant = int(&saved, "Variant");
        n.home = home.pos;
        n.fixed_range = fixed;
        n.anger = Anger::read(&saved);
    });
    update_range(host, me);
}

/// Writes the brain's saved fields back into the attachment.
pub fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    let n = BRAINS.get(me.id()).unwrap_or_default();
    saved.remove(&"AngryAt".into());
    n.anger.write(&mut saved);
    hobbits::write(&n, &mut saved);
    duergar::write(&n, &mut saved);
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

fn is_day(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    me.level(host)
        .and_then(|l| l.day_time(host))
        .is_none_or(crate::entities::kobolds::is_day)
}

/// `updateRange`: the home and today's range (`setPositionTarget`).
fn update_range(host: &mut dyn ServerHost, me: EntityRef) {
    let (home, fixed, kind) = BRAINS.read(me.id(), |n| (n.home, n.fixed_range, n.kind));
    let (Some(home), Some(kind)) = (home, kind) else {
        return;
    };
    let range = fixed.unwrap_or_else(|| {
        if is_day(host, me) {
            kind.day_range
        } else {
            kind.night_range
        }
    });
    placed::restrict(host, me, home, range);
}

/// `nearHome(entity, range)`: always, for an NPC without a home.
pub fn near_home(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef, range: i32) -> bool {
    let Some(h) = BRAINS.read(me.id(), |n| n.home) else {
        return true;
    };
    let p = e.block_position(host).unwrap_or(h);
    let d = [
        (p[0] - h[0]) as f64,
        (p[1] - h[1]) as f64,
        (p[2] - h[2]) as f64,
    ];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < (range as f64) * (range as f64)
}

/// A villager's pitch at the race's multiplier.
pub fn pitch(race: Race) -> f32 {
    (1.0 + (c::rand_f32() - c::rand_f32()) * 0.2) * race.pitch()
}

// ---- Damage ----

/// `isFriendlyFire`: a race's own folk don't hurt it (elves: only their arrows).
pub fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    if e.entity <= 0 || e.source.causing <= 0 {
        return;
    }
    let (victim, attacker) = (e.entity as u32, e.source.causing as u32);
    let (Some(a), Some(b)) = (race_of(victim), race_of(attacker)) else {
        return;
    };
    let projectile = e.source.direct > 0 && e.source.direct != e.source.causing;
    if a == b && (a != Race::Elf || projectile) {
        e.cancelled = true;
    }
}

pub fn on_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && is_npc(hit.victim) {
        BRAINS.with(hit.victim, |n| n.struck_by.push(hit.attacker));
        tieflings::on_hit(hit);
        duergar::on_hit(hit);
    }
}

/// `callGuards` / `defend`: every guard of `race` within [`DEFENCE_RANGE`] of `npc` turns on `player`.
pub fn call_guards(host: &mut dyn ServerHost, npc: EntityRef, race: Race, player: PlayerRef) {
    if race == Race::Gnome {
        // `GnomeTinkerEntity.defend`: the Clockwork Sentinels within range.
        crate::entities::sentinel::defend(host, npc, player);
        return;
    }
    let guards = race.guards();
    if guards.is_empty() {
        return;
    }
    let (min, max) = c::box_grown(host, npc, DEFENCE_RANGE);
    for g in c::living_in(host, npc, min, max) {
        let kind = g.kind(host).map(|k| k.id(host)).unwrap_or_default();
        if guards.contains(&kind.as_str()) && c::is_alive(host, g) {
            super::grudges::provoke_guard(host, g, &kind, player);
        }
    }
}

// ---- Guards: hostility (`SettlementGuard`, `GuardAnger`) ----

/// `shouldAngerAt`: a grudge, or Hostile with the race's faction (`SettlementGuard.attacksOnSight`).
pub fn should_anger_at(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) -> bool {
    if c::is_untouchable_player(host, player.entity()) {
        return false;
    }
    if BRAINS.read(me.id(), |n| n.anger.at(player.uuid())) {
        return true;
    }
    let Some(race) = race_of(me.id()) else {
        return false;
    };
    let peaceful = me
        .level(host)
        .and_then(|l| l.difficulty(host))
        .is_some_and(|d| d == "peaceful");
    !peaceful && tiers::attacks_on_sight(tiers::tier_with_id(host, player.uuid(), race.faction()))
}

/// `SettlementGuard.provoke`: turns on `player`, with the kind's shout if it wasn't angry at them already.
pub fn provoke(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) {
    let Some(kind) = BRAINS.read(me.id(), |n| n.kind) else {
        return;
    };
    if !kind.is_guard() {
        return;
    }
    let shout = !should_anger_at(host, me, player);
    let mut a = BRAINS.read(me.id(), |n| n.anger);
    anger::provoke(host, me, &mut a, player);
    BRAINS.with(me.id(), |n| n.anger = a);
    if shout {
        if kind.race == Race::Duergar {
            c::sound(
                host,
                me,
                "minecraft:entity.vindicator.celebrate",
                1.0,
                pitch(kind.race),
            );
        } else {
            c::sound(
                host,
                me,
                "minecraft:entity.villager.no",
                1.0,
                pitch(kind.race) * 0.8,
            );
        }
    }
    save(host, me);
}

/// `SettlementGrudges.forgive` for one guard: drops its grudge against `player`. True if it held one.
pub fn forgive(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) -> bool {
    let targeting = host
        .mob(me)
        .and_then(|m| m.target(host))
        .is_some_and(|t| t.entity().id() == player.entity().id());
    if !should_anger_at(host, me, player) && !targeting {
        return false;
    }
    let mut a = BRAINS.read(me.id(), |n| n.anger);
    anger::stop(host, me, &mut a);
    BRAINS.with(me.id(), |n| n.anger = a);
    save(host, me);
    true
}

pub fn set_target(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, target.map(LivingRef::new));
    }
}

pub fn target_of(host: &mut dyn ServerHost, me: EntityRef) -> Option<EntityRef> {
    host.mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t))
}

/// `mayTarget` (Java `setTarget` override): folk never fight; a guard fights a player who struck it or that it's
/// angry at, and anything but its own race near enough home to hunt.
fn may_target(
    host: &mut dyn ServerHost,
    me: EntityRef,
    kind: &Kind,
    t: EntityRef,
    fresh: bool,
) -> bool {
    if !kind.is_guard() || (kind.race == Race::Duergar && duergar::retreating(me.id())) {
        return false;
    }
    if let Some(player) = c::as_player(host, t) {
        return LivingRef::new(me)
            .last_attacker(host)
            .is_some_and(|a| a.id() == t.id())
            || should_anger_at(host, me, player);
    }
    if race_of(t.id()) == Some(kind.race) {
        return false;
    }
    // The prey's `nearHome(entity, HUNT_RANGE)`, checked when the target is picked.
    !fresh
        || LivingRef::new(me)
            .last_attacker(host)
            .is_some_and(|a| a.id() == t.id())
        || near_home(host, me, t, kind.hunt_range)
}

// ---- The tick (`mobTick`) ----

fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: &'static Kind) {
    if !BRAINS.read(me.id(), |n| n.loaded) {
        on_join(host, me, false);
    }
    let age = me.tick_count(host).unwrap_or(0) as i64;
    if age % RANGE_CHECK_TICKS == 0 {
        update_range(host, me);
    }

    // Struck by a player (not creative or spectator): the race's guards come.
    let struck = BRAINS.with(me.id(), |n| std::mem::take(&mut n.struck_by));
    for attacker in struck {
        if let Some(player) = host.entity(attacker).and_then(|a| c::as_player(host, a))
            && !player.is_creative(host).unwrap_or(false)
            && !player.is_spectator(host).unwrap_or(false)
        {
            call_guards(host, me, kind.race, player);
        }
    }

    if kind.is_guard() {
        let mut a = BRAINS.read(me.id(), |n| n.anger);
        let before = a;
        if anger::tick(host, me, &mut a) == AngerOutcome::Stopped {
            set_target(host, me, None);
        }
        BRAINS.with(me.id(), |n| n.anger = a);
        if a.angry_at != before.angry_at || (a.time == 0) != (before.time == 0) {
            save(host, me);
        }
    } else if age % 10 == 0 {
        flee_scan(host, me);
    }

    // `setTarget` refusals: dropped the tick after (no target-change hook).
    let target = target_of(host, me);
    let last = BRAINS.with(me.id(), |n| {
        std::mem::replace(&mut n.last_target, target.map(|t| t.id()))
    });
    if let Some(t) = target {
        let fresh = last != Some(t.id());
        if (fresh || age % 20 == 0) && !may_target(host, me, kind, t, fresh) {
            set_target(host, me, None);
            BRAINS.with(me.id(), |n| n.last_target = None);
        }
    }

    match kind.race {
        Race::Elf => elves::tick(host, me, kind),
        Race::Hobbit => hobbits::tick(host, me),
        Race::Tiefling => tieflings::tick(host, me, kind),
        Race::Dragonborn => dragonborn::tick(host, me, kind),
        Race::Duergar => duergar::tick(host, me, kind, age),
        Race::Gnome => {}
    }
    if super::merchant::is_merchant(kind.id) {
        super::merchant::tick(host, me, kind.id, age);
    }

    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        strike(host, me, kind, victim, Hand::Main);
    }
}

/// Players Hostile with the faction within 8 blocks: the nearest is run from.
fn flee_scan(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(race) = race_of(me.id()) else {
        return;
    };
    let p = c::pos(host, me);
    let mut best: Option<([f64; 3], f64)> = None;
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        let pe = player.entity();
        if !c::is_alive(host, pe) || c::is_untouchable_player(host, pe) {
            continue;
        }
        let at = c::pos(host, pe);
        let d = c::dist_sq(at, p);
        if d > PLAYER_FLEE_DISTANCE * PLAYER_FLEE_DISTANCE || best.is_some_and(|(_, b)| b <= d) {
            continue;
        }
        if tiers::flees_from(tiers::tier_with_id(host, player.uuid(), race.faction())) {
            best = Some((at, d));
        }
    }
    BRAINS.with(me.id(), |n| {
        n.flee_from = best.map(|(at, d)| (at, d < 49.0))
    });
}

/// A guard's blow: the attack damage attribute, the weapon's modifier and Enlarge.
pub fn strike(
    host: &mut dyn ServerHost,
    me: EntityRef,
    kind: &Kind,
    victim: EntityRef,
    hand: Hand,
) {
    let weapon = mainhand_id(host, me);
    let mut damage = kind.attack + weapon_bonus(&weapon);
    if kind.race == Race::Duergar && duergar::enlarged(me.id()) {
        damage += duergar::ENLARGE_DAMAGE;
    }
    // TODO(horizon-api): the Strength effect (the Taskmaster's Drive) isn't added: no effect read in the blow.
    LivingRef::new(me).swing(host, hand, false);
    let _ = victim.hurt(host, "minecraft:mob_attack", damage, Some(me), Some(me));
}

pub fn mainhand_id(host: &mut dyn ServerHost, me: EntityRef) -> String {
    LivingRef::new(me)
        .equipment(host, EquipmentSlot::MainHand)
        .map(|s| crate::items::stack::item_id(host, &s))
        .unwrap_or_default()
}

/// The main-hand item's attack damage modifier.
pub fn weapon_bonus(item: &str) -> f32 {
    match item {
        "minecraft:iron_sword" => 5.0,
        "minecraft:golden_sword" | "minecraft:wooden_sword" => 3.0,
        "minecraft:iron_pickaxe" => 3.0,
        "minecraft:trident" => 8.0,
        other => super::orcs::weapon_bonus(other),
    }
}

// ---- The Gnome Tinker (Java `GnomeTinkerEntity`) ----

pub const GNOME_TINKER: &str = "dndclasses:gnome_tinker";
pub const GNOME_ROLE_TAG: &str = "dndclasses.role.gnome_tinker";
const GNOME_NAMES: &[&str] = &[
    "Alston",
    "Boddynock",
    "Brocc",
    "Burgell",
    "Dimble",
    "Eldon",
    "Erky",
    "Fonkin",
    "Frug",
    "Gerbo",
    "Gimble",
    "Glim",
    "Jebeddo",
    "Kellen",
    "Namfoodle",
    "Orryn",
    "Roondar",
    "Seebo",
    "Sindri",
    "Warryn",
    "Wrenn",
    "Zook",
    "Bimpnottin",
    "Breena",
    "Caramip",
    "Carlin",
    "Donella",
    "Duvamil",
    "Ella",
    "Ellyjobell",
    "Ellywick",
    "Lilli",
    "Loopmottin",
    "Lorilla",
    "Mardnab",
    "Nissa",
    "Nyx",
    "Oda",
    "Orla",
    "Roywyn",
    "Shamil",
    "Tana",
    "Waywocket",
    "Zanna",
];
const GNOME_CLANS: &[&str] = &[
    "Beren",
    "Daergel",
    "Folkor",
    "Garrick",
    "Nackle",
    "Murnig",
    "Ningel",
    "Raulnor",
    "Scheppen",
    "Timbers",
    "Turen",
    "Cogwhistle",
    "Sprocketson",
    "Gearloose",
];

pub static GNOME_KIND: Kind = Kind {
    id: GNOME_TINKER,
    race: Race::Gnome,
    day_range: 8,
    night_range: 8,
    hunt_range: 0,
    attack: 0.0,
};

pub static GNOME_SPEC: spec::MobSpec = spec::MobSpec {
    id: GNOME_TINKER,
    attributes: &[
        ("minecraft:max_health", 18.0),
        ("minecraft:movement_speed", 0.27),
        ("minecraft:follow_range", 16.0),
    ],
    xp: 5,
    goals: || folk_goals(1.3, Some((8.0, 1.25)), 0.5, None),
    targets: Vec::new,
    keep: &["SettlementFleePlayers"],
    on_join: Some(on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(clear),
    register: Some(|r| register_part(r, &GNOME_KIND)),
    on_hit: Some(on_hit),
    on_incoming: Some(on_incoming),
    ..spec::MobSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_unique_and_found() {
        for k in KINDS {
            assert_eq!(kind_of(k.id).map(|f| f.id), Some(k.id));
            assert!(k.day_range > 0 && k.night_range > 0);
        }
        assert!(kind_of("dndclasses:mountain_dwarf").is_none());
    }

    #[test]
    fn blows() {
        assert_eq!(weapon_bonus("minecraft:iron_axe"), 8.0);
        assert_eq!(weapon_bonus("minecraft:trident"), 8.0);
        assert_eq!(weapon_bonus("minecraft:lead"), 0.0);
    }

    #[test]
    fn voices() {
        assert!(Race::Hobbit.pitch() > Race::Elf.pitch() && Race::Duergar.pitch() < 1.0);
        assert_eq!(Race::Tiefling.variants(), 5);
    }
}
