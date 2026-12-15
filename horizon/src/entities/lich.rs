//! The Lich and its phylactery (Java `LichEntity`, `LichSpells`, `LichBoltEntity`, `PhylacteryEntity`,
//! `CasterMovementGoal`, the Lich half of `BossSaves`, and their models and renderers).
//!
//! A late-game undead caster boss. It keeps its distance and casts: wither bolts, a ray of frost, a
//! frost nova when cornered, and waves of raised undead. Its soul is kept in a phylactery placed
//! nearby on its first tick: while that stands, killing the Lich only sends it back to reform there
//! after [`REFORM_TICKS`] (no loot), so the phylactery has to be smashed first. Smashing it while the
//! Lich reforms is the Lich's true death, and the phylactery then drops the Lich's rewards.
//!
//! Phases: below 60% it raises stronger undead; below 30% it gets desperate (faster spells, triple
//! wither bolts, blinking away from melee). Each phase change, and a reform, brings Dread Presence.
//! Necromancers are its rivals: it goes for them first, its undead ignore their truce with
//! Necromancers, and Necromancers deal [`NECROMANCER_DAMAGE_BONUS`]x damage to it and its phylactery.

use mod_api::{
    AttachmentCodec, AttachmentType, AttributeModifier, AttributeOperation, BossBarColor,
    BossBarOverlay, Compound, EntityPart, EntityRef, GeneralEntityTickEvent, Goal, GoalContext,
    GoalFlags, GoalRegistrar, Holder, Identifier, LevelRandomHost, LivingIncomingDamageEvent,
    LivingRef, ModifierLifetime, PlayerRef, ServerHost, SpawnReason, Tag, Text,
};

use crate::core::{Ability, DndClass};
use crate::d20::Creature;
use crate::entities::boss::{self, BossFight, Phase, minions};
use crate::entities::common::placed::{self, get_pos, put_pos};
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains};
use crate::entities::geo::renderer::{AnimView, GeoVisual};
use crate::entities::geo::sync;
use crate::items::stack::{get_uuid, put_uuid};

pub const LICH: &str = "dndclasses:lich";
pub const PHYLACTERY: &str = "dndclasses:phylactery";
pub const MINION_TAG: &str = "dndclasses.lich_minion";
/// On a phylactery whose Lich is reforming (read by the quest package).
pub const REFORMING_TAG: &str = "dndclasses.reforming";
pub const LOOT_TABLE: &str = "dndclasses:entities/lich";
pub const ADVANCEMENT: &str = "dndclasses:lichbane";
pub const XP: i32 = 150;
pub const PHYLACTERY_XP: i32 = 10;
pub const NECROMANCER_DAMAGE_BONUS: f32 = 1.5;
pub const CONSECRATED_RADIUS: i32 = 24;
pub const CONSECRATED_MINION_HEALTH: f32 = 0.5;
pub const REFORM_TICKS: i32 = 600;
const SPEECH_RANGE: f64 = 48.0;
const LEASH_RANGE: f64 = 28.0;
const HOME_RADIUS: i32 = 12;
const DESPERATE_SPEED_ID: &str = "dndclasses:lich_desperate_speed";
const PEDESTAL: &str = "dndclasses:phylactery_pedestal";
// `BossSaves`
pub const BOSS_DC: i32 = 15;
pub const LAST_PHASE_DC: i32 = BOSS_DC + 1;
pub const NOVA_WINDOW: i64 = 20;
pub const DREAD_WINDOW: i64 = 40;
pub const DREAD_RADIUS: f64 = 24.0;
pub const DREAD_FRIGHTENED_TICKS: i32 = 160;
pub const FEAR_REPEAT_TICKS: i32 = 60;
const FROST_NOVA_SAVE: &str = "save.dndclasses.frost_nova";
const FROST_NOVA_EFFECT: &str = "save.dndclasses.effect.frost_nova";
const DREAD_SAVE: &str = "save.dndclasses.dread_presence";
const DREAD_EFFECT: &str = "save.dndclasses.effect.dread_presence";
// `LichSpells`
const MINION_RANGE: f64 = 32.0;
const NOVA_RADIUS: f64 = 5.0;
const FROST_RANGE: f64 = 20.0;
const SCAN_INTERVAL: i64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spell {
    WitherBolt,
    RayOfFrost,
    FrostNova,
    RaiseDead,
}

impl Spell {
    const ALL: [Spell; 4] = [
        Spell::WitherBolt,
        Spell::RayOfFrost,
        Spell::FrostNova,
        Spell::RaiseDead,
    ];

    fn index(self) -> usize {
        self as usize
    }
    pub fn wind_up(self) -> i64 {
        match self {
            Spell::WitherBolt => 8,
            Spell::RayOfFrost => 12,
            Spell::FrostNova => 10,
            Spell::RaiseDead => 24,
        }
    }
    pub fn base_cooldown(self) -> i64 {
        match self {
            Spell::WitherBolt => 50,
            Spell::RayOfFrost => 90,
            Spell::FrostNova => 140,
            Spell::RaiseDead => 400,
        }
    }
    fn animation(self) -> &'static str {
        match self {
            Spell::FrostNova => "nova",
            Spell::RaiseDead => "summon",
            _ => "cast",
        }
    }
}

/// A spell's cooldown in `phase`: Raise Dead comes round faster from phase 1, and everything is
/// 3/5 as long once desperate (phase 2).
pub fn cooldown(spell: Spell, phase: usize) -> i64 {
    let mut cd = spell.base_cooldown();
    if spell == Spell::RaiseDead && phase >= 1 {
        cd = 300;
    }
    if phase >= 2 { cd * 3 / 5 } else { cd }
}

