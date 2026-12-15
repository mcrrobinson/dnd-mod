//! The Ancient Red Dragon (Java `AncientDragonEntity`, `AncientRedDragonEntity`, `AncientDragonAttackGoal`,
//! `AncientFireBreath`, `LegendaryActions`, `AncientSaves`, `AncientDragonNames`, `ChromaticColor.RED`): the
//! endgame boss of the volcanic caldera.
//!
//! - **Frightful Presence**: at the fight's start, every 30 s and on entering Molten Fury, players within 48 blocks
//!   who can see it make a WIS save or are Frightened; a success makes them immune for the rest of the fight.
//! - **Breath**: a 28-block cone; a breath spends it, and every 3 s it rolls a d6 to recharge (5-6, 4-6 in Molten
//!   Fury).
//! - **Legendary Resistance** (3 a day) and **legendary actions** (tail, wing, detect: 3 points, back every 6 s).
//! - **Lair actions** ([`super::lair_actions`]) within 64 blocks of its lair, every 20 / 14 / 10 s by phase.
//! - **Phases**: below 60% "The Mountain Answers" (calls its kobolds), below 30% "Molten Fury" (+15% speed).
//! - The fight in the air (circling, diving to breathe), landing beside its foe, and on the ground; it flies home
//!   when drawn more than 96 blocks from its lair and rests on its perch between fights.

use mod_api::{
    AttachmentCodec, AttachmentType, AttributeModifier, AttributeOperation, BossBarColor,
    BossBarOverlay, Compound, EntityRef, Holder, LivingRef, ModifierLifetime, PlayerRef,
    ServerHost, Text,
};

use super::breath::{self, Element, Spec};
use super::lair_actions::{self, Effect};
use crate::core::{Ability, nbt};
use crate::d20::Creature;
use crate::d20::conditions::{self, Condition};
use crate::entities::boss::legendary::{self, LegendaryResistance};
use crate::entities::boss::{self, BossFight, Phase};
use crate::entities::common::spec::{self, GoalList};
use crate::entities::common::{self as c, Brains, placed};

/// `AncientDragonEntity.SCALE`: drawn 2.5 times `ancient_dragon.geo.json`.
pub const SCALE: f32 = 2.5;
pub const FLY_SPEED: f64 = 0.65;
pub const BITE_COOLDOWN: i32 = 30;
pub const BITE_RANGE: f64 = 10.0;
pub const XP: i32 = 500;
pub const FRIGHT_RADIUS: f64 = 48.0;
pub const FRIGHT_INTERVAL: i32 = 600;
pub const FRIGHT_TICKS: i32 = 200;
pub const FRIGHT_REPEAT_TICKS: i32 = 60;
pub const RECHARGE_TICKS: i32 = 60;
pub const RECHARGE_ON: i32 = 5;
pub const RECHARGE_ON_FURY: i32 = 4;
pub const LAIR_RADIUS: f64 = 64.0;
pub const LAIR_INTERVALS: [i32; 3] = [400, 280, 200];
pub const LEASH: f64 = 96.0;
pub const WAKE_RANGE: f64 = 40.0;
pub const BAR_RANGE: f64 = 96.0;
pub const QUIET_RESET_TICKS: i32 = 1200;
pub const FURY_SPEED_BONUS: f64 = 0.15;
pub const KOBOLD_STRENGTH_TICKS: i32 = 1200;
const FURY_SPEED_ID: &str = "dndclasses:ancient_fury_speed";

/// `AncientSaves`.
pub const FIRE_BREATH_DC: i32 = 18;
pub const FRIGHTFUL_PRESENCE_DC: i32 = 17;
pub const WING_ATTACK_DC: i32 = 18;
const FRIGHTFUL_PRESENCE: &str = "save.dndclasses.frightful_presence";
const FRIGHTFUL_PRESENCE_EFFECT: &str = "save.dndclasses.effect.frightful_presence";
const WING_ATTACK: &str = "save.dndclasses.wing_attack";
const WING_ATTACK_EFFECT: &str = "save.dndclasses.effect.wing_attack";

/// `AncientFireBreath`: 28 blocks, 15 degrees either side, a 20-tick inhale, 50 ticks of flame, 7 damage.
pub const BREATH: Spec = Spec {
    element: Element::Ancient,
    range: 28.0,
    damage: 7.0,
    dc: FIRE_BREATH_DC,
    windup: 20,
    flame: 50,
    cone_deg: 15.0,
    mouth: [10.0, 4.7],
};

/// `AncientDragonAttackGoal`.
pub const CIRCLE_RADIUS: f64 = 24.0;
pub const CIRCLE_HEIGHT: f64 = 16.0;
pub const DIVE_RADIUS: f64 = 14.0;
pub const DIVE_HEIGHT: f64 = 9.0;
pub const BREATH_START: f64 = 24.0;
pub const AIR_TICKS: i32 = 400;
pub const GROUND_TICKS: i32 = 200;
pub const GROUND_TICKS_LATER: i32 = 300;
const LANDING_TIMEOUT: i32 = 160;
const ROOF_CHECK: i32 = 6;

/// `LegendaryActions`.
pub const POINTS: i32 = 3;
pub const REFILL_TICKS: i32 = 120;
pub const MIN_GAP: i32 = 20;
pub const TAIL_RANGE: f64 = 14.0;
pub const TAIL_DAMAGE: f32 = 12.0;
pub const TAIL_KNOCKBACK: f64 = 1.6;
pub const WING_RANGE: f64 = 15.0;
pub const WING_CLOSE: f64 = 8.0;
pub const WING_DAMAGE: f32 = 10.0;
pub const WING_KNOCKBACK: f64 = 2.0;
pub const WING_KNOCKBACK_SAVED: f64 = 0.8;
pub const WING_PRONE_TICKS: i32 = 40;
pub const WING_LIFT: f64 = 1.3;
pub const DETECT_GLOW_TICKS: i32 = 60;
const FRONT_HALF_ARC: f64 = 60.0;

