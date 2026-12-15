//! The skill trees' actives, passives and subclass features (Java `Progression.Classes.*Skills`
//! and `SkillHelpers`), one file per class.
//!
//! The progression (unlocked nodes, the skill bar, mana costs, XP) belongs to the systems package;
//! it reaches the skills through [`activate`], [`after_activate`], [`mana_cost`] and [`kill_xp`].
//! The damage hooks get a level host that reads neither attachments nor items, so each player tick
//! writes a [`SkillSnap`] and nearby mobs' state goes into a [`MobInfo`] cache; side effects of a
//! hit (effects, fire, thorns, heals) are queued as [`Post`] work and done at the end of the tick.

pub mod alchemist;
pub mod artificer;
pub mod barbarian;
pub mod bard;
pub mod bloodhunter;
pub mod cleric;
pub mod druid;
pub mod fighter;
pub mod monk;
pub mod necromancer;
pub mod paladin;
pub mod ranger;
pub mod rogue;
pub mod warlock;
pub mod wizard;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

use mod_api::{
    AttributeOperation, EffectCategory, EntityRef, LevelRef, LivingRef, PlayerRef, ServerHost, Text,
};

use super::common::{self, Deferred};
use super::fx;
use crate::core::DndClass;

// ---- Node ids ----

/// The passives and subclasses of each class whose effects live here: the ids a player's
/// [`SkillSnap`] records when they own them.
pub fn owned_ids(class: DndClass) -> &'static [&'static str] {
    match class {
        DndClass::None => &[],
        DndClass::Barbarian => barbarian::IDS,
        DndClass::Bard => bard::IDS,
        DndClass::Cleric => cleric::IDS,
        DndClass::Druid => druid::IDS,
        DndClass::Fighter => fighter::IDS,
        DndClass::Monk => monk::IDS,
        DndClass::Paladin => paladin::IDS,
        DndClass::Ranger => ranger::IDS,
        DndClass::Rogue => rogue::IDS,
        DndClass::Wizard => wizard::IDS,
        DndClass::Necromancer => necromancer::IDS,
        DndClass::Warlock => warlock::IDS,
        DndClass::Artificer => artificer::IDS,
        DndClass::BloodHunter => bloodhunter::IDS,
        DndClass::Alchemist => alchemist::IDS,
    }
}

/// Java `progress.hasPassive(id) || progress.hasSubclass(id)`.
pub fn owns(host: &mut dyn ServerHost, player: u128, id: &str) -> bool {
    common::has_passive(host, player, id) || common::has_subclass(host, player, id)
}

// ---- Entry points for the progression ----

/// Java `ClassSkills.activate`: the active skill `id` (`"rogue.shadowstep"`). True if it went off and
/// its mana is spent; a skill with nothing to act on keeps the mana.
// TODO(merge): systems — the skill bar's activation calls this after checking the node is unlocked.
pub fn activate(host: &mut dyn ServerHost, player: u128, id: &str) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let class = id.split('.').next().unwrap_or_default();
    match class {
        "barbarian" => barbarian::activate(host, p, id),
        "bard" => bard::activate(host, p, id),
        "cleric" => cleric::activate(host, p, id),
        "druid" => druid::activate(host, p, id),
        "fighter" => fighter::activate(host, p, id),
        "monk" => monk::activate(host, p, id),
        "paladin" => paladin::activate(host, p, id),
        "ranger" => ranger::activate(host, p, id),
        "rogue" => rogue::activate(host, p, id),
        "wizard" => wizard::activate(host, p, id),
        "necromancer" => necromancer::activate(host, p, id),
        "warlock" => warlock::activate(host, p, id),
        "artificer" => artificer::activate(host, p, id),
        "bloodhunter" => bloodhunter::activate(host, p, id),
        "alchemist" => alchemist::activate(host, p, id),
        _ => false,
    }
}

/// Java `ClassSkills.afterActivate`: after any skill or special went off (Abjuration's Arcane Ward).
// TODO(merge): systems — call after a successful activation.
pub fn after_activate(host: &mut dyn ServerHost, player: u128) {
    if common::class_of(host, player) == DndClass::Wizard {
        wizard::after_activate(host, player);
    }
}

/// Java `ClassSkills.manaCost`: a node's cost for this player (Profane Soul's cheaper Curse of Binding).
// TODO(merge): systems — the skill bar reads costs through this.
pub fn mana_cost(host: &mut dyn ServerHost, player: u128, id: &str, base: i32) -> i32 {
    if id == bloodhunter::CURSE_OF_BINDING
        && common::has_subclass(host, player, bloodhunter::PROFANE_SOUL)
    {
        return bloodhunter::RITE_FOCUS_BINDING_MANA;
    }
    base
}

// ---- Shared state: time, randomness ----

fn now() -> u64 {
    super::server_tick_count()
}