/// How many raised dead it keeps up in `phase`.
pub fn max_minions(phase: usize) -> usize {
    match phase {
        0 => 4,
        1 => 6,
        _ => 8,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LinkState {
    #[default]
    None,
    Linked,
    Destroyed,
}

#[derive(Clone, Debug, Default)]
struct Saved {
    state: LinkState,
    phylactery: Option<u128>,
    phylactery_pos: Option<[i32; 3]>,
    lair: Option<([i32; 3], f64)>,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "lich",
    default: Saved::default,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            let state = match s.state {
                LinkState::None => "NONE",
                LinkState::Linked => "LINKED",
                LinkState::Destroyed => "DESTROYED",
            };
            c.insert("PhylacteryState".into(), Tag::String(state.into()));
            if let Some(u) = s.phylactery {
                put_uuid(&mut c, "Phylactery", u);
            }
            if let Some(p) = s.phylactery_pos {
                put_pos(&mut c, "PhylacteryPos", p);
            }
            if let Some((p, leash)) = s.lair {
                put_pos(&mut c, "Lair", p);
                c.insert("LairLeash".into(), Tag::Double(leash.to_bits()));
            }
            Ok(c)
        },
        decode: |c| {
            let flag = matches!(c.get(&"NoPhylactery".into()), Some(Tag::Byte(1)));
            let state = if flag {
                LinkState::Destroyed
            } else {
                match c.get(&"PhylacteryState".into()) {
                    Some(Tag::String(s)) if s.to_string_lossy() == "LINKED" => LinkState::Linked,
                    Some(Tag::String(s)) if s.to_string_lossy() == "DESTROYED" => {
                        LinkState::Destroyed
                    }
                    _ => LinkState::None,
                }
            };
            let leash = match c.get(&"LairLeash".into()) {
                Some(Tag::Double(b)) => f64::from_bits(*b),
                _ => LEASH_RANGE,
            };
            Ok(Saved {
                state,
                phylactery: get_uuid(c, "Phylactery"),
                phylactery_pos: get_pos(c, "PhylacteryPos"),
                lair: get_pos(c, "Lair").map(|p| (p, leash)),
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

#[derive(Clone, Debug, Default)]
struct PhylSaved {
    lich: Option<u128>,
    reform_ticks: i32,
    lair: Option<([i32; 3], f64)>,
}

static PHYL_SAVED: AttachmentType<PhylSaved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "phylactery",
    default: || PhylSaved {
        lich: None,
        reform_ticks: -1,
        lair: None,
    },
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            if let Some(u) = s.lich {
                put_uuid(&mut c, "Lich", u);
            }
            c.insert("ReformTicks".into(), Tag::Int(s.reform_ticks));
            if let Some((p, leash)) = s.lair {
                put_pos(&mut c, "LichLair", p);
                c.insert("LichLairLeash".into(), Tag::Double(leash.to_bits()));
            }
            Ok(c)
        },
        decode: |c| {
            let leash = match c.get(&"LichLairLeash".into()) {
                Some(Tag::Double(b)) => f64::from_bits(*b),
                _ => LEASH_RANGE,
            };
            Ok(PhylSaved {
                lich: get_uuid(c, "Lich"),
                reform_ticks: match c.get(&"ReformTicks".into()) {
                    Some(Tag::Int(t)) => *t,
                    _ => -1,
                },
                lair: get_pos(c, "LichLair").map(|p| (p, leash)),
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

#[derive(Clone, Debug, Default)]
struct Lich {
    loaded: bool,
    saved: Saved,
    phylactery_id: Option<u32>,
    soul_fled: bool,
    greeted: bool,
    last_dread: i64,
    taunted: Vec<u128>,
    last_target: Option<u32>,
    next_blink: i64,
    next_defend: i64,
    casting: Option<Spell>,
    cast_time: i64,
    next_cast: [i64; 4],
    next_scan: i64,
    /// Hits since the last tick: (attacker, direct).
    hits: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Default)]
struct Phyl {
    loaded: bool,
    saved: PhylSaved,
    lich_id: Option<u32>,
    hits: Vec<u32>,
}

static LICHES: Brains<Lich> = Brains::new();
static PHYLS: Brains<Phyl> = Brains::new();
/// Liches, phylacteries and raised dead in loaded levels: none hurts another.
static LICH_SIDE: Brains<()> = Brains::new();

fn is_lich_side(id: u32) -> bool {
    id != 0 && LICH_SIDE.contains(id)
}

/// The Lich and its raised dead don't honour the undead's truce with Necromancers.
pub fn defies_necromancers(mob: u32) -> bool {
    is_lich_side(mob)
}

/// Java `LichEntity.soulFled`: this dead Lich's soul fled to its phylactery (not a real kill).
pub fn soul_fled(lich: u32) -> bool {
    LICHES.contains(lich) && LICHES.read(lich, |l| l.soul_fled)
}

/// The phylactery's Lich is reforming in it.
pub fn is_reforming(phylactery: u32) -> bool {
    PHYLS.contains(phylactery) && PHYLS.read(phylactery, |p| p.saved.reform_ticks >= 0)
}

fn is_necromancer(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    c::as_player(host, e)
        .is_some_and(|p| crate::classes::common::class_of(host, p.uuid()) == DndClass::Necromancer)
}

fn is_necromancer_id(id: i32) -> bool {
    id > 0 && crate::classes::common::snapshot(id).is_some_and(|s| s.class == DndClass::Necromancer)
}

/// `entity_join_level` / `entity_leave_level` of the kinds a Lich raises: keeps [`LICH_SIDE`].
pub fn note_entity(host: &mut dyn ServerHost, id: u32, kind: &str, joined: bool) {
    match kind {
        LICH | PHYLACTERY => {}
        "minecraft:zombie"
        | "minecraft:husk"
        | "minecraft:skeleton"
        | "minecraft:stray"
        | "minecraft:wither_skeleton" => {
            if !joined {
                LICH_SIDE.forget(id);
                return;
            }
            let tagged = host
                .entity(id)
                .and_then(|e| e.tags(host))
                .is_some_and(|t| t.iter().any(|t| t == MINION_TAG));
            if !tagged {
                return;
            }
        }
        _ => return,
    }
    if joined {
        LICH_SIDE.with(id, |_| ());
    } else {
        LICH_SIDE.forget(id);
    }
}

/// The Lich side never hurts itself; Necromancers hit the Lich and its phylactery harder.
/// Every entity's incoming damage passes here (the raised dead are vanilla mobs).
fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    if e.entity <= 0 {
        return;
    }
    let victim = e.entity as u32;
    if is_lich_side(victim) && e.source.causing > 0 && is_lich_side(e.source.causing as u32) {
        e.cancelled = true;
        return;
    }
    if PHYLS.contains(victim)
        && matches!(
            e.source.damage_type,
            "minecraft:drown"
                | "minecraft:fall"
                | "minecraft:in_wall"
                | "minecraft:freeze"
                | "minecraft:cramming"
        )
    {
        e.cancelled = true;
        return;
    }
    if (LICHES.contains(victim) || PHYLS.contains(victim)) && is_necromancer_id(e.source.causing) {
        let d = e.container.new_damage();
        e.container.set_new_damage(d * NECROMANCER_DAMAGE_BONUS);
    }
}

// ---- Specs ----

fn lich_goals() -> GoalList {
    vec![
        (1, spec::swim()),
        (5, spec::wander_far(0.6)),
        (6, spec::look_at_player(12.0)),
        (7, spec::look_around()),
    ]
}

fn lich_targets() -> GoalList {
    vec![
        (1, spec::revenge(true)),
        // Rivals first: a Necromancer in sight is picked in the tick (no target predicate in the spec).
        (3, spec::target_players(true)),
        (
            4,
            spec::target_species(&["minecraft:iron_golem"], 10, true, false),
        ),
    ]
}

pub static LICH_FIGHT: BossFight = BossFight {
    range: SPEECH_RANGE,
    music: Some("dndclasses:music.lich_fight"),
    phases: &[
        Phase {
            below: 0.6,
            color: BossBarColor::Blue,
            on_enter: enter_raise_phase,
        },
        Phase {
            below: 0.3,
            color: BossBarColor::Red,
            on_enter: enter_desperate_phase,
        },
    ],
    advancement: Some(ADVANCEMENT),
    ..BossFight::new(BossBarColor::Purple, BossBarOverlay::Notched10)
};

pub static LICH_SPEC: MobSpec = MobSpec {
    id: LICH,
    attributes: &[
        ("minecraft:max_health", 300.0),
        ("minecraft:armor", 10.0),
        ("minecraft:armor_toughness", 4.0),
        ("minecraft:knockback_resistance", 0.8),
        ("minecraft:movement_speed", 0.26),
        ("minecraft:attack_damage", 6.0),
        ("minecraft:follow_range", 40.0),
    ],
    xp: XP,
    goals: lich_goals,
    targets: lich_targets,
    keep: &["LichCasterMovement"],
    on_join: Some(|host, e, _| {
        LICH_SIDE.with(e.id(), |_| ());
        if let Some(mob) = host.mob(e) {
            // `cannotDespawn`.
            mob.set_persistence_required(host);
        }
    }),
    forget: Some(|id| {
        LICHES.forget(id);
        LICH_SIDE.forget(id);
    }),
    clear: Some(|| {
        LICHES.clear();
        PHYLS.clear();
        LICH_SIDE.clear();
    }),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(LICH, LichPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(e, LICH, std::sync::Arc::new(LichVisual))
    }),
    on_hit: Some(lich_hit),
    on_incoming: Some(on_incoming),
    on_death: Some(lich_death),
    no_drops: Some(soul_fled),
    ..MobSpec::BASE
};

pub static PHYLACTERY_SPEC: MobSpec = MobSpec {
    id: PHYLACTERY,
    attributes: &[
        ("minecraft:max_health", 60.0),
        ("minecraft:armor", 8.0),
        ("minecraft:knockback_resistance", 1.0),
        ("minecraft:movement_speed", 0.0),
    ],
    xp: PHYLACTERY_XP,
    // It's an object: no AI.
    goals: Vec::new,
    targets: Vec::new,
    on_join: Some(|host, e, _| {
        LICH_SIDE.with(e.id(), |_| ());
        if let Some(mob) = host.mob(e) {
            mob.set_persistence_required(host);
        }
    }),
    forget: Some(|id| {
        PHYLS.forget(id);
        LICH_SIDE.forget(id);
    }),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(PHYLACTERY, PhylacteryPart);
    }),
    renderer: Some(|e| {
        crate::entities::geo::renderer::register(
            e,
            PHYLACTERY,
            std::sync::Arc::new(PhylacteryVisual),
        )
    }),
    on_hit: Some(|hit| {
        if hit.attacker != 0 && PHYLS.contains(hit.victim) {
            PHYLS.with(hit.victim, |p| p.hits.push(hit.attacker));
        }
    }),
    on_death: Some(phylactery_death),
    extra_drops: Some(|host, e, drops| {
        // Smashed while its Lich reforms: the Lich's true death, so it drops the Lich's rewards.
        if is_reforming(e.id())
            && let Some(level) = e.level(host)
        {
            let at = c::pos(host, e);
            if let Ok(Some(stacks)) = level.roll_loot(host, LOOT_TABLE, at, None, Some(e)) {
                drops.clear();
                for stack in stacks {
                    drops.push(mod_api::ItemDrop::new(stack, at, [0.0, 0.2, 0.0], 10));
                }
            }
        }
    }),
    ..MobSpec::BASE
};

/// `living_experience_drop`: a phylactery smashed during a reform gives the Lich's XP.
pub fn experience(kind: &str, id: u32) -> Option<i32> {
    (kind == PHYLACTERY && is_reforming(id)).then_some(XP)
}

/// Gives a Lich a lair to keep to (a dungeon's boss room): it blinks back whenever it's more than
/// `leash` blocks from `centre`. Without one it keeps within [`LEASH_RANGE`] of its phylactery.
pub fn set_lair(host: &mut dyn ServerHost, lich: EntityRef, centre: [i32; 3], leash: f64) {
    let mut saved = SAVED
        .get(host, Holder::Entity(lich.id()))
        .unwrap_or_default();
    saved.lair = Some((centre, leash));
    let _ = SAVED.set(host, Holder::Entity(lich.id()), saved.clone());
    if LICHES.contains(lich.id()) {
        LICHES.with(lich.id(), |l| l.saved.lair = Some((centre, leash)));
    }
    placed::restrict(host, lich, centre, HOME_RADIUS);
}

/// Where the phylactery goes when the Lich first ticks (structures).
pub fn set_phylactery_spot(host: &mut dyn ServerHost, lich: EntityRef, pos: [i32; 3]) {
    let mut saved = SAVED
        .get(host, Holder::Entity(lich.id()))
        .unwrap_or_default();
    saved.phylactery_pos = Some(pos);
    let home = saved.lair.map_or(pos, |(p, _)| p);
    let _ = SAVED.set(host, Holder::Entity(lich.id()), saved);
    placed::restrict(host, lich, home, HOME_RADIUS);
}

// ---- Speech ----

fn speech(speaker: Text, line: &str, args: Vec<Text>) -> Text {
    let mut said = Text::translate(format!("entity.dndclasses.lich.say.{line}"), args);
    said.style.italic = Some(true);
    crate::items::colored(
        Text::translate("chat.dndclasses.lich.speech", vec![speaker, said]),
        "dark_purple",
    )
}

fn broadcast(host: &mut dyn ServerHost, from: EntityRef, message: Text) {
    let p = c::pos(host, from);
    let players = from
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default();
    for player in players {
        if c::dist_sq(c::pos(host, player.entity()), p) < SPEECH_RANGE * SPEECH_RANGE {
            let _ = player.tell(host, message.clone());
        }
    }
}

fn display_name(host: &mut dyn ServerHost, e: EntityRef) -> Text {
    Text::literal(e.name(host).unwrap_or_else(|| "Lich".into()))
}

/// Says a line (`entity.dndclasses.lich.say.<line>`) to every player nearby.
fn speak(host: &mut dyn ServerHost, me: EntityRef, line: &str, args: Vec<Text>) {
    let name = display_name(host, me);
    broadcast(host, me, speech(name, line, args));
}

// ---- Goals ----

/// `CasterMovementGoal`: backs off within 6 blocks, closes in beyond 14 or out of sight, otherwise
/// stands its ground to cast.
struct CasterMovement {
    repath: i32,
}

impl Goal for CasterMovement {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "LichCasterMovement"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        mob.target(host)
            .is_some_and(|t| t.alive(host).unwrap_or(false))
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
        let casting = LICHES.contains(mob.entity().id())
            && LICHES.read(mob.entity().id(), |l| l.casting.is_some());
        let yaw = mob.entity().rotation(host).map_or(0.0, |r| r[0]);
        if let Some(eye) = t.eye_position(host) {
            cx.look_at(eye);
        }
        self.repath -= 1;
        if casting || self.repath > 0 {
            return;
        }
        self.repath = 10;
        let d = c::dist_sq(a, b);
        if d < 6.0 * 6.0 {
            cx.move_to(crate::entities::kobolds::away_point(a, b, 8.0, yaw), 1.2);
        } else if d > 14.0 * 14.0 || !sees {
            cx.move_to(b, 1.0);
        } else {
            cx.stop_navigation();
        }
    }
}

pub struct LichPart;

#[mod_api::horizon_part]
impl EntityPart for LichPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(2, CasterMovement { repath: 0 });
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if !c::is_alive(host, me) {
            return;
        }
        lich_tick(host, me);
        LICH_FIGHT.tick(host, me);
    }
}

