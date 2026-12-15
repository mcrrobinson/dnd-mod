//! Alchemist skills (Java `AlchemistSkills`): Volatile Flask, Elixir of Healing, Grand Elixir, Iron
//! Stomach, Philosopher's Touch, the Mutagenist's Mutagen. Transmute and the brewing bans live in
//! `classes::alchemist`.

use std::sync::{Mutex, OnceLock};

use mod_api::{
    Compound, EntityRef, ExplosionInteraction, ExplosionSettings, Identifier, ItemStack, LivingRef,
    PlayerRef, ServerHost, Tag,
};

use super::{Kill, allies_near, effects};
use crate::classes::{common, fx};
use crate::core::DndClass;

pub const IRON_STOMACH: &str = "alchemist.iron_stomach";
pub const POTENT_BREWS: &str = "alchemist.potent_brews";
pub const EFFICIENT_BREWER: &str = "alchemist.efficient_brewer";
pub const PHILOSOPHERS_TOUCH: &str = "alchemist.philosophers_touch";
pub const MUTAGENIST: &str = "alchemist.mutagenist";
pub const TRANSMUTER: &str = "alchemist.transmuter";
pub const IDS: &[&str] = &[
    IRON_STOMACH,
    POTENT_BREWS,
    EFFICIENT_BREWER,
    PHILOSOPHERS_TOUCH,
    MUTAGENIST,
    TRANSMUTER,
];

/// Class XP per bottle brewed.
pub const BREW_XP: i32 = 2;
pub const EFFICIENT_BREWER_CHANCE: f32 = 0.25;

/// A brew finished at a stand the player used last (Java `AlchemistSkills.onBrew`): an Alchemist gets
/// [`BREW_XP`] per bottle brewed. True when Efficient Brewer keeps the ingredient.
pub fn on_brew(host: &mut dyn ServerHost, brewer: u128, brewed: i32) -> bool {
    let Some(player) = host.player(brewer) else {
        return false;
    };
    if common::class_of(host, brewer) != DndClass::Alchemist {
        return false;
    }
    crate::systems::progression::add_xp(host, player, brewed * BREW_XP);
    common::has_passive(host, brewer, EFFICIENT_BREWER) && super::chance(EFFICIENT_BREWER_CHANCE)
}

pub const MUTAGEN_TICKS: i32 = 10 * 20;
pub const POTION_KILL_BONUS_XP: i32 = 2;
pub const PHILOSOPHER_CHANCE: f32 = 0.1;
pub const FLASK_POWER: f32 = 2.5;
pub const FLASK_COLOR: i32 = 0xFF6A00;
pub const FLASK_MAX_AGE: u64 = 200;
pub const FLASK_SPEED: f32 = 1.0;
pub const FLASK_PITCH_OFFSET: f32 = -20.0;
pub const GRAND_ELIXIR_TICKS: i32 = 600;
pub const GRAND_ELIXIR_EFFECTS: usize = 3;
pub const ELIXIR_EFFECTS: [&str; 9] = [
    "minecraft:speed",
    "minecraft:strength",
    "minecraft:regeneration",
    "minecraft:resistance",
    "minecraft:fire_resistance",
    "minecraft:haste",
    "minecraft:jump_boost",
    "minecraft:absorption",
    "minecraft:night_vision",
];

/// Volatile flasks in flight: the projectile, its thrower and the tick it was thrown.
fn flasks() -> &'static Mutex<Vec<(EntityRef, u128, u64)>> {
    static F: OnceLock<Mutex<Vec<(EntityRef, u128, u64)>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

/// `GRAND_ELIXIR_EFFECTS` different picks from the pool, by a shuffle of `draws`.
pub fn pick_effects(mut draw: impl FnMut(usize) -> usize) -> Vec<&'static str> {
    let mut pool = ELIXIR_EFFECTS.to_vec();
    for i in (1..pool.len()).rev() {
        pool.swap(i, draw(i + 1));
    }
    pool.truncate(GRAND_ELIXIR_EFFECTS);
    pool
}

fn flask_stack(host: &dyn mod_api::Host) -> Option<ItemStack> {
    let key = host.item_key(&Identifier::parse("minecraft:splash_potion").ok()?)?;
    let mut stack = ItemStack::of(key);
    let mut contents = Compound::new();
    contents.insert("potion".into(), Tag::String("minecraft:awkward".into()));
    contents.insert("custom_color".into(), Tag::Int(FLASK_COLOR));
    let mut patch = Compound::new();
    patch.insert("minecraft:potion_contents".into(), Tag::Compound(contents));
    let _ = stack.apply_components(&patch);
    Some(stack)
}