/// A small generator for the damage hooks' chances (Tipsy Sway, Deflect Missiles), which can't
/// reach the player's random.
pub fn chance(p: f32) -> bool {
    static SEED: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let mut x = SEED.load(Ordering::Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    SEED.store(x, Ordering::Relaxed);
    ((x >> 40) as f32 / (1u64 << 24) as f32) < p
}

/// A random index below `n`, from the same generator.
pub fn pick(n: usize) -> usize {
    static SEED: AtomicU64 = AtomicU64::new(0x2545_F491_4F6C_DD1D);
    let mut x = SEED.load(Ordering::Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    SEED.store(x, Ordering::Relaxed);
    if n == 0 { 0 } else { (x % n as u64) as usize }
}

/// A random number in `0..1`.
pub fn unit() -> f64 {
    pick(1 << 24) as f64 / (1u64 << 24) as f64
}

// ---- Cooldowns (Java `SkillHelpers.Cooldowns`) ----

/// A named per-player timer in server ticks.
#[derive(Clone, Copy, Debug)]
pub struct Cooldowns(pub &'static str);

fn cooldowns() -> &'static Mutex<HashMap<(&'static str, u128), u64>> {
    static C: OnceLock<Mutex<HashMap<(&'static str, u128), u64>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

impl Cooldowns {
    pub fn start(self, player: u128, ticks: i32) {
        if let Ok(mut c) = cooldowns().lock() {
            c.insert((self.0, player), now() + ticks.max(0) as u64);
        }
    }
    /// Running (and not yet over).
    pub fn active(self, player: u128) -> bool {
        let t = now();
        cooldowns()
            .lock()
            .is_ok_and(|c| c.get(&(self.0, player)).is_some_and(|end| t < *end))
    }
    pub fn ready(self, player: u128) -> bool {
        !self.active(player)
    }
    /// Ends the timer; whether it was running.
    pub fn take(self, player: u128) -> bool {
        let running = self.active(player);
        if let Ok(mut c) = cooldowns().lock() {
            c.remove(&(self.0, player));
        }
        running
    }
    /// Started and now over (removes it, so it reports once).
    pub fn finished(self, player: u128) -> bool {
        let t = now();
        let Ok(mut c) = cooldowns().lock() else {
            return false;
        };
        match c.get(&(self.0, player)) {
            Some(end) if t >= *end => {
                c.remove(&(self.0, player));
                true
            }
            _ => false,
        }
    }
    pub fn remove(self, player: u128) -> bool {
        cooldowns()
            .lock()
            .is_ok_and(|mut c| c.remove(&(self.0, player)).is_some())
    }
}

// ---- Per-player state for the damage hooks ----

/// What the damage hooks need to know about a player's skills, written every player tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillSnap {
    pub uuid: u128,
    /// The player's network id.
    pub entity: i32,
    pub class: DndClass,
    /// The [`owned_ids`] the player owns.
    pub owned: Vec<&'static str>,
    pub health: f32,
    pub max_health: f32,
    /// Sneaking or invisible (Backstab).
    pub stealthy: bool,
    /// In the Nether or the End (Planar Warrior).
    pub planar: bool,
    /// Nothing on the chest (Tipsy Sway).
    pub chest_empty: bool,
    /// A wizard staff in the main hand (Java `ExtendedSwordItem`).
    pub staff: bool,
    /// A sword in the main hand.
    pub sword: bool,
    /// An empty hand or a monk staff (a monk strike).
    pub monk_weapon: bool,
    /// Has Danger Sense.
    pub danger_sense: bool,
    /// Druid in a Wild Shape form.
    pub transformed: bool,
    /// Night by the player's level clock.
    pub night: bool,
    /// A paladin with Aura of Protection stands within 8 blocks.
    pub protected_by_aura: bool,
}

impl SkillSnap {
    pub fn entity_id(&self) -> i32 {
        self.entity
    }
    pub fn owns(&self, id: &str) -> bool {
        self.owned.contains(&id)
    }
}

fn snaps() -> &'static RwLock<HashMap<u32, SkillSnap>> {
    static S: OnceLock<RwLock<HashMap<u32, SkillSnap>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

pub fn snap(entity_id: i32) -> Option<SkillSnap> {
    let id = u32::try_from(entity_id).ok()?;
    snaps().read().ok()?.get(&id).cloned()
}

/// Aura of Protection cover, by player network id (written once a second).
pub fn set_protected(marks: &[(u32, bool)]) {
    if let Ok(mut s) = snaps().write() {
        for (id, covered) in marks {
            if let Some(snap) = s.get_mut(id) {
                snap.protected_by_aura = *covered;
            }
        }
    }
}

fn snap_by_uuid(uuid: u128) -> Option<SkillSnap> {
    snaps()
        .read()
        .ok()?
        .values()
        .find(|s| s.uuid == uuid)
        .cloned()
}

// ---- Mob state for the damage hooks ----

/// What a dealt-damage rule reads about the target, or a taken-damage rule about the attacker.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MobInfo {
    pub undead: bool,
    pub monster: bool,
    /// A `MobEntity` (has a target).
    pub mob: bool,
    pub glowing: bool,
    pub on_fire: bool,
    /// Has `dndclasses:freeze`.
    pub frozen: bool,
    pub health: f32,
    pub max_health: f32,
    /// The UUID of the mob's target.
    pub target: Option<u128>,
}

fn mob_infos() -> &'static RwLock<HashMap<u32, MobInfo>> {
    static M: OnceLock<RwLock<HashMap<u32, MobInfo>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Entity types in `minecraft:undead`, and the hostile ones, read from the registry once.
/// Undead and hostile entity type ids.
type KindSets = RwLock<Option<(HashSet<String>, HashSet<String>)>>;

fn kind_sets() -> &'static KindSets {
    static K: OnceLock<KindSets> = OnceLock::new();
    K.get_or_init(|| RwLock::new(None))
}

fn load_kinds(host: &mut dyn ServerHost) {
    if kind_sets().read().map(|k| k.is_some()).unwrap_or(true) {
        return;
    }
    let Some(entries) = host.registry_entries("minecraft:entity_type") else {
        return;
    };
    let mut undead = HashSet::new();
    let mut hostile = HashSet::new();
    for id in entries {
        let name = id.to_string();
        if host.entity_type_in_tag(&name, "minecraft:undead") {
            undead.insert(name.clone());
        }
        if host.entity_type_is_enemy(&name) {
            hostile.insert(name);
        }
    }
    if let Ok(mut k) = kind_sets().write() {
        *k = Some((undead, hostile));
    }
}

/// Java `getGroup() == UNDEAD` for an entity type id.
pub fn kind_is_undead(kind: &str) -> bool {
    kind_sets()
        .read()
        .ok()
        .and_then(|k| k.as_ref().map(|(u, _)| u.contains(kind)))
        .unwrap_or(false)
}

/// Java `instanceof Monster` for an entity type id.
pub fn kind_is_monster(kind: &str) -> bool {
    kind_sets()
        .read()
        .ok()
        .and_then(|k| k.as_ref().map(|(_, h)| h.contains(kind)))
        .unwrap_or(false)
}

fn read_mob(host: &mut dyn ServerHost, living: LivingRef) -> MobInfo {
    let e = living.entity();
    let mob = host.mob(e);
    let target = mob
        .and_then(|m| m.target(host))
        .and_then(|t| t.entity().known_uuid(host));
    MobInfo {
        undead: common::is_undead(host, e),
        monster: common::is_monster(host, e),
        mob: mob.is_some(),
        glowing: common::has_effect(host, living, "minecraft:glowing"),
        on_fire: e.is_on_fire(host).unwrap_or(false),
        frozen: common::has_effect(host, living, FREEZE),
        health: living.health(host).unwrap_or(0.0),
        max_health: living.max_health(host).unwrap_or(0.0),
        target,
    }
}

/// Re-reads one mob (a melee swing, just before its damage).
pub fn refresh_mob(host: &mut dyn ServerHost, living: LivingRef) {
    let info = read_mob(host, living);
    if let Ok(mut m) = mob_infos().write() {
        m.insert(living.entity().id(), info);
    }
}

fn refresh_mobs_near(host: &mut dyn ServerHost, players: &[PlayerRef]) {
    let mut fresh = HashMap::new();
    for p in players {
        let e = p.entity();
        let Some(pos) = e.position(host) else {
            continue;
        };
        for l in common::living_within(host, e, pos, MOB_CACHE_RADIUS) {
            let id = l.entity().id();
            if fresh.contains_key(&id) || l.entity() == e {
                continue;
            }
            let info = read_mob(host, l);
            fresh.insert(id, info);
        }
    }
    if let Ok(mut m) = mob_infos().write() {
        *m = fresh;
    }
}

/// How far from a player mobs' state is cached, and how often.
pub const MOB_CACHE_RADIUS: f64 = 32.0;
pub const MOB_CACHE_INTERVAL: u64 = 10;

fn mob_info(entity_id: i32, kind: &str) -> MobInfo {
    let mut info = u32::try_from(entity_id)
        .ok()
        .and_then(|id| mob_infos().read().ok()?.get(&id).cloned())
        .unwrap_or_default();
    if !kind.is_empty() {
        info.undead = kind_is_undead(kind);
        info.monster = kind_is_monster(kind);
    }
    info
}

// ---- Work a hit leaves for the end of the tick ----

/// Side effects the damage hooks queue (their host can't change entities).
#[derive(Clone, Debug, PartialEq)]
pub enum Post {
    /// An effect on an entity, from a player (`addStatusEffect(effect, player)`).
    Effect {
        target: u32,
        effect: &'static str,
        ticks: i32,
        amplifier: i32,
        ambient: bool,
        visible: bool,
    },
    /// Sets an entity on fire for at least this many ticks (`setOnFireFor`).
    Fire { target: u32, ticks: i32 },
    /// Damage to an entity from a player (thorns, Riposte).
    Hurt {
        target: u32,
        damage_type: &'static str,
        amount: f32,
        by: u128,
    },
    /// Particles at an entity's middle.
    Particles {
        target: u32,
        id: &'static str,
        count: i32,
        spread: f64,
        speed: f64,
    },
    /// A sound at an entity.
    Sound {
        target: u32,
        sound: &'static str,
        volume: f32,
        pitch: f32,
    },
    /// Mana for a player (Combat Superiority).
    Mana { player: u128 },
    /// An action-bar line for a player.
    Message { player: u128, text: Box<Text> },
}

fn posts() -> &'static Mutex<Vec<Post>> {
    static P: OnceLock<Mutex<Vec<Post>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

pub fn post(work: Post) {
    if let Ok(mut p) = posts().lock() {
        p.push(work);
    }
}

/// A heal for a player, on their next tick.
pub fn heal_later(player: u128, amount: f32) {
    if amount > 0.0 {
        common::defer(player, Deferred::Heal(amount));
    }
}

fn run_posts(host: &mut dyn ServerHost) {
    let work: Vec<Post> = posts()
        .lock()
        .map(|mut p| std::mem::take(&mut *p))
        .unwrap_or_default();
    for w in work {
        match w {
            Post::Effect {
                target,
                effect,
                ticks,
                amplifier,
                ambient,
                visible,
            } => {
                if let Some(l) = host.entity(target).and_then(|e| host.living(e))
                    && common::is_alive(host, l)
                {
                    common::add_effect_flags(
                        host, l, effect, ticks, amplifier, ambient, visible, true,
                    );
                }
            }
            Post::Fire { target, ticks } => {
                if let Some(e) = host.entity(target) {
                    set_on_fire(host, e, ticks);
                }
            }
            Post::Hurt {
                target,
                damage_type,
                amount,
                by,
            } => {
                let by = host.player(by).map(|p| p.entity());
                if let Some(e) = host.entity(target) {
                    e.hurt(host, damage_type, amount, by, by);
                }
            }
            Post::Particles {
                target,
                id,
                count,
                spread,
                speed,
            } => {
                if let Some(e) = host.entity(target)
                    && let Some(pos) = e.position(host)
                {
                    let h = e.dimensions(host).map(|d| d[1]).unwrap_or(1.0);
                    fx::particles_at(
                        host,
                        e,
                        id,
                        [pos[0], pos[1] + h / 2.0, pos[2]],
                        count,
                        [spread; 3],
                        speed,
                    );
                }
            }
            Post::Sound {
                target,
                sound,
                volume,
                pitch,
            } => {
                if let Some(e) = host.entity(target) {
                    fx::sound_pitched(host, e, sound, volume, pitch);
                }
            }
            Post::Mana { player } => {
                if !crate::core::mana::has_full(host, player) {
                    crate::core::mana::regenerate(host, player);
                }
            }
            Post::Message { player, text } => {
                if let Some(p) = host.player(player) {
                    common::action_bar(host, p, *text);
                }
            }
        }
    }
}

// ---- Helpers the skills share (Java `SkillHelpers`) ----

/// `dndclasses:freeze`, the mod's freeze effect (items package registers it).
pub const FREEZE: &str = "dndclasses:freeze";

/// Living entities in the player's bounding box grown by `radius` (`getEntitiesByClass(...,
/// getBoundingBox().expand(radius), ...)`), the player excluded.
pub fn living_around(host: &mut dyn ServerHost, p: PlayerRef, radius: f64) -> Vec<LivingRef> {
    let e = p.entity();
    let Some([min, max]) = e.bounding_box(host) else {
        return Vec::new();
    };
    let min = [min[0] - radius, min[1] - radius, min[2] - radius];
    let max = [max[0] + radius, max[1] + radius, max[2] + radius];
    common::living_in_box(host, e, min, max)
        .into_iter()
        .filter(|l| l.entity() != e && common::is_alive(host, *l))
        .collect()
}

/// `hostilesNear`: alive hostile mobs.
pub fn hostiles_near(host: &mut dyn ServerHost, p: PlayerRef, radius: f64) -> Vec<LivingRef> {
    living_around(host, p, radius)
        .into_iter()
        .filter(|l| common::is_monster(host, l.entity()))
        .collect()
}

/// `enemiesNear`: anything alive but players and the player's own pets.
pub fn enemies_near(host: &mut dyn ServerHost, p: PlayerRef, radius: f64) -> Vec<LivingRef> {
    let owner = p.uuid();
    living_around(host, p, radius)
        .into_iter()
        .filter(|l| !common::is_player(host, l.entity()) && l.owner(host) != Some(owner))
        .collect()
}

/// `alliesNear`: players (the caster included) and the player's own pets.
pub fn allies_near(host: &mut dyn ServerHost, p: PlayerRef, radius: f64) -> Vec<LivingRef> {
    let owner = p.uuid();
    let mut allies: Vec<LivingRef> = living_around(host, p, radius)
        .into_iter()
        .filter(|l| common::is_player(host, l.entity()) || l.owner(host) == Some(owner))
        .collect();
    if let Some(me) = host.living(p.entity()) {
        allies.insert(0, me);
    }
    allies
}

/// Players within `radius`, the caster included, not spectators (Paladin `playersNear`).
pub fn players_near(host: &mut dyn ServerHost, p: PlayerRef, radius: f64) -> Vec<PlayerRef> {
    let mut out = vec![p];
    for l in living_around(host, p, radius) {
        if let Some(uuid) = common::player_uuid_of(host, l.entity())
            && let Some(other) = host.player(uuid)
            && !other.is_spectator(host).unwrap_or(false)
        {
            out.push(other);
        }
    }
    out
}

/// `effects(player, sound, particle, count)`: a sound at the player and particles around them.
pub fn effects(host: &mut dyn ServerHost, p: PlayerRef, sound: &str, particle: &str, count: i32) {
    let e = p.entity();
    fx::sound(host, e, sound);
    if let Some(pos) = e.position(host) {
        fx::particles_at(
            host,
            e,
            particle,
            [pos[0], pos[1] + 1.0, pos[2]],
            count,
            [1.0, 0.6, 1.0],
            0.05,
        );
    }
}

/// `lookTarget`: the first living thing in view within `range`, not a player or the player's pet.
pub fn look_target(host: &mut dyn ServerHost, p: PlayerRef, range: f64) -> Option<LivingRef> {
    let owner = p.uuid();
    common::looked_at(host, p, range, &move |h, l| {
        !common::is_player(h, l.entity()) && l.owner(h) != Some(owner)
    })
}

/// An effect on `target` from the player.
pub fn give(host: &mut dyn ServerHost, target: LivingRef, effect: &str, ticks: i32, amp: i32) {
    common::add_effect(host, target, effect, ticks, amp);
}

/// `setOnFireFor`: at least `ticks` of fire.
pub fn set_on_fire(host: &mut dyn ServerHost, e: EntityRef, ticks: i32) {
    let current = e.fire_ticks(host).unwrap_or(0);
    if current < ticks {
        e.set_remaining_fire_ticks(host, ticks);
    }
}

/// `LivingEntity.takeKnockback(strength, x, z)` pushing `target` away from `from`, with `lift` up.
// TODO(horizon-api): no `takeKnockback`; a push away of the same strength stands in.
pub fn knock_away(
    host: &mut dyn ServerHost,
    from: [f64; 3],
    target: EntityRef,
    strength: f64,
    lift: f64,
) {
    let Some(pos) = target.position(host) else {
        return;
    };
    let (dx, dz) = (pos[0] - from[0], pos[2] - from[2]);
    let len = (dx * dx + dz * dz).sqrt();
    let (nx, nz) = if len > 1.0e-4 {
        (dx / len, dz / len)
    } else {
        (0.0, 0.0)
    };
    target.push(host, [nx * strength, lift, nz * strength]);
}

/// Removes every harmful effect.
pub fn remove_harmful(host: &mut dyn ServerHost, living: LivingRef) {
    let harmful: Vec<_> = living
        .effects(host)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.id.category(host) == Some(EffectCategory::Harmful))
        .map(|e| e.id)
        .collect();
    for key in harmful {
        living.remove_effect(host, key);
    }
}

