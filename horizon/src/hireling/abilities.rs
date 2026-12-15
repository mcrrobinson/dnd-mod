//! Each hireling role's automatic ability (Java `HirelingAbilities`, `docs/systems/hirelings.md`, "Role
//! abilities"):
//! - Tank, Taunt: every 200 ticks, hostiles within 8 blocks that target its owner or a party member turn on it
//!   for 100 ticks (a boss only 30% of the time).
//! - Healer, Cure Wounds: every 300 ticks, heals the most hurt ally under half health (or Poisoned or
//!   Frightened) within 12 blocks for 6 (x1.25 Triage on players) and ends Poisoned and Frightened. Revivify:
//!   stabilises the Downed in 20 ticks and, with Cure Wounds ready, stands them up.
//! - Damage, Hunter's Mark: every 160 ticks, its next hit on a mob that targets someone else deals +6 and makes
//!   it glow for 100 ticks (in `super::incoming_damage`).
//! - Support, Rallying Song: every 400 ticks, when an ally within 8 blocks is under half health or Frightened:
//!   Regeneration I for 100 ticks to the allies there, and it ends Frightened.
//! - Utility, Scout and Torchbearer: passive Perception 15 for hidden things within 8 blocks, revealed to its
//!   owner and party; in the dark it lays a torch every 10 blocks walked, from a stock of 16.
//!
//! Devoted hirelings heal and hit 10% harder. Abilities stop while the hireling can't act. Logs:
//! `[Hireling] <name> <ability> -> <target>`.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{EntityRef, Hand, ItemStack, PlayerRef, ServerHost};

use super::entity;
use super::model::Role;
use super::state::{Hireling, TORCH_STOCK};
use crate::d20::Creature;
use crate::d20::conditions::{self, Condition};
use crate::entities::common as c;
use crate::quest::host as qh;
use crate::quest::util::{self, Color, TextExt, tr};

pub const TAUNT_COOLDOWN: i32 = 200;
pub const TAUNT_RANGE: f64 = 8.0;
pub const TAUNT_TICKS: i64 = 100;
pub const TAUNT_BOSS_CHANCE: f32 = 0.30;

pub const CURE_COOLDOWN: i32 = 300;
pub const CURE_RANGE: f64 = 12.0;
pub const CURE_HEAL: f32 = 6.0;

pub const MARK_COOLDOWN: i32 = 160;
pub const MARK_DAMAGE: f32 = 6.0;
pub const MARK_GLOW_TICKS: i32 = 100;

pub const SONG_COOLDOWN: i32 = 400;
pub const SONG_RANGE: f64 = 8.0;
pub const SONG_REGEN_TICKS: i32 = 100;

pub const SCOUT_PASSIVE: i32 = 15;
pub const SCOUT_RANGE: f64 = 8.0;
pub const SCOUT_INTERVAL: u64 = 20;
pub const TORCH_LIGHT: i32 = 3;
pub const TORCH_EVERY: f64 = 10.0;

/// Below this share of max health an ally needs healing (or a song).
pub const HURT: f32 = 0.5;

/// Taunted mob -> the Tank it must stay on, and the game time it ends.
static TAUNTS: Mutex<Option<HashMap<u32, (u32, i64)>>> = Mutex::new(None);
/// Each Guide's last position and how far it has walked in the dark since its last torch.
/// Last position and distance walked since the last torch.
type Walk = ([f64; 3], f64);
static TORCH_WALK: Mutex<Option<HashMap<u32, Walk>>> = Mutex::new(None);

