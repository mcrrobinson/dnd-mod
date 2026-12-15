//! Necromancer (Java `PowerUpEffect.spawnUndead`, `NecromancerSkills`, `ActiveTargetGoalMixin`,
//! `DnDClasses` wither-on-hit).
//!
//! - Every melee hit withers the target briefly (Wither I, 5 ticks).
//! - Undead monsters never pick a Necromancer as their target.
//! - Raise Dead: undead allies in a ring round the player (roster, gear and lifetime by rank), at
//!   most 10 at once, plus a Bone Wyvern at rank 5. They hunt hostile mobs and follow the player.

use std::sync::{Mutex, OnceLock};

use mod_api::{
    EntityRef, EquipmentSlot, Host, Identifier, ItemStack, LivingRef, MobRef, ServerHost,
    SpawnReason,
};

use super::common::{self, per_rank, ticks};
use super::fx;

pub const RAISE_DEAD_COUNT: [usize; 5] = [2, 3, 4, 5, 5];
pub const RAISE_DEAD_SECONDS: [f64; 5] = [10.0, 12.0, 14.0, 16.0, 20.0];
pub const BONE_WYVERN_RANK: u8 = 5;
pub const BONE_WYVERN: &str = "dndclasses:bone_wyvern";
pub const MAX_RAISED: usize = 10;
pub const RAISED_TAG: &str = "dndclasses.raised_dead";
pub const SUMMON_TAG: &str = "dndclasses.necromancer_summon";
/// Owner tag, `dndclasses.summoner:<uuid>` (Java uses a scoreboard team named after the UUID).
// TODO(horizon-api): no scoreboard team API; ownership is a command tag instead.
pub const OWNER_TAG_PREFIX: &str = "dndclasses.summoner:";
pub const CLASS_HIT_WITHER_TICKS: i32 = 5;
pub const BONECALLER: &str = "necromancer.bonecaller";
pub const PLAGUEBRINGER: &str = "necromancer.plaguebringer";
pub const UNDYING_SERVANTS_MULTIPLIER: f64 = 1.25;
/// How far a summon looks for hostile mobs (`ActiveTargetGoal` follow range), and the follow distances
/// of `FollowSummonerGoal(mob, player, 2.0, 5, 10)`.
pub const HUNT_RANGE: f64 = 16.0;
pub const FOLLOW_SPEED: f64 = 2.0;
pub const FOLLOW_START: f64 = 10.0;
pub const FOLLOW_STOP: f64 = 5.0;
pub const TELEPORT_DISTANCE: f64 = 24.0;
pub const MANAGE_INTERVAL: u64 = 10;

/// The undead Raise Dead raises at a rank, in order.
pub fn roster(rank: u8) -> &'static [&'static str] {
    match rank {
        0 | 1 => &["minecraft:zombie", "minecraft:skeleton"],
        2 => &["minecraft:zombie", "minecraft:skeleton", "minecraft:spider"],
        3 => &[
            "minecraft:husk",
            "minecraft:stray",
            "minecraft:spider",
            "minecraft:zombie",
        ],
        _ => &[
            "minecraft:wither_skeleton",
            "minecraft:wither_skeleton",
            "minecraft:husk",
            "minecraft:stray",
            "minecraft:spider",
        ],
    }
}

fn is_skeleton(kind: &str) -> bool {
    matches!(
        kind,
        "minecraft:skeleton" | "minecraft:stray" | "minecraft:wither_skeleton" | "minecraft:bogged"
    )
}

fn is_zombie(kind: &str) -> bool {
    matches!(
        kind,
        "minecraft:zombie" | "minecraft:husk" | "minecraft:drowned" | "minecraft:zombie_villager"
    )
}

/// Main hand and helmet for a raised mob (`PowerUpEffect.equipRaised`).
pub fn gear(kind: &str, rank: u8) -> (Option<&'static str>, Option<&'static str>) {
    let weapon = if is_skeleton(kind) {
        Some(if kind == "minecraft:wither_skeleton" {
            "minecraft:stone_sword"
        } else {
            "minecraft:bow"
        })
    } else if is_zombie(kind) {
        match rank {
            0 | 1 => None,
            2 => Some("minecraft:stone_sword"),
            _ => Some("minecraft:iron_sword"),
        }
    } else {
        None
    };
    let helmet = (is_skeleton(kind) || is_zombie(kind)).then_some(match rank {
        0..=2 => "minecraft:leather_helmet",
        3 => "minecraft:chainmail_helmet",
        _ => "minecraft:iron_helmet",
    });
    (weapon, helmet)
}