/// Particles from `from` to `to`, three a block.
pub fn beam(host: &mut dyn ServerHost, around: EntityRef, id: &str, from: [f64; 3], to: [f64; 3]) {
    let step = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let len = (step[0] * step[0] + step[1] * step[1] + step[2] * step[2]).sqrt();
    let points = (len * 3.0) as i32;
    for i in 1..=points {
        let t = f64::from(i) / f64::from(points);
        fx::particles_at(
            host,
            around,
            id,
            [
                from[0] + step[0] * t,
                from[1] + step[1] * t,
                from[2] + step[2] * t,
            ],
            1,
            [0.02; 3],
            0.0,
        );
    }
}

/// The middle of an entity's bounding box.
pub fn center_of(host: &dyn mod_api::Host, e: EntityRef) -> Option<[f64; 3]> {
    let [min, max] = e.bounding_box(host)?;
    Some([
        (min[0] + max[0]) / 2.0,
        (min[1] + max[1]) / 2.0,
        (min[2] + max[2]) / 2.0,
    ])
}

/// `player.raycast(range, 0, false)`: where the player's view meets a block, or the end of the ray.
pub fn view_hit(host: &dyn mod_api::Host, p: PlayerRef, range: f64) -> Option<(bool, [f64; 3])> {
    let hit = p.entity().pick(host, range)?;
    Some((!hit.miss, hit.location))
}