pub fn clear() {
    *TAUNTS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *TORCH_WALK.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn name_of(host: &mut dyn ServerHost, e: EntityRef) -> String {
    if let Some(h) = entity::get(e.id()) {
        return h.first_name().to_owned();
    }
    e.name(host).unwrap_or_default()
}

fn health_ratio(host: &dyn ServerHost, e: EntityRef) -> f32 {
    let Some(l) = host.living(e) else { return 1.0 };
    l.health(host).unwrap_or(0.0) / l.max_health(host).unwrap_or(1.0).max(1.0)
}

/// The owner and their online party members in the hireling's level (not DMs, not spectators, alive).
fn side_players(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) -> Vec<PlayerRef> {
    let Some(owner) = s.owner else {
        return Vec::new();
    };
    let mut people = crate::systems::party::members(host, owner);
    if people.is_empty() {
        people.push(owner);
    }
    let level = me.level(host);
    let mut out = Vec::new();
    for u in people {
        let Some(p) = host.player(u) else { continue };
        if p.entity().level(host) == level
            && c::is_alive(host, p.entity())
            && !p.is_spectator(host).unwrap_or(false)
            && !crate::dm::is_dm(host, u)
        {
            out.push(p);
        }
    }
    out
}

/// Allies within `range` that are on their feet: side players and the side's hirelings (itself too).
fn allies(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling, range: f64) -> Vec<EntityRef> {
    let at = c::pos(host, me);
    let mut list: Vec<EntityRef> = side_players(host, me, s)
        .into_iter()
        .filter(|p| {
            !crate::systems::downed::is_downed_now(p.uuid())
                && c::dist_sq(c::pos(host, p.entity()), at) <= range * range
        })
        .map(|p| p.entity())
        .collect();
    let level = me.level(host);
    for (id, other, pos) in entity::all() {
        if other.is_active()
            && c::dist_sq(pos, at) <= range * range
            && (id == me.id() || super::same_side(host, &other, s))
            && let Some(e) = host.entity(id).filter(|e| e.level(host) == level)
        {
            list.push(e);
        }
    }
    list
}

fn is_boss(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
    kind == "minecraft:ender_dragon"
        || kind == "minecraft:wither"
        || crate::entities::boss::is_boss(e.id())
}

fn swing(host: &mut dyn ServerHost, me: EntityRef, hand: Hand) {
    if let Some(l) = host.living(me) {
        let _ = l.swing(host, hand, false);
    }
}

/// Every tick of an active (hired, conscious) hireling.
pub fn tick(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) {
    if s.ability_cooldown > 0 {
        entity::edit(me.id(), |t| t.ability_cooldown -= 1);
    }
    let age = entity::read(me.id(), |b| b.age).unwrap_or(0);
    if !conditions::can_act(Creature::of(host, me)) || entity::owner_player(host, s).is_none() {
        return;
    }
    let ready = s.ability_cooldown <= 0;
    match s.role {
        Role::Tank if ready && age.is_multiple_of(5) => {
            taunt(host, me, s);
        }
        Role::Healer if ready && age.is_multiple_of(5) => {
            cure_wounds(host, me, s);
        }
        Role::Support if ready && age.is_multiple_of(5) => {
            rallying_song(host, me, s);
        }
        Role::Utility => {
            if age.is_multiple_of(SCOUT_INTERVAL) {
                scout(host, me, s);
            }
            torchbearer(host, me, s);
        }
        _ => {}
    }
}

// ---- Tank: Taunt ----

fn taunt(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) -> bool {
    let at = c::pos(host, me);
    let (min, max) = c::box_grown(host, me, TAUNT_RANGE);
    let mut mobs = Vec::new();
    for e in c::living_in(host, me, min, max) {
        if !matches!(e.classification(host), Some(mod_api::MobCategory::Monster))
            || c::dist_sq(c::pos(host, e), at) > TAUNT_RANGE * TAUNT_RANGE
        {
            continue;
        }
        let Some(mob) = host.mob(e) else { continue };
        let Some(victim) = mob
            .target(host)
            .and_then(|t| c::as_player(host, t.entity()))
        else {
            continue;
        };
        if super::allied_with(host, s, victim.uuid()) {
            mobs.push((mob, victim));
        }
    }
    if mobs.is_empty() {
        return false;
    }
    let until = c::game_time(host, me) + TAUNT_TICKS;
    let mut taunted = 0;
    for (mob, victim) in mobs {
        let was = qh::name(host, victim.uuid());
        let mob_name = name_of(host, mob.entity());
        if is_boss(host, mob.entity()) {
            let roll = c::rand_f32();
            if roll >= TAUNT_BOSS_CHANCE {
                log::info!(
                    "[Hireling] {} Taunt -> {mob_name} resists (roll {roll:.2} vs {TAUNT_BOSS_CHANCE})",
                    s.first_name()
                );
                continue;
            }
        }
        let tank = host.living(me);
        mob.set_target(host, tank);
        TAUNTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(mob.entity().id(), (me.id(), until));
        taunted += 1;
        log::info!(
            "[Hireling] {} Taunt -> {mob_name} (was on {was})",
            s.first_name()
        );
    }
    entity::edit(me.id(), |t| t.ability_cooldown = TAUNT_COOLDOWN);
    swing(host, me, Hand::Main);
    c::sound(host, me, "minecraft:item.shield.block", 1.0, 0.6);
    let y = c::body_y(host, me, 1.1);
    c::particles(
        host,
        me,
        "minecraft:angry_villager",
        [at[0], y, at[2]],
        3,
        [0.3, 0.2, 0.3],
        0.0,
    );
    if taunted > 0
        && let Some(o) = s.owner
    {
        qh::action_bar(
            host,
            o,
            tr(
                "hireling.dndclasses.ability.taunt",
                vec![util::lit(s.first_name()), util::lit(taunted.to_string())],
            )
            .color(Color::Gold),
        );
    }
    taunted > 0
}

/// Keeps taunted mobs on their Tank until the taunt runs out or the Tank goes down (every server tick).
pub fn hold_taunts(host: &mut dyn ServerHost) {
    let taunts: Vec<(u32, (u32, i64))> = TAUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|m| m.iter().map(|(k, v)| (*k, *v)).collect())
        .unwrap_or_default();
    if taunts.is_empty() {
        return;
    }
    let mut ended = Vec::new();
    for (mob_id, (tank_id, until)) in taunts {
        let mob = host
            .entity(mob_id)
            .filter(|e| c::is_alive(host, *e))
            .and_then(|e| host.mob(e));
        let tank = host
            .entity(tank_id)
            .filter(|_| entity::get(tank_id).is_some_and(|t| t.is_active()));
        let (Some(mob), Some(tank)) = (mob, tank) else {
            ended.push(mob_id);
            continue;
        };
        if c::game_time(host, tank) >= until {
            ended.push(mob_id);
            continue;
        }
        if mob.target(host).map(|t| t.entity().id()) != Some(tank_id) {
            let living = host.living(tank);
            mob.set_target(host, living);
        }
    }
    if let Some(m) = TAUNTS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        for id in ended {
            m.remove(&id);
        }
    }
}