fn lich_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && LICHES.contains(hit.victim) {
        LICHES.with(hit.victim, |l| l.hits.push((hit.attacker, hit.direct)));
    }
}

fn phase(me: EntityRef) -> usize {
    boss::phase(me.id())
}

fn is_desperate(me: EntityRef) -> bool {
    phase(me) >= 2
}

fn lich_tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !LICHES.read(me.id(), |l| l.loaded) {
        let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
        // A Lich placed by a structure keeps its phylactery spot as the structure's extra spot.
        if saved.phylactery_pos.is_none() {
            saved.phylactery_pos = boss::structures::extra_spot(host, me);
        }
        let home = saved.lair.map(|(p, _)| p).or(saved.phylactery_pos);
        if let Some(home) = home {
            placed::restrict(host, me, home, HOME_RADIUS);
        }
        LICHES.with(me.id(), |l| {
            l.loaded = true;
            l.saved = saved;
        });
    }
    let now = c::game_time(host, me);
    let age = me.tick_count(host).unwrap_or(0) as i64;
    // Undead and cold-proof: no wither, poison or freezing.
    for effect in ["minecraft:wither", "minecraft:poison"] {
        if let Some(key) = host.effect_key(effect) {
            LivingRef::new(me).remove_effect(host, key);
        }
    }
    me.set_ticks_frozen(host, 0);
    tick_target(host, me, age);
    tick_hits(host, me, now);
    if LICHES.read(me.id(), |l| l.saved.state) == LinkState::None {
        create_phylactery(host, me);
    }
    if let Some(phyl) = find_phylactery(host, me) {
        tick_link(host, me, phyl, now, age);
    }
    tick_lair_leash(host, me, now, age);
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    tick_spells(host, me, target, now);
}

/// Rivals first, and the greeting or taunt when it picks a player (the Java `setTarget` override).
fn tick_target(host: &mut dyn ServerHost, me: EntityRef, age: i64) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let current = mob.target(host).map(|t| t.entity());
    if age % 10 == 0 && !current.is_some_and(|t| is_necromancer(host, t)) {
        let p = c::pos(host, me);
        let players = me
            .level(host)
            .and_then(|l| l.online_players(host))
            .unwrap_or_default();
        for player in players {
            let e = player.entity();
            if c::is_alive(host, e)
                && !c::is_untouchable_player(host, e)
                && c::dist_sq(c::pos(host, e), p) <= 40.0 * 40.0
                && is_necromancer(host, e)
                && LivingRef::new(me)
                    .has_line_of_sight(host, e)
                    .unwrap_or(false)
            {
                mob.set_target(host, Some(LivingRef::new(e)));
                break;
            }
        }
    }
    let target = mob.target(host).map(|t| t.entity());
    let changed = LICHES.with(me.id(), |l| {
        let changed = l.last_target != target.map(|t| t.id());
        l.last_target = target.map(|t| t.id());
        changed
    });
    let Some(player) = target
        .filter(|_| changed)
        .and_then(|t| c::as_player(host, t))
    else {
        return;
    };
    if is_necromancer(host, player.entity()) {
        let first = LICHES.with(me.id(), |l| {
            l.greeted = true;
            if l.taunted.contains(&player.uuid()) {
                false
            } else {
                l.taunted.push(player.uuid());
                true
            }
        });
        if first {
            let line = if c::rand_f32() < 0.5 {
                "necromancer"
            } else {
                "necromancer_alt"
            };
            let name = Text::literal(player.name(host).unwrap_or_default());
            speak(host, me, line, vec![name]);
        }
    } else if !LICHES.with(me.id(), |l| std::mem::replace(&mut l.greeted, true)) {
        speak(host, me, "greet", vec![]);
    }
}

