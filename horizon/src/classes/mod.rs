//! Class traits, weaknesses and special abilities (work package `classes`), one file per class.
//!
//! `lib.rs` calls the hook entry points below; each one fans out to the classes that need it.
//! The root specials are reached through [`special_for`] and [`power_up`].

pub mod alchemist;
pub mod artificer;
pub mod barbarian;
pub mod bard;
pub mod bloodhunter;
pub mod cleric;
pub mod client;
pub mod common;
pub mod druid;
pub mod fighter;
pub mod fx;
pub mod monk;
pub mod necromancer;
pub mod paladin;
pub mod potions;
pub mod ranger;
pub mod rogue;
pub mod skills;
pub mod warlock;
pub mod wizard;

use std::sync::atomic::{AtomicU64, Ordering};

use mod_api::{
    EffectApplicable, Flow, HostSide, LevelRandomHost, LivingRef, PayloadId, PlayerRef, Registrar,
    ServerHost,
};

use crate::core::{self, DndClass};
use common::{Deferred, Snapshot};

/// A class's root special: `activate(host, player, rank)`, true if it went off (the mana is spent).
pub type SpecialFn = fn(&mut dyn ServerHost, u128, u8) -> bool;

/// The root special of a class.
pub fn special_for(class: DndClass) -> Option<SpecialFn> {
    Some(match class {
        DndClass::None => return None,
        DndClass::Barbarian => barbarian::activate,
        DndClass::Bard => bard::activate,
        DndClass::Cleric => cleric::activate,
        DndClass::Druid => druid::activate,
        DndClass::Fighter => fighter::activate,
        DndClass::Monk => monk::activate,
        DndClass::Paladin => paladin::activate,
        DndClass::Ranger => ranger::activate,
        DndClass::Rogue => rogue::activate,
        DndClass::Wizard => wizard::activate,
        DndClass::Necromancer => necromancer::activate,
        DndClass::Warlock => warlock::activate,
        DndClass::Artificer => artificer::activate,
        DndClass::BloodHunter => bloodhunter::activate,
        DndClass::Alchemist => alchemist::activate,
    })
}

/// The power-up (Java `PowerUpEffect.play`): with full mana, fire the class's special and spend it
/// all. A special that finds nothing to act on keeps the mana.
// TODO(merge): systems — the power-up key, mana regeneration and `systems::specials` call this.
pub fn power_up(host: &mut dyn ServerHost, player: u128) -> bool {
    let class = common::class_of(host, player);
    let Some(special) = special_for(class) else {
        return false;
    };
    if !core::mana::has_full(host, player) {
        return false;
    }
    let rank = common::rank(host, player, class);
    if !special(host, player, rank) {
        return false;
    }
    core::mana::try_spend(host, player, core::mana::MANA_ICONS)
}

// ---- Registration ----

pub fn register(r: &mut dyn Registrar) {
    fx::register(r);
    r.register_key_mapping(
        mod_api::KeyRegistration::new(crate::races::breath::KEY_ID, "key.keyboard.b")
            .label(crate::races::breath::KEY_LABEL),
    );
    let mut payloads = r.payload_handlers();
    let mut reg = payloads.registrar("1");
    let air_jump = reg.play_to_server_typed::<client::AirJumpRequest>(
        PayloadId(client::AIR_JUMP_PAYLOAD.into()),
        |_, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?.uuid();
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            monk::on_air_jump(host, player);
            Ok(())
        },
    );
    let fireball = reg.play_to_server_typed::<warlock::FireballRequest>(
        PayloadId(warlock::FIREBALL_PAYLOAD.into()),
        |_, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?.uuid();
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            warlock::on_fireball_request(host, player);
            Ok(())
        },
    );
    let racial = reg.play_to_server_typed::<crate::races::breath::RacialPowerRequest>(
        PayloadId(crate::races::breath::PAYLOAD.into()),
        |_, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?.uuid();
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            crate::races::breath::use_racial_power(host, player);
            Ok(())
        },
    );
    let _ = client::RACIAL_POWER.set(racial);
    let _ = client::AIR_JUMP.set(air_jump);
    let _ = client::FIREBALL.set(fireball);
}

// ---- Server ticks ----

static SERVER_TICK: AtomicU64 = AtomicU64::new(0);

pub fn server_tick_count() -> u64 {
    SERVER_TICK.load(Ordering::Relaxed)
}