// ---- Blocks and tools ----

/// The block id of a state (`minecraft:iron_ore`), without its properties.
pub fn block_id(host: &dyn mod_api::Host, state: mod_api::BlockState) -> Option<String> {
    let s = host.block_state_string(state)?;
    Some(s.split('[').next().unwrap_or_default().to_owned())
}

/// Whether the state's block is in the block tag `tag`.
pub fn block_in_tag(host: &dyn mod_api::Host, state: mod_api::BlockState, tag: &str) -> bool {
    block_id(host, state)
        .and_then(|id| host.block_key(&id))
        .and_then(|key| host.block_in_tag(key, tag))
        .unwrap_or(false)
}

/// A stack's enchantment level, from its `minecraft:enchantments` component.
pub fn enchantment_level(stack: &mod_api::ItemStack, enchantment: &str) -> i32 {
    use mod_api::Tag;
    let Some(nbt) = stack.components().map(|c| c.as_nbt()) else {
        return 0;
    };
    let Some(Tag::Compound(enchants)) = nbt.get(&"minecraft:enchantments".into()) else {
        return 0;
    };
    // `{levels: {id: n}}` before 1.21.5, `{id: n}` after.
    let levels = match enchants.get(&"levels".into()) {
        Some(Tag::Compound(levels)) => levels,
        _ => enchants,
    };
    match levels.get(&enchantment.into()) {
        Some(Tag::Int(n)) => *n,
        Some(Tag::Byte(n)) => i32::from(*n),
        Some(Tag::Short(n)) => i32::from(*n),
        _ => 0,
    }
}