/// Cornered and desperate: 40% of melee hits make it blink away.
fn tick_hits(host: &mut dyn ServerHost, me: EntityRef, now: i64) {
    let hits = LICHES.with(me.id(), |l| std::mem::take(&mut l.hits));
    for (attacker, direct) in hits {
        if !is_desperate(me) || now < LICHES.read(me.id(), |l| l.next_blink) || attacker != direct {
            continue;
        }
        let Some(a) = host.entity(attacker) else {
            continue;
        };
        if c::dist_sq(c::pos(host, a), c::pos(host, me)) < 16.0 && c::rand_f32() < 0.4 {
            LICHES.with(me.id(), |l| {
                l.next_blink = now + 60;
                l.casting = None;
            });
            blink(host, me, None, 6.0, 10.0);
        }
    }
}

fn blink(
    host: &mut dyn ServerHost,
    me: EntityRef,
    center: Option<[i32; 3]>,
    min: f64,
    max: f64,
) -> bool {
    let p = c::pos(host, me);
    let at = center.unwrap_or([
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ]);
    c::blink(host, me, at, min, max, None, "minecraft:soul")
}

// ---- Phases ----

fn enter_raise_phase(host: &mut dyn ServerHost, me: EntityRef) {
    speak(host, me, "phase_raise", vec![]);
    dread_presence(host, me);
    // Answer the wound with a wave straight away.
    let now = c::game_time(host, me);
    LICHES.with(me.id(), |l| l.next_cast[Spell::RaiseDead.index()] = now);
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.6);
    c::particles(
        host,
        me,
        "minecraft:sculk_soul",
        [p[0], y, p[2]],
        20,
        [0.8, 1.0, 0.8],
        0.02,
    );
}

fn enter_desperate_phase(host: &mut dyn ServerHost, me: EntityRef) {
    speak(host, me, "phase_desperate", vec![]);
    let living = LivingRef::new(me);
    if let Ok(id) = Identifier::parse(DESPERATE_SPEED_ID) {
        let has = living
            .attribute_modifiers(host, "minecraft:movement_speed")
            .is_some_and(|m| m.iter().any(|m| m.id == id));
        if !has {
            living.add_attribute_modifier(
                host,
                "minecraft:movement_speed",
                AttributeModifier::new(id, 0.25, AttributeOperation::AddMultipliedBase),
                ModifierLifetime::Permanent,
            );
        }
    }
    c::sound(host, me, "minecraft:entity.wither.ambient", 2.0, 0.6);
    let now = c::game_time(host, me);
    LICHES.with(me.id(), |l| l.next_cast[Spell::FrostNova.index()] = now);
    dread_presence(host, me);
}

fn save_dc(me: EntityRef) -> i32 {
    if is_desperate(me) {
        LAST_PHASE_DC
    } else {
        BOSS_DC
    }
}

/// Dread Presence: every player within [`DREAD_RADIUS`] makes a WIS save (DC 15, 16 in the last
/// phase) or is Frightened for 8 s; Necromancers have advantage. One per tick at most.
pub fn dread_presence(host: &mut dyn ServerHost, me: EntityRef) {
    let now = c::game_time(host, me);
    if LICHES.with(me.id(), |l| std::mem::replace(&mut l.last_dread, now)) == now {
        return; // both thresholds passed by one hit: one Dread Presence
    }
    let mut line = Text::translate(
        "chat.dndclasses.lich.dread_presence",
        vec![display_name(host, me)],
    );
    line.style.italic = Some(true);
    broadcast(host, me, crate::items::colored(line, "dark_purple"));
    if let Some(level) = me.level(host) {
        let at = c::pos(host, me);
        level.play_sound(
            host,
            "minecraft:entity.elder_guardian.curse",
            at,
            mod_api::SoundSource::Hostile,
            1.5,
            0.6,
        );
    }
    let p = c::pos(host, me);
    let mid = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:sculk_soul",
        [p[0], mid, p[2]],
        64,
        [1.5, 0.1, 1.5],
        0.3,
    );
    c::particles(
        host,
        me,
        "minecraft:squid_ink",
        [p[0], mid, p[2]],
        30,
        [0.6, 1.0, 0.6],
        0.05,
    );
    let dc = save_dc(me);
    let players = me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default();
    for player in players {
        let e = player.entity();
        if !c::is_alive(host, e)
            || c::is_untouchable_player(host, e)
            || c::dist_sq(c::pos(host, e), p) > DREAD_RADIUS * DREAD_RADIUS
        {
            continue;
        }
        let necro = is_necromancer(host, e);
        let save = crate::d20::saves::of(Creature::player(player), Ability::Wis, dc)
            .label(DREAD_SAVE)
            .source(Some(me))
            .exposure_entity(Some(me), "dread", DREAD_WINDOW)
            .tags(&["fear"])
            .advantage_if(necro)
            .on_success(DREAD_EFFECT)
            .on_failure("save.dndclasses.effect.dread_presence.failure")
            .roll(host);
        if save.fresh && save.failed() {
            crate::d20::conditions::of(
                Creature::player(player),
                crate::d20::conditions::Condition::Frightened,
            )
            .source(host, Some(me))
            .key("dread")
            .ticks(DREAD_FRIGHTENED_TICKS)
            .save_label(DREAD_SAVE)
            .repeat_save(Ability::Wis, dc, FEAR_REPEAT_TICKS)
            .save_tags(&["fear"])
            .apply(host);
        }
    }
}

// ---- Phylactery link ----

fn find_phylactery(host: &mut dyn ServerHost, me: EntityRef) -> Option<EntityRef> {
    let (state, id, uuid) = LICHES.read(me.id(), |l| {
        (l.saved.state, l.phylactery_id, l.saved.phylactery)
    });
    if state != LinkState::Linked {
        return None;
    }
    let found = id
        .and_then(|id| host.entity(id))
        .or_else(|| uuid.and_then(|u| host.entity_by_uuid(mod_api::EntityUuid(u))))
        .filter(|e| {
            c::is_alive(host, *e) && e.kind(host).is_some_and(|k| k.id(host) == PHYLACTERY)
        });
    LICHES.with(me.id(), |l| l.phylactery_id = found.map(|e| e.id()));
    found
}