/// `ChromaticColor.RED`'s name syllables.
const SYLLABLES: [&[&str]; 3] = [
    &["Khar", "Vyr", "Ash", "Ign", "Mor"],
    &["zan", "rak", "kel", "tor", "a"],
    &["thrax", "rath", "loth", "ion", "axis"],
];

pub const ATTRIBUTES: &[(&str, f64)] = &[
    ("minecraft:max_health", 700.0),
    ("minecraft:movement_speed", 0.32),
    ("minecraft:attack_damage", 20.0),
    ("minecraft:armor", 14.0),
    ("minecraft:armor_toughness", 8.0),
    ("minecraft:knockback_resistance", 1.0),
    ("minecraft:follow_range", 96.0),
];

/// `AncientDragonEntity.ANCIENT_DRAGONS` (`#dndclasses:ancient_dragons`).
// TODO(horizon-api): no entity type tag reads; the tag's members are listed.
pub const ANCIENT_DRAGONS: &[&str] = &[super::ANCIENT_RED_DRAGON];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Air,
    Landing,
    Ground,
}

#[derive(Clone, Debug, Default)]
struct Ancient {
    loaded: bool,
    named: bool,
    resistance: LegendaryResistance,
    points: i32,
    refill: i32,
    gap: i32,
    fright_immune: Vec<u128>,
    effects: Vec<Effect>,
    breath_spent: bool,
    recharge: i32,
    fright_timer: i32,
    lair_timer: i32,
    last_lair: Option<usize>,
    fight_on: bool,
    quiet: i32,
    last_day: i64,
    wingbeat: i32,
    returning: bool,
    perch: Option<[i32; 3]>,
    mode: Mode,
    mode_ticks: i32,
    cooldown: i32,
    circle: f64,
    just_landed: bool,
    attacking: bool,
}

static BRAINS: Brains<Ancient> = Brains::new();

pub fn forget(id: u32) {
    BRAINS.forget(id);
}

pub fn clear() {
    BRAINS.clear();
}

/// Saved: its Legendary Resistance and actions left, whether its breath is charged, and whether it was named.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Saved {
    resistance: i32,
    points: i32,
    spent: bool,
    named: bool,
}

static SAVED: AttachmentType<Option<Saved>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "ancient_dragon",
    default: || None,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            if let Some(s) = s {
                nbt::put_int(&mut c, "LegendaryResistance", s.resistance);
                nbt::put_int(&mut c, "LegendaryActions", s.points);
                nbt::put_int(&mut c, "BreathSpent", s.spent as i32);
                nbt::put_int(&mut c, "Named", s.named as i32);
            }
            Ok(c)
        },
        decode: |c| {
            Ok(nbt::int(c, "LegendaryResistance").map(|r| Saved {
                resistance: r,
                points: nbt::int_or(c, "LegendaryActions", POINTS),
                spent: nbt::int_or(c, "BreathSpent", 0) != 0,
                named: nbt::int_or(c, "Named", 0) != 0,
            }))
        },
    }),
    copy_on_death: false,
    sync: false,
};

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let s = BRAINS.read(me.id(), |b| Saved {
        resistance: b.resistance.left,
        points: b.points,
        spent: b.breath_spent,
        named: b.named,
    });
    let _ = SAVED.set(host, Holder::Entity(me.id()), Some(s));
}

pub fn is_mountain_phase(id: u32) -> bool {
    boss::phase(id) >= 1
}

pub fn is_molten_fury(id: u32) -> bool {
    boss::phase(id) >= 2
}

/// `isAlly` beyond itself: its own kind and the kobolds that serve it.
pub fn is_ally_kind(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let kind = super::kind_id(host, e);
    ANCIENT_DRAGONS.contains(&kind.as_str()) || crate::entities::kobolds::is_kobold(e.id())
}

fn foe(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef) -> bool {
    c::is_alive(host, e)
        && e.id() != me.id()
        && !c::is_untouchable_player(host, e)
        && !super::is_ally(host, me, e)
}

// ---- Specs ----

pub fn goals() -> GoalList {
    vec![
        (1, spec::swim()),
        (6, spec::look_at_player(16.0)),
        (7, spec::look_around()),
    ]
}

/// `RevengeGoal`; the wake-up within [`WAKE_RANGE`] of a player is the tick's.
pub fn targets() -> GoalList {
    vec![(1, spec::revenge(false))]
}

pub static FIGHT: BossFight = BossFight {
    range: BAR_RANGE,
    music: Some("dndclasses:music.ancient_fight"),
    advancement: Some("dndclasses:wyrmslayer"),
    phases: &[
        Phase {
            below: 0.6,
            color: BossBarColor::Purple,
            on_enter: enter_mountain,
        },
        Phase {
            below: 0.3,
            color: BossBarColor::Yellow,
            on_enter: enter_fury,
        },
    ],
    active_when: Some(super::wild),
    title: Some(bar_title),
    ..BossFight::new(BossBarColor::Red, BossBarOverlay::Notched10)
};

/// "Kharzanthrax, Ancient Red Dragon ◆◆◆".
fn bar_title(host: &mut dyn ServerHost, me: EntityRef) -> Text {
    let kind = Text::translate("entity.dndclasses.ancient_red_dragon", vec![]);
    let named = BRAINS.read(me.id(), |b| b.named);
    let name = if named {
        Text::translate(
            "boss.dndclasses.ancient_bar.named",
            vec![Text::literal(me.name(host).unwrap_or_default()), kind],
        )
    } else {
        kind
    };
    let diamonds = BRAINS.read(me.id(), |b| b.resistance.diamonds());
    Text::translate(
        "boss.dndclasses.ancient_bar",
        vec![name, Text::literal(diamonds)],
    )
}