/// The player's harvest of the block at `pos` dropped once more (Prospector, Philosopher's Touch):
/// only with the right tool and no Silk Touch.
pub fn extra_drops(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    pos: [i32; 3],
    state: mod_api::BlockState,
    particle: &str,
) {
    if p.is_creative(host).unwrap_or(false)
        || !p.has_correct_tool_for_drops(host, state).unwrap_or(false)
    {
        return;
    }
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    let tool = common::main_hand(host, living);
    if tool
        .as_ref()
        .is_some_and(|t| enchantment_level(t, "minecraft:silk_touch") > 0)
    {
        return;
    }
    let Some(level) = p.level(host) else {
        return;
    };
    let drops = level
        .block_drops(host, pos, tool.as_ref(), Some(p.entity()))
        .ok()
        .flatten()
        .unwrap_or_default();
    for stack in drops {
        let _ = level.pop_resource(host, pos, stack);
    }
    let at = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ];
    fx::particles_in(host, level, particle, at, 8, [0.3; 3], 0.02);
}

// ---- Summons with a lifetime (Java `spawnSummon`) ----

struct Timed {
    entity: EntityRef,
    expires: u64,
}

fn timed() -> &'static Mutex<Vec<Timed>> {
    static T: OnceLock<Mutex<Vec<Timed>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// Discards `entity` with a puff of smoke after `ticks`.
pub fn expire_after(entity: EntityRef, ticks: i32) {
    if let Ok(mut t) = timed().lock() {
        t.push(Timed {
            entity,
            expires: now() + ticks.max(0) as u64,
        });
    }
}

fn tick_timed(host: &mut dyn ServerHost, tick: u64) {
    let due: Vec<EntityRef> = timed()
        .lock()
        .map(|mut t| {
            let (gone, keep): (Vec<_>, Vec<_>) = t.drain(..).partition(|s| s.expires <= tick);
            *t = keep;
            gone.into_iter().map(|s| s.entity).collect()
        })
        .unwrap_or_default();
    for e in due {
        if let Some(pos) = e.position(host) {
            fx::particles_at(
                host,
                e,
                "minecraft:poof",
                [pos[0], pos[1] + 0.5, pos[2]],
                8,
                [0.3; 3],
                0.02,
            );
            e.discard(host);
        }
    }
}

// ---- Timed areas (Java `SkillHelpers.TimedArea`) ----

/// What an area does each tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AreaKind {
    WitherCloud,
    RainOfArrows,
    Hellgate,
    MeteorSwarm,
}

#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub kind: AreaKind,
    pub owner: u128,
    pub level: LevelRef,
    pub center: [f64; 3],
    pub start: u64,
    pub end: u64,
    /// The area stops when its owner leaves.
    pub ends_with_owner: bool,
}

impl Area {
    pub fn age(&self, now: u64) -> u64 {
        now - self.start
    }
}

fn areas() -> &'static Mutex<Vec<Area>> {
    static A: OnceLock<Mutex<Vec<Area>>> = OnceLock::new();
    A.get_or_init(Default::default)
}

/// `startArea`.
pub fn start_area(
    kind: AreaKind,
    owner: u128,
    level: LevelRef,
    center: [f64; 3],
    ticks: i32,
    ends_with_owner: bool,
) {
    let start = now();
    if let Ok(mut a) = areas().lock() {
        a.push(Area {
            kind,
            owner,
            level,
            center,
            start,
            end: start + ticks.max(0) as u64,
            ends_with_owner,
        });
    }
}

fn tick_areas(host: &mut dyn ServerHost, tick: u64) {
    let live: Vec<Area> = {
        let Ok(mut a) = areas().lock() else {
            return;
        };
        if a.is_empty() {
            return;
        }
        a.retain(|area| tick < area.end);
        a.clone()
    };
    let mut ended = Vec::new();
    for (i, area) in live.iter().enumerate() {
        if area.ends_with_owner && host.player(area.owner).is_none() {
            ended.push(i);
            continue;
        }
        match area.kind {
            AreaKind::WitherCloud => necromancer::wither_cloud(host, area, tick),
            AreaKind::RainOfArrows => ranger::rain(host, area, tick),
            AreaKind::Hellgate => warlock::hellgate(host, area, tick),
            AreaKind::MeteorSwarm => wizard::meteor_swarm(host, area, tick),
        }
    }
    if !ended.is_empty()
        && let Ok(mut a) = areas().lock()
    {
        let gone: Vec<(u128, u64)> = ended
            .iter()
            .map(|i| (live[*i].owner, live[*i].start))
            .collect();
        a.retain(|area| !gone.contains(&(area.owner, area.start)));
    }
}

