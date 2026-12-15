//! Druid (Java `DruidRules`, `PlayerEntityMixin` tick, `DruidSkills.WILD_SHAPE`).
//!
//! - +1 heart of max health per living tamed animal the Druid owns in their level, up to 5 (10 with
//!   Beast Bond), recounted every second.
//! - Light 10+ regenerates 0.5 health a second; light 4 or less adds 0.1 exhaustion a second.
//! - Can't swim: sinks at 0.5 blocks a tick when fully under water (not creative, spectator, flying,
//!   or with Tidecaller).
//! - Wild Shape: needs the Identity mod's player morphs, which Horizon has no route for.

use mod_api::{AttributeOperation, LightLayer, LivingRef, PlayerRef, ServerHost};

use super::common::{self, per_rank, ticks};

pub const MAX_ANIMAL_HEARTS: usize = 5;
pub const BEAST_BOND_MAX_ANIMAL_HEARTS: usize = 10;
pub const REGEN_LIGHT_LEVEL: i32 = 10;
pub const DARK_LIGHT_LEVEL: i32 = 4;
/// 4.0 is half a drumstick, so about one every 40 s.
pub const DARK_EXHAUSTION_PER_SECOND: f32 = 0.1;
pub const SINK_SPEED: f64 = -0.5;
pub const ANIMAL_HEARTS_ID: &str = "druid_animal_hearts";
/// Wild Shape duration per rank, in seconds.
pub const WILD_SHAPE_SECONDS: [f64; 4] = [15.0, 20.0, 25.0, 30.0];

/// The tier a form needs (Wild Shape rank), Java `DruidSkills.bestiaryRank`.
pub fn form_tier(entity_type: &str) -> u8 {
    match entity_type.strip_prefix("minecraft:") {
        Some("wolf" | "goat" | "cat" | "ocelot" | "axolotl" | "bee" | "parrot" | "strider") => 2,
        Some(
            "polar_bear" | "horse" | "donkey" | "mule" | "skeleton_horse" | "zombie_horse"
            | "llama" | "trader_llama" | "camel" | "panda" | "hoglin" | "sniffer",
        ) => 3,
        Some(_) => 1,
        // The mod's own creatures (Owlbear) and other mods' creatures.
        None => 4,
    }
}

/// Health bonus from `tamed` animals.
pub fn animal_hearts_bonus(tamed: usize, beast_bond: bool) -> f64 {
    let max = if beast_bond {
        BEAST_BOND_MAX_ANIMAL_HEARTS
    } else {
        MAX_ANIMAL_HEARTS
    };
    tamed.min(max) as f64 * 2.0
}

/// Java `World.getLightLevel(pos)`: the brighter of block light and sky light less the sky darkening.
pub fn light_level(host: &mut dyn ServerHost, p: PlayerRef) -> Option<i32> {
    let e = p.entity();
    let level = e.level(host)?;
    let pos = e.block_position(host)?;
    let block = level.brightness(host, LightLayer::Block, pos)?;
    let sky =
        level.brightness(host, LightLayer::Sky, pos)? - level.get_sky_darken(host).unwrap_or(0);
    Some(block.max(sky))
}

fn count_tamed(host: &mut dyn ServerHost, p: PlayerRef) -> usize {
    let owner = p.uuid();
    let Some(level) = p.level(host) else {
        return 0;
    };
    level
        .all_entities(host)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| host.living(e))
        .filter(|l| common::is_alive(host, *l) && l.owner(host) == Some(owner))
        .count()
}

/// Keeps the animal-hearts modifier in step; removes it for any other class.
pub fn update_animal_hearts(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    living: LivingRef,
    is_druid: bool,
) {
    let bonus = if is_druid {
        let beast_bond = common::has_passive(host, p.uuid(), "druid.beast_bond");
        animal_hearts_bonus(count_tamed(host, p), beast_bond)
    } else {
        0.0
    };
    let changed = common::keep_modifier(
        host,
        living,
        "minecraft:max_health",
        ANIMAL_HEARTS_ID,
        bonus,
        AttributeOperation::AddValue,
        bonus > 0.0,
    );
    if changed {
        common::cap_health(host, living);
    }
}

/// Once a second for Druids: animal hearts and light.
pub fn second_tick(host: &mut dyn ServerHost, p: PlayerRef, living: LivingRef, age: i32) {
    update_animal_hearts(host, p, living, true);
    let Some(light) = light_level(host, p) else {
        return;
    };
    if light >= REGEN_LIGHT_LEVEL {
        if living.health(host) < living.max_health(host) {
            living.heal(host, 0.5);
        }
        // Photosynthesis: half a drumstick every 3 seconds.
        if age % 60 < 20 && common::has_passive(host, p.uuid(), "druid.photosynthesis") {
            p.feed(host, 1, 0.5);
        }
    } else if light <= DARK_LIGHT_LEVEL {
        p.add_exhaustion(host, DARK_EXHAUSTION_PER_SECOND);
    }
}

/// Every tick: Druids can't swim.
pub fn tick(host: &mut dyn ServerHost, p: PlayerRef) {
    let e = p.entity();
    if !e.is_under_water(host).unwrap_or(false) || common::is_creative_or_spectator(host, p) {
        return;
    }
    if p.abilities(host).is_some_and(|a| a.flying)
        || common::has_passive(host, p.uuid(), "druid.tidecaller")
    {
        return;
    }
    if let Some(v) = e.velocity(host) {
        // A player's own client moves it, so this goes through the player's velocity.
        p.set_velocity(host, [v[0], SINK_SPEED, v[2]]);
    }
}

/// Wild Shape.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let _ = ticks(per_rank(&WILD_SHAPE_SECONDS, rank));
    // TODO(horizon-api): player morphs (the Identity mod's `PlayerIdentity.updateIdentity`); the Java also
    // refuses without Identity installed, keeping the mana.
    if let Some(p) = host.player(player) {
        let text = common::msg(
            "druid.needs_identity",
            "Animal forms need the Identity mod.",
            "red",
        );
        common::action_bar(host, p, text);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hearts_cap() {
        assert_eq!(animal_hearts_bonus(0, false), 0.0);
        assert_eq!(animal_hearts_bonus(3, false), 6.0);
        assert_eq!(animal_hearts_bonus(8, false), 10.0);
        assert_eq!(animal_hearts_bonus(8, true), 16.0);
    }

    #[test]
    fn tiers() {
        assert_eq!(form_tier("minecraft:cow"), 1);
        assert_eq!(form_tier("minecraft:wolf"), 2);
        assert_eq!(form_tier("minecraft:panda"), 3);
        assert_eq!(form_tier("dndclasses:owlbear"), 4);
    }
}
