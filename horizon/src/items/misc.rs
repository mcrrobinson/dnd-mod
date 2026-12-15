//! Small items from `classes/Items/`:
//!
//! - **Grog** (`GrogItem`): food data only (2 hunger, Strength I 60 s, Nausea 5 s, drunk not
//!   eaten, stack 16). 26.3 keeps all of that in the item's `minecraft:food`/`consumable`
//!   components, so it lives in `horizon/item/grog.json`; [`GROG_EFFECTS`] are the numbers.
//! - **Salve of Stone to Flesh** (`SalveOfStoneToFleshItem`): use it, or use it on a creature, to
//!   end Petrified and the turning-to-stone Restrained.
//! - **Monk's Staff** (`MonkStaff`): a diamond sword with +9 damage and -2.2 speed (declaration);
//!   [`is_monk_weapon`] is the Monk rule's item test.
//! - The DM Wand (`DmWandItem`) belongs to the DM package (`src/dm/`).

use mod_api::{
    EntityInteractEvent, EntityRef, Hand, HostSide, InteractionResult, ItemPart, ParticleKey,
    ParticleOptions, PlayerRef, ServerHost, SoundSource, Text, TooltipEvent, UseItemEvent,
};
use std::sync::OnceLock;

use crate::items::stack;

pub const GROG: &str = "dndclasses:grog";
/// Grog's effects: (effect, ticks, amplifier), each always applied.
pub const GROG_EFFECTS: [(&str, i32, i32); 2] = [
    ("minecraft:strength", 20 * 60, 0),
    ("minecraft:nausea", 20 * 5, 0),
];

pub const SALVE: &str = "dndclasses:salve_of_stone_to_flesh";
pub const MONK_STAFF: &str = "dndclasses:monk_staff";

/// Whether a Monk can fight with what's in their main hand: a bare fist or the Monk's Staff (Java
/// `MonkRules.canAttackWith`, `MonkSkills.isMonkStrike`). `held` is the item id, `None` for empty.
pub fn is_monk_weapon(held: Option<&str>) -> bool {
    held.is_none_or(|id| id == MONK_STAFF || id == "minecraft:air")
}

static HAPPY: OnceLock<ParticleKey> = OnceLock::new();

/// Whether the salve has anything to cure on `target`: Petrified, or Restrained with the
/// petrifying key (Java `needsSalve`).
pub fn needs_salve(host: &mut dyn ServerHost, target: EntityRef) -> bool {
    use crate::d20::conditions::{self, Condition};
    let t = crate::d20::Creature::of(host, target);
    conditions::has(t, Condition::Petrified)
        || conditions::all(t)
            .iter()
            .any(|i| i.condition == Condition::Restrained && i.key == PETRIFYING_KEY)
}

/// Java `BasiliskSaves.PETRIFYING_KEY`: the Restrained a basilisk's gaze starts with.
pub const PETRIFYING_KEY: &str = "petrifying";