/// Living entities in the box around `center` (`new Box(c, c).expand(r, h, r)`).
pub fn living_in_area(
    host: &mut dyn ServerHost,
    level: LevelRef,
    center: [f64; 3],
    radius: f64,
    height: f64,
) -> Vec<LivingRef> {
    let min = [center[0] - radius, center[1] - height, center[2] - radius];
    let max = [center[0] + radius, center[1] + height, center[2] + radius];
    level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| host.living(e))
        .filter(|l| common::is_alive(host, *l))
        .collect()
}

// ---- Attribute bonuses (Java `ClassSkills.attributeBonuses`) ----

/// `(skill, attribute, amount, operation)`: a modifier a passive or subclass keeps on the player.
pub const ATTRIBUTE_BONUSES: &[(&str, &str, f64, AttributeOperation)] = &[
    (
        "barbarian.thick_skin",
        "minecraft:armor",
        4.0,
        AttributeOperation::AddValue,
    ),
    (
        "barbarian.unstoppable",
        "minecraft:knockback_resistance",
        0.5,
        AttributeOperation::AddValue,
    ),
    (
        "bard.jack_of_all_trades",
        "minecraft:max_health",
        2.0,
        AttributeOperation::AddValue,
    ),
    (
        "fighter.brawler",
        "minecraft:attack_damage",
        2.0,
        AttributeOperation::AddValue,
    ),
    (
        "fighter.defensive_style",
        "minecraft:armor",
        2.0,
        AttributeOperation::AddValue,
    ),
    (
        "fighter.defensive_style",
        "minecraft:armor_toughness",
        2.0,
        AttributeOperation::AddValue,
    ),
    (
        "necromancer.bone_armor",
        "minecraft:armor",
        3.0,
        AttributeOperation::AddValue,
    ),
    (
        "ranger.natural_explorer",
        "minecraft:movement_speed",
        0.1,
        AttributeOperation::AddMultipliedBase,
    ),
    (
        "rogue.fleet",
        "minecraft:movement_speed",
        0.15,
        AttributeOperation::AddMultipliedBase,
    ),
    (
        "wizard.mage_armor",
        "minecraft:armor",
        4.0,
        AttributeOperation::AddValue,
    ),
    (
        "wizard.fortitude",
        "minecraft:max_health",
        4.0,
        AttributeOperation::AddValue,
    ),
    (
        "artificer.reinforced_plating",
        "minecraft:armor_toughness",
        3.0,
        AttributeOperation::AddValue,
    ),
    (
        "artificer.overclock",
        "minecraft:attack_speed",
        0.1,
        AttributeOperation::AddMultipliedTotal,
    ),
];

fn apply_attribute_bonuses(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    let uuid = p.uuid();
    for (skill, attribute, amount, op) in ATTRIBUTE_BONUSES {
        let wanted = owns(host, uuid, skill);
        common::keep_modifier(host, living, attribute, skill, *amount, *op, wanted);
    }
    common::cap_health(host, living);
}

// ---- Hook entry points ----

/// `server_tick` (end phase): queued hit work, areas, timed summons, the mob cache, and each
/// player's once-a-second skill tick.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    if tick.is_multiple_of(200) {
        load_kinds(host);
    }
    run_posts(host);
    tick_areas(host, tick);
    tick_timed(host, tick);
    alchemist::server_tick(host, tick);
    let players = host.players().server_players();
    if tick.is_multiple_of(MOB_CACHE_INTERVAL) {
        refresh_mobs_near(host, &players);
    }
    if tick.is_multiple_of(20) {
        paladin::mark_protected(host, &players);
        for p in &players {
            second_tick(host, *p);
        }
    }
    if tick.is_multiple_of(5) {
        for p in &players {
            monk::update_unarmored_movement(host, *p);
        }
    }
}

/// Java `ProgressionEvents.secondTick`: attribute bonuses for every class, then the class's own tick.
fn second_tick(host: &mut dyn ServerHost, p: PlayerRef) {
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    apply_attribute_bonuses(host, p, living);
    let uuid = p.uuid();
    let class = common::class_of(host, uuid);
    match class {
        DndClass::Barbarian => barbarian::second_tick(host, p, living),
        DndClass::Bard => bard::second_tick(host, p, living),
        DndClass::Cleric => cleric::second_tick(host, p, living),
        DndClass::Druid => druid::second_tick(host, p, living),
        DndClass::Fighter => fighter::second_tick(host, p, living),
        DndClass::Paladin => paladin::second_tick(host, p, living),
        DndClass::Ranger => ranger::second_tick(host, p, living),
        DndClass::Wizard => wizard::second_tick(host, p, living),
        DndClass::Necromancer => necromancer::second_tick(host, p, living),
        DndClass::Artificer => artificer::second_tick(host, p, living),
        DndClass::BloodHunter => bloodhunter::second_tick(host, p, living),
        DndClass::Alchemist => alchemist::second_tick(host, p, living),
        _ => {}
    }
    // Rules that tidy up after a class change run whatever the class.
    if class != DndClass::Fighter {
        fighter::forget_modifiers(host, p, living);
    }
    if class != DndClass::BloodHunter {
        bloodhunter::stalkers_prowess(host, living, false);
    }
    if class != DndClass::Wizard {
        wizard::drop_ward(host, p, living);
    }
}

