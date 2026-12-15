//! Potions and brewing (Java `Registry/ModPotions`, `BrewingStandAccess`, mixins
//! `BrewingStandBlockMixin`/`BrewingStandBlockEntityMixin`, `Blocks/FastBrewingStandBlock`;
//! docs/items/potions-and-brewing.md).
//!
//! - Paladins can't open a brewing stand.
//! - The Fast Brewing Stand opens for Alchemists only.
//! - A brew started while a classed non-Alchemist (and no Alchemist) has the stand open is armed:
//!   when it would finish, the stand blows up (power 10, no terrain damage, damage type
//!   `dndclasses:brewing_stand_explosion`) and breaks, dropping itself and its contents.
//!
//! The potions themselves (`dndclasses:freeze`, `invulnerability`, `arrow_storm`) and their
//! brewing mixes are registry content: see GAPS.md.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use mod_api::{
    BlockPart, BrewingStartEvent, ExplosionInteraction, ExplosionSettings, Flow, InteractionResult,
    LevelRef, PlayerRef, PotionBrewPostEvent, PotionBrewPreEvent, ServerHost, Text,
    UseWithoutItemEvent,
};

use crate::core::DndClass;

pub const BREWING_STAND: &str = "minecraft:brewing_stand";
pub const FAST_BREWING_STAND: &str = "dndclasses:fast_brewing_stand";
pub const EXPLOSION_POWER: f32 = 10.0;
pub const EXPLOSION_DAMAGE_TYPE: &str = "dndclasses:brewing_stand_explosion";
/// Java `FastBrewingStandBlockEntity.SPEED_MODIFIER`: brew time counts down 10 a tick.
pub const FAST_SPEED_MODIFIER: i32 = 10;

/// The mod's potions (Java `ModPotions`): id, effect, duration in ticks.
pub const POTIONS: [(&str, &str, i32); 3] = [
    ("dndclasses:freeze", "dndclasses:freeze", 3600),
    (
        "dndclasses:invulnerability",
        "dndclasses:invulnerability",
        3600,
    ),
    ("dndclasses:arrow_storm", "dndclasses:arrow_storm", 3600),
];

/// The mod's brewing mixes (Java `DnDClasses.onInitialize`, `UnderdarkFlora`): input potion, ingredient,
/// output potion.
pub const MIXES: [(&str, &str, &str); 3] = [
    ("minecraft:awkward", "minecraft:ice", "dndclasses:freeze"),
    (
        "minecraft:awkward",
        "dndclasses:glow_spores",
        "minecraft:night_vision",
    ),
    (
        "minecraft:awkward",
        "dndclasses:ancient_red_scale",
        "minecraft:long_fire_resistance",
    ),
];

type StandKey = (String, [i32; 3]);

/// Armed stands. TODO(horizon-api): Java saved the flag (and the last user) in the brewing
/// stand's NBT; vanilla block entities have no mod data slot, so it doesn't survive a restart.
static ARMED: OnceLock<Mutex<HashSet<StandKey>>> = OnceLock::new();
/// Who opened each stand last: the brewer an Alchemist's XP goes to.
static LAST_USER: OnceLock<Mutex<HashMap<StandKey, u128>>> = OnceLock::new();

fn armed() -> std::sync::MutexGuard<'static, HashSet<StandKey>> {
    ARMED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn last_user() -> std::sync::MutexGuard<'static, HashMap<StandKey, u128>> {
    LAST_USER
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Whether the viewers' classes arm a brew (Java `startedByNonAlchemist`): any Alchemist
/// disarms it; otherwise one classed viewer arms it. Classless viewers don't count.
pub fn arms(viewers: &[DndClass]) -> bool {
    if viewers.contains(&DndClass::Alchemist) {
        return false;
    }
    viewers.iter().any(|c| *c != DndClass::None)
}

fn class_of(host: &mut dyn ServerHost, uuid: u128) -> DndClass {
    crate::systems::lifecycle::class_of(host, uuid)
}

/// The loaded levels with a brewing stand at `pos`, with their dimension ids. Brewing hooks don't
/// say which level fired them. TODO(horizon-api): a level (or dimension) in the brewing events.
fn stands_at(host: &dyn ServerHost, pos: [i32; 3]) -> Vec<(LevelRef, String)> {
    host.levels()
        .list_levels()
        .into_iter()
        .filter(|level| {
            host.block_entity(*level, pos)
                .and_then(|be| be.kind(host))
                .is_some_and(|k| matches!(k.id(host).as_str(), BREWING_STAND | FAST_BREWING_STAND))
        })
        .filter_map(|level| Some((level, level.dimension().id(host)?)))
        .collect()
}

/// A brew started: arm or disarm it from who has the stand open. Hoppers' brews (nobody
/// watching) never arm.
pub fn brewing_start(host: &mut dyn ServerHost, event: &BrewingStartEvent<'_>) {
    for (level, dim) in stands_at(host, event.pos) {
        let viewers: Vec<PlayerRef> = host
            .block_entity(level, event.pos)
            .and_then(|be| be.viewers(host))
            .unwrap_or_default();
        let classes: Vec<DndClass> = viewers.iter().map(|p| class_of(host, p.uuid())).collect();
        let key = (dim, event.pos);
        if arms(&classes) {
            armed().insert(key);
        } else {
            armed().remove(&key);
        }
    }
}