/// Night on the player's level clock (13000 to 23000), always in the Underdark (Java `GameTime`).
// TODO(merge): world — the Underdark's fixed clock belongs to the world package.
fn is_night(host: &mut dyn ServerHost, p: PlayerRef) -> bool {
    if p.dimension(host)
        .is_some_and(|d| d.to_string() == "dndclasses:underdark")
    {
        return true;
    }
    let time = p
        .level(host)
        .and_then(|l| l.day_time(host))
        .unwrap_or(0)
        .rem_euclid(24000);
    (13000..23000).contains(&time)
}

/// `server_tick` (end phase).
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    SERVER_TICK.store(tick, Ordering::Relaxed);
    if tick.is_multiple_of(200) {
        common::load_damage_tags(host);
    }
    necromancer::server_tick(host, tick);
    alchemist::server_tick(host, tick);
    skills::server_tick(host, tick);

    let players = host.players().server_players();
    let mut fighters = Vec::new();
    let mut warlocks = Vec::new();
    for p in players {
        let Some(living) = host.living(p.entity()) else {
            continue;
        };
        match common::class_of(host, p.uuid()) {
            DndClass::Fighter => fighters.push((p, living)),
            DndClass::Warlock => warlocks.push((p, living)),
            _ => {}
        }
    }
    warlock::server_tick(host, tick, &warlocks);
    if tick.is_multiple_of(fighter::ATTRACT_INTERVAL) {
        fighter::attract(host, &fighters);
    }
}

/// `player_tick_post` on the server.
pub fn player_tick(host: &mut dyn ServerHost, p: PlayerRef) {
    let uuid = p.uuid();
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    let class = common::class_of(host, uuid);
    let race = common::race_of(host, uuid);
    common::cache_class(uuid, class);
    let tick = server_tick_count();
    let age = tick as i32;
    let alive = common::is_alive(host, living);

    for work in common::take_deferred(uuid) {
        match work {
            Deferred::Heal(amount) => {
                if alive && living.health(host) < living.max_health(host) {
                    living.heal(host, amount);
                }
            }
            Deferred::Rebuke(attacker) => {
                if alive && let Some(attacker) = host.entity(attacker) {
                    crate::races::hellish_rebuke(host, p, attacker);
                }
            }
        }
    }
    for text in common::take_messages(uuid) {
        common::action_bar(host, p, text);
    }

    let main = common::main_hand(host, living);
    let snapshot = Snapshot {
        uuid,
        class,
        race,
        sword_in_main_hand: main.as_ref().is_some_and(|s| common::is_sword(host, s)),
        night: is_night(host, p),
        poisoned: common::has_effect(host, living, "minecraft:poison"),
        flurry_invulnerable: monk::is_rushing(uuid),
        monk_weapon: main
            .as_ref()
            .is_none_or(|s| common::is_item(host, s, monk::MONK_STAFF)),
        bear_totem: class == DndClass::Barbarian
            && common::has_subclass(host, uuid, barbarian::TOTEM_WARRIOR)
            && barbarian::is_raging(host, uuid),
    };
    common::store_snapshot(p.entity().id(), snapshot);
    skills::player_tick(host, p, living, snapshot.night);

    // Attribute rules run for every class, so a class change takes its modifiers away.
    monk::update_damage_modifier(host, living, class == DndClass::Monk);
    artificer::update_modifiers(host, uuid, living, class);
    paladin::update_nether_weakness(host, p, living, class);
    if tick.is_multiple_of(20) {
        druid::update_animal_hearts(host, p, living, class == DndClass::Druid);
    }
    ranger::tick_arrow_storm(host, p, living, class, age);
    crate::races::player_tick(host, p, living, race, tick);
    if !alive {
        return;
    }
    let game_time = p.level(host).and_then(|l| l.game_time(host)).unwrap_or(0);
    match class {
        DndClass::Cleric => cleric::tick(host, p, living, game_time, tick),
        _ => cleric::tick_repelled(host, p, living, game_time),
    }
    match class {
        DndClass::Druid => {
            druid::tick(host, p);
            if tick.is_multiple_of(20) {
                druid::second_tick(host, p, living, age);
            }
        }
        DndClass::Monk => {
            monk::tick_air_jumps(host, p, living);
            monk::tick_rush(host, p);
        }
        DndClass::Ranger => ranger::tick(host, p),
        DndClass::Rogue => rogue::tick(host, p),
        DndClass::Wizard => wizard::remove_heavy_armor(host, p, living),
        _ => {}
    }
}