pub fn activate(host: &mut dyn ServerHost, p: PlayerRef, id: &str) -> bool {
    let me = p.entity();
    match id {
        "alchemist.volatile_flask" => {
            let (Some(living), Some(stack), Ok(kind)) = (
                host.living(me),
                flask_stack(host),
                Identifier::parse("minecraft:splash_potion"),
            ) else {
                return false;
            };
            let Some(flask) = host.spawn_projectile_from_rotation(
                living,
                &kind,
                &stack,
                FLASK_PITCH_OFFSET,
                FLASK_SPEED,
                1.0,
            ) else {
                return false;
            };
            if let Ok(mut f) = flasks().lock() {
                f.push((flask.entity(), p.uuid(), super::now()));
            }
            fx::sound_pitched(host, me, "minecraft:entity.splash_potion.throw", 1.0, 0.8);
        }
        "alchemist.elixir_of_healing" => {
            for ally in allies_near(host, p, 6.0) {
                ally.heal(host, 8.0);
            }
            effects(
                host,
                p,
                "minecraft:entity.witch.drink",
                "minecraft:heart",
                15,
            );
        }
        "alchemist.grand_elixir" => {
            let picked = pick_effects(super::pick);
            for ally in allies_near(host, p, 8.0) {
                for effect in &picked {
                    common::add_effect(host, ally, effect, GRAND_ELIXIR_TICKS, 1);
                }
            }
            effects(
                host,
                p,
                "minecraft:block.brewing_stand.brew",
                "minecraft:witch",
                40,
            );
        }
        _ => return false,
    }
    true
}

/// `projectile_impact`: a Volatile Flask explodes where it lands (power 2.5, blocks kept).
pub fn on_projectile_impact(host: &mut dyn ServerHost, projectile: u32, at: [f64; 3]) {
    let Some(entity) = host.entity(projectile) else {
        return;
    };
    let thrower = flasks().lock().ok().and_then(|mut f| {
        let i = f.iter().position(|(e, _, _)| *e == entity)?;
        Some(f.remove(i).1)
    });
    let Some(thrower) = thrower else {
        return;
    };
    let Some(level) = entity.level(host) else {
        return;
    };
    let source = host.player(thrower).map(|p| p.entity());
    let _ = level.explode(
        host,
        source,
        at,
        FLASK_POWER,
        false,
        ExplosionInteraction::None,
        ExplosionSettings::default(),
    );
}

/// Flasks that never land are forgotten after 10 s.
pub fn server_tick(_host: &mut dyn ServerHost, tick: u64) {
    if let Ok(mut f) = flasks().lock() {
        f.retain(|(_, _, thrown)| tick - thrown < FLASK_MAX_AGE);
    }
}

/// Magic and explosion kills.
pub fn kill_xp(kill: &Kill<'_>) -> i32 {
    let t = kill.damage_type;
    let alchemical = matches!(t, "minecraft:magic" | "minecraft:indirect_magic")
        || common::damage_in_tag(t, "minecraft:is_explosion");
    i32::from(alchemical) * POTION_KILL_BONUS_XP
}

/// Iron Stomach: no Poison, Wither or Nausea.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef) {
    if super::owns(host, p.uuid(), IRON_STOMACH) {
        for effect in ["minecraft:poison", "minecraft:wither", "minecraft:nausea"] {
            common::remove_effect(host, living, effect);
        }
    }
}

/// Philosopher's Touch: 10% of ores drop twice.
pub fn on_block_broken(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    pos: [i32; 3],
    state: mod_api::BlockState,
) {
    if p.is_creative(host).unwrap_or(false)
        || !is_ore(host, state)
        || !super::owns(host, p.uuid(), PHILOSOPHERS_TOUCH)
    {
        return;
    }
    if super::chance(PHILOSOPHER_CHANCE) {
        super::extra_drops(host, p, pos, state, "minecraft:wax_on");
    }
}

fn is_ore(host: &dyn mod_api::Host, state: mod_api::BlockState) -> bool {
    const TAGS: [&str; 8] = [
        "minecraft:coal_ores",
        "minecraft:iron_ores",
        "minecraft:gold_ores",
        "minecraft:copper_ores",
        "minecraft:diamond_ores",
        "minecraft:emerald_ores",
        "minecraft:lapis_ores",
        "minecraft:redstone_ores",
    ];
    TAGS.iter().any(|t| super::block_in_tag(host, state, t))
        || super::block_id(host, state).as_deref() == Some("minecraft:nether_quartz_ore")
}

/// Mutagen (Mutagenist): drinking a potion with effects gives Strength for 10 s.
// TODO(horizon-api): Potent Brews (+50% potion durations) and the Transmuter's stronger Instant
// Health need the potion's effect application, which no hook exposes.
pub fn on_potion_drunk(host: &mut dyn ServerHost, player: u128, stack: &ItemStack) {
    if !common::is_item(host, stack, "minecraft:potion")
        || crate::classes::alchemist::potion_contents(stack).is_empty()
        || common::class_of(host, player) != DndClass::Alchemist
        || !common::has_subclass(host, player, MUTAGENIST)
    {
        return;
    }
    if let Some(l) = common::player_living(host, player) {
        common::add_effect(host, l, "minecraft:strength", MUTAGEN_TICKS, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grand_elixir_picks_three_different() {
        let mut n = 0;
        let picked = pick_effects(|bound| {
            n += 1;
            n % bound
        });
        assert_eq!(picked.len(), 3);
        assert!(picked[0] != picked[1] && picked[1] != picked[2] && picked[0] != picked[2]);
    }
}