/// `AncientDragonNames.roll`: one syllable from each table.
pub fn roll_name(mut pick: impl FnMut(usize) -> usize) -> String {
    SYLLABLES.iter().map(|t| t[pick(t.len())]).collect()
}

pub fn on_join(host: &mut dyn ServerHost, me: EntityRef, _fresh: bool) {
    let saved = SAVED.get(host, Holder::Entity(me.id())).ok().flatten();
    let perch = placed::home(host, me).pos;
    BRAINS.with(me.id(), |b| {
        b.loaded = true;
        b.resistance = LegendaryResistance::new(3);
        b.points = POINTS;
        b.last_day = -1;
        b.perch = perch;
        if let Some(s) = saved {
            b.resistance.load(s.resistance);
            b.points = s.points.clamp(0, POINTS);
            b.breath_spent = s.spent;
            b.named = s.named;
        }
    });
    if let Some(mob) = host.mob(me) {
        mob.set_persistence_required(host);
    }
}

/// `speak`: a line to every player within [`BAR_RANGE`] blocks.
fn speak(host: &mut dyn ServerHost, me: EntityRef, line: &str, color: &str) {
    let name = me.name(host).unwrap_or_default();
    let mut text = Text::translate(
        "entity.dndclasses.ancient_dragon.say",
        vec![
            Text::literal(name),
            Text::translate(
                format!("entity.dndclasses.ancient_dragon.say.{line}"),
                vec![],
            ),
        ],
    );
    text.style.color = Some(color.into());
    let p = c::pos(host, me);
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        if c::dist_sq(c::pos(host, player.entity()), p) < BAR_RANGE * BAR_RANGE {
            let _ = player.tell(host, text.clone());
        }
    }
}

fn target_of(host: &mut dyn ServerHost, me: EntityRef) -> Option<EntityRef> {
    host.mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
}

fn enter_mountain(host: &mut dyn ServerHost, me: EntityRef) {
    let t = target_of(host, me);
    c::log_action(host, me, "phase_1", t);
    speak(host, me, "phase_mountain", "dark_purple");
    c::sound(host, me, "dndclasses:ancient_roar", 6.0, 0.9);
    // Every kobold within the lair radius turns on its foe, emboldened.
    let Some(foe) = t else {
        return;
    };
    let (min, max) = c::box_grown(host, me, LAIR_RADIUS);
    for k in c::living_in(host, me, min, max) {
        if crate::entities::kobolds::is_kobold(k.id()) && c::is_alive(host, k) {
            if let Some(mob) = host.mob(k) {
                mob.set_target(host, Some(LivingRef::new(foe)));
            }
            c::effect(
                host,
                k,
                "minecraft:strength",
                KOBOLD_STRENGTH_TICKS,
                0,
                false,
                true,
            );
        }
    }
}

fn enter_fury(host: &mut dyn ServerHost, me: EntityRef) {
    let t = target_of(host, me);
    c::log_action(host, me, "phase_2", t);
    speak(host, me, "phase_fury", "gold");
    if let Ok(id) = mod_api::Identifier::parse(FURY_SPEED_ID) {
        let living = LivingRef::new(me);
        let has = living
            .attribute_modifiers(host, "minecraft:movement_speed")
            .is_some_and(|m| m.iter().any(|m| m.id == id));
        if !has {
            let modifier =
                AttributeModifier::new(id, FURY_SPEED_BONUS, AttributeOperation::AddMultipliedBase);
            living.add_attribute_modifier(
                host,
                "minecraft:movement_speed",
                modifier,
                ModifierLifetime::Permanent,
            );
        }
    }
    BRAINS.with(me.id(), |b| {
        b.fright_immune.clear();
        b.fright_timer = 0;
    });
    frightful_presence(host, me);
}

/// `wakeForHoard`: someone opened a chest in its hoard hall; it turns on them and roars.
pub fn wake_for_hoard(host: &mut dyn ServerHost, me: EntityRef, thief: PlayerRef) {
    if !c::is_alive(host, me) || c::is_untouchable_player(host, thief.entity()) {
        return;
    }
    let was = target_of(host, me).is_some_and(|t| t.id() == thief.entity().id());
    BRAINS.with(me.id(), |b| b.returning = false);
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, Some(LivingRef::new(thief.entity())));
    }
    c::log_action(host, me, "hoard_wake", Some(thief.entity()));
    if !was {
        c::sound(host, me, "dndclasses:ancient_roar", 8.0, 0.7);
        frightful_presence(host, me);
    }
}

/// `frightfulPresence`.
fn frightful_presence(host: &mut dyn ServerHost, me: EntityRef) {
    let t = target_of(host, me);
    c::log_action(host, me, "frightful_presence", t);
    c::sound(host, me, "dndclasses:ancient_roar", 6.0, 1.0);
    let p = c::pos(host, me);
    let y = c::body_y(host, me, 0.5);
    for i in 0..64 {
        let a = i as f64 / 64.0 * std::f64::consts::TAU;
        c::particles(
            host,
            me,
            "minecraft:large_smoke",
            [p[0], y, p[2]],
            0,
            [a.cos(), 0.02, a.sin()],
            0.8,
        );
    }
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        let e = player.entity();
        if !c::is_alive(host, e)
            || c::is_untouchable_player(host, e)
            || c::dist_sq(c::pos(host, e), p) > FRIGHT_RADIUS * FRIGHT_RADIUS
        {
            continue;
        }
        if BRAINS.read(me.id(), |b| b.fright_immune.contains(&player.uuid()))
            || !LivingRef::new(me)
                .has_line_of_sight(host, e)
                .unwrap_or(false)
        {
            continue;
        }
        let creature = Creature::player(player);
        let save = crate::d20::saves::of(creature, Ability::Wis, FRIGHTFUL_PRESENCE_DC)
            .label(FRIGHTFUL_PRESENCE)
            .source(Some(me))
            .exposure_entity(Some(me), "frightful_presence", 20)
            .tags(&["fear", "dragon"])
            .on_success(FRIGHTFUL_PRESENCE_EFFECT)
            .on_failure("save.dndclasses.effect.frightful_presence.failure")
            .roll(host);
        if !save.fresh {
            continue;
        }
        if save.succeeded() {
            BRAINS.with(me.id(), |b| b.fright_immune.push(player.uuid()));
        } else {
            conditions::of(creature, Condition::Frightened)
                .source(host, Some(me))
                .key("frightful_presence")
                .ticks(FRIGHT_TICKS)
                .repeat_save(Ability::Wis, FRIGHTFUL_PRESENCE_DC, FRIGHT_REPEAT_TICKS)
                .save_label(FRIGHTFUL_PRESENCE)
                .save_tags(&["fear", "dragon"])
                .apply(host);
        }
    }
}

