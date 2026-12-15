//! A mob type's fixed facts from the Java (`createXAttributes`, `initGoals`, `experiencePoints`)
//! and what the port does with them when one joins a level: the template's goals are taken out
//! and the Java's vanilla goals put back at the Java priorities (the mod's own goals, added by its
//! `EntityPart::register_goals`, stay), its attributes are set on a fresh spawn, and it drops the
//! Java's experience.

use mod_api::{
    EntityRef, GoalSpec, LevelRandomHost, LivingIncomingDamageEvent, LivingRef, MobFilter,
    RegisterEntityRenderersEvent, Registrar, ServerHost,
};

pub type GoalList = Vec<(i32, GoalSpec)>;

/// See [`MobSpec::extra_drops`].
pub type ExtraDrops = fn(&mut dyn ServerHost, EntityRef, &mut Vec<mod_api::ItemDrop>);

/// See [`MobSpec::prevent_death`].
pub type PreventDeath = fn(&mut dyn ServerHost, EntityRef, &str) -> bool;

/// A hit that landed (`living_damage_post`), as every mob module hears it.
#[derive(Clone, Copy, Debug)]
pub struct Hit<'a> {
    pub victim: u32,
    /// `getAttacker` (0 for none).
    pub attacker: u32,
    /// `getSource` (the projectile, or the attacker for melee; 0 for none).
    pub direct: u32,
    pub damage_type: &'a str,
    /// The incoming amount (the Java `damage(source, amount)` argument).
    pub amount: f32,
}

fn no_goals() -> GoalList {
    Vec::new()
}