/// The brew is about to finish: an armed one explodes instead and breaks the stand.
#[allow(clippy::field_reassign_with_default)] // ExplosionSettings is non_exhaustive
pub fn potion_brew_pre(host: &mut dyn ServerHost, event: &mut PotionBrewPreEvent<'_>) -> Flow {
    for (level, dim) in stands_at(host, event.pos) {
        if !armed().remove(&(dim, event.pos)) {
            continue;
        }
        let p = event.pos;
        let centre = [
            f64::from(p[0]) + 0.5,
            f64::from(p[1]) + 0.5,
            f64::from(p[2]) + 0.5,
        ];
        let mut settings = ExplosionSettings::default();
        settings.damage_type = Some(EXPLOSION_DAMAGE_TYPE.into());
        // Hurts everyone nearby but leaves the terrain alone.
        let _ = level.explode(
            host,
            None,
            centre,
            EXPLOSION_POWER,
            false,
            ExplosionInteraction::None,
            settings,
        );
        // Breaking it after the explosion keeps the drops from being blown up.
        let _ = level.destroy_block(host, p, true, None, false);
        return Flow::Cancel;
    }
    // The slots as they were, so the post hook can tell which bottles brewed.
    BEFORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(event.pos, event.stacks.clone());
    Flow::Continue
}

/// Each stand's slots just before its brew, read back by [`potion_brew_post`].
type Slots = [Option<mod_api::ItemStack>; 5];
static BEFORE: Mutex<Option<HashMap<[i32; 3], Slots>>> = Mutex::new(None);

/// After a brew: the Alchemist's brewing XP and Efficient Brewer.
pub fn potion_brew_post(host: &mut dyn ServerHost, event: &mut PotionBrewPostEvent<'_>) {
    let brewer = stands_at(host, event.pos)
        .into_iter()
        .find_map(|(_, dim)| last_user().get(&(dim, event.pos)).copied());
    let before = BEFORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|m| m.remove(&event.pos));
    let (Some(brewer), Some(before)) = (brewer, before) else {
        return;
    };
    // Java counts the bottles with a recipe for the ingredient: exactly the ones the brew changed.
    let brewed = (0..3)
        .filter(|i| before[*i].is_some() && before[*i] != event.stacks[*i])
        .count() as i32;
    // Efficient Brewer: the ingredient (already used up by now) goes back.
    if crate::classes::skills::alchemist::on_brew(host, brewer, brewed) {
        event.stacks[3] = before[3].clone();
    }
}

/// Why `class` can't open the stand `block`, if it can't (Java `BrewingStandBlockMixin`,
/// `FastBrewingStandBlock.onUse`).
pub fn refusal(block: &str, class: DndClass) -> Option<Text> {
    if class == DndClass::Paladin {
        // Java hard-coded the English.
        return Some(crate::items::tr_or(
            "message.dndclasses.brewing_stand.paladin",
            "Paladins cannot brew potions!",
        ));
    }
    if block == FAST_BREWING_STAND && class != DndClass::Alchemist {
        return Some(Text::translate(
            "message.dndclasses.fast_brewing_stand.alchemist_only",
            vec![],
        ));
    }
    None
}

struct StandPart(&'static str);

#[mod_api::horizon_part]
impl BlockPart for StandPart {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let player = host.player(click.player)?;
        if let Some(line) = refusal(self.0, class_of(host, click.player)) {
            let _ = player.action_bar(host, crate::items::colored(line, "red"));
            // Java: CONSUME for the vanilla stand, FAIL for the fast one.
            return Some(if self.0 == BREWING_STAND {
                InteractionResult::Consume
            } else {
                InteractionResult::Fail
            });
        }
        if let Some(level) = player.entity().level(host)
            && let Some(dim) = level.dimension().id(host)
        {
            last_user().insert((dim, click.pos), click.player);
        }
        // TODO(horizon-api): Java's fast stand brews 10x as fast (`FAST_SPEED_MODIFIER`); no hook
        // reaches a vanilla brewing stand's brew time.
        None
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    for id in [BREWING_STAND, FAST_BREWING_STAND] {
        let key = r.block_key(id);
        r.block_part(key, StandPart(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arming() {
        assert!(!arms(&[]));
        assert!(!arms(&[DndClass::None]));
        assert!(arms(&[DndClass::Wizard]));
        assert!(arms(&[DndClass::None, DndClass::Bard]));
        assert!(!arms(&[DndClass::Wizard, DndClass::Alchemist]));
        assert!(!arms(&[DndClass::Alchemist]));
    }

    #[test]
    fn who_may_brew() {
        assert!(refusal(BREWING_STAND, DndClass::Paladin).is_some());
        assert!(refusal(BREWING_STAND, DndClass::Wizard).is_none());
        assert!(refusal(BREWING_STAND, DndClass::None).is_none());
        assert!(refusal(FAST_BREWING_STAND, DndClass::Wizard).is_some());
        assert!(refusal(FAST_BREWING_STAND, DndClass::None).is_some());
        assert!(refusal(FAST_BREWING_STAND, DndClass::Alchemist).is_none());
    }
}
