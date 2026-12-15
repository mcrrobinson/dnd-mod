//! Paladin (Java `Misc/PaladinNetherWeakness`, `SlotMixin`, `SmithingScreenHandlerMixin`,
//! `BrewingStandBlockMixin`, `PotionImmunity`, `PaladinSkills.divineJudgment`).
//!
//! - Unaffected by potions; can't drink them ([`super::potions`]).
//! - Can't take crafting, stonecutter, loom or smithing results.
//! - Can't open brewing stands.
//! - Weak in the Nether: half damage, half armor, 20% slower (not with Hellforged).
//! - Divine Judgment: holy beams on the looked-at mob (and more from rank III) with shockwaves.

use mod_api::{AttributeOperation, EntityRef, Flow, LivingRef, PlayerRef, ServerHost};

use super::common::{self, per_rank};
use crate::core::DndClass;

pub const HELLFORGED: &str = "paladin.hellforged";
pub const CONQUEST: &str = "paladin.conquest";
const ATTACK_ID: &str = "paladin_nether_weakness_attack";
const ARMOR_ID: &str = "paladin_nether_weakness_armor";
const SPEED_ID: &str = "paladin_nether_weakness_speed";

pub const JUDGMENT_DAMAGE: [f32; 4] = [8.0, 12.0, 16.0, 20.0];
pub const JUDGMENT_SHOCKWAVE: [f64; 4] = [3.0, 4.0, 5.0, 6.0];
pub const JUDGMENT_BEAMS: [usize; 4] = [1, 1, 2, 3];
pub const JUDGMENT_RANGE: f64 = 30.0;
pub const JUDGMENT_CHAIN_RADIUS: f64 = 12.0;
pub const SHOCKWAVE_SHARE: f32 = 0.4;
pub const JUDGMENT_UNDEAD_MULTIPLIER: f32 = 1.5;
pub const JUDGMENT_FIRE_TICKS: i32 = 5 * 20;
pub const BEAM_HEIGHT: f64 = 16.0;

/// Keeps the Nether weakness in step; called on the 20-tick sweep and each dimension change.
pub fn update_nether_weakness(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    living: LivingRef,
    class: DndClass,
) {
    let in_nether = p
        .dimension(host)
        .is_some_and(|d| d.to_string() == "minecraft:the_nether");
    let weak =
        class == DndClass::Paladin && in_nether && !common::has_passive(host, p.uuid(), HELLFORGED);
    let applied = common::has_modifier(host, living, "minecraft:attack_damage", ATTACK_ID);
    if weak == applied {
        return;
    }
    let op = AttributeOperation::AddMultipliedTotal;
    common::keep_modifier(
        host,
        living,
        "minecraft:attack_damage",
        ATTACK_ID,
        -0.5,
        op,
        weak,
    );
    common::keep_modifier(host, living, "minecraft:armor", ARMOR_ID, -0.5, op, weak);
    common::keep_modifier(
        host,
        living,
        "minecraft:movement_speed",
        SPEED_ID,
        -0.2,
        op,
        weak,
    );
    if weak {
        let text = common::msg(
            "paladin.nether_weakness",
            "The Nether saps your holy strength...",
            "dark_red",
        );
        common::action_bar(host, p, text);
    } else if class == DndClass::Paladin {
        let text = common::msg(
            "paladin.nether_weakness_ends",
            "Your holy strength returns.",
            "gold",
        );
        common::action_bar(host, p, text);
    }
}

/// Whether menu slot `slot` of an open menu of type `menu` (None: the player's own inventory) is a
/// crafting output a Paladin can't take (`SlotMixin.isCraftingOutput` and the smithing output).
pub fn is_crafting_output(menu: Option<&str>, slot: i32) -> bool {
    match menu {
        None | Some("minecraft:crafting") => slot == 0,
        Some("minecraft:stonecutter") => slot == 1,
        Some("minecraft:loom" | "minecraft:smithing") => slot == 3,
        _ => false,
    }
}

/// `container_click`: Paladins can't take crafting results (any click on the output slot).
// TODO(horizon-api): `menu_slot_pickup` is a per-menu-part query, not a global hook, so the server
// refuses the click instead; the client's prediction is corrected by the server.
pub fn on_container_click(
    host: &mut dyn ServerHost,
    player: u128,
    menu: Option<&str>,
    slot: i32,
) -> Flow {
    if common::class_of(host, player) != DndClass::Paladin || !is_crafting_output(menu, slot) {
        return Flow::Continue;
    }
    if let Some(p) = host.player(player) {
        let text = common::msg(
            "paladin.cannot_craft",
            "Paladins cannot craft items!",
            "red",
        );
        common::action_bar(host, p, text);
    }
    Flow::Cancel
}

/// `container_opened`: Paladins can't brew.
pub fn on_container_opened(host: &mut dyn ServerHost, player: u128, kind: &str) -> Flow {
    if kind != "minecraft:brewing_stand" || common::class_of(host, player) != DndClass::Paladin {
        return Flow::Continue;
    }
    if let Some(p) = host.player(player) {
        let text = common::msg(
            "paladin.cannot_brew",
            "Paladins cannot brew potions!",
            "red",
        );
        common::action_bar(host, p, text);
    }
    Flow::Cancel
}