/// Whether the mob is held on a Tank hireling by a Taunt right now.
pub fn is_taunted(mob: u32) -> bool {
    TAUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|m| m.contains_key(&mob))
}

// ---- Healer: Cure Wounds and Revivify ----

fn has_poison(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let Some(key) = host.effect_key("minecraft:poison") else {
        return false;
    };
    host.living(e)
        .and_then(|l| l.effects(host))
        .is_some_and(|effects| effects.iter().any(|x| x.id == key))
}

fn curable(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let creature = Creature::of(host, e);
    conditions::has(creature, Condition::Poisoned)
        || conditions::has(creature, Condition::Frightened)
        || has_poison(host, e)
}

fn heal(host: &mut dyn ServerHost, target: EntityRef, amount: f32) {
    let Some(living) = host.living(target) else {
        return;
    };
    if c::as_player(host, target).is_some() {
        crate::systems::downed::revives::heal_from(host, living, amount);
    } else {
        let _ = living.heal(host, amount);
    }
}

fn cure_wounds(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) -> bool {
    let mut best: Option<(f32, EntityRef)> = None;
    for ally in allies(host, me, s, CURE_RANGE) {
        let ratio = health_ratio(host, ally);
        if ratio >= HURT && !curable(host, ally) {
            continue;
        }
        if best.is_none_or(|(b, _)| ratio < b) {
            best = Some((ratio, ally));
        }
    }
    let Some((_, target)) = best else {
        return false;
    };
    let mut amount = CURE_HEAL * s.devoted_bonus();
    let player = c::as_player(host, target);
    if let Some(p) = player {
        let boosted = amount * crate::systems::party::synergies::TRIAGE_MULTIPLIER;
        log::info!(
            "[Party] Triage: {} (hireling) heals {} for {boosted} instead of {amount}",
            s.first_name(),
            qh::name(host, p.uuid())
        );
        amount = boosted;
    }
    heal(host, target, amount);
    let creature = Creature::of(host, target);
    let mut ended = Vec::new();
    if conditions::remove(host, creature, Condition::Poisoned) {
        ended.push("poisoned");
    }
    if let (Some(key), Some(l)) = (host.effect_key("minecraft:poison"), host.living(target))
        && l.remove_effect(host, key)
        && !ended.contains(&"poisoned")
    {
        ended.push("poison");
    }
    if conditions::remove(host, creature, Condition::Frightened) {
        ended.push("frightened");
    }
    entity::edit(me.id(), |t| t.ability_cooldown = CURE_COOLDOWN);
    swing(host, me, Hand::Main);
    let tp = c::pos(host, target);
    let ty = c::body_y(host, target, 1.0);
    c::face_towards(host, me, tp);
    c::particles(
        host,
        me,
        "minecraft:heart",
        [tp[0], ty, tp[2]],
        5,
        [0.4, 0.3, 0.4],
        0.0,
    );
    c::sound(
        host,
        target,
        "minecraft:entity.experience_orb.pickup",
        0.6,
        1.4,
    );
    let ends = if ended.is_empty() {
        String::new()
    } else {
        format!(", ends {}", ended.join(", "))
    };
    log::info!(
        "[Hireling] {} Cure Wounds -> {} ({amount} HP{ends})",
        s.first_name(),
        name_of(host, target)
    );
    if let Some(p) = player {
        qh::action_bar(
            host,
            p.uuid(),
            tr(
                "hireling.dndclasses.ability.cure",
                vec![util::lit(s.first_name())],
            )
            .color(Color::Green),
        );
    }
    true
}