/// Every player tick: the player's [`SkillSnap`].
pub fn player_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef, night: bool) {
    let uuid = p.uuid();
    let class = common::class_of(host, uuid);
    let owned: Vec<&'static str> = owned_ids(class)
        .iter()
        .copied()
        .filter(|id| owns(host, uuid, id))
        .collect();
    let e = p.entity();
    let main = common::main_hand(host, living);
    let dimension = p.dimension(host).map(|d| d.to_string()).unwrap_or_default();
    let protected = snaps()
        .read()
        .ok()
        .and_then(|s| s.get(&e.id()).map(|s| s.protected_by_aura))
        .unwrap_or(false);
    let snap = SkillSnap {
        uuid,
        entity: e.id() as i32,
        class,
        owned,
        health: living.health(host).unwrap_or(0.0),
        max_health: living.max_health(host).unwrap_or(20.0),
        stealthy: e.is_crouching(host).unwrap_or(false) || e.is_invisible(host).unwrap_or(false),
        planar: dimension == "minecraft:the_nether" || dimension == "minecraft:the_end",
        chest_empty: living
            .equipment(host, mod_api::EquipmentSlot::Chest)
            .is_none_or(|s| s.count() == 0),
        staff: main.as_ref().is_some_and(|s| wizard::is_staff(host, s)),
        sword: main.as_ref().is_some_and(|s| common::is_sword(host, s)),
        monk_weapon: main
            .as_ref()
            .is_none_or(|s| common::is_item(host, s, super::monk::MONK_STAFF)),
        danger_sense: common::has_effect(host, living, rogue::DANGER_SENSE_EFFECT),
        transformed: druid::is_transformed(host, uuid),
        night,
        protected_by_aura: protected,
    };
    if let Ok(mut s) = snaps().write() {
        s.insert(e.id(), snap);
    }
}

pub fn player_logged_out(player: u128) {
    if let Ok(mut s) = snaps().write() {
        s.retain(|_, s| s.uuid != player);
    }
    monk::forget(player);
    wizard::forget(player);
    druid::forget(player);
    warlock::forget(player);
}

/// The hit's damage source as the skills read it.
#[derive(Clone, Copy, Debug)]
pub struct SkillHit<'a> {
    pub damage_type: &'a str,
    pub causing: i32,
    pub direct: i32,
    /// The hurt entity's network id and type.
    pub victim: i32,
    pub victim_kind: &'a str,
}

impl SkillHit<'_> {
    /// `source.getSource() == attacker`: a melee hit by `id`.
    pub fn melee_by(&self, id: i32) -> bool {
        id > 0 && self.causing == id && self.direct == id
    }
    /// `source.getSource() instanceof PersistentProjectileEntity`.
    pub fn arrow(&self) -> bool {
        matches!(self.damage_type, "minecraft:arrow" | "minecraft:trident")
    }
    pub fn projectile(&self) -> bool {
        common::damage_in_tag(self.damage_type, "minecraft:is_projectile")
    }
    pub fn explosion(&self) -> bool {
        common::damage_in_tag(self.damage_type, "minecraft:is_explosion")
    }
    pub fn bypasses(&self) -> bool {
        common::bypasses_invulnerability(self.damage_type)
    }
    pub fn victim_id(&self) -> Option<u32> {
        u32::try_from(self.victim).ok()
    }
    pub fn attacker_id(&self) -> Option<u32> {
        u32::try_from(self.causing).ok().filter(|id| *id > 0)
    }
}

/// `ProgressionEvents.modifyDamage`'s skill part: the attacker's dealt rules, then the victim's
/// taken rules. Returns the new amount; 0 or less cancels the hit.
pub fn modify_damage(hit: &SkillHit<'_>, amount: f32) -> f32 {
    let mut amount = amount;
    if hit.causing > 0
        && hit.causing != hit.victim
        && let Some(attacker) = snap(hit.causing)
    {
        let target = mob_info(hit.victim, hit.victim_kind);
        amount = dealt(&attacker, hit, &target, amount);
    }
    if let Some(victim) = snap(hit.victim) {
        let attacker = (hit.causing > 0).then(|| mob_info(hit.causing, ""));
        amount = taken(&victim, hit, attacker.as_ref(), amount);
        if victim.protected_by_aura && amount > 0.0 {
            amount *= paladin::AURA_PROTECTION;
        }
    }
    amount
}

fn dealt(s: &SkillSnap, hit: &SkillHit<'_>, target: &MobInfo, amount: f32) -> f32 {
    match s.class {
        DndClass::Barbarian => barbarian::dealt(s, amount),
        DndClass::Bard => bard::dealt(s, amount),
        DndClass::Cleric => cleric::dealt(s, target, amount),
        DndClass::Druid => druid::dealt(s, hit, amount),
        DndClass::Monk => monk::dealt(s, hit, amount),
        DndClass::Paladin => paladin::dealt(s, hit, target, amount),
        DndClass::Ranger => ranger::dealt(s, hit, target, amount),
        DndClass::Rogue => rogue::dealt(s, hit, target, amount),
        DndClass::Wizard => wizard::dealt(s, hit, target, amount),
        DndClass::Necromancer => necromancer::dealt(s, hit, amount),
        DndClass::Warlock => warlock::dealt(s, hit, target, amount),
        DndClass::Artificer => artificer::dealt(s, hit, amount),
        DndClass::BloodHunter => bloodhunter::dealt(s, hit, target, amount),
        _ => amount,
    }
}

fn taken(s: &SkillSnap, hit: &SkillHit<'_>, attacker: Option<&MobInfo>, amount: f32) -> f32 {
    match s.class {
        DndClass::Fighter => fighter::taken(s, hit, amount),
        DndClass::Monk => monk::taken(s, hit, amount),
        DndClass::Paladin => paladin::taken(s, hit, attacker, amount),
        DndClass::Rogue => rogue::taken(s, hit, amount),
        DndClass::Wizard => wizard::taken(s, hit, amount),
        DndClass::Warlock => warlock::taken(s, hit, amount),
        DndClass::Artificer => artificer::taken(s, hit, amount),
        _ => amount,
    }
}

/// `attack_entity`: the target's state is read fresh for the melee hit that follows.
pub fn attack_entity(host: &mut dyn ServerHost, p: PlayerRef, target: LivingRef) {
    refresh_mob(host, target);
    if common::class_of(host, p.uuid()) == DndClass::Necromancer {
        necromancer::on_attack(host, p, target);
    }
}

/// What a kill tells the skills (`onKill`, `killXp`).
#[derive(Clone, Debug)]
pub struct Kill<'a> {
    pub killer: PlayerRef,
    pub victim: EntityRef,
    pub victim_kind: &'a str,
    pub damage_type: &'a str,
    /// `source.getSource() == player`.
    pub melee: bool,
    /// The damage came from an arrow or trident.
    pub arrow: bool,
}