/// Wakes on a player within [`WAKE_RANGE`] it can see (the Java's `ActiveTargetGoal` with that predicate).
fn wake(host: &mut dyn ServerHost, me: EntityRef) {
    let p = c::pos(host, me);
    let mut best: Option<(f64, PlayerRef)> = None;
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        let e = player.entity();
        let d = c::dist_sq(c::pos(host, e), p);
        if d > WAKE_RANGE * WAKE_RANGE
            || !foe(host, me, e)
            || !LivingRef::new(me)
                .has_line_of_sight(host, e)
                .unwrap_or(false)
        {
            continue;
        }
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, player));
        }
    }
    if let (Some((_, player)), Some(mob)) = (best, host.mob(me)) {
        mob.set_target(host, Some(LivingRef::new(player.entity())));
    }
}

/// `AncientDragonEntity.serverTick` plus the goals (`ReturnHomeGoal`, `AncientDragonAttackGoal`, `PerchGoal`).
pub fn tick(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    if !BRAINS.read(me.id(), |b| b.loaded) {
        on_join(host, me, false);
    }
    let age = me.tick_count(host).unwrap_or(0);
    if !BRAINS.read(me.id(), |b| b.named) {
        let name = roll_name(|n| c::rand_int(n as i32) as usize);
        if me.set_custom_name(host, Some(Text::literal(name))).is_ok() {
            BRAINS.with(me.id(), |b| b.named = true);
            save(host, me);
        }
    }
    // Its Legendary Resistance comes back each dawn.
    let day = me.level(host).and_then(|l| l.day_time(host)).unwrap_or(0) / 24000;
    BRAINS.with(me.id(), |b| {
        if b.last_day >= 0 && day != b.last_day {
            b.resistance.refill();
        }
        b.last_day = day;
    });
    let on_ground = me.on_ground(host).unwrap_or(true);
    if !on_ground
        && BRAINS.with(me.id(), |b| {
            b.wingbeat += 1;
            let beat = b.wingbeat >= 24;
            if beat {
                b.wingbeat = 0;
            }
            beat
        })
    {
        c::sound(
            host,
            me,
            "dndclasses:ancient_wingbeat",
            4.0,
            0.9 + c::rand_f32() * 0.1,
        );
    }
    let lair = super::lair(me.id());
    let p = c::pos(host, me);
    if let Some(l) = lair
        && !BRAINS.read(me.id(), |b| b.returning)
        && (l[0] as f64 + 0.5 - p[0]).powi(2) + (l[2] as f64 + 0.5 - p[2]).powi(2) > LEASH * LEASH
    {
        BRAINS.with(me.id(), |b| b.returning = true);
        if let Some(mob) = host.mob(me) {
            mob.set_target(host, None);
        }
        c::log_action(host, me, "return_home", None);
    }
    if target.is_none() && age % 10 == 0 && !BRAINS.read(me.id(), |b| b.returning) {
        wake(host, me);
    }

    let returning = BRAINS.read(me.id(), |b| b.returning);
    let fighting = FIGHT.is_fighting_player(host, me) && !returning;
    if fighting && !BRAINS.read(me.id(), |b| b.fight_on) {
        start_fight(host, me);
    }
    BRAINS.with(me.id(), |b| b.fight_on = fighting);
    tick_effects(host, me);
    if fighting {
        fight_tick(host, me);
    } else {
        let reset = BRAINS.with(me.id(), |b| {
            b.quiet += 1;
            if b.quiet == QUIET_RESET_TICKS {
                b.resistance.refill();
                b.points = POINTS;
                b.refill = 0;
                b.fright_immune.clear();
                true
            } else {
                false
            }
        });
        if reset {
            save(host, me);
        }
    }

    // The goals.
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t));
    if returning {
        return_home(host, me);
    } else if let Some(t) = target {
        if !BRAINS.with(me.id(), |b| std::mem::replace(&mut b.attacking, true)) {
            start_attack(host, me, t, on_ground);
        }
        attack(host, me, t, on_ground);
    } else {
        BRAINS.with(me.id(), |b| b.attacking = false);
        perch(host, me, on_ground);
    }
}

fn start_fight(host: &mut dyn ServerHost, me: EntityRef) {
    let t = target_of(host, me);
    c::log_action(host, me, "fight_start", t);
    BRAINS.with(me.id(), |b| {
        b.breath_spent = false;
        b.fright_timer = 0;
        b.lair_timer = 0;
    });
    if boss::phase(me.id()) == 0 {
        speak(host, me, "start", "red");
    }
    frightful_presence(host, me);
}