/// Ends the petrification on `target`; whether anything ended (Java `cure`). A statue mob comes
/// back, a hostile one turning on `user`.
pub fn cure(host: &mut dyn ServerHost, target: EntityRef, user: Option<PlayerRef>) -> bool {
    use crate::d20::conditions::{self, Condition};
    let t = crate::d20::Creature::of(host, target);
    let statue = t.player.is_none()
        && conditions::get(t, Condition::Petrified).is_some_and(|i| i.ends_at < 0);
    let mut cured = conditions::remove(host, t, Condition::Petrified);
    cured |= conditions::remove_key(host, t, Condition::Restrained, PETRIFYING_KEY);
    log::info!(
        "[Salve] {} applies Salve of Stone to Flesh to {}: {}",
        user.and_then(|u| u.name(host))
            .unwrap_or_else(|| "nobody".into()),
        target.name(host).unwrap_or_default(),
        if !cured {
            "nothing to cure"
        } else if statue {
            "statue restored"
        } else {
            "cured"
        }
    );
    if !cured {
        return false;
    }
    // Back from stone, and not grateful.
    if statue
        && let Some(user) = user
        && !user.is_creative(host).unwrap_or(false)
        && target.classification(host) == Some(mod_api::MobCategory::Monster)
        && let Some(mob) = host.mob(target)
    {
        let living = host.living(user.entity());
        mob.set_target(host, living);
    }
    let (Some(level), Some(pos)) = (target.level(host), target.position(host)) else {
        return true;
    };
    let (w, h) = target.dimensions(host).map_or((0.6, 1.8), |d| (d[0], d[1]));
    if let Some(key) = HAPPY.get() {
        level.send_particles(
            host,
            &ParticleOptions::simple(*key),
            None,
            [pos[0], pos[1] + h * 0.5, pos[2]],
            [w / 2.0, h / 3.0, w / 2.0],
            0.0,
            12,
        );
    }
    level.play_sound(
        host,
        "minecraft:block.honey_block.slide",
        pos,
        SoundSource::Players,
        1.0,
        1.2,
    );
    if let Some(player) = host
        .living(target)
        .and_then(|_| target.uuid(host))
        .and_then(|u| host.player(u))
    {
        let line = crate::items::colored(
            Text::translate("item.dndclasses.salve_of_stone_to_flesh.cured", vec![]),
            "green",
        );
        let _ = player.action_bar(host, line);
    }
    true
}

fn consume(host: &mut dyn ServerHost, user: PlayerRef, hand: Hand) {
    if user.abilities(host).is_some_and(|a| a.instabuild) {
        return;
    }
    if let Some(living) = host.living(user.entity())
        && let Some(held) = living.hand_item(host, hand)
    {
        let _ = living.set_hand_item(host, hand, held.shrink(1));
    }
}

struct Salve;

#[mod_api::horizon_part]
impl ItemPart for Salve {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        // TODO(horizon-api): Java answered on the client too (from the synced Restrained); the
        // client has no condition reads here, so it waits for the server.
        let HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(event.player)?;
        let me = player.entity();
        if !needs_salve(host, me) {
            let line = crate::items::colored(
                Text::translate("item.dndclasses.salve_of_stone_to_flesh.nothing", vec![]),
                "gray",
            );
            let _ = player.action_bar(host, line);
            return Some(InteractionResult::Pass);
        }
        if cure(host, me, Some(player)) {
            consume(host, player, event.hand);
        }
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        let line = crate::items::colored(
            Text::translate("item.dndclasses.salve_of_stone_to_flesh.tooltip", vec![]),
            "gray",
        );
        event.lines.push((line, u32::MAX));
    }
}

/// Right-clicking a creature with the salve applies it to that creature, before the creature's own
/// interaction (so a petrified villager doesn't open its trades). Hook: `entity_interact`.
pub fn entity_interact(
    host: HostSide,
    event: &EntityInteractEvent<'_>,
) -> Option<InteractionResult> {
    let HostSide::Server(host) = host else {
        return None;
    };
    let stack = event.stack?;
    if !stack::is(host, stack, SALVE) {
        return None;
    }
    let player = host.players().acting_player()?;
    if player.entity().spectator(host) == Some(true) {
        return None;
    }
    let target = host.entity(event.entity as u32)?;
    host.living(target)?;
    if !needs_salve(host, target) {
        return None;
    }
    if cure(host, target, Some(player)) {
        consume(host, player, event.hand);
    }
    Some(InteractionResult::Success)
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = HAPPY.set(r.particle_key("minecraft:happy_villager"));
    let key = r.item_key(SALVE);
    r.item_part(key, Salve);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monk_weapons() {
        assert!(is_monk_weapon(None));
        assert!(is_monk_weapon(Some(MONK_STAFF)));
        assert!(!is_monk_weapon(Some("minecraft:diamond_sword")));
    }

    #[test]
    fn grog_numbers() {
        assert_eq!(GROG_EFFECTS[0], ("minecraft:strength", 1200, 0));
        assert_eq!(GROG_EFFECTS[1], ("minecraft:nausea", 100, 0));
    }
}