pub fn player_logged_out(player: u128) {
    barbarian::forget(player);
    monk::forget(player);
    ranger::forget(player);
    warlock::forget(player);
    necromancer::forget(player);
    alchemist::on_container_closed(player);
    common::forget_snapshot(player);
    skills::player_logged_out(player);
}

// ---- Combat ----

/// `attack_entity`: the acting player swings at `target`.
pub fn attack_entity(host: &mut dyn ServerHost, target: i32) -> Flow {
    let Some(p) = host.players().acting_player() else {
        return Flow::Continue;
    };
    let Some(attacker) = host.living(p.entity()) else {
        return Flow::Continue;
    };
    let class = common::class_of(host, p.uuid());
    if class == DndClass::Monk && !monk::can_attack_with(host, attacker) {
        let text = common::msg(
            "monk.staff_or_fists",
            "Monks can only fight with a staff or bare fists!",
            "red",
        );
        common::action_bar(host, p, text);
        return Flow::Cancel;
    }
    let Some(target) = u32::try_from(target).ok().and_then(|id| host.entity(id)) else {
        return Flow::Continue;
    };
    match class {
        DndClass::Necromancer => {
            if let Some(living) = host.living(target) {
                necromancer::on_attack(host, living);
            }
        }
        DndClass::BloodHunter => bloodhunter::on_attack(host, attacker, target),
        _ => {}
    }
    if let Some(living) = host.living(target) {
        skills::attack_entity(host, p, living);
    }
    Flow::Continue
}

/// `living_incoming_damage`.
pub fn incoming_damage(
    _level: &mut dyn LevelRandomHost,
    event: &mut mod_api::LivingIncomingDamageEvent<'_>,
) -> Flow {
    let damage_type = event.source.damage_type;
    if let Some(victim) = common::snapshot(event.entity) {
        if victim.flurry_invulnerable && !common::bypasses_invulnerability(damage_type) {
            return Flow::Cancel;
        }
        if victim.class == DndClass::Warlock && common::is_fire_damage(damage_type) {
            return Flow::Cancel;
        }
        // Bard: a poison tick (magic damage from nothing) heals 1 instead.
        if victim.class == DndClass::Bard
            && victim.poisoned
            && damage_type == "minecraft:magic"
            && event.source.causing <= 0
            && event.source.direct <= 0
        {
            common::defer(victim.uuid, Deferred::Heal(1.0));
            return Flow::Cancel;
        }
        if victim.bear_totem {
            let d = event.container.new_damage();
            event
                .container
                .set_new_damage(d * barbarian::BEAR_TOTEM_MULTIPLIER);
        }
        let d = event.container.new_damage();
        let raced = crate::races::incoming_damage(
            &victim,
            damage_type,
            event.source.causing,
            event.source.direct,
            d,
        );
        if raced != d {
            event.container.set_new_damage(raced);
        }
    }
    let hit = skills::SkillHit {
        damage_type,
        causing: event.source.causing,
        direct: event.source.direct,
        victim: event.entity,
        victim_kind: event.kind,
    };
    let d = event.container.new_damage();
    let modified = skills::modify_damage(&hit, d);
    if modified <= 0.0 && d > 0.0 {
        return Flow::Cancel;
    }
    if modified != d {
        event.container.set_new_damage(modified);
    }
    if event.source.causing > 0
        && let Some(attacker) = common::snapshot(event.source.causing)
        && attacker.class == DndClass::BloodHunter
        && attacker.sword_in_main_hand
    {
        let d = event.container.new_damage();
        event
            .container
            .set_new_damage(d * bloodhunter::sword_multiplier(attacker.night));
    }
    Flow::Continue
}