/// After a Healer stabilises a Downed ally: with Cure Wounds ready, it stands them up with 6 HP.
pub fn revivify(host: &mut dyn ServerHost, me: EntityRef, patient: PlayerRef) {
    let Some(s) = entity::get(me.id()) else {
        return;
    };
    if s.role != Role::Healer
        || s.ability_cooldown > 0
        || !conditions::can_act(Creature::of(host, me))
        || !crate::systems::downed::is_downed_now(patient.uuid())
    {
        return;
    }
    let amount = CURE_HEAL * s.devoted_bonus();
    entity::edit(me.id(), |t| t.ability_cooldown = CURE_COOLDOWN);
    log::info!(
        "[Hireling] {} Revivify -> {} ({amount} HP)",
        s.first_name(),
        qh::name(host, patient.uuid())
    );
    heal(host, patient.entity(), amount);
    let at = c::pos(host, patient.entity());
    let y = c::body_y(host, patient.entity(), 1.0);
    c::particles(
        host,
        me,
        "minecraft:heart",
        [at[0], y, at[2]],
        8,
        [0.4, 0.3, 0.4],
        0.0,
    );
}

// ---- Support: Rallying Song ----

fn rallying_song(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) -> bool {
    let near = allies(host, me, s, SONG_RANGE);
    let needed = near.iter().any(|a| {
        health_ratio(host, *a) < HURT
            || conditions::has(Creature::of(host, *a), Condition::Frightened)
    });
    if !needed {
        return false;
    }
    let ticks = (SONG_REGEN_TICKS as f32 * s.devoted_bonus()).round() as i32;
    let mut names = Vec::new();
    for ally in near {
        c::effect(host, ally, "minecraft:regeneration", ticks, 0, false, true);
        let creature = Creature::of(host, ally);
        let calmed = conditions::remove(host, creature, Condition::Frightened);
        names.push(format!(
            "{}{}",
            name_of(host, ally),
            if calmed {
                " (no longer frightened)"
            } else {
                ""
            }
        ));
        if let Some(p) = c::as_player(host, ally) {
            qh::action_bar(
                host,
                p.uuid(),
                tr(
                    "hireling.dndclasses.ability.song",
                    vec![util::lit(s.first_name())],
                )
                .color(Color::LightPurple),
            );
        }
    }
    entity::edit(me.id(), |t| t.ability_cooldown = SONG_COOLDOWN);
    swing(host, me, Hand::Main);
    let at = c::pos(host, me);
    let y = c::body_y(host, me, 1.2);
    c::particles(
        host,
        me,
        "minecraft:note",
        [at[0], y, at[2]],
        8,
        [0.6, 0.3, 0.6],
        1.0,
    );
    c::sound(host, me, "minecraft:block.note_block.harp", 1.0, 1.2);
    log::info!(
        "[Hireling] {} Rallying Song -> {} (Regeneration I, {ticks} ticks)",
        s.first_name(),
        names.join(", ")
    );
    true
}

// ---- Utility: Scout and Torchbearer ----

fn scout(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) {
    let people = side_players(host, me, s);
    if people.is_empty() {
        return;
    }
    let at = c::pos(host, me);
    for thing in crate::d20::perception::near(host, at, SCOUT_RANGE) {
        if thing.perception_dc() > SCOUT_PASSIVE {
            continue;
        }
        for p in &people {
            if !thing.hidden_from(host, *p) {
                continue;
            }
            log::info!(
                "[Perception] {} (hireling) spots {} for {} (passive {SCOUT_PASSIVE} vs DC {}) -> revealed",
                s.first_name(),
                thing.describe(),
                qh::name(host, p.uuid()),
                thing.perception_dc()
            );
            // As if they'd found it themselves: traps get outlined, hidden doors revealed to the party.
            thing.perceive(host, *p, true);
            if s.owner == Some(p.uuid()) {
                qh::tell(
                    host,
                    p.uuid(),
                    tr(
                        "hireling.dndclasses.ability.scout",
                        vec![util::lit(s.first_name())],
                    )
                    .color(Color::Aqua),
                );
            }
        }
    }
}