fn save_lich(host: &mut dyn ServerHost, me: EntityRef) {
    let saved = LICHES.read(me.id(), |l| l.saved.clone());
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

/// Links this Lich to `phyl` (a new one, or the one it reformed at).
fn link(host: &mut dyn ServerHost, me: EntityRef, phyl: EntityRef) {
    let pos = phyl.block_position(host);
    let uuid = phyl.uuid(host);
    LICHES.with(me.id(), |l| {
        l.saved.state = LinkState::Linked;
        l.saved.phylactery = uuid;
        l.saved.phylactery_pos = pos;
        l.phylactery_id = Some(phyl.id());
    });
    save_lich(host, me);
    let home = LICHES
        .read(me.id(), |l| l.saved.lair.map(|(p, _)| p))
        .or(pos);
    if let Some(home) = home {
        placed::restrict(host, me, home, HOME_RADIUS);
    }
    let lich_uuid = me.uuid(host);
    let mut ps = PHYL_SAVED
        .get(host, Holder::Entity(phyl.id()))
        .unwrap_or_default();
    ps.lich = lich_uuid;
    let _ = PHYL_SAVED.set(host, Holder::Entity(phyl.id()), ps.clone());
    PHYLS.with(phyl.id(), |p| {
        p.loaded = true;
        p.saved = ps;
        p.lich_id = Some(me.id());
    });
}

fn create_phylactery(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(level) = me.level(host) else {
        return;
    };
    let spot = LICHES.read(me.id(), |l| l.saved.phylactery_pos);
    let (hw, h) = (0.4, 1.25);
    let free = |host: &mut dyn ServerHost, at: [f64; 3]| {
        !level
            .has_collisions(
                host,
                [
                    at[0] - hw,
                    at[1],
                    at[2] - hw,
                    at[0] + hw,
                    at[1] + h,
                    at[2] + hw,
                ],
            )
            .unwrap_or(true)
    };
    let mut at = spot
        .map(|p| [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5])
        .filter(|a| free(host, *a));
    if at.is_none() {
        let p = c::pos(host, me);
        at = Some(c::standing_room(host, level, p, 4.0, 7.0, 16, 2, 3, hw, h).unwrap_or(p));
    }
    let mut at = at.unwrap_or_else(|| c::pos(host, me));
    at = raise_pedestal(host, level, at, hw, h);
    let Some(phyl) = level.spawn_mob(host, PHYLACTERY, at, SpawnReason::MobSummoned) else {
        LICHES.with(me.id(), |l| l.saved.state = LinkState::Destroyed);
        save_lich(host, me);
        return;
    };
    phyl.set_rotation(host, c::rand_f32() * 360.0, 0.0);
    link(host, me, phyl);
    // Encounter tags carry over, so /dm encounter clear and "loot": false cover the phylactery too.
    for tag in me.tags(host).unwrap_or_default() {
        if tag != crate::dm::freeze::TAG {
            phyl.add_tag(host, &tag);
        }
    }
}

/// A Phylactery Pedestal under a new phylactery that isn't already on one, when mob griefing is on
/// and there's room for it a block up. Returns where the phylactery stands.
fn raise_pedestal(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    at: [f64; 3],
    hw: f64,
    h: f64,
) -> [f64; 3] {
    let feet = [
        at[0].floor() as i32,
        (at[1] + 0.01).floor() as i32,
        at[2].floor() as i32,
    ];
    let below = level
        .block_state(host, [feet[0], feet[1] - 1, feet[2]])
        .and_then(|s| host.block_state_string(s));
    if below.is_some_and(|b| b.starts_with(PEDESTAL)) {
        return at;
    }
    let griefing = matches!(
        level.game_rule(host, "minecraft:mob_griefing"),
        Ok(Some(mod_api::GameRuleValue::Bool(true)))
    );
    let air = level
        .block_state(host, feet)
        .and_then(|s| host.block_state_string(s))
        .is_some_and(|s| matches!(s.as_str(), "minecraft:air" | "minecraft:cave_air"));
    if !griefing || !air {
        return at;
    }
    let y = feet[1] as f64 + 1.0;
    if level
        .has_collisions(
            host,
            [at[0] - hw, y, at[2] - hw, at[0] + hw, y + h, at[2] + hw],
        )
        .unwrap_or(true)
    {
        return at;
    }
    if let Some(state) = host.block_state_id(PEDESTAL)
        && level
            .set_block(host, feet, state, crate::blocks::notify_all())
            .unwrap_or(false)
    {
        return [at[0], y, at[2]];
    }
    at
}

fn tick_link(host: &mut dyn ServerHost, me: EntityRef, phyl: EntityRef, now: i64, age: i64) {
    let ppos = phyl.block_position(host);
    LICHES.with(me.id(), |l| l.saved.phylactery_pos = ppos);
    let distance = c::dist_sq(c::pos(host, me), c::pos(host, phyl)).sqrt();
    let living = LivingRef::new(me);
    if age % 20 == 0 && living.health(host).unwrap_or(0.0) < living.max_health(host).unwrap_or(0.0)
    {
        // The phylactery slowly mends the Lich: another reason to smash it.
        living.heal(host, 1.0);
    }
    if age % 10 == 0 && distance < 24.0 {
        // A faint thread of souls between the Lich and its phylactery.
        let from = [
            c::pos(host, phyl)[0],
            c::body_y(host, phyl, 0.8),
            c::pos(host, phyl)[2],
        ];
        let to = [
            c::pos(host, me)[0],
            c::body_y(host, me, 0.6),
            c::pos(host, me)[2],
        ];
        let t = ((age / 10) % 8) as f64 / 8.0;
        let p = [
            from[0] + (to[0] - from[0]) * t,
            from[1] + (to[1] - from[1]) * t,
            from[2] + (to[2] - from[2]) * t,
        ];
        c::particles(
            host,
            me,
            "minecraft:soul_fire_flame",
            p,
            1,
            [0.02, 0.02, 0.02],
            0.0,
        );
    }
    let (lair, casting, next_blink) = LICHES.read(me.id(), |l| {
        (l.saved.lair, l.casting.is_some(), l.next_blink)
    });
    if lair.is_none() && age % 20 == 0 && distance > LEASH_RANGE && !casting && now >= next_blink {
        LICHES.with(me.id(), |l| l.next_blink = now + 100);
        blink(host, me, ppos, 2.0, 5.0);
    }
    if age % 20 == 0 {
        save_lich(host, me);
    }
}

fn tick_lair_leash(host: &mut dyn ServerHost, me: EntityRef, now: i64, age: i64) {
    let (lair, casting, next_blink) = LICHES.read(me.id(), |l| {
        (l.saved.lair, l.casting.is_some(), l.next_blink)
    });
    let Some((centre, leash)) = lair else {
        return;
    };
    let at = me.block_position(host).unwrap_or(centre);
    let d = (((at[0] - centre[0]).pow(2) + (at[1] - centre[1]).pow(2) + (at[2] - centre[2]).pow(2))
        as f64)
        .sqrt();
    if age % 20 == 0 && !casting && now >= next_blink && d > leash {
        LICHES.with(me.id(), |l| l.next_blink = now + 100);
        blink(host, me, Some(centre), 2.0, 5.0);
    }
}

/// The phylactery was hit: come back to defend it and turn on the attacker.
fn defend_phylactery(
    host: &mut dyn ServerHost,
    me: EntityRef,
    phyl: EntityRef,
    attacker: EntityRef,
) {
    if c::is_untouchable_player(host, attacker) {
        return;
    }
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, Some(LivingRef::new(attacker)));
    }
    let now = c::game_time(host, me);
    if now < LICHES.read(me.id(), |l| l.next_defend) {
        return;
    }
    LICHES.with(me.id(), |l| l.next_defend = now + 600);
    speak(host, me, "defend", vec![]);
    let far = c::dist_sq(c::pos(host, me), c::pos(host, phyl)) > 64.0;
    if far && now >= LICHES.read(me.id(), |l| l.next_blink) {
        LICHES.with(me.id(), |l| l.next_blink = now + 100);
        let at = phyl.block_position(host);
        blink(host, me, at, 2.0, 4.0);
    }
}

fn on_phylactery_destroyed(host: &mut dyn ServerHost, me: EntityRef, attacker: Option<EntityRef>) {
    LICHES.with(me.id(), |l| {
        l.saved.state = LinkState::Destroyed;
        l.saved.phylactery = None;
        l.phylactery_id = None;
    });
    save_lich(host, me);
    speak(host, me, "phylactery_destroyed", vec![]);
    c::sound(host, me, "minecraft:entity.wither.hurt", 2.0, 0.5);
    if let Some(a) =
        attacker.filter(|a| host.living(*a).is_some() && !c::is_untouchable_player(host, *a))
        && let Some(mob) = host.mob(me)
    {
        mob.set_target(host, Some(LivingRef::new(a)));
    }
}

// ---- Death ----

fn lich_death(host: &mut dyn ServerHost, me: EntityRef) {
    if !LICHES.contains(me.id()) {
        LICHES.with(me.id(), |l| {
            l.saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default()
        });
    }
    if let Some(phyl) = find_phylactery(host, me) {
        LICHES.with(me.id(), |l| l.soul_fled = true);
        speak(host, me, "flee", vec![]);
        begin_reform(host, phyl, me);
    } else {
        LICH_FIGHT.on_death(host, me);
        let killer = LivingRef::new(me).kill_credit(host);
        if let Some(k) = killer.filter(|k| is_necromancer(host, *k)) {
            let name = Text::literal(k.name(host).unwrap_or_default());
            speak(host, me, "death_necromancer", vec![name]);
        } else {
            speak(host, me, "death", vec![]);
        }
    }
    // The raised dead crumble with their master.
    for minion in minions_of(host, me) {
        let p = c::pos(host, minion);
        let y = c::body_y(host, minion, 0.5);
        c::particles(
            host,
            minion,
            "minecraft:soul",
            [p[0], y, p[2]],
            8,
            [0.3, 0.5, 0.3],
            0.02,
        );
        minion.hurt(host, "minecraft:generic_kill", f32::MAX, None, None);
    }
}

fn minions_of(host: &mut dyn ServerHost, me: EntityRef) -> Vec<EntityRef> {
    let p = c::pos(host, me);
    let r = MINION_RANGE;
    c::living_in(
        host,
        me,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    )
    .into_iter()
    .filter(|e| is_lich_side(e.id()) && !LICHES.contains(e.id()) && !PHYLS.contains(e.id()))
    .filter(|e| c::is_alive(host, *e))
    .collect()
}