/// `living_death`: Half-Orc Relentless Endurance (cancels the death), then Berserker Frenzy on melee kills.
pub fn living_death(
    host: &mut dyn ServerHost,
    entity: u32,
    source: &mod_api::HurtSource<'_>,
) -> Flow {
    if let Some(e) = host.entity(entity)
        && let Some(uuid) = common::player_uuid_of(host, e)
        && let Some(p) = host.player(uuid)
        && crate::races::relentless_endurance(host, p, source.damage_type)
    {
        return Flow::Cancel;
    }
    if source.causing > 0
        && source.causing == source.direct
        && let Some(killer) = common::snapshot(source.causing)
        && killer.class == DndClass::Barbarian
    {
        barbarian::on_melee_kill(host, killer.uuid);
    }
    let Some(victim) = host.entity(entity) else {
        return Flow::Continue;
    };
    let kind = common::entity_type(host, victim).unwrap_or_default();
    if let Some(killer) = common::snapshot(source.causing)
        && killer.uuid != common::player_uuid_of(host, victim).unwrap_or(0)
        && let Some(p) = host.player(killer.uuid)
    {
        let kill = skills::Kill {
            killer: p,
            victim,
            victim_kind: &kind,
            damage_type: source.damage_type,
            melee: source.causing > 0 && source.causing == source.direct,
            arrow: matches!(source.damage_type, "minecraft:arrow" | "minecraft:trident"),
        };
        skills::on_kill(host, &kill);
    }
    skills::on_death(host, victim, source);
    Flow::Continue
}

/// `living_drops`: Necromancer summons drop nothing.
pub fn living_drops(host: &mut dyn ServerHost, entity: u32, drops: &mut Vec<mod_api::ItemDrop>) {
    if let Some(e) = host.entity(entity)
        && necromancer::drops_nothing(host, e)
    {
        drops.clear();
    }
}

// ---- Effects and targets ----

/// `mob_effect_applicable`.
pub fn effect_applicable(
    host: &mut dyn ServerHost,
    entity: LivingRef,
    effect: mod_api::EffectKey,
) -> Option<EffectApplicable> {
    rogue::effect_applicable(host, entity, effect)
        .or_else(|| wizard::effect_applicable(host, entity, effect))
        .or_else(|| {
            let uuid = common::player_uuid_of(host, entity.entity())?;
            let id = ["minecraft:wither", "minecraft:poison"]
                .into_iter()
                .find(|id| host.effect_key(id) == Some(effect))?;
            skills::paladin::blocks_effect(host, uuid, id).then_some(EffectApplicable::Deny)
        })
}

/// `living_change_target`: whether the mob must not take `new_target`.
pub fn blocks_target(host: &dyn mod_api::Host, mob: mod_api::MobRef, target: LivingRef) -> bool {
    let me = mob.entity();
    let them = target.entity();
    let uuid = common::player_uuid_of(host, them);
    if bard::blocks_target(host, me, them, uuid) {
        return true;
    }
    let class = uuid.map(common::cached_class).unwrap_or_default();
    if necromancer::blocks_target(host, me, them, class == DndClass::Necromancer) {
        return true;
    }
    if uuid.is_none() {
        return false;
    }
    if common::has_effect(host, target, cleric::MOB_REPEL) {
        return true;
    }
    // Bard: monsters don't pick a Bard as a target.
    // TODO(merge): systems — Java lets them while the Bard has Identity hostility (attacked recently).
    class == DndClass::Bard && common::is_monster(host, me)
}

// ---- Items ----

/// `living_entity_use_item_start` for a player (`entity` None).
pub fn use_item_start(host: HostSide, stack: &mod_api::ItemStack) -> Flow {
    match host {
        HostSide::Server(host) => {
            let Some(p) = host.players().acting_player() else {
                return Flow::Continue;
            };
            let class = common::class_of(host, p.uuid());
            let item = common::item_id(host, stack);
            let Some((key, fallback)) = potions::use_ban(class, &item) else {
                return Flow::Continue;
            };
            let text = common::msg(key, fallback, "white");
            common::action_bar(host, p, text);
            Flow::Cancel
        }
        HostSide::Client(host) => {
            let Some(p) = host.local_player() else {
                return Flow::Continue;
            };
            let class = common::cached_class(p.uuid());
            let item = common::item_id(host, stack);
            if potions::use_ban(class, &item).is_some() {
                Flow::Cancel
            } else {
                Flow::Continue
            }
        }
    }
}