/// How far a step went (flat), or None for a teleport.
pub fn walked(last: [f64; 3], now: [f64; 3]) -> Option<f64> {
    let step = ((now[0] - last[0]).powi(2) + (now[2] - last[2]).powi(2)).sqrt();
    (step <= 4.0).then_some(step)
}

fn torchbearer(host: &mut dyn ServerHost, me: EntityRef, s: &Hireling) {
    let now = c::pos(host, me);
    let last = TORCH_WALK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .get(&me.id())
        .copied();
    let walked_so_far = last.map_or(0.0, |(_, w)| w);
    let store = |pos: [f64; 3], w: f64| {
        TORCH_WALK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(me.id(), (pos, w));
    };
    store(now, walked_so_far);
    let Some((last_pos, _)) = last else { return };
    let owner_here =
        entity::owner_player(host, s).is_some_and(|p| p.entity().level(host) == me.level(host));
    if s.waiting || !owner_here || s.torches <= 0 {
        return;
    }
    let Some(step) = walked(last_pos, now) else {
        return;
    };
    let Some(level) = me.level(host) else { return };
    let at = crate::dungeon::access::block_of(now);
    let light = {
        use mod_api::LightLayer;
        let block = level.brightness(host, LightLayer::Block, at).unwrap_or(15);
        let sky = level.brightness(host, LightLayer::Sky, at).unwrap_or(15)
            - level.get_sky_darken(host).unwrap_or(0);
        block.max(sky)
    };
    if light > TORCH_LIGHT {
        return;
    }
    let total = walked_so_far + step;
    store(now, total);
    if total < TORCH_EVERY {
        return;
    }
    let on_ground = me.on_ground(host).unwrap_or(false);
    let floor = [at[0], at[1] - 1, at[2]];
    let sturdy = level
        .block_face_sturdy(
            host,
            floor,
            mod_api::BlockFace::Up,
            mod_api::SupportType::Center,
        )
        .unwrap_or(false);
    if !crate::dungeon::access::is_air(host, level, at) || !sturdy || !on_ground {
        return; // try again next step
    }
    if !crate::dungeon::access::set(host, level, at, "minecraft:torch") {
        return;
    }
    c::sound(host, me, "minecraft:block.wood.place", 0.8, 1.0);
    swing(host, me, Hand::Off);
    entity::edit(me.id(), |t| t.torches -= 1);
    store(now, 0.0);
    let left = s.torches - 1;
    log::info!(
        "[Hireling] {} Torchbearer -> torch at {} {} {} ({left} left)",
        s.first_name(),
        at[0],
        at[1],
        at[2]
    );
    if left == 0
        && let Some(o) = s.owner
    {
        qh::tell(
            host,
            o,
            tr(
                "hireling.dndclasses.ability.torches_out",
                vec![util::lit(s.first_name())],
            )
            .color(Color::Yellow),
        );
    }
}

/// The owner right-clicks the Guide with torches: they go into its stock, up to 16.
pub fn refill_torches(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    me: EntityRef,
    held: &ItemStack,
    id: &str,
) -> bool {
    let Some(s) = entity::get(me.id()) else {
        return false;
    };
    if s.role != Role::Utility || id != "minecraft:torch" {
        return false;
    }
    let take = (held.count() as i32).min(TORCH_STOCK - s.torches);
    if take <= 0 {
        qh::action_bar(
            host,
            player.uuid(),
            tr(
                "hireling.dndclasses.ability.torches_full",
                vec![
                    util::lit(s.first_name()),
                    util::lit(TORCH_STOCK.to_string()),
                ],
            )
            .color(Color::Yellow),
        );
        return true;
    }
    if !super::state::is_creative(host, player)
        && let Some(l) = host.living(player.entity())
    {
        let _ = l.set_hand_item(host, Hand::Main, held.clone().shrink(take as u32));
    }
    entity::edit(me.id(), |t| t.torches += take);
    let now = s.torches + take;
    qh::action_bar(
        host,
        player.uuid(),
        tr(
            "hireling.dndclasses.ability.torches",
            vec![util::lit(s.first_name()), util::lit(now.to_string())],
        )
        .color(Color::Green),
    );
    log::info!(
        "[Hireling] {} takes {take} torches ({now} now)",
        s.first_name()
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_and_teleports() {
        assert_eq!(walked([0.0; 3], [3.0, 5.0, 4.0]), None);
        assert_eq!(walked([0.0; 3], [3.0, 5.0, 0.0]), Some(3.0));
    }
}
