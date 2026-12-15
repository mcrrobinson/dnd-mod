//! What each condition does (Java `ConditionEffects`): saves and checks, movement, blocked actions, damage
//! multipliers, blindness, statues and the server-driven visuals. See docs/systems/conditions.md.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, RwLock};

use mod_api::{
    ActiveEffect, AttributeModifier, AttributeOperation, ClipBlock, ClipFluid, Host, Identifier,
    ModifierLifetime, ParticleKey, ParticleOptions, Registrar, ServerHost, Text,
};

use crate::core::Ability;

use super::super::dice::{Advantage, RollKind};
use super::super::label::Label;
use super::super::saves::{self, PreRoll};
use super::super::scores::{RollFilter, Skill};
use super::super::{Creature, sheet};
use super::{Condition, EndReason, Instance, all, has, has_from, mask, mask_by_entity_id, resolve};

pub const MOB_ADVANTAGE: f32 = 1.25;
pub const MOB_DISADVANTAGE: f32 = 0.75;
pub const MOB_POISONED: f32 = 0.8;
/// Melee this close to a Prone target has advantage; further (and projectiles) don't.
pub const PRONE_MELEE_RANGE: f64 = 3.0;
pub const PRONE_PROJECTILE: f32 = 0.75;
/// Melee this close to a Paralyzed target is a critical hit.
pub const PARALYZED_CRIT_RANGE: f64 = 2.5;
pub const PETRIFIED_DAMAGE: f32 = 0.5;
pub const FRIGHTENED_DAMAGE: f32 = 0.5;
/// A Frightened creature's source counts as "in sight" this close (and in line of sight).
pub const FRIGHTENED_SIGHT: f64 = 32.0;
/// Blinded mobs can't target or keep a target further than this.
pub const BLINDED_TARGET_RANGE: f64 = 4.0;
/// Charmed mobs stay this close to a mob charmer.
pub const THRALL_FOLLOW: f64 = 12.0;

const ROOTED_ID: &str = "dndclasses:condition_rooted";
const PRONE_ID: &str = "dndclasses:condition_prone";
const STONE_ID: &str = "dndclasses:condition_petrified";

static PARTICLES: OnceLock<[ParticleKey; 2]> = OnceLock::new();

pub(crate) fn register_keys(r: &mut dyn Registrar) {
    let stars = r.particle_key("minecraft:wax_off");
    let heart = r.particle_key("minecraft:heart");
    let _ = PARTICLES.set([stars, heart]);
}

// ---------------------------------------------------------------- registration

pub(crate) fn register() {
    // Saves: STR and DEX auto-fail while Stunned, Paralyzed or Petrified; DEX at disadvantage while Restrained.
    saves::register_pre_roll(|_, target, ability, _| {
        if matches!(ability, Ability::Str | Ability::Dex) {
            for c in [
                Condition::Stunned,
                Condition::Paralyzed,
                Condition::Petrified,
            ] {
                if has(target, c) {
                    return Some(PreRoll::AutoFail(Label::tr(c.translation_key())));
                }
            }
        }
        if ability == Ability::Dex && has(target, Condition::Restrained) {
            return Some(PreRoll::Mode(
                Advantage::Disadvantage,
                Label::tr(Condition::Restrained.translation_key()),
            ));
        }
        None
    });
    // The sheet: check disadvantages.
    sheet::register("dndclasses:conditions", true, |host, player, c| {
        let me = Creature::player(player);
        if has(me, Condition::Frightened) && frightened_source_in_sight(host, me) {
            c.disadvantage(
                RollFilter::Kind(RollKind::Check),
                "ability checks (Frightened)",
                "Frightened",
            );
        }
        if has(me, Condition::Poisoned) {
            c.disadvantage(
                RollFilter::Kind(RollKind::Check),
                "ability checks (Poisoned)",
                "Poisoned",
            );
        }
        if has(me, Condition::Blinded) {
            c.disadvantage(
                RollFilter::Check(Skill::Perception).or(RollFilter::tag("search")),
                "Perception and Search (Blinded)",
                "Blinded",
            );
        }
    });
}

// ---------------------------------------------------------------- queries