pub struct MobSpec {
    /// `dndclasses:owlbear`.
    pub id: &'static str,
    /// Base attribute values (`createXAttributes`), by attribute id.
    pub attributes: &'static [(&'static str, f64)],
    /// `experiencePoints`.
    pub xp: i32,
    /// Vanilla goals of the goal selector, at the Java priorities.
    pub goals: fn() -> GoalList,
    /// Vanilla goals of the target selector.
    pub targets: fn() -> GoalList,
    /// Names (`Goal::name`) of the mod goals the type's part registers: kept when the
    /// template's goals are removed.
    pub keep: &'static [&'static str],
    /// More to do on joining (`fresh` on a new spawn, not a load).
    pub on_join: Option<fn(&mut dyn ServerHost, EntityRef, bool)>,
    /// Drops one mob's runtime state (its `Brains`) when it leaves its level.
    pub forget: Option<fn(u32)>,
    /// Drops every mob's runtime state when the server stops.
    pub clear: Option<fn()>,
    /// `Hooks::register`: attach the type's entity part(s) (behind
    /// `#[cfg(not(target_arch = "wasm32"))]`: parts are native-only).
    pub register: Option<fn(&mut dyn Registrar)>,
    /// `Hooks::register_entity_renderers`: the type's renderer.
    pub renderer: Option<fn(&mut RegisterEntityRenderersEvent<'_>)>,
    /// Every hit of every living entity (filter on your own brains/ids).
    pub on_hit: Option<fn(Hit<'_>)>,
    /// Every incoming hit before it lands (`living_incoming_damage`; set `event.cancelled` to
    /// refuse it, or change `event.container`): a stunned mob's blow, damage resistances.
    pub on_incoming: Option<fn(&mut dyn LevelRandomHost, &mut LivingIncomingDamageEvent<'_>)>,
    /// `onDeath` of a mob of this type.
    pub on_death: Option<fn(&mut dyn ServerHost, EntityRef)>,
    /// A death to refuse (the troll falls instead): given the damage type, returns true to keep it
    /// alive (it must set its own health above 0).
    pub prevent_death: Option<PreventDeath>,
    /// This death drops no loot or experience (a troll not burned).
    pub no_drops: Option<fn(u32) -> bool>,
    /// Changes the drops on death (the cube's absorbed items, the mimic's chest loot).
    pub extra_drops: Option<ExtraDrops>,
}

impl MobSpec {
    /// The empty spec to fill with struct update syntax (`..MobSpec::BASE`).
    pub const BASE: MobSpec = MobSpec {
        id: "",
        attributes: &[],
        xp: 0,
        goals: no_goals,
        targets: no_goals,
        keep: &[],
        on_join: None,
        forget: None,
        clear: None,
        register: None,
        renderer: None,
        on_hit: None,
        on_incoming: None,
        on_death: None,
        prevent_death: None,
        no_drops: None,
        extra_drops: None,
    };
}

impl MobSpec {
    pub fn join(&self, host: &mut dyn ServerHost, entity: EntityRef, fresh: bool) {
        if let Some(mob) = host.mob(entity) {
            replace_goals(host, mob, self.keep, &(self.goals)(), &(self.targets)());
            if fresh {
                // A zombie template's baby roll and reinforcement chance are not the Java mob's.
                mob.set_baby(host, false);
            }
        }
        if fresh {
            let living = LivingRef::new(entity);
            for (attribute, value) in self.attributes {
                living.set_attribute_base(host, attribute, *value);
            }
            living.set_attribute_base(host, "minecraft:spawn_reinforcements", 0.0);
            if let Some(max) = living.max_health(host) {
                living.set_health(host, max);
            }
        }
        if let Some(f) = self.on_join {
            f(host, entity, fresh);
        }
    }
}

/// Removes every goal of both selectors not named in `keep`, then adds `goals` and `targets`.
pub fn replace_goals(
    host: &mut dyn ServerHost,
    mob: mod_api::MobRef,
    keep: &[&str],
    goals: &[(i32, GoalSpec)],
    targets: &[(i32, GoalSpec)],
) {
    let mut ids: Vec<&'static str> = mob
        .goals(host)
        .unwrap_or_default()
        .iter()
        .map(|g| g.id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids.into_iter().filter(|id| !keep.contains(id)) {
        mob.remove_goal(host, id);
    }
    let mut ids: Vec<&'static str> = mob
        .target_goals(host)
        .unwrap_or_default()
        .iter()
        .map(|g| g.id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids.into_iter().filter(|id| !keep.contains(id)) {
        mob.remove_target_goal(host, id);
    }
    for (priority, goal) in goals {
        if !mob.add_goal(host, *priority, goal) {
            log::warn!(
                "[dndclasses] {} refused goal {}",
                mob.entity().id(),
                goal.id()
            );
        }
    }
    for (priority, goal) in targets {
        if !mob.add_target_goal(host, *priority, goal) {
            log::warn!(
                "[dndclasses] {} refused target goal {}",
                mob.entity().id(),
                goal.id()
            );
        }
    }
}

// ---- The vanilla goals the Java uses, by their Yarn names ----

/// `SwimGoal`.
pub fn swim() -> GoalSpec {
    GoalSpec::Float
}

/// `MeleeAttackGoal(mob, speed, pauseWhenMobIdle)`.
pub fn melee(speed: f64, follow_unseen: bool) -> GoalSpec {
    GoalSpec::MeleeAttack {
        speed,
        follow_unseen,
    }
}

/// `WanderAroundFarGoal(mob, speed)`: a water-avoiding stroll (probability 0.001).
pub fn wander_far(speed: f64) -> GoalSpec {
    GoalSpec::Stroll {
        speed,
        interval: 120,
        water_avoiding: Some(0.001),
        swim: false,
        flying: false,
    }
}

/// `WanderAroundGoal(mob, speed)`.
pub fn wander(speed: f64) -> GoalSpec {
    GoalSpec::Stroll {
        speed,
        interval: 120,
        water_avoiding: None,
        swim: false,
        flying: false,
    }
}

/// `LookAtEntityGoal(mob, PlayerEntity.class, range)`.
pub fn look_at_player(range: f32) -> GoalSpec {
    GoalSpec::LookAtPlayer {
        range,
        probability: 0.02,
        only_horizontal: false,
        mobs: false,
        only: None,
    }
}

/// `LookAroundGoal`.
pub fn look_around() -> GoalSpec {
    GoalSpec::RandomLookAround
}

/// `RevengeGoal(mob)`; `alert` is `.setGroupRevenge()`.
pub fn revenge(alert: bool) -> GoalSpec {
    GoalSpec::HurtByTarget { alert }
}

/// `ActiveTargetGoal<>(mob, PlayerEntity.class, checkVisibility)`.
pub fn target_players(must_see: bool) -> GoalSpec {
    GoalSpec::NearestTarget {
        prey: MobFilter::Player,
        must_see,
        must_reach: false,
        interval: 10,
    }
}

/// `ActiveTargetGoal<>(mob, <species>, reciprocalChance, checkVisibility, checkCanNavigate, ...)`.
pub fn target_species(
    species: &[&str],
    interval: i32,
    must_see: bool,
    must_reach: bool,
) -> GoalSpec {
    GoalSpec::NearestTarget {
        prey: MobFilter::Species(species.iter().map(|s| (*s).to_owned()).collect()),
        must_see,
        must_reach,
        interval,
    }
}

/// `MerchantEntity.class` as a target: the villagers and wandering traders.
pub const MERCHANTS: &[&str] = &["minecraft:villager", "minecraft:wandering_trader"];

/// `AnimalEntity.class` (the vanilla animals; `AnimalEntity` has no species filter in Horizon's
/// goal spec, so the farm and wild animals are listed).
pub const ANIMALS: &[&str] = &[
    "minecraft:cow",
    "minecraft:pig",
    "minecraft:sheep",
    "minecraft:chicken",
    "minecraft:rabbit",
    "minecraft:goat",
    "minecraft:fox",
    "minecraft:llama",
    "minecraft:horse",
    "minecraft:donkey",
    "minecraft:mule",
    "minecraft:mooshroom",
    "minecraft:wolf",
    "minecraft:cat",
    "minecraft:ocelot",
    "minecraft:panda",
    "minecraft:polar_bear",
    "minecraft:turtle",
    "minecraft:armadillo",
    "minecraft:camel",
    "minecraft:sniffer",
    "minecraft:frog",
    "minecraft:goat",
];