/// `living_death` by a player's hand: the class's `onKill`, and its bonus XP.
pub fn on_kill(host: &mut dyn ServerHost, kill: &Kill<'_>) {
    let uuid = kill.killer.uuid();
    let class = common::class_of(host, uuid);
    match class {
        DndClass::Barbarian => barbarian::on_kill(host, kill),
        DndClass::Warlock => warlock::on_kill(host, kill),
        DndClass::Necromancer => necromancer::on_kill(host, kill),
        _ => {}
    }
    let xp = kill_xp(host, class, kill);
    if xp > 0 {
        add_xp(host, uuid, xp);
    }
}

/// Necromancer: a wither kill by anyone's hand still counts for the player who withered it
/// (Grim Harvest), and summons' kills give their Necromancer XP.
pub fn on_death(host: &mut dyn ServerHost, victim: EntityRef, source: &mod_api::HurtSource<'_>) {
    necromancer::on_any_death(host, victim, source);
}

/// Java `ClassSkills.killXp`: the class's bonus on top of the progression's base kill XP.
pub fn kill_xp(host: &mut dyn ServerHost, class: DndClass, kill: &Kill<'_>) -> i32 {
    let monster = kind_is_monster(kill.victim_kind) || common::is_monster(host, kill.victim);
    match class {
        DndClass::Barbarian => i32::from(monster && kill.melee) * barbarian::MELEE_KILL_BONUS_XP,
        DndClass::Fighter => fighter::kill_xp(host, kill, monster),
        DndClass::Monk => monk::kill_xp(host, kill, monster),
        DndClass::Paladin => paladin::kill_xp(host, kill, monster),
        DndClass::Ranger => ranger::kill_xp(host, kill, monster),
        DndClass::Rogue => rogue::kill_xp(host, kill, monster),
        DndClass::Wizard => wizard::kill_xp(host, kill, monster),
        DndClass::Necromancer => necromancer::kill_xp(host, kill),
        DndClass::Warlock => warlock::kill_xp(host, kill),
        DndClass::Cleric => {
            i32::from(common::is_undead(host, kill.victim)) * cleric::UNDEAD_KILL_BONUS_XP
        }
        DndClass::BloodHunter => bloodhunter::kill_xp(host, kill, monster),
        DndClass::Alchemist => alchemist::kill_xp(kill),
        DndClass::Druid => druid::kill_xp(host, kill, monster),
        DndClass::Bard => bard::kill_xp(host, kill, monster),
        _ => 0,
    }
}

/// Progression XP for the player.
// TODO(merge): systems — `Progression.addXp`.
pub fn add_xp(host: &mut dyn ServerHost, player: u128, amount: i32) {
    let amount = crate::races::passives::ambitious_xp(host, player, amount);
    let _ = (host, player, amount);
}

/// `critical_hit`: Improved Critical.
pub fn critical_hit(host: &mut dyn ServerHost, critical: bool, multiplier: &mut f32) {
    let Some(p) = host.players().acting_player() else {
        return;
    };
    if critical && owns(host, p.uuid(), fighter::IMPROVED_CRITICAL) {
        *multiplier *= fighter::CRIT_BONUS;
    }
}

/// `living_shield_block`: Combat Superiority.
pub fn shield_block(entity: i32, source: &mod_api::HurtSource<'_>, blocked: bool) {
    if !blocked {
        return;
    }
    if let Some(s) = snap(entity) {
        fighter::on_shield_block(&s, source);
    }
}

/// `projectile_impact` on a player: Danger Sense and Entropic Ward turn it aside. True cancels
/// the impact (the projectile flies on, as Java's `canHit` false lets it).
pub fn projectile_hits_player(
    host: &mut dyn ServerHost,
    player: u128,
    projectile: EntityRef,
    owner: u32,
) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(living) = host.living(p.entity()) else {
        return false;
    };
    if common::has_effect(host, living, rogue::DANGER_SENSE_EFFECT) {
        if rogue::dodged_once(projectile) {
            rogue::sidestep(host, p, projectile);
        }
        return true;
    }
    if owner != p.entity().id() && warlock::entropic_ward(host, p) {
        rogue::sidestep(host, p, projectile);
        return true;
    }
    false
}

/// `break_block` by the acting player: Prospector and Philosopher's Touch.
pub fn block_broken(host: &mut dyn ServerHost, pos: [i32; 3], state: mod_api::BlockState) {
    let Some(p) = host.players().acting_player() else {
        return;
    };
    match common::class_of(host, p.uuid()) {
        DndClass::Cleric => cleric::on_block_broken(host, p, pos, state),
        _ => alchemist::on_block_broken(host, p, pos, state),
    }
}

/// `living_entity_use_item_finish` on the server: Mutagen.
pub fn item_used(host: &mut dyn ServerHost, entity: i32, stack: &mod_api::ItemStack) {
    let Some(e) = u32::try_from(entity).ok().and_then(|id| host.entity(id)) else {
        return;
    };
    let Some(uuid) = common::player_uuid_of(host, e) else {
        return;
    };
    alchemist::on_potion_drunk(host, uuid, stack);
    crate::races::passives::second_breakfast(host, uuid, stack);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_class_lists_its_ids_under_its_own_name() {
        for class in DndClass::ALL {
            for id in owned_ids(*class) {
                assert!(
                    id.starts_with(&format!("{}.", class.id().replace('_', ""))),
                    "{id}"
                );
            }
        }
    }

    #[test]
    fn chance_bounds() {
        assert!(!chance(0.0));
        assert!(chance(1.0));
        for _ in 0..100 {
            assert!(pick(7) < 7);
            let u = unit();
            assert!((0.0..1.0).contains(&u));
        }
    }

    #[test]
    fn hit_kinds() {
        let hit = SkillHit {
            damage_type: "minecraft:player_attack",
            causing: 5,
            direct: 5,
            victim: 9,
            victim_kind: "minecraft:zombie",
        };
        assert!(hit.melee_by(5));
        assert!(!hit.arrow());
        let arrow = SkillHit {
            damage_type: "minecraft:arrow",
            direct: 12,
            ..hit
        };
        assert!(!arrow.melee_by(5));
        assert!(arrow.arrow());
        assert!(arrow.projectile());
    }
}