/// The first incapacitating condition's name, for messages.
pub fn incapacitating_name(target: Creature) -> Label {
    for c in [
        Condition::Petrified,
        Condition::Paralyzed,
        Condition::Stunned,
        Condition::Incapacitated,
    ] {
        if has(target, c) {
            return Label::tr(c.translation_key());
        }
    }
    Label::tr(Condition::Incapacitated.translation_key())
}

/// Whether a Frightened creature's fear is "in sight": a sourceless fear always is; otherwise any source within
/// `FRIGHTENED_SIGHT` blocks and in line of sight.
pub fn frightened_source_in_sight(host: &mut dyn ServerHost, target: Creature) -> bool {
    for inst in all(target)
        .into_iter()
        .filter(|i| i.condition == Condition::Frightened)
    {
        if inst.source.is_none() {
            return true;
        }
        let Some(source) = resolve(host, inst.source) else {
            continue;
        };
        let (Some(from), Some(to)) = (target.entity.eye_position(host), source.eye_position(host))
        else {
            continue;
        };
        let d2 = (0..3).map(|i| (from[i] - to[i]).powi(2)).sum::<f64>();
        if d2 > FRIGHTENED_SIGHT * FRIGHTENED_SIGHT {
            continue;
        }
        let clear = target
            .entity
            .level(host)
            .and_then(|l| l.clip(host, from, to, ClipBlock::Collider, ClipFluid::None))
            .is_none_or(|hit| hit.miss);
        if clear {
            return true;
        }
    }
    false
}

/// An indefinitely Petrified mob: a statue.
pub fn is_statue(target: Creature) -> bool {
    target.player.is_none()
        && super::get(target, Condition::Petrified).is_some_and(|i| i.indefinite())
}

// ---------------------------------------------------------------- attack modes