// ---- Spells (`LichSpells`) ----

fn tick_spells(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>, now: i64) {
    let casting = LICHES.read(me.id(), |l| l.casting.map(|s| (s, l.cast_time)));
    if let Some((spell, at)) = casting {
        if let Some(mob) = host.mob(me) {
            mob.stop(host);
            if let Some(eye) = target.and_then(|t| t.eye_position(host)) {
                mob.look_at(host, eye);
            }
        }
        let particle = if matches!(spell, Spell::WitherBolt | Spell::RaiseDead) {
            "minecraft:soul_fire_flame"
        } else {
            "minecraft:snowflake"
        };
        let p = c::pos(host, me);
        let y = c::body_y(host, me, 0.9);
        c::particles(
            host,
            me,
            particle,
            [p[0], y, p[2]],
            2,
            [0.4, 0.4, 0.4],
            0.02,
        );
        if now >= at {
            LICHES.with(me.id(), |l| l.casting = None);
            cast(host, me, spell, target);
        }
        return;
    }
    let Some(t) = target.filter(|t| c::is_alive(host, *t)) else {
        return;
    };
    if let Some(spell) = choose_spell(host, me, t, now) {
        let cd = cooldown(spell, phase(me));
        LICHES.with(me.id(), |l| {
            l.casting = Some(spell);
            l.cast_time = now + spell.wind_up();
            l.next_cast[spell.index()] = now + cd;
        });
        let _ = sync::trigger(host, me, spell.animation());
        let sound = if spell == Spell::RaiseDead {
            "minecraft:entity.evoker.prepare_summon"
        } else {
            "minecraft:entity.evoker.prepare_attack"
        };
        c::sound(host, me, sound, 2.0, 0.7);
    }
}

fn ready(me: EntityRef, spell: Spell, now: i64) -> bool {
    now >= LICHES.read(me.id(), |l| l.next_cast[spell.index()])
}

fn choose_spell(
    host: &mut dyn ServerHost,
    me: EntityRef,
    target: EntityRef,
    now: i64,
) -> Option<Spell> {
    let distance = c::dist_sq(c::pos(host, me), c::pos(host, target)).sqrt();
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);
    // The nova and Raise Dead need entity scans: only look every SCAN_INTERVAL ticks.
    let scan = LICHES.with(me.id(), |l| {
        if now >= l.next_scan {
            l.next_scan = now + SCAN_INTERVAL;
            true
        } else {
            false
        }
    });
    if scan
        && ready(me, Spell::FrostNova, now)
        && !enemies_within(host, me, NOVA_RADIUS - 1.0).is_empty()
    {
        return Some(Spell::FrostNova);
    }
    if scan
        && ready(me, Spell::RaiseDead, now)
        && minions_of(host, me).len() < max_minions(phase(me))
    {
        return Some(Spell::RaiseDead);
    }
    if sees && ready(me, Spell::RayOfFrost, now) && distance <= FROST_RANGE {
        return Some(Spell::RayOfFrost);
    }
    if sees && ready(me, Spell::WitherBolt, now) && distance <= 32.0 {
        return Some(Spell::WitherBolt);
    }
    let _ = Spell::ALL;
    None
}

fn cast(host: &mut dyn ServerHost, me: EntityRef, spell: Spell, target: Option<EntityRef>) {
    c::log_action(host, me, &format!("cast {spell:?}"), target);
    match spell {
        Spell::WitherBolt => wither_bolt(host, me, target),
        Spell::RayOfFrost => ray_of_frost(host, me, target),
        Spell::FrostNova => frost_nova(host, me),
        Spell::RaiseDead => raise_dead(host, me, target),
    }
}

fn staff_tip(host: &mut dyn ServerHost, me: EntityRef) -> [f64; 3] {
    let yaw = (me.body_yaw(host).unwrap_or(0.0) as f64).to_radians();
    let p = c::pos(host, me);
    // The staff is held to the Lich's right, a little forward.
    let (side, forward) = (-0.4, 0.3);
    [
        p[0] - yaw.sin() * forward + yaw.cos() * side,
        p[1] + 2.2,
        p[2] + yaw.cos() * forward + yaw.sin() * side,
    ]
}

/// Lich bolts in flight: wither skulls whose blast hurts but never breaks blocks.
static BOLTS: Brains<u32> = Brains::new();

fn wither_bolt(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    let Some(t) = target.filter(|t| c::is_alive(host, *t)) else {
        return;
    };
    let Some(dimension) = me.level(host).and_then(|l| l.dimension().id(host)) else {
        return;
    };
    let tip = staff_tip(host, me);
    let desperate = is_desperate(me);
    let bolts = if desperate { 3 } else { 1 };
    let yaw = (me.body_yaw(host).unwrap_or(0.0) as f64).to_radians();
    let tp = c::pos(host, t);
    let ty = c::body_y(host, t, 0.5);
    for i in 0..bolts {
        let spread = (i as f64 - (bolts - 1) as f64 / 2.0) * 1.5;
        let dir = [
            tp[0] - tip[0] + spread * yaw.cos(),
            ty - tip[1],
            tp[2] - tip[2] + spread * yaw.sin(),
        ];
        let mut extra = Compound::new();
        if desperate && i == 1 {
            extra.insert("dangerous".into(), Tag::Byte(1));
        }
        if let Some(id) = c::summon_hurting_projectile(
            host,
            &dimension,
            "minecraft:wither_skull",
            tip,
            dir,
            me,
            extra,
        ) {
            BOLTS.with(id, |owner| *owner = me.id());
        }
    }
    c::sound(host, me, "minecraft:entity.wither.shoot", 1.0, 0.8);
}

/// `Hooks::projectile_impact` for a Lich bolt: the wither skull's hit, then a blast that breaks no
/// blocks. True to cancel vanilla's impact.
pub fn projectile_impact(
    host: &mut dyn ServerHost,
    event: &mod_api::ProjectileImpactEvent<'_>,
) -> bool {
    if !BOLTS.contains(event.projectile) {
        return false;
    }
    let owner = BOLTS.read(event.projectile, |o| *o);
    BOLTS.forget(event.projectile);
    let Some(skull) = host.entity(event.projectile) else {
        return false;
    };
    let lich = host.entity(owner);
    if let Some(victim) = event.entity.and_then(|id| host.entity(id))
        && !is_lich_side(victim.id())
        && victim
            .hurt(host, "minecraft:wither_skull", 8.0, Some(skull), lich)
            .unwrap_or(false)
        && c::is_alive(host, victim)
        && host.living(victim).is_some()
    {
        // `WitherSkull.onHitEntity`: Wither II for 10 s (40 s on Hard).
        let hard = victim
            .level(host)
            .and_then(|l| l.difficulty(host))
            .is_some_and(|d| d == "hard");
        c::effect(
            host,
            victim,
            "minecraft:wither",
            if hard { 800 } else { 200 },
            1,
            false,
            true,
        );
    }
    if let Some(level) = skull.level(host) {
        let _ = level.explode(
            host,
            Some(skull),
            event.at,
            1.0,
            false,
            mod_api::ExplosionInteraction::None,
            Default::default(),
        );
    }
    skull.discard(host);
    true
}

fn ray_of_frost(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    let Some(t) = target.filter(|t| c::is_alive(host, *t)) else {
        return;
    };
    if !LivingRef::new(me)
        .has_line_of_sight(host, t)
        .unwrap_or(false)
    {
        return;
    }
    let tip = staff_tip(host, me);
    let tp = c::pos(host, t);
    let end = [tp[0], c::body_y(host, t, 0.5), tp[2]];
    let step = [end[0] - tip[0], end[1] - tip[1], end[2] - tip[2]];
    let len = (step[0] * step[0] + step[1] * step[1] + step[2] * step[2]).sqrt();
    let points = ((len * 3.0) as i32).max(4);
    for i in 0..=points {
        let f = i as f64 / points as f64;
        let p = [
            tip[0] + step[0] * f,
            tip[1] + step[1] * f,
            tip[2] + step[2] * f,
        ];
        c::particles(
            host,
            me,
            "minecraft:snowflake",
            p,
            2,
            [0.05, 0.05, 0.05],
            0.0,
        );
    }
    c::particles(
        host,
        me,
        "minecraft:item_snowball",
        end,
        12,
        [0.3, 0.4, 0.3],
        0.05,
    );
    c::sound(host, t, "minecraft:entity.player.hurt_freeze", 1.5, 0.8);
    c::sound(host, me, "minecraft:block.glass.break", 0.8, 1.6);
    chill(host, me, t, 7.0, 100, 2);
}