fn fight_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let (fright, recharge) = BRAINS.with(me.id(), |b| {
        b.quiet = 0;
        if b.points < POINTS {
            b.refill += 1;
            if b.refill >= REFILL_TICKS {
                b.points = POINTS;
                b.refill = 0;
            }
        }
        if b.gap > 0 {
            b.gap -= 1;
        }
        b.fright_timer += 1;
        let fright = b.fright_timer >= FRIGHT_INTERVAL;
        if fright {
            b.fright_timer = 0;
        }
        let mut recharge = false;
        if b.breath_spent {
            b.recharge += 1;
            if b.recharge >= RECHARGE_TICKS {
                b.recharge = 0;
                recharge = true;
            }
        }
        (fright, recharge)
    });
    if fright {
        frightful_presence(host, me);
    }
    if recharge {
        let roll = 1 + c::rand_int(6);
        let needed = if is_molten_fury(me.id()) {
            RECHARGE_ON_FURY
        } else {
            RECHARGE_ON
        };
        let charged = roll >= needed;
        BRAINS.with(me.id(), |b| b.breath_spent = !charged);
        let line = format!(
            "breath_recharge {roll} ({})",
            if charged { "charged" } else { "spent" }
        );
        c::log_action(host, me, &line, None);
    }
    if in_lair(host, me) {
        let interval = LAIR_INTERVALS[boss::phase(me.id()).min(LAIR_INTERVALS.len() - 1)];
        let run = BRAINS.with(me.id(), |b| {
            b.lair_timer += 1;
            let run = b.lair_timer >= interval;
            if run {
                b.lair_timer = 0;
            }
            run
        });
        if run {
            run_lair_action(host, me);
        }
    }
}

fn in_lair(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    super::lair(me.id()).is_some_and(|l| {
        let centre = [l[0] as f64 + 0.5, l[1] as f64 + 0.5, l[2] as f64 + 0.5];
        c::dist_sq(c::pos(host, me), centre) <= LAIR_RADIUS * LAIR_RADIUS
    })
}

/// Players within [`LAIR_RADIUS`] of the lair centre.
pub fn players_in_lair(host: &mut dyn ServerHost, me: EntityRef) -> Vec<PlayerRef> {
    let Some(l) = super::lair(me.id()) else {
        return Vec::new();
    };
    let centre = [l[0] as f64 + 0.5, l[1] as f64 + 0.5, l[2] as f64 + 0.5];
    me.level(host)
        .and_then(|lv| lv.online_players(host))
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            let e = p.entity();
            c::is_alive(host, e)
                && !p.is_spectator(host).unwrap_or(false)
                && c::dist_sq(c::pos(host, e), centre) <= LAIR_RADIUS * LAIR_RADIUS
        })
        .collect()
}

fn run_lair_action(host: &mut dyn ServerHost, me: EntityRef) {
    let in_lair = players_in_lair(host, me);
    let last = BRAINS.read(me.id(), |b| b.last_lair);
    let mut choices: Vec<usize> = (0..lair_actions::RED.len()).collect();
    if choices.len() > 1
        && let Some(l) = last
    {
        choices.retain(|i| *i != l);
    }
    let pick = choices[c::rand_int(choices.len() as i32) as usize];
    BRAINS.with(me.id(), |b| b.last_lair = Some(pick));
    let action = lair_actions::RED[pick];
    let t = target_of(host, me);
    c::log_action(host, me, &format!("lair_{}", action.id()), t);
    let effects = action.run(host, me, &in_lair);
    BRAINS.with(me.id(), |b| b.effects.extend(effects));
}

fn tick_effects(host: &mut dyn ServerHost, me: EntityRef) {
    let mut effects = BRAINS.with(me.id(), |b| std::mem::take(&mut b.effects));
    effects.retain_mut(|e| !e.tick(host, me));
    BRAINS.with(me.id(), |b| {
        effects.append(&mut b.effects);
        b.effects = effects;
    });
}

/// `breathe`: breathes on the target if the breath is charged; true if it started.
fn breathe(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) -> bool {
    if BRAINS.read(me.id(), |b| b.breath_spent) || breath::is_breathing(me.id()) {
        return false;
    }
    if !breath::start(host, me, &BREATH, target) {
        return false;
    }
    BRAINS.with(me.id(), |b| {
        b.breath_spent = true;
        b.recharge = 0;
    });
    true
}

/// `takeOff`: beats up into the air.
fn take_off(host: &mut dyn ServerHost, me: EntityRef, lift: f64) {
    c::add_velocity(host, me, [0.0, lift, 0.0]);
}

fn under_roof(host: &mut dyn ServerHost, target: EntityRef) -> bool {
    let Some(level) = target.level(host) else {
        return false;
    };
    let p = c::pos(host, target);
    let head = [
        p[0].floor() as i32,
        c::eye_y(host, target).floor() as i32,
        p[2].floor() as i32,
    ];
    (1..=ROOF_CHECK).any(|i| {
        let (x, y, z) = (head[0] as f64, (head[1] + i) as f64, head[2] as f64);
        let cell = [x + 0.05, y + 0.05, z + 0.05, x + 0.95, y + 0.95, z + 0.95];
        level.has_collisions(host, cell).unwrap_or(false)
    })
}

fn set_mode(id: u32, mode: Mode) {
    BRAINS.with(id, |b| {
        b.mode = mode;
        b.mode_ticks = 0;
    });
}

fn start_attack(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef, on_ground: bool) {
    set_mode(me.id(), if on_ground { Mode::Ground } else { Mode::Air });
    let (p, t) = (c::pos(host, me), c::pos(host, target));
    BRAINS.with(me.id(), |b| {
        b.cooldown = 0;
        b.circle = (p[2] - t[2]).atan2(p[0] - t[0]);
    });
}