/// Something besides conditions that gives a mob advantage or disadvantage on an attack (a kobold's Pack Tactics,
/// Sunlight Sensitivity, a feat). Gets attacker and target entity ids; Normal when it doesn't apply.
pub type MobAttackModeFn = fn(u32, u32) -> Advantage;
static MOB_ATTACK_MODES: RwLock<Vec<(&'static str, MobAttackModeFn)>> = RwLock::new(Vec::new());

/// Adds a mob attack mode. Each that answers Advantage or Disadvantage counts as one more source on top of the
/// conditions, so they stack and cancel. It applies to a non-player attacker's melee hits and its projectiles.
pub fn register_mob_attack_mode(name: &'static str, f: MobAttackModeFn) {
    if let Ok(mut v) = MOB_ATTACK_MODES.write() {
        v.push((name, f));
    }
}

/// Targets for which being Blinded gives attackers no advantage (the Alert feat), by entity id.
pub type NoBlindSpotsFn = fn(u32) -> bool;
static NO_BLIND_SPOTS: RwLock<Vec<NoBlindSpotsFn>> = RwLock::new(Vec::new());

pub fn register_no_blind_spots(f: NoBlindSpotsFn) {
    if let Ok(mut v) = NO_BLIND_SPOTS.write() {
        v.push(f);
    }
}

fn mob_attack_modes(attacker: u32, target: u32) -> (u32, u32) {
    let modes = MOB_ATTACK_MODES
        .read()
        .map(|v| v.clone())
        .unwrap_or_default();
    modes
        .iter()
        .fold((0, 0), |(a, d), (_, f)| match f(attacker, target) {
            Advantage::Advantage => (a + 1, d),
            Advantage::Disadvantage => (a, d + 1),
            Advantage::Normal => (a, d),
        })
}

/// Sources of advantage a target's conditions give a melee attacker at `distance`.
pub fn advantages_against(target_mask: i32, target_id: u32, distance: Option<f64>) -> u32 {
    let mut n = 0;
    if target_mask & Condition::Prone.bit() != 0 && distance.is_some_and(|d| d <= PRONE_MELEE_RANGE)
    {
        n += 1;
    }
    let no_blind = || {
        NO_BLIND_SPOTS
            .read()
            .map(|v| v.iter().any(|f| f(target_id)))
            .unwrap_or(false)
    };
    for c in [
        Condition::Restrained,
        Condition::Blinded,
        Condition::Stunned,
        Condition::Petrified,
        Condition::Paralyzed,
    ] {
        if target_mask & c.bit() != 0 && !(c == Condition::Blinded && no_blind()) {
            n += 1;
        }
    }
    n
}

/// Sources of disadvantage an attacker's own conditions give it. `fear_in_sight`: a Frightened attacker's source
/// is in sight (the damage path, which has no host, counts any Frightened).
pub fn disadvantages_of(attacker_mask: i32, fear_in_sight: bool) -> u32 {
    let mut n = [
        Condition::Prone,
        Condition::Restrained,
        Condition::Blinded,
        Condition::Poisoned,
    ]
    .iter()
    .filter(|c| attacker_mask & c.bit() != 0)
    .count() as u32;
    if attacker_mask & Condition::Frightened.bit() != 0 && fear_in_sight {
        n += 1;
    }
    n
}

/// A player's melee attack roll mode against this target (for the attack-roll panel in `checks`).
pub fn attack_mode(host: &mut dyn ServerHost, player: Creature, target: Creature) -> Advantage {
    let distance = player
        .entity
        .position(host)
        .and_then(|p| target.entity.distance_to_sqr(host, p))
        .map(f64::sqrt);
    let adv = advantages_against(mask(target), target.entity.id(), distance);
    let fear = has(player, Condition::Frightened) && frightened_source_in_sight(host, player);
    let dis = disadvantages_of(mask(player), fear);
    Advantage::resolve(adv, dis)
}

/// Whether a player's melee hit on this target is an automatic critical (Paralyzed within 2.5 blocks).
pub fn auto_crit(host: &mut dyn ServerHost, player: Creature, target: Creature) -> bool {
    has(target, Condition::Paralyzed)
        && player
            .entity
            .position(host)
            .and_then(|p| target.entity.distance_to_sqr(host, p))
            .is_some_and(|d| d <= PARALYZED_CRIT_RANGE * PARALYZED_CRIT_RANGE)
}

/// Damage multipliers from conditions (Java `modifyDamage`), with no host: masks come from the live mirror.
/// `melee`: the direct entity is the attacker. `distance`: attacker to target, when known.
pub fn modify_damage(
    target_id: u32,
    attacker_id: Option<u32>,
    melee: bool,
    projectile: bool,
    distance: Option<f64>,
    mut amount: f32,
) -> f32 {
    if amount <= 0.0 {
        return amount;
    }
    let target_mask = mask_by_entity_id(target_id);
    if target_mask & Condition::Petrified.bit() != 0 {
        amount *= PETRIFIED_DAMAGE;
    }
    if target_mask & Condition::Prone.bit() != 0 && projectile {
        amount *= PRONE_PROJECTILE;
    }
    let Some(attacker) = attacker_id else {
        return amount;
    };
    let attacker_mask = mask_by_entity_id(attacker);
    let attacker_is_player = super::is_player_entity(attacker);
    if melee {
        if attacker_mask & Condition::Frightened.bit() != 0 {
            amount *= FRIGHTENED_DAMAGE;
        }
        if !attacker_is_player {
            if target_mask & Condition::Paralyzed.bit() != 0
                && distance.is_some_and(|d| d <= PARALYZED_CRIT_RANGE)
            {
                return amount * 2.0; // an automatic critical
            }
            let adv = advantages_against(target_mask, target_id, distance);
            // TODO(horizon-api): no host in the damage hook, so "Frightened source in sight" can't be checked here;
            // any Frightened attacker counts.
            let dis = disadvantages_of(attacker_mask, true);
            let (xa, xd) = mob_attack_modes(attacker, target_id);
            match Advantage::resolve(adv + xa, dis + xd) {
                Advantage::Advantage => amount *= MOB_ADVANTAGE,
                Advantage::Disadvantage => {
                    let only_poison =
                        dis == 1 && xd == 0 && attacker_mask & Condition::Poisoned.bit() != 0;
                    amount *= if only_poison {
                        MOB_POISONED
                    } else {
                        MOB_DISADVANTAGE
                    };
                }
                Advantage::Normal => {}
            }
        }
    } else if !attacker_is_player && projectile {
        // A mob's projectile: only the registered modes count, not conditions.
        let (xa, xd) = mob_attack_modes(attacker, target_id);
        match Advantage::resolve(xa, xd) {
            Advantage::Advantage => amount *= MOB_ADVANTAGE,
            Advantage::Disadvantage => amount *= MOB_DISADVANTAGE,
            Advantage::Normal => {}
        }
    }
    amount
}

/// Whether a statue refuses this hit: only a player's pickaxe in hand breaks one (Java `allowDamage`).
pub fn statue_refuses(target: Creature, attacker_is_player_with_pickaxe: bool) -> bool {
    is_statue(target) && !attacker_is_player_with_pickaxe
}

/// Whether a charmed attacker refuses to hurt its charmer (Java `allowDamage`); the action bar says so.
pub fn charm_refuses(host: &mut dyn ServerHost, attacker: Creature, target: Creature) -> bool {
    let Some(target_uuid) = target.uuid(host) else {
        return false;
    };
    if !has_from(attacker, Condition::Charmed, Some(target_uuid)) {
        return false;
    }
    if let Some(p) = attacker.player_ref(host) {
        let name = target.name(host);
        let _ = p.action_bar(
            host,
            colored(
                Label::tr_args(
                    "condition.dndclasses.charmed.refuse",
                    vec![Label::literal(name)],
                )
                .to_text(),
                "light_purple",
            ),
        );
    }
    true
}

/// Charm breaks when the charmer (or one of its thralls) hurts the charmed creature.
pub fn break_charm_on_hit(host: &mut dyn ServerHost, attacker: Creature, target: Creature) {
    if !has(target, Condition::Charmed) {
        return;
    }
    let Some(attacker_uuid) = attacker.uuid(host) else {
        return;
    };
    for inst in all(target)
        .into_iter()
        .filter(|i| i.condition == Condition::Charmed)
    {
        if inst.source == Some(attacker_uuid) || has_from(attacker, Condition::Charmed, inst.source)
        {
            super::end_matching(
                host,
                target,
                |i| *i == inst,
                EndReason::Removed,
                Some("charm broken"),
            );
        }
    }
}

/// Whether a mob may not target `target` (Java `blocksTarget`): Petrified creatures are ignored, Blinded mobs
/// can't see past 4 blocks, Charmed mobs won't go for their charmer or its other thralls. Read-only, so the
/// `living_change_target` hook can ask it.
pub fn blocks_target(host: &dyn Host, attacker: Creature, target: Creature) -> bool {
    if attacker.is_player() {
        return false;
    }
    if has(target, Condition::Petrified) {
        return true;
    }
    if has(attacker, Condition::Blinded)
        && attacker
            .entity
            .position(host)
            .and_then(|p| target.entity.distance_to_sqr(host, p))
            .is_some_and(|d| d > BLINDED_TARGET_RANGE * BLINDED_TARGET_RANGE)
    {
        return true;
    }
    if has(attacker, Condition::Charmed) {
        for inst in all(attacker)
            .into_iter()
            .filter(|i| i.condition == Condition::Charmed)
        {
            let Some(src) = inst.source else { continue };
            // A mob charmer is matched by the entity id `resolve` last saw for it (no UUID lookup on `&dyn Host`).
            let is_charmer =
                target.player == Some(src) || super::resolved_id(src) == Some(target.entity.id());
            if is_charmer || has_from(target, Condition::Charmed, Some(src)) {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------- blocked actions

static LAST_BLOCK_MESSAGE: Mutex<Option<HashMap<u128, u64>>> = Mutex::new(None);

/// Whether an Incapacitated player is blocked from `what` (attack, break, use block/entity/item, rest); tells them
/// at most every 10 ticks. Callers cancel the action when true.
pub fn blocked(host: &mut dyn ServerHost, player: Creature, what: &str) -> bool {
    if super::can_act(player) {
        return false;
    }
    let now = sheet::now_ticks();
    let Some(uuid) = player.player else {
        return true;
    };
    let tell = LAST_BLOCK_MESSAGE.lock().ok().is_some_and(|mut m| {
        let m = m.get_or_insert_with(HashMap::new);
        let due = m.get(&uuid).is_none_or(|t| now.abs_diff(*t) >= 10);
        if due {
            m.insert(uuid, now);
        }
        due
    });
    if tell {
        let reason = incapacitating_name(player);
        super::super::log(format!(
            "[Conditions] {} blocked: {what} ({}, server)",
            player.name(host),
            reason.key_or_text()
        ));
        if let Some(p) = player.player_ref(host) {
            let _ = p.action_bar(
                host,
                colored(
                    Label::tr_args("condition.dndclasses.blocked", vec![reason]).to_text(),
                    "red",
                ),
            );
        }
    }
    true
}

pub(crate) fn colored(text: Text, color: &str) -> Text {
    let mut style = mod_api::text::TextStyle::default();
    style.color = Some(color.into());
    text.with_style(style)
}

// ---------------------------------------------------------------- lifecycle

fn seconds(ticks: i32) -> String {
    if ticks % 20 == 0 {
        (ticks / 20).to_string()
    } else {
        format!("{:.1}", f64::from(ticks) / 20.0)
    }
}

fn applied_message(inst: &Instance) -> Label {
    let name = Label::tr(inst.condition.translation_key());
    let save = inst.save.as_ref().map(|s| {
        (
            Label::tr(super::super::scores::short_translation_key(s.ability)),
            Label::literal(seconds(s.every)),
        )
    });
    match (inst.source_label(), save) {
        (Some(src), Some((ab, secs))) => Label::tr_args(
            "condition.dndclasses.applied_save",
            vec![name, src, ab, secs],
        ),
        (Some(src), None) => Label::tr_args("condition.dndclasses.applied", vec![name, src]),
        (None, Some((ab, secs))) => Label::tr_args(
            "condition.dndclasses.applied_self_save",
            vec![name, ab, secs],
        ),
        (None, None) => Label::tr_args("condition.dndclasses.applied_self", vec![name]),
    }
}

pub(crate) fn on_applied(
    host: &mut dyn ServerHost,
    target: Creature,
    inst: &Instance,
    fresh: bool,
    silent: bool,
) {
    let c = inst.condition;
    if !silent
        && fresh
        && let Some(p) = target.player_ref(host)
    {
        let _ = p.action_bar(host, colored(applied_message(inst).to_text(), "gold"));
    }
    if (c.incapacitates() || c.roots())
        && let Some(mob) = host.mob(target.entity)
    {
        // TODO(horizon-api): no `LivingEntity.stopUsingItem` route (a raised shield should drop).
        mob.stop(host);
    }
    if c == Condition::Petrified {
        super::remove(host, target, Condition::Poisoned);
        if let (Some(l), Some(poison)) = (
            host.living(target.entity),
            host.effect_key("minecraft:poison"),
        ) {
            l.remove_effect(host, poison);
        }
        setup_statue(host, target);
    }
    if c == Condition::Blinded && target.is_player() {
        hidden_blindness(host, target);
    }
}

pub(crate) fn on_ended(
    host: &mut dyn ServerHost,
    target: Creature,
    inst: &Instance,
    reason: EndReason,
) {
    let c = inst.condition;
    let still = has(target, c);
    if !still
        && !matches!(reason, EndReason::Death | EndReason::Escalated)
        && let Some(p) = target.player_ref(host)
    {
        let _ = p.action_bar(
            host,
            colored(
                Label::tr_args(
                    "condition.dndclasses.ended",
                    vec![Label::tr(c.translation_key())],
                )
                .to_text(),
                "green",
            ),
        );
    }
    if c == Condition::Blinded
        && !still
        && let (Some(l), Some(blind)) = (
            host.living(target.entity),
            host.effect_key("minecraft:blindness"),
        )
        && l.effect(host, blind).is_some_and(|e| !e.show_icon)
    {
        l.remove_effect(host, blind);
    }
    if c == Condition::Petrified && !still && forget_statue(target.entity.id()) {
        target.entity.set_silent(host, false);
    }
}

pub(crate) fn on_loaded(host: &mut dyn ServerHost, target: Creature) {
    update_attributes(host, target);
    if has(target, Condition::Petrified) {
        setup_statue(host, target);
    }
}

/// Entity ids this module silenced as statues (unsilenced when the stone falls away).
// TODO(horizon-api): Java kept a persistent `dndStatue` flag; a statue that reloads is re-silenced by `on_loaded`.
static STATUES: Mutex<Option<Vec<u32>>> = Mutex::new(None);

/// Whether this module had silenced the entity (and forgets it).
fn forget_statue(id: u32) -> bool {
    let Ok(mut g) = STATUES.lock() else {
        return false;
    };
    let list = g.get_or_insert_with(Vec::new);
    let before = list.len();
    list.retain(|x| *x != id);
    list.len() != before
}

fn setup_statue(host: &mut dyn ServerHost, target: Creature) {
    if !is_statue(target) {
        return;
    }
    let Some(mob) = host.mob(target.entity) else {
        return;
    };
    // TODO(horizon-api): no `MobEntity.setPersistent` route; statues may despawn.
    if target.entity.is_silent(host) == Some(false) {
        target.entity.set_silent(host, true);
        if let Ok(mut s) = STATUES.lock() {
            s.get_or_insert_with(Vec::new).push(target.entity.id());
        }
    }
    mob.set_target(host, None);
}

pub(crate) fn on_mask_changed(
    host: &mut dyn ServerHost,
    target: Creature,
    before: i32,
    after: i32,
) {
    update_attributes(host, target);
    if before != after
        && let Some(p) = target.player_ref(host)
    {
        sheet::invalidate(host, p);
    }
    if after & Condition::Incapacitated.bit() != 0
        && let Some(mob) = host.mob(target.entity)
    {
        mob.stop(host);
    }
}

fn set_modifier(
    host: &mut dyn ServerHost,
    target: Creature,
    attribute: &str,
    id: &str,
    amount: f64,
    op: AttributeOperation,
    wanted: bool,
) {
    let Some(l) = host.living(target.entity) else {
        return;
    };
    let Ok(ident) = Identifier::parse(id) else {
        return;
    };
    let has = l
        .attribute_modifiers(host, attribute)
        .is_some_and(|m| m.iter().any(|m| m.id == ident));
    if wanted && !has {
        l.add_attribute_modifier(
            host,
            attribute,
            AttributeModifier::new(ident, amount, op),
            ModifierLifetime::Transient,
        );
    } else if !wanted && has {
        l.remove_attribute_modifier(host, attribute, &ident);
    }
}

fn update_attributes(host: &mut dyn ServerHost, target: Creature) {
    let m = mask(target);
    let rooted = !super::mask_can_move(m);
    let prone = m & Condition::Prone.bit() != 0;
    set_modifier(
        host,
        target,
        "minecraft:movement_speed",
        ROOTED_ID,
        -1.0,
        AttributeOperation::AddMultipliedTotal,
        rooted,
    );
    set_modifier(
        host,
        target,
        "minecraft:movement_speed",
        PRONE_ID,
        -0.5,
        AttributeOperation::AddMultipliedTotal,
        prone && !rooted,
    );
    set_modifier(
        host,
        target,
        "minecraft:knockback_resistance",
        STONE_ID,
        1.0,
        AttributeOperation::AddValue,
        m & Condition::Petrified.bit() != 0,
    );
    // TODO(horizon-api): no route to stop a player sprinting or jumping (Java `ConditionsTrackerMixin`), to force the
    // crawl pose for Prone players, or to clamp a Frightened player's movement input toward the source.
}

/// No icon, no particles: the condition's HUD icon says it.
fn hidden_blindness(host: &mut dyn ServerHost, target: Creature) {
    let (Some(l), Some(blind)) = (
        host.living(target.entity),
        host.effect_key("minecraft:blindness"),
    ) else {
        return;
    };
    let current = l.effect(host, blind);
    if current.is_none_or(|e| !e.show_icon && e.duration < 30) {
        let effect = ActiveEffect::new(blind, 40, 0, false, false, false);
        l.add_effect(host, &effect);
    }
}

// ---------------------------------------------------------------- per tick

/// Upkeep for a creature with live conditions, every tick.
pub(crate) fn tick(host: &mut dyn ServerHost, target: Creature, now: i64) {
    let m = mask(target);
    let particles = PARTICLES.get().copied();
    let level = target.entity.level(host);
    let pos = target.entity.position(host);
    let height = target.entity.dimensions(host).map_or(1.8, |d| d[1]);
    if let (Some(level), Some([x, y, z]), Some([stars, heart])) = (level, pos, particles) {
        if m & (Condition::Stunned.bit() | Condition::Paralyzed.bit()) != 0 && now % 4 == 0 {
            // Stars circling over the head.
            let angle = now as f64 * 0.35;
            let top = y + height + 0.25;
            for i in 0..2 {
                let a = angle + f64::from(i) * std::f64::consts::PI;
                level.send_particles(
                    host,
                    &ParticleOptions::simple(stars),
                    None,
                    [x + a.cos() * 0.45, top, z + a.sin() * 0.45],
                    [0.0; 3],
                    0.0,
                    1,
                );
            }
        }
        if m & Condition::Charmed.bit() != 0 && now % 20 == 0 {
            level.send_particles(
                host,
                &ParticleOptions::simple(heart),
                None,
                [x, y + height + 0.3, z],
                [0.2, 0.1, 0.2],
                0.0,
                1,
            );
        }
        // TODO(horizon-api): Prone mobs' block dust needs the block-state particle (`state` of the block below).
    }
    if m & Condition::Blinded.bit() != 0 && target.is_player() && now % 10 == 0 {
        hidden_blindness(host, target);
    }
    if now % 10 != 0 {
        return;
    }
    if m & Condition::Petrified.bit() != 0 {
        drop_targets_on(host, target);
    }
    if let Some(mob) = host.mob(target.entity) {
        if m & Condition::Blinded.bit() != 0
            && let Some(t) = mob.target(host)
            && let Some(tp) = t.entity().position(host)
            && target
                .entity
                .distance_to_sqr(host, tp)
                .is_some_and(|d| d > BLINDED_TARGET_RANGE * BLINDED_TARGET_RANGE)
        {
            mob.set_target(host, None);
        }
        if m & Condition::Charmed.bit() != 0 && super::can_act(target) {
            thrall(host, target);
        }
    }
}

/// Mobs attacking a statue lose interest.
fn drop_targets_on(host: &mut dyn ServerHost, statue: Creature) {
    let (Some(level), Some([x, y, z])) = (statue.entity.level(host), statue.entity.position(host))
    else {
        return;
    };
    let r = 48.0;
    let Some(nearby) = level.entities_in(host, [x - r, y - r, z - r], [x + r, y + r, z + r]) else {
        return;
    };
    for e in nearby {
        if let Some(mob) = host.mob(e)
            && mob
                .target(host)
                .is_some_and(|t| t.entity() == statue.entity)
        {
            mob.set_target(host, None);
            super::super::log(format!(
                "[Conditions] {} stops targeting petrified {}",
                e.name(host).unwrap_or_default(),
                statue.name(host)
            ));
        }
    }
}

/// A charmed mob follows a mob charmer and fights what it fights.
fn thrall(host: &mut dyn ServerHost, target: Creature) {
    let Some(mob) = host.mob(target.entity) else {
        return;
    };
    for inst in all(target)
        .into_iter()
        .filter(|i| i.condition == Condition::Charmed)
    {
        let Some(charmer) = resolve(host, inst.source) else {
            continue;
        };
        let Some(master) = host.mob(charmer) else {
            continue;
        };
        if host.living(charmer).and_then(|l| l.alive(host)) != Some(true) {
            continue;
        }
        if mob.target(host).is_some_and(|t| t.entity() == charmer) {
            mob.set_target(host, None);
        }
        let wanted = master.target(host);
        if let Some(w) = wanted
            && w.entity() != target.entity
            && w.alive(host) == Some(true)
            && !blocks_target(&*host, target, super::creature_cached(w.entity()))
        {
            mob.set_target(host, Some(w));
        } else if let Some(p) = charmer.position(host)
            && target
                .entity
                .distance_to_sqr(host, p)
                .is_some_and(|d| d > THRALL_FOLLOW * THRALL_FOLLOW)
        {
            let _ = mob.move_to(host, p, 1.1);
        }
        return;
    }
}