/// How long a summon lasts: Undying Servants makes a Bonecaller's 25% longer.
pub fn lifetime(ticks: i32, bonecaller: bool) -> i32 {
    if bonecaller {
        (ticks as f64 * UNDYING_SERVANTS_MULTIPLIER).round() as i32
    } else {
        ticks
    }
}

fn owner_tag(player: u128) -> String {
    format!("{OWNER_TAG_PREFIX}{}", super::bard::uuid_string(player))
}

/// The summoner's UUID string of a Necromancer summon.
pub fn summoner_of(host: &dyn Host, entity: EntityRef) -> Option<String> {
    entity
        .tags(host)?
        .into_iter()
        .find_map(|t| t.strip_prefix(OWNER_TAG_PREFIX).map(str::to_owned))
}

/// Summons alive, and the server tick each one goes on (`SkillHelpers.spawnSummon`).
struct Summon {
    entity: EntityRef,
    owner: u128,
    expires: u64,
}

fn summons() -> &'static Mutex<Vec<Summon>> {
    static S: OnceLock<Mutex<Vec<Summon>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn now() -> &'static Mutex<u64> {
    static N: OnceLock<Mutex<u64>> = OnceLock::new();
    N.get_or_init(Default::default)
}

fn stack(host: &dyn Host, id: &str) -> Option<ItemStack> {
    let key = host.item_key(&Identifier::parse(id).ok()?)?;
    Some(ItemStack::of(key))
}