fn frost_nova(host: &mut dyn ServerHost, me: EntityRef) {
    let p = c::pos(host, me);
    c::particles(
        host,
        me,
        "minecraft:snowflake",
        [p[0], p[1] + 0.3, p[2]],
        48,
        [1.5, 0.05, 1.5],
        0.5,
    );
    let mid = c::body_y(host, me, 0.5);
    c::particles(
        host,
        me,
        "minecraft:item_snowball",
        [p[0], mid, p[2]],
        40,
        [1.5, 0.6, 1.5],
        0.1,
    );
    c::sound(host, me, "minecraft:block.powder_snow.break", 2.0, 0.5);
    c::sound(host, me, "minecraft:entity.evoker.cast_spell", 1.5, 0.6);
    let dc = save_dc(me);
    for victim in enemies_within(host, me, NOVA_RADIUS) {
        // CON save (one per nova): half damage and half the slow, but the shove lands either way.
        let creature = Creature::of(host, victim);
        let save = crate::d20::saves::of(creature, Ability::Con, dc)
            .label(FROST_NOVA_SAVE)
            .source(Some(me))
            .exposure_entity(Some(me), "nova", NOVA_WINDOW)
            .halves_damage()
            .on_success(FROST_NOVA_EFFECT)
            .roll(host);
        chill(host, me, victim, save.damage(8.0), save.duration(120), 3);
        let v = c::pos(host, victim);
        c::knockback(host, victim, 1.6, p[0] - v[0], p[2] - v[2]);
    }
}

/// Frost damage plus slowness and freezing (the powder snow overlay and its chip damage).
fn chill(
    host: &mut dyn ServerHost,
    me: EntityRef,
    victim: EntityRef,
    damage: f32,
    slow_ticks: i32,
    amplifier: i32,
) {
    victim.hurt(host, "minecraft:indirect_magic", damage, Some(me), Some(me));
    c::effect(
        host,
        victim,
        "minecraft:slowness",
        slow_ticks,
        amplifier,
        false,
        true,
    );
    // `getMinFreezeDamageTicks` is 140.
    let frozen = victim
        .ticks_frozen(host)
        .unwrap_or(0)
        .max(140 + slow_ticks * 2);
    victim.set_ticks_frozen(host, frozen);
}

fn enemies_within(host: &mut dyn ServerHost, me: EntityRef, radius: f64) -> Vec<EntityRef> {
    let p = c::pos(host, me);
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity().id());
    let r = radius + 1.0;
    let found = c::living_in(
        host,
        me,
        [p[0] - r, p[1] - r, p[2] - r],
        [p[0] + r, p[1] + r, p[2] + r],
    );
    found
        .into_iter()
        .filter(|e| {
            if !c::is_alive(host, *e)
                || is_lich_side(e.id())
                || c::dist_sq(c::pos(host, *e), p) > radius * radius
            {
                return false;
            }
            if c::as_player(host, *e).is_some() {
                return !c::is_untouchable_player(host, *e);
            }
            Some(e.id()) == target
                || e.kind(host)
                    .is_some_and(|k| k.id(host) == "minecraft:iron_golem")
        })
        .collect()
}

fn pick_minion(phase: usize, index: usize) -> &'static str {
    if phase >= 1 && c::rand_int(3) == 0 {
        return "minecraft:wither_skeleton";
    }
    if index % 2 == 1 {
        return if phase >= 1 && c::rand_f32() < 0.5 {
            "minecraft:stray"
        } else {
            "minecraft:skeleton"
        };
    }
    if c::rand_int(4) == 0 {
        "minecraft:husk"
    } else {
        "minecraft:zombie"
    }
}

fn raise_dead(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    let Some(level) = me.level(host) else {
        return;
    };
    let phase = phase(me);
    let wave = 2 + phase;
    let at = c::pos(host, me);
    // A consecrated altar nearby raises the dead at CONSECRATED_MINION_HEALTH.
    let block = at.map(|v| v.floor() as i32);
    let consecrated =
        crate::obstacles::divine::consecrated_near(&*host, level, block, CONSECRATED_RADIUS);
    for i in 0..wave {
        let kind = pick_minion(phase, i);
        let Some(spot) = c::standing_room(host, level, at, 2.0, 4.0, 16, 2, 3, 0.35, 1.99) else {
            continue;
        };
        let Some(minion) = level.spawn_mob(host, kind, spot, SpawnReason::MobSummoned) else {
            continue;
        };
        minion.add_tag(host, MINION_TAG);
        LICH_SIDE.with(minion.id(), |_| ());
        minions::mark(host, minion);
        if consecrated {
            let l = LivingRef::new(minion);
            if let Some(max) = l.max_health(host) {
                l.set_health(host, max * CONSECRATED_MINION_HEALTH);
            }
        }
        if let (Some(t), Some(m)) = (target.filter(|t| c::is_alive(host, *t)), host.mob(minion)) {
            m.set_target(host, Some(LivingRef::new(t)));
        }
        c::particles(
            host,
            minion,
            "minecraft:soul",
            [spot[0], spot[1] + 0.2, spot[2]],
            15,
            [0.4, 0.2, 0.4],
            0.03,
        );
        let mid = c::body_y(host, minion, 0.5);
        c::particles(
            host,
            minion,
            "minecraft:large_smoke",
            [spot[0], mid, spot[2]],
            10,
            [0.3, 0.6, 0.3],
            0.01,
        );
    }
    c::sound(host, me, "minecraft:entity.evoker.cast_spell", 2.0, 0.5);
    c::sound(host, me, "minecraft:entity.zombie_villager.cure", 0.6, 0.5);
}

// ---- Phylactery ----

pub struct PhylacteryPart;

#[mod_api::horizon_part]
impl EntityPart for PhylacteryPart {
    fn register_goals(&self, _goals: &mut GoalRegistrar<'_>) {}

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if !c::is_alive(host, me) {
            return;
        }
        phylactery_tick(host, me);
    }
}

fn find_lich(host: &mut dyn ServerHost, phyl: EntityRef) -> Option<EntityRef> {
    let (id, uuid) = PHYLS.read(phyl.id(), |p| (p.lich_id, p.saved.lich));
    let found = id
        .and_then(|id| host.entity(id))
        .or_else(|| uuid.and_then(|u| host.entity_by_uuid(mod_api::EntityUuid(u))))
        .filter(|e| c::is_alive(host, *e) && e.kind(host).is_some_and(|k| k.id(host) == LICH));
    PHYLS.with(phyl.id(), |p| p.lich_id = found.map(|e| e.id()));
    found
}

fn save_phyl(host: &mut dyn ServerHost, phyl: EntityRef) {
    let saved = PHYLS.read(phyl.id(), |p| p.saved.clone());
    let _ = PHYL_SAVED.set(host, Holder::Entity(phyl.id()), saved);
}

fn phylactery_tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !PHYLS.read(me.id(), |p| p.loaded) {
        let saved = PHYL_SAVED
            .get(host, Holder::Entity(me.id()))
            .unwrap_or_default();
        PHYLS.with(me.id(), |p| {
            p.loaded = true;
            p.saved = saved;
        });
        let _ = sync::set_flag(host, me, 1, is_reforming(me.id()));
    }
    // `checkDespawn`: gone on Peaceful.
    if me
        .level(host)
        .and_then(|l| l.difficulty(host))
        .is_some_and(|d| d == "peaceful")
    {
        me.discard(host);
        return;
    }
    // It can't be pushed or have status effects (TODO(horizon-api): no per-entity push or effect
    // immunity; held in place and cleared here).
    if let Some(v) = me.velocity(host) {
        me.set_velocity(host, [0.0, v[1].min(0.0), 0.0]);
    }
    let effects = LivingRef::new(me).effects(host).unwrap_or_default();
    for fx in effects {
        LivingRef::new(me).remove_effect(host, fx.id);
    }
    me.set_ticks_frozen(host, 0);
    let hits = PHYLS.with(me.id(), |p| std::mem::take(&mut p.hits));
    for attacker in hits {
        if let (Some(a), Some(lich)) = (host.entity(attacker), find_lich(host, me))
            && host.living(a).is_some()
        {
            defend_phylactery(host, lich, me, a);
        }
    }
    let age = me.tick_count(host).unwrap_or(0);
    let p = c::pos(host, me);
    if age % 20 == 0 {
        let y = c::body_y(host, me, 0.8);
        c::particles(
            host,
            me,
            "minecraft:soul_fire_flame",
            [p[0], y, p[2]],
            1,
            [0.15, 0.15, 0.15],
            0.005,
        );
    }
    let left = PHYLS.read(me.id(), |p| p.saved.reform_ticks);
    if left >= 0 {
        let angle = age as f64 * 0.4;
        let y = c::body_y(host, me, 0.6);
        c::particles(
            host,
            me,
            "minecraft:soul",
            [p[0] + angle.cos() * 0.8, y, p[2] + angle.sin() * 0.8],
            1,
            [0.0, 0.05, 0.0],
            0.01,
        );
        if left % 100 == 0 && left > 0 {
            c::sound(host, me, "minecraft:block.beacon.ambient", 2.0, 0.5);
        }
        PHYLS.with(me.id(), |p| p.saved.reform_ticks -= 1);
        if left == 0 {
            reform_lich(host, me);
        }
        if age % 20 == 0 {
            save_phyl(host, me);
        }
    }
}