/// `AncientDragonAttackGoal.tick`.
fn attack(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef, on_ground: bool) {
    let eye = target
        .eye_position(host)
        .unwrap_or_else(|| c::pos(host, target));
    if let Some(mob) = host.mob(me) {
        mob.look_at(host, eye);
    }
    if breath::is_breathing(me.id()) {
        // Hold still and keep facing the target while it breathes.
        super::fly_to(me.id(), None, 1.0);
        if let Some(mob) = host.mob(me) {
            mob.stop(host);
        }
        c::face_towards(host, me, eye);
        return;
    }
    let just_landed = BRAINS.with(me.id(), |b| {
        b.mode_ticks += 1;
        if b.cooldown > 0 {
            b.cooldown -= 1;
        }
        b.just_landed
    });
    if legendary_action(host, me, just_landed) {
        BRAINS.with(me.id(), |b| b.just_landed = false);
        if BRAINS.read(me.id(), |b| b.mode) == Mode::Ground && !me.on_ground(host).unwrap_or(true) {
            set_mode(me.id(), Mode::Air);
        }
        return;
    }
    BRAINS.with(me.id(), |b| b.just_landed = false);
    let distance = c::dist_sq(c::pos(host, me), c::pos(host, target)).sqrt();
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);
    if BRAINS.read(me.id(), |b| b.cooldown) <= 0 && distance <= BITE_RANGE {
        if let Some(mob) = host.mob(me) {
            mob.attack(host, LivingRef::new(target));
        }
        let _ = crate::entities::geo::sync::trigger(host, me, "attack.melee1");
        BRAINS.with(me.id(), |b| b.cooldown = BITE_COOLDOWN);
    }
    match BRAINS.read(me.id(), |b| b.mode) {
        Mode::Air => air(host, me, target, distance, sees),
        Mode::Landing => landing(host, me, target, on_ground),
        Mode::Ground => ground(host, me, target, distance, sees),
    }
}

fn air(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef, distance: f64, sees: bool) {
    if BRAINS.read(me.id(), |b| b.mode_ticks) >= AIR_TICKS || under_roof(host, target) {
        set_mode(me.id(), Mode::Landing);
        return;
    }
    let charged = !BRAINS.read(me.id(), |b| b.breath_spent);
    if charged
        && sees
        && distance <= BREATH_START
        && BRAINS.read(me.id(), |b| b.cooldown) <= 0
        && breathe(host, me, target)
    {
        BRAINS.with(me.id(), |b| b.cooldown = 20);
        return;
    }
    let angle = BRAINS.with(me.id(), |b| {
        b.circle += if charged { 0.02 } else { 0.035 };
        b.circle
    });
    let (radius, height) = if charged {
        (DIVE_RADIUS, DIVE_HEIGHT)
    } else {
        (CIRCLE_RADIUS, CIRCLE_HEIGHT)
    };
    let t = c::pos(host, target);
    super::fly_to(
        me.id(),
        Some([
            t[0] + angle.cos() * radius,
            t[1] + height,
            t[2] + angle.sin() * radius,
        ]),
        1.0,
    );
}

fn landing(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef, on_ground: bool) {
    if on_ground || BRAINS.read(me.id(), |b| b.mode_ticks) >= LANDING_TIMEOUT {
        BRAINS.with(me.id(), |b| b.just_landed = on_ground);
        set_mode(me.id(), Mode::Ground);
        super::fly_to(me.id(), None, 1.0);
        return;
    }
    // Down beside the target, on the side it's coming from.
    let (p, t) = (c::pos(host, me), c::pos(host, target));
    let (mut ax, mut az) = (p[0] - t[0], p[2] - t[2]);
    let l = (ax * ax + az * az).sqrt();
    if l < 1.0e-2 {
        (ax, az) = (1.0, 0.0);
    } else {
        (ax, az) = (ax / l, az / l);
    }
    super::fly_to(
        me.id(),
        Some([t[0] + ax * 8.0, t[1] - 1.0, t[2] + az * 8.0]),
        1.0,
    );
}

fn ground(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef, distance: f64, sees: bool) {
    let limit = if is_mountain_phase(me.id()) {
        GROUND_TICKS_LATER
    } else {
        GROUND_TICKS
    };
    if BRAINS.read(me.id(), |b| b.mode_ticks) >= limit && !under_roof(host, target) {
        take_off(host, me, 1.0);
        set_mode(me.id(), Mode::Air);
        return;
    }
    let charged = !BRAINS.read(me.id(), |b| b.breath_spent);
    if charged
        && sees
        && distance > BITE_RANGE
        && distance <= BREATH_START
        && BRAINS.read(me.id(), |b| b.cooldown) <= 0
        && breathe(host, me, target)
    {
        BRAINS.with(me.id(), |b| b.cooldown = 20);
        return;
    }
    if distance > BITE_RANGE - 2.0 {
        let t = c::pos(host, target);
        super::fly_to(me.id(), None, 1.0);
        if let Some(mob) = host.mob(me) {
            mob.move_to(host, t, 0.8);
        }
    }
}

/// `ReturnHomeGoal`: flies back over its lair, then takes up the fight again.
fn return_home(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(l) = super::lair(me.id()) else {
        BRAINS.with(me.id(), |b| b.returning = false);
        return;
    };
    let home = [l[0] as f64 + 0.5, l[1] as f64 + 16.0, l[2] as f64 + 0.5];
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, None);
    }
    super::fly_to(me.id(), Some(home), 1.0);
    let p = c::pos(host, me);
    if (home[0] - p[0]).powi(2) + (home[2] - p[2]).powi(2) < 24.0 * 24.0 {
        BRAINS.with(me.id(), |b| b.returning = false);
    }
}

/// `PerchGoal`: between fights it flies over its perch, drops onto it and stays put.
fn perch(host: &mut dyn ServerHost, me: EntityRef, on_ground: bool) {
    let Some(perch) = BRAINS.read(me.id(), |b| b.perch) else {
        return;
    };
    let spot = [
        perch[0] as f64 + 0.5,
        perch[1] as f64,
        perch[2] as f64 + 0.5,
    ];
    let p = c::pos(host, me);
    let flat = ((spot[0] - p[0]).powi(2) + (spot[2] - p[2]).powi(2)).sqrt();
    if flat > 1.5 {
        // Over the perch first, high enough to clear the crater's rim and spires.
        let height = if flat > 12.0 {
            (spot[1] + 8.0).max(p[1])
        } else {
            spot[1] + 2.0
        };
        super::fly_to(me.id(), Some([spot[0], height, spot[2]]), 1.0);
    } else if !on_ground {
        super::fly_to(me.id(), Some(spot), 0.6);
    } else {
        super::fly_to(me.id(), None, 1.0);
        if let Some(mob) = host.mob(me) {
            mob.stop(host);
        }
    }
}