/// Raise Dead.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let (Some(level), Some(center)) = (p.level(host), p.entity().position(host)) else {
        return false;
    };
    let bonecaller = common::has_subclass(host, player, BONECALLER);
    let life = lifetime(ticks(per_rank(&RAISE_DEAD_SECONDS, rank)), bonecaller);
    let roster = roster(rank);
    let tag = owner_tag(player);

    // Recasting tops the last lot up to the cap rather than stacking forever.
    let alive = summons()
        .lock()
        .map(|s| {
            s.iter()
                .filter(|s| s.owner == player)
                .map(|s| s.entity)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .into_iter()
        .filter(|e| {
            e.tags(host)
                .is_some_and(|t| t.iter().any(|t| t == RAISED_TAG))
        })
        .filter(|e| host.living(*e).is_some_and(|l| common::is_alive(host, l)))
        .count();
    let count = per_rank(&RAISE_DEAD_COUNT, rank).min(MAX_RAISED.saturating_sub(alive));
    for i in 0..count {
        let angle = i as f64 * std::f64::consts::TAU / count as f64;
        let kind = roster[i % roster.len()];
        let at = [
            center[0] + angle.cos() * 1.5,
            center[1],
            center[2] + angle.sin() * 1.5,
        ];
        let Some(entity) = level.spawn_mob(host, kind, at, SpawnReason::MobSummoned) else {
            continue;
        };
        if let Some(living) = host.living(entity) {
            equip(host, living, kind, rank);
        }
        entity.add_tag(host, RAISED_TAG);
        setup(host, entity, player, &tag, life);
    }

    if rank >= BONE_WYVERN_RANK && !has_bone_wyvern(host, player) {
        let at = [center[0], center[1] + 1.5, center[2]];
        if let Some(entity) = level.spawn_mob(host, BONE_WYVERN, at, SpawnReason::MobSummoned) {
            // `BoneWyvernEntity.setOwner(player)`: the SDK can't set an owner, so the Bone Wyvern reads its
            // Necromancer from `owner_of_servant` (`entities::dragons::owner_of`).
            setup(host, entity, player, &tag, life);
        }
    }
    fx::particles_at(
        host,
        p.entity(),
        "minecraft:soul",
        [center[0], center[1] + 0.5, center[2]],
        10 + 4 * count as i32,
        [1.5, 0.5, 1.5],
        0.02,
    );
    true
}

fn equip(host: &mut dyn ServerHost, living: LivingRef, kind: &str, rank: u8) {
    let (weapon, helmet) = gear(kind, rank);
    if let Some(w) = weapon.and_then(|w| stack(host, w)) {
        let _ = living.set_equipment(host, EquipmentSlot::MainHand, Some(w));
    }
    if let Some(h) = helmet.and_then(|h| stack(host, h)) {
        let _ = living.set_equipment(host, EquipmentSlot::Head, Some(h));
    }
    // Drop chances: TODO(horizon-api) no `setEquipmentDropChance`; summons' drops are cancelled in
    // `on_living_drops` instead.
    common::add_effect_flags(
        host,
        living,
        "minecraft:fire_resistance",
        -1,
        0,
        false,
        false,
        true,
    );
}

fn setup(host: &mut dyn ServerHost, entity: EntityRef, player: u128, tag: &str, life: i32) {
    entity.add_tag(host, SUMMON_TAG);
    entity.add_tag(host, tag);
    if let Some(mob) = host.mob(entity) {
        mob.set_persistence_required(host);
        // Their own target goals go, so spiders don't hunt players and zombies leave villagers alone.
        for goal in mob.target_goals(host).unwrap_or_default() {
            mob.remove_target_goal(host, goal.id);
        }
        // TODO(horizon-api): no "target any Monster" or "follow summoner" goal spec; `manage` steers them.
        mob.set_target(host, None);
    }
    let expires = now().lock().map(|n| *n).unwrap_or(0) + life.max(0) as u64;
    if let Ok(mut s) = summons().lock() {
        s.push(Summon {
            entity,
            owner: player,
            expires,
        });
    }
    fx::particles(host, entity, "minecraft:soul", 10, 0.3);
}

/// A summon from a skill (Skeletal Archers, Army of the Dead, Call of the Wild): spawned at
/// `angle` 1.5 blocks round the player, holding `weapon`, tracked and steered like the raised dead
/// for `life` ticks. Fire resistance for its lifetime when `fire_resistant`.
#[allow(clippy::too_many_arguments)]
pub fn spawn_servant(
    host: &mut dyn ServerHost,
    player: u128,
    kind: &str,
    weapon: Option<&str>,
    angle: f64,
    life: i32,
    fire_resistant: bool,
) -> Option<EntityRef> {
    let p = host.player(player)?;
    let level = p.level(host)?;
    let center = p.entity().position(host)?;
    let at = [
        center[0] + angle.cos() * 1.5,
        center[1],
        center[2] + angle.sin() * 1.5,
    ];
    let entity = level.spawn_mob(host, kind, at, SpawnReason::MobSummoned)?;
    if let Some(living) = host.living(entity) {
        if let Some(w) = weapon.and_then(|w| stack(host, w)) {
            let _ = living.set_equipment(host, EquipmentSlot::MainHand, Some(w));
        }
        if fire_resistant {
            common::add_effect(host, living, "minecraft:fire_resistance", life, 0);
        }
    }
    let tag = owner_tag(player);
    setup(host, entity, player, &tag, life);
    Some(entity)
}

/// The player's summons still tracked.
pub fn servants_of(player: u128) -> Vec<EntityRef> {
    summons()
        .lock()
        .map(|s| {
            s.iter()
                .filter(|s| s.owner == player)
                .map(|s| s.entity)
                .collect()
        })
        .unwrap_or_default()
}

/// The summoner of a tracked summon.
pub fn owner_of_servant(entity: EntityRef) -> Option<u128> {
    summons()
        .lock()
        .ok()?
        .iter()
        .find(|s| s.entity == entity)
        .map(|s| s.owner)
}

fn has_bone_wyvern(host: &mut dyn ServerHost, player: u128) -> bool {
    let entities: Vec<EntityRef> = summons()
        .lock()
        .map(|s| {
            s.iter()
                .filter(|s| s.owner == player)
                .map(|s| s.entity)
                .collect()
        })
        .unwrap_or_default();
    entities.into_iter().any(|e| {
        common::entity_type(host, e).as_deref() == Some(BONE_WYVERN)
            && host.living(e).is_some_and(|l| common::is_alive(host, l))
    })
}

/// Every server tick: expire summons, and every half second point them at hostile mobs and bring
/// them after their summoner.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    if let Ok(mut n) = now().lock() {
        *n = tick;
    }
    let due: Vec<EntityRef> = summons()
        .lock()
        .map(|mut s| {
            let (gone, keep): (Vec<_>, Vec<_>) = s.drain(..).partition(|s| s.expires <= tick);
            *s = keep;
            gone.into_iter().map(|s| s.entity).collect()
        })
        .unwrap_or_default();
    for e in due {
        if e.position(host).is_some() {
            fx::particles(host, e, "minecraft:soul", 10, 0.3);
            e.discard(host);
        }
    }
    if !tick.is_multiple_of(MANAGE_INTERVAL) {
        return;
    }
    let list: Vec<(EntityRef, u128)> = summons()
        .lock()
        .map(|s| s.iter().map(|s| (s.entity, s.owner)).collect())
        .unwrap_or_default();
    let mut dead = Vec::new();
    for (entity, owner) in list {
        let Some(mob) = host.mob(entity) else {
            dead.push(entity);
            continue;
        };
        if !common::is_alive(host, mob.living()) {
            dead.push(entity);
            continue;
        }
        manage(host, mob, owner);
    }
    if !dead.is_empty()
        && let Ok(mut s) = summons().lock()
    {
        s.retain(|s| !dead.contains(&s.entity));
    }
}