/// `food_level_changed`.
pub fn food_level_changed(host: &mut dyn ServerHost, player: u128, from: i32, to: i32) -> Flow {
    if rogue::on_food_level_changed(host, player, from, to) {
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// `item_toss`: Blood Hunters keep their swords (Horizon loses a cancelled toss, so it's given back).
pub fn item_toss(host: &mut dyn ServerHost, player: u128, item: mod_api::ItemEntityRef) -> Flow {
    let Some(stack) = item.stack(host) else {
        return Flow::Continue;
    };
    if !bloodhunter::blocks_toss(host, player, &stack) {
        return Flow::Continue;
    }
    if let Some(p) = host.player(player) {
        let _ = p.give_stack(host, stack);
    }
    Flow::Cancel
}

/// `item_picked_up`.
pub fn item_picked_up(host: &mut dyn ServerHost, event: &mut mod_api::ItemPickedUpEvent<'_>) {
    ranger::on_item_picked_up(host, event);
}

/// `living_get_projectile`: Arrow Storm needs no arrows, on both sides (the client checks for ammo
/// before it starts drawing).
pub fn get_projectile(host: HostSide, event: &mut mod_api::LivingGetProjectileEvent<'_>) {
    let Some(player) = event.player else {
        return;
    };
    let arrow_storm = match &host {
        HostSide::Server(h) => h
            .player(player)
            .and_then(|p| h.living(p.entity()))
            .is_some_and(|l| common::has_effect(*h, l, ranger::ARROW_STORM)),
        HostSide::Client(h) => h
            .player(player)
            .and_then(|p| h.living(p.entity()))
            .is_some_and(|l| common::has_effect(*h, l, ranger::ARROW_STORM)),
    };
    let arrow = || {
        let host: &dyn mod_api::Host = match &host {
            HostSide::Server(h) => *h,
            HostSide::Client(h) => *h,
        };
        mod_api::Identifier::parse("minecraft:arrow")
            .ok()
            .and_then(|id| host.item_key(&id))
            .map(mod_api::ItemStack::of)
    };
    if let Some(stack) = ranger::projectile(arrow_storm, event.projectile, arrow) {
        *event.projectile = Some(stack);
    }
}

// ---- Menus ----

/// `container_opened`.
pub fn container_opened(
    host: &mut dyn ServerHost,
    player: u128,
    kind: &str,
    pos: Option<[i32; 3]>,
) -> Flow {
    if matches!(
        paladin::on_container_opened(host, player, kind),
        Flow::Cancel
    ) {
        return Flow::Cancel;
    }
    alchemist::on_container_opened(host, player, kind, pos);
    Flow::Continue
}

/// `anvil_update`: Alchemists can't put enchanted books on.
pub fn anvil_update(host: HostSide, event: &mut mod_api::AnvilUpdateEvent<'_>) {
    let (class, right_is_book) = match &host {
        HostSide::Server(h) => {
            let book = event
                .update
                .right
                .as_ref()
                .is_some_and(|s| common::is_item(*h, s, "minecraft:enchanted_book"));
            (common::cached_class(event.player), book)
        }
        HostSide::Client(h) => {
            let book = event
                .update
                .right
                .as_ref()
                .is_some_and(|s| common::is_item(*h, s, "minecraft:enchanted_book"));
            (common::cached_class(event.player), book)
        }
    };
    if class != DndClass::Alchemist || !alchemist::block_anvil_book(event.update, right_is_book) {
        return;
    }
    if let HostSide::Server(h) = host
        && let Some(p) = h.player(event.player)
    {
        let text = common::msg(
            "alchemist.cannot_enchant",
            "Alchemists cannot enchant items.",
            "red",
        );
        common::action_bar(h, p, text);
    }
}

/// `projectile_impact`: Danger Sense and Entropic Ward let a projectile pass a player; Transmute
/// flasks become clouds and Volatile Flasks explode where they land.
pub fn projectile_impact(
    host: &mut dyn ServerHost,
    event: &mut mod_api::ProjectileImpactEvent<'_>,
) -> Flow {
    if let Some(hit) = event.entity
        && let Some(target) = host.entity(hit)
        && let Some(uuid) = common::player_uuid_of(host, target)
        && let Some(projectile) = host.entity(event.projectile)
        && skills::projectile_hits_player(host, uuid, projectile, event.owner)
    {
        return Flow::Cancel;
    }
    alchemist::on_projectile_impact(host, event.projectile, event.at);
    skills::alchemist::on_projectile_impact(host, event.projectile, event.at);
    Flow::Continue
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_class_has_a_special() {
        for class in DndClass::ALL {
            assert_eq!(special_for(*class).is_some(), *class != DndClass::None);
        }
    }

    #[test]
    fn tick_counter() {
        SERVER_TICK.store(5, Ordering::Relaxed);
        assert_eq!(server_tick_count(), 5);
    }
}