// ---- Legendary actions ----

fn foes_near(host: &mut dyn ServerHost, me: EntityRef, range: f64) -> Vec<PlayerRef> {
    let p = c::pos(host, me);
    me.level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
        .into_iter()
        .filter(|pl| {
            let e = pl.entity();
            foe(host, me, e) && c::dist_sq(c::pos(host, e), p) <= range * range
        })
        .collect()
}

/// `LegendaryActions.behind`: outside the 120-degree arc in front of its body.
pub fn behind(yaw: f32, from: [f64; 3], to: [f64; 3]) -> bool {
    let y = (yaw as f64).to_radians();
    let facing = [-y.sin(), y.cos()];
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let l = (dx * dx + dz * dz).sqrt();
    if l < 1.0e-2 {
        return false;
    }
    (facing[0] * dx + facing[1] * dz) / l < FRONT_HALF_ARC.to_radians().cos()
}

/// `LegendaryActions.tryUse`: the first action that fits; true if it used one.
fn legendary_action(host: &mut dyn ServerHost, me: EntityRef, just_landed: bool) -> bool {
    let (points, gap) = BRAINS.read(me.id(), |b| (b.points, b.gap));
    if gap > 0 {
        return false;
    }
    let p = c::pos(host, me);
    let near = foes_near(host, me, WING_RANGE);
    let close = near
        .iter()
        .any(|pl| c::dist_sq(c::pos(host, pl.entity()), p) <= WING_CLOSE * WING_CLOSE);
    let spend = |cost: i32| {
        BRAINS.with(me.id(), |b| {
            b.points -= cost;
            b.gap = MIN_GAP;
        })
    };
    if points >= 2 && (near.len() >= 2 || close || (just_landed && !near.is_empty())) {
        spend(2);
        wing_attack(host, me);
        save(host, me);
        return true;
    }
    if points >= 1 {
        let yaw = me.rotation(host).map_or(0.0, |r| r[0]);
        for player in foes_near(host, me, TAIL_RANGE) {
            if behind(yaw, p, c::pos(host, player.entity())) {
                spend(1);
                tail_attack(host, me, player.entity());
                save(host, me);
                return true;
            }
        }
        if let Some(t) = target_of(host, me).filter(|t| c::is_alive(host, *t))
            && !LivingRef::new(me)
                .has_line_of_sight(host, t)
                .unwrap_or(true)
        {
            spend(1);
            c::log_action(host, me, "detect", Some(t));
            let eye = t.eye_position(host).unwrap_or_else(|| c::pos(host, t));
            c::face_towards(host, me, eye);
            c::effect(
                host,
                t,
                "minecraft:glowing",
                DETECT_GLOW_TICKS,
                0,
                false,
                false,
            );
            save(host, me);
            return true;
        }
    }
    false
}

fn knock(host: &mut dyn ServerHost, me: EntityRef, victim: EntityRef, strength: f64) {
    let (p, v) = (c::pos(host, me), c::pos(host, victim));
    let (mut ax, mut az) = (v[0] - p[0], v[2] - p[2]);
    if ax * ax + az * az < 1.0e-4 {
        (ax, az) = (1.0, 0.0);
    }
    c::knockback(host, victim, strength, -ax, -az);
}

fn tail_attack(host: &mut dyn ServerHost, me: EntityRef, player: EntityRef) {
    c::log_action(host, me, "tail", Some(player));
    c::sound(
        host,
        player,
        "minecraft:entity.player.attack.knockback",
        2.0,
        0.5,
    );
    let at = [
        c::pos(host, player)[0],
        c::body_y(host, player, 0.5),
        c::pos(host, player)[2],
    ];
    c::particles(
        host,
        me,
        "minecraft:sweep_attack",
        at,
        3,
        [0.5, 0.3, 0.5],
        0.0,
    );
    if player.hurt(
        host,
        "minecraft:mob_attack",
        TAIL_DAMAGE,
        Some(me),
        Some(me),
    ) == Some(true)
    {
        knock(host, me, player, TAIL_KNOCKBACK);
    }
}

fn wing_attack(host: &mut dyn ServerHost, me: EntityRef) {
    let t = target_of(host, me);
    c::log_action(host, me, "wing", t);
    c::sound(host, me, "dndclasses:ancient_wingbeat", 6.0, 0.8);
    let p = c::pos(host, me);
    for i in 0..48 {
        let a = i as f64 / 48.0 * std::f64::consts::TAU;
        let at = [p[0] + a.cos() * 3.0, p[1] + 0.3, p[2] + a.sin() * 3.0];
        c::particles(
            host,
            me,
            "minecraft:cloud",
            at,
            0,
            [a.cos(), 0.05, a.sin()],
            0.9,
        );
    }
    let (min, max) = c::box_grown(host, me, WING_RANGE);
    for victim in c::living_in(host, me, min, max) {
        if !foe(host, me, victim) || c::dist_sq(c::pos(host, victim), p) > WING_RANGE * WING_RANGE {
            continue;
        }
        let creature = Creature::of(host, victim);
        let save = crate::d20::saves::of(creature, Ability::Dex, WING_ATTACK_DC)
            .label(WING_ATTACK)
            .source(Some(me))
            .exposure_entity(Some(me), "wing", 10)
            .tags(&["dragon"])
            .halves_damage()
            .on_success(WING_ATTACK_EFFECT)
            .on_failure("save.dndclasses.effect.wing_attack.failure")
            .roll(host);
        if victim.hurt(
            host,
            "minecraft:mob_attack",
            save.damage(WING_DAMAGE),
            Some(me),
            Some(me),
        ) == Some(true)
        {
            knock(
                host,
                me,
                victim,
                if save.succeeded() {
                    WING_KNOCKBACK_SAVED
                } else {
                    WING_KNOCKBACK
                },
            );
        }
        if save.failed() {
            conditions::of(creature, Condition::Prone)
                .source(host, Some(me))
                .key("wing_attack")
                .ticks(WING_PRONE_TICKS)
                .apply(host);
        }
    }
    take_off(host, me, WING_LIFT);
}