fn manage(host: &mut dyn ServerHost, mob: MobRef, owner: u128) {
    let entity = mob.entity();
    let Some(pos) = entity.position(host) else {
        return;
    };
    let has_target = mob.target(host).is_some_and(|t| common::is_alive(host, t));
    if !has_target {
        let target = common::living_within(host, entity, pos, HUNT_RANGE)
            .into_iter()
            .filter(|l| {
                common::is_alive(host, *l)
                    && common::is_monster(host, l.entity())
                    && summoner_of(host, l.entity()).is_none()
                    && super::bard::companion_owner(host, l.entity()).is_none()
            })
            .min_by(|a, b| {
                let da = a.entity().distance_to_sqr(host, pos).unwrap_or(f64::MAX);
                let db = b.entity().distance_to_sqr(host, pos).unwrap_or(f64::MAX);
                da.total_cmp(&db)
            });
        if let Some(t) = target {
            mob.set_target(host, Some(t));
            return;
        }
    }
    let Some(p) = host.player(owner) else {
        return;
    };
    let Some(owner_pos) = p.entity().position(host) else {
        return;
    };
    if p.level(host) != entity.level(host) {
        return;
    }
    let d2 = entity.distance_to_sqr(host, owner_pos).unwrap_or(0.0);
    if !has_target && d2 > TELEPORT_DISTANCE * TELEPORT_DISTANCE {
        entity.teleport_to(host, owner_pos, None);
    } else if !has_target && d2 > FOLLOW_START * FOLLOW_START {
        mob.move_to(host, owner_pos, FOLLOW_SPEED);
    }
}

/// Summons tagged as such but not in this server's list came back from a restart or chunk reload
/// without their behaviour; they go, as in Java.
pub fn tidy_untracked(host: &mut dyn ServerHost, entity: EntityRef) {
    let tracked = summons()
        .lock()
        .is_ok_and(|s| s.iter().any(|s| s.entity == entity));
    if !tracked
        && entity
            .tags(host)
            .is_some_and(|t| t.iter().any(|t| t == SUMMON_TAG))
    {
        entity.discard(host);
    }
}

/// `attack_entity` by a Necromancer: Wither I for 5 ticks.
pub fn on_attack(host: &mut dyn ServerHost, target: LivingRef) {
    common::add_effect(host, target, "minecraft:wither", CLASS_HIT_WITHER_TICKS, 0);
}

/// `living_change_target`: undead monsters leave Necromancers alone, and summons never turn on
/// players or each other.
pub fn blocks_target(
    host: &dyn Host,
    mob: EntityRef,
    target: EntityRef,
    target_class_necromancer: bool,
) -> bool {
    if summoner_of(host, mob).is_some() {
        return common::is_player(host, target) || summoner_of(host, target).is_some();
    }
    target_class_necromancer
        && common::is_undead(host, mob)
        && common::is_monster(host, mob)
        && !crate::entities::lich::defies_necromancers(mob.id())
}

/// `living_drops`: summons drop nothing.
pub fn drops_nothing(host: &dyn Host, entity: EntityRef) -> bool {
    entity
        .tags(host)
        .is_some_and(|t| t.iter().any(|t| t == SUMMON_TAG))
}

pub fn forget(player: u128) {
    let _ = player; // Summons outlive a relog until their time is up, as in Java.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rosters() {
        assert_eq!(roster(1).len(), 2);
        assert_eq!(roster(4)[0], "minecraft:wither_skeleton");
        assert_eq!(roster(5), roster(4));
        for rank in 1..=5 {
            assert!(per_rank(&RAISE_DEAD_COUNT, rank) >= roster(rank).len() || rank == 1);
        }
    }

    #[test]
    fn gear_by_rank() {
        assert_eq!(
            gear("minecraft:zombie", 1),
            (None, Some("minecraft:leather_helmet"))
        );
        assert_eq!(
            gear("minecraft:zombie", 3),
            (
                Some("minecraft:iron_sword"),
                Some("minecraft:chainmail_helmet")
            )
        );
        assert_eq!(
            gear("minecraft:wither_skeleton", 4),
            (Some("minecraft:stone_sword"), Some("minecraft:iron_helmet"))
        );
        assert_eq!(gear("minecraft:spider", 4), (None, None));
    }

    #[test]
    fn undying_servants() {
        assert_eq!(lifetime(200, false), 200);
        assert_eq!(lifetime(200, true), 250);
    }
}