/// Divine Judgment. False (keep the mana) with nothing in sight.
pub fn activate(host: &mut dyn ServerHost, player: u128, rank: u8) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(target) =
        common::looked_at(host, p, JUDGMENT_RANGE, &common::not_player_or_pet(player))
    else {
        let text = common::msg(
            "paladin.no_judgment_target",
            "No target for Divine Judgment in sight.",
            "white",
        );
        common::action_bar(host, p, text);
        return false;
    };
    let damage = per_rank(&JUDGMENT_DAMAGE, rank);
    let radius = per_rank(&JUDGMENT_SHOCKWAVE, rank);
    let beams = per_rank(&JUDGMENT_BEAMS, rank);
    let mut struck = vec![target];
    if beams > 1
        && let Some(at) = target.entity().position(host)
    {
        let mut more: Vec<(f64, LivingRef)> =
            common::living_within(host, target.entity(), at, JUDGMENT_CHAIN_RADIUS + 1.0)
                .into_iter()
                .filter(|l| {
                    *l != target
                        && common::is_alive(host, *l)
                        && common::is_monster(host, l.entity())
                })
                .filter_map(|l| l.entity().distance_to_sqr(host, at).map(|d| (d, l)))
                .collect();
        more.sort_by(|a, b| a.0.total_cmp(&b.0));
        struck.extend(more.into_iter().take(beams - 1).map(|(_, l)| l));
    }
    let mut hit: Vec<LivingRef> = struck.clone();
    let me = p.entity();
    for mob in struck {
        strike(host, me, player, mob, damage, radius, &mut hit);
    }
    super::fx::sound_pitched(host, me, "minecraft:block.beacon.power_select", 1.0, 1.2);
    true
}

/// Conquering Presence: Frightened (their blows land at half strength) for 3 seconds.
pub const CONQUERING_FRIGHT_TICKS: i32 = 3 * 20;

fn frighten(host: &mut dyn ServerHost, me: EntityRef, mob: EntityRef) {
    let target = crate::d20::Creature::of(host, mob);
    if target.alive(host) {
        let _ = crate::d20::conditions::of(target, crate::d20::conditions::Condition::Frightened)
            .source(host, Some(me))
            .ticks(CONQUERING_FRIGHT_TICKS)
            .apply(host);
    }
}

fn hurt(host: &mut dyn ServerHost, me: EntityRef, mob: LivingRef, mut amount: f32) {
    if common::is_undead(host, mob.entity()) {
        amount *= JUDGMENT_UNDEAD_MULTIPLIER;
    }
    // No direct entity, only the attacker: melee-only bonuses must not count the beam.
    mob.entity()
        .hurt(host, "minecraft:indirect_magic", amount, None, Some(me));
}

fn strike(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: u128,
    target: LivingRef,
    damage: f32,
    radius: f64,
    hit: &mut Vec<LivingRef>,
) {
    let t = target.entity();
    let Some(at) = t.position(host) else {
        return;
    };
    let mut dy = 0.0;
    while dy < BEAM_HEIGHT {
        super::fx::particles_at(
            host,
            t,
            "minecraft:end_rod",
            [at[0], at[1] + dy, at[2]],
            1,
            [0.08, 0.0, 0.08],
            0.0,
        );
        dy += 0.4;
    }
    super::fx::particles_at(
        host,
        t,
        "minecraft:electric_spark",
        [at[0], at[1] + 0.5, at[2]],
        30,
        [0.4, 0.6, 0.4],
        0.3,
    );
    let points = (radius * 12.0) as usize;
    for i in 0..points {
        let angle = std::f64::consts::TAU * i as f64 / points as f64;
        let p = [
            at[0] + angle.cos() * radius,
            at[1] + 0.2,
            at[2] + angle.sin() * radius,
        ];
        super::fx::particles_at(host, t, "minecraft:end_rod", p, 1, [0.0, 0.05, 0.0], 0.01);
    }
    super::fx::sound_pitched(host, t, "minecraft:entity.lightning_bolt.impact", 1.2, 1.4);
    super::fx::sound_pitched(host, t, "minecraft:item.trident.thunder", 0.6, 1.6);

    hurt(host, me, target, damage);
    t.set_remaining_fire_ticks(host, JUDGMENT_FIRE_TICKS);
    let conquering = common::has_subclass(host, player, CONQUEST);
    if conquering && common::is_monster(host, t) {
        frighten(host, me, t);
    }

    for mob in common::living_within(host, t, at, radius) {
        if !common::is_alive(host, mob)
            || !common::is_monster(host, mob.entity())
            || hit.contains(&mob)
        {
            continue; // Each mob is hit once, by its own beam or the first shockwave
        }
        hit.push(mob);
        hurt(host, me, mob, damage * SHOCKWAVE_SHARE);
        if conquering {
            frighten(host, me, mob.entity());
        }
        if common::is_undead(host, mob.entity()) {
            mob.entity()
                .set_remaining_fire_ticks(host, JUDGMENT_FIRE_TICKS);
        }
        if let Some(m) = mob.entity().position(host) {
            let (dx, dz) = (m[0] - at[0], m[2] - at[2]);
            let len = (dx * dx + dz * dz).sqrt();
            if len > 1.0e-2 {
                // TODO(horizon-api): `takeKnockback(0.6, ...)`; a push of the same strength stands in.
                mob.entity()
                    .push(host, [dx / len * 0.6, 0.4, dz / len * 0.6]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crafting_outputs() {
        assert!(is_crafting_output(Some("minecraft:crafting"), 0));
        assert!(is_crafting_output(None, 0));
        assert!(!is_crafting_output(None, 5));
        assert!(is_crafting_output(Some("minecraft:stonecutter"), 1));
        assert!(!is_crafting_output(Some("minecraft:stonecutter"), 0));
        assert!(is_crafting_output(Some("minecraft:loom"), 3));
        assert!(!is_crafting_output(Some("minecraft:furnace"), 2));
    }

    #[test]
    fn judgment_ranks() {
        assert_eq!(per_rank(&JUDGMENT_DAMAGE, 3), 16.0);
        assert_eq!(per_rank(&JUDGMENT_BEAMS, 4), 3);
    }
}