// ---- Death and registration ----

/// Each tick of a dead Ancient (the Java's 60-tick crash in fire and dust; vanilla removes it after 20).
// TODO(horizon-api): no `updatePostDeath` override, so the body can't stay for the Java's 60 ticks.
pub fn dying(host: &mut dyn ServerHost, me: EntityRef) {
    let age = me.tick_count(host).unwrap_or(0);
    if age % 3 == 0 {
        let p = c::pos(host, me);
        c::particles(
            host,
            me,
            "minecraft:flame",
            [p[0], p[1] + 3.0, p[2]],
            30,
            [5.0, 3.0, 5.0],
            0.05,
        );
        c::particles(
            host,
            me,
            "minecraft:large_smoke",
            [p[0], p[1] + 4.0, p[2]],
            10,
            [5.0, 3.0, 5.0],
            0.02,
        );
    }
}

pub fn on_death(host: &mut dyn ServerHost, me: EntityRef) {
    FIGHT.on_death(host, me);
    let t = LivingRef::new(me).last_attacker(host);
    c::log_action(host, me, "death", t);
    speak(host, me, "death", "dark_red");
    c::sound(host, me, "dndclasses:ancient_roar", 8.0, 0.6);
    let p = c::pos(host, me);
    for i in 0..72 {
        let a = i as f64 / 72.0 * std::f64::consts::TAU;
        c::particles(
            host,
            me,
            "minecraft:campfire_cosy_smoke",
            [p[0], p[1] + 0.3, p[2]],
            0,
            [a.cos(), 0.02, a.sin()],
            0.6,
        );
    }
    c::particles(
        host,
        me,
        "minecraft:explosion_emitter",
        [p[0], p[1] + 2.0, p[2]],
        1,
        [0.0; 3],
        0.0,
    );
}

/// The Ancient answering a hoard thief: the nearest one alive within `range` of `pos`.
pub fn nearest(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: [f64; 3],
    range: f64,
) -> Option<EntityRef> {
    let all: Vec<EntityRef> = BRAINS
        .ids()
        .into_iter()
        .filter_map(|id| host.entity(id))
        .collect();
    let mut best: Option<(f64, EntityRef)> = None;
    for e in all {
        if e.level(host) != Some(level) || !c::is_alive(host, e) {
            continue;
        }
        let d = c::dist_sq(c::pos(host, e), pos);
        if d <= range * range && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, e));
        }
    }
    best.map(|(_, e)| e)
}

/// Legendary Resistance on the d20 saves (Java `LegendaryCreature` through `SavingThrow.registerResultHook`).
fn legendary_hook(
    host: &mut dyn ServerHost,
    creature: Creature,
    _ability: Ability,
    result: crate::d20::saves::SaveResult,
) -> crate::d20::saves::SaveResult {
    let id = creature.entity.id();
    if !BRAINS.contains(id) {
        return result;
    }
    let mut res = BRAINS.read(id, |b| b.resistance);
    if legendary::overrule(
        host,
        creature.entity,
        Some(&mut res),
        result.fresh,
        result.succeeded(),
        result.halves_damage,
    ) {
        BRAINS.with(id, |b| b.resistance = res);
        save(host, creature.entity);
        return result.overruled(crate::d20::label::Label::tr(
            "save.dndclasses.legendary_resistance",
        ));
    }
    result
}

/// `AncientSaves.register`.
pub fn register() {
    use crate::d20::saves::register_mob_save;
    let id = super::ANCIENT_RED_DRAGON;
    register_mob_save(
        id,
        breath::ANCIENT_FIRE_BREATH,
        Ability::Dex,
        FIRE_BREATH_DC,
        true,
        breath::FIRE_BREATH_EFFECT,
    );
    register_mob_save(
        id,
        FRIGHTFUL_PRESENCE,
        Ability::Wis,
        FRIGHTFUL_PRESENCE_DC,
        false,
        FRIGHTFUL_PRESENCE_EFFECT,
    );
    register_mob_save(
        id,
        WING_ATTACK,
        Ability::Dex,
        WING_ATTACK_DC,
        true,
        WING_ATTACK_EFFECT,
    );
    lair_actions::register_saves(id);
    crate::d20::study::register_weakness(
        id,
        crate::d20::label::Label::tr("study.dndclasses.weakness.ancient"),
    );
    crate::d20::saves::register_result_hook(legendary_hook);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_take_one_syllable_each() {
        assert_eq!(roll_name(|_| 0), "Kharzanthrax");
        assert_eq!(roll_name(|n| n - 1), "Mor".to_owned() + "a" + "axis");
    }

    #[test]
    fn behind_is_outside_the_front_arc() {
        // Facing south (+z).
        assert!(!behind(0.0, [0.0; 3], [0.0, 0.0, 5.0]));
        assert!(behind(0.0, [0.0; 3], [0.0, 0.0, -5.0]));
        assert!(behind(0.0, [0.0; 3], [5.0, 0.0, 0.0]));
        assert!(!behind(0.0, [0.0; 3], [1.0, 0.0, 5.0]));
    }

    #[test]
    fn lair_intervals_by_phase() {
        assert_eq!(LAIR_INTERVALS[2.min(LAIR_INTERVALS.len() - 1)], 200);
        assert_eq!(
            BREATH.windup + BREATH.flame + 10,
            breath::ANCIENT_WINDOW as i32
        );
    }
}