/// The linked Lich died: its soul flies here and it reforms in [`REFORM_TICKS`].
fn begin_reform(host: &mut dyn ServerHost, phyl: EntityRef, lich: EntityRef) {
    let lair = LICHES.read(lich.id(), |l| l.saved.lair);
    PHYLS.with(phyl.id(), |p| {
        p.saved.reform_ticks = REFORM_TICKS;
        p.saved.lair = lair;
    });
    save_phyl(host, phyl);
    phyl.add_tag(host, REFORMING_TAG);
    let _ = sync::set_flag(host, phyl, 1, true);
    // A trail of souls from the body to the phylactery.
    let a = [
        c::pos(host, lich)[0],
        c::body_y(host, lich, 0.6),
        c::pos(host, lich)[2],
    ];
    let b = [
        c::pos(host, phyl)[0],
        c::body_y(host, phyl, 0.7),
        c::pos(host, phyl)[2],
    ];
    for i in 0..=20 {
        let t = i as f64 / 20.0;
        let p = [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ];
        c::particles(host, phyl, "minecraft:soul", p, 2, [0.1, 0.1, 0.1], 0.01);
    }
    c::sound(host, phyl, "minecraft:particle.soul_escape", 3.0, 0.6);
}

fn reform_lich(host: &mut dyn ServerHost, phyl: EntityRef) {
    let lair = PHYLS.with(phyl.id(), |p| {
        p.saved.reform_ticks = -1;
        p.saved.lair
    });
    save_phyl(host, phyl);
    phyl.remove_tag(host, REFORMING_TAG);
    let _ = sync::set_flag(host, phyl, 1, false);
    let Some(level) = phyl.level(host) else {
        return;
    };
    let p = c::pos(host, phyl);
    let angle = c::rand_f32() as f64 * std::f64::consts::TAU;
    let mut at = [p[0] + angle.cos() * 1.5, p[1], p[2] + angle.sin() * 1.5];
    if level
        .has_collisions(
            host,
            [
                at[0] - 0.45,
                at[1],
                at[2] - 0.45,
                at[0] + 0.45,
                at[1] + 2.5,
                at[2] + 0.45,
            ],
        )
        .unwrap_or(true)
    {
        at = p;
    }
    let Some(lich) = level.spawn_mob(host, LICH, at, SpawnReason::MobSummoned) else {
        return;
    };
    // TODO(horizon-api): no custom-name read on a live entity, so a named Lich comes back unnamed.
    if let Some(mob) = host.mob(lich) {
        mob.set_persistence_required(host);
    }
    LICHES.with(lich.id(), |l| {
        l.loaded = true;
        l.saved.lair = lair;
    });
    if let Some((centre, leash)) = lair {
        set_lair(host, lich, centre, leash);
    }
    link(host, lich, phyl);
    // A dungeon's boss stays its dungeon's boss: the room's ward finds it again by these tags.
    for tag in phyl.tags(host).unwrap_or_default() {
        if tag.starts_with("dndclasses.dungeon") {
            lich.add_tag(host, &tag);
        }
    }
    let mid = c::body_y(host, lich, 0.5);
    c::particles(
        host,
        lich,
        "minecraft:soul_fire_flame",
        [at[0], mid, at[2]],
        60,
        [0.5, 1.0, 0.5],
        0.05,
    );
    c::particles(
        host,
        lich,
        "minecraft:large_smoke",
        [at[0], mid, at[2]],
        30,
        [0.5, 1.0, 0.5],
        0.02,
    );
    c::sound(host, lich, "minecraft:entity.wither.spawn", 1.0, 1.4);
    speak(host, lich, "reform", vec![]);
    dread_presence(host, lich);
    let players = level.online_players(host).unwrap_or_default();
    let mut nearest: Option<(f64, PlayerRef)> = None;
    for player in players {
        let d = c::dist_sq(c::pos(host, player.entity()), at);
        if d <= 24.0 * 24.0 && nearest.is_none_or(|(nd, _)| d < nd) {
            nearest = Some((d, player));
        }
    }
    if let Some((_, player)) = nearest
        && !c::is_untouchable_player(host, player.entity())
        && let Some(mob) = host.mob(lich)
    {
        mob.set_target(host, Some(LivingRef::new(player.entity())));
    }
}

fn phylactery_death(host: &mut dyn ServerHost, me: EntityRef) {
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.6);
    c::particles(
        host,
        me,
        "minecraft:soul",
        [p[0], y, p[2]],
        40,
        [0.4, 0.4, 0.4],
        0.08,
    );
    c::sound(host, me, "minecraft:block.glass.break", 2.0, 0.5);
    c::sound(host, me, "minecraft:entity.wither.death", 0.6, 1.6);
    if is_reforming(me.id()) {
        // The Lich had nowhere left to go: this is its true death.
        if let Some(player) = LivingRef::new(me)
            .kill_credit(host)
            .and_then(|k| c::as_player(host, k))
        {
            boss::grant_advancement(host, player, ADVANCEMENT);
        }
        broadcast(
            host,
            me,
            speech(
                Text::translate("entity.dndclasses.lich", vec![]),
                "unmade",
                vec![],
            ),
        );
    } else if let Some(lich) = find_lich(host, me) {
        let attacker = LivingRef::new(me).last_attacker(host);
        on_phylactery_destroyed(host, lich, attacker);
    }
}

/// Registers the Lich's saves for creature study (`BossSaves` entries).
pub fn register_saves() {
    crate::d20::saves::register_mob_save(
        LICH,
        FROST_NOVA_SAVE,
        Ability::Con,
        BOSS_DC,
        true,
        FROST_NOVA_EFFECT,
    );
    crate::d20::saves::register_mob_save(
        LICH,
        DREAD_SAVE,
        Ability::Wis,
        BOSS_DC,
        false,
        DREAD_EFFECT,
    );
}

// ---- Client ----

pub struct LichVisual;

impl GeoVisual for LichVisual {
    fn asset(&self) -> &'static str {
        "lich"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/lich"
    }
    fn base_transition(&self) -> f32 {
        5.0
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.moving { "walk" } else { "idle" })
    }
}

pub struct PhylacteryVisual;

impl GeoVisual for PhylacteryVisual {
    fn asset(&self) -> &'static str {
        "phylactery"
    }
    fn texture(&self, _: &AnimView<'_>) -> &'static str {
        "dndclasses:entity/phylactery"
    }
    fn base_transition(&self) -> f32 {
        5.0
    }
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str> {
        Some(if view.has(1) { "reform" } else { "idle" })
    }
    fn death_rotation(&self) -> f32 {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldowns_follow_the_phases() {
        assert_eq!(cooldown(Spell::WitherBolt, 0), 50);
        assert_eq!(cooldown(Spell::RaiseDead, 0), 400);
        assert_eq!(cooldown(Spell::RaiseDead, 1), 300);
        assert_eq!(cooldown(Spell::RaiseDead, 2), 180);
        assert_eq!(cooldown(Spell::FrostNova, 2), 84);
    }

    #[test]
    fn minion_caps() {
        assert_eq!(max_minions(0), 4);
        assert_eq!(max_minions(1), 6);
        assert_eq!(max_minions(2), 8);
    }
}
