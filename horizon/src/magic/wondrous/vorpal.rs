//! The Vorpal Sword (Java `VorpalSwordItem`): a +3 unbreakable netherite sword. On a natural 20
//! attack roll it beheads anything with a head that isn't a player or a boss (dropping zombie,
//! skeleton, creeper and piglin heads); bosses take 6d8 extra instead.
//!
//! The natural 20 comes from the d20 package's attack rolls: `items::combat::after_attack_roll` calls
//! [`natural_twenty`] when the swing's natural (`d20::attacks::natural_of`) is a 20 and not a Moon wish.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{ItemKey, ItemStack, PlayerRef, ServerHost, SoundSource, Text};

use super::die;
use crate::items::colored;
use crate::magic::effects;

pub const VORPAL_SWORD: &str = "dndclasses:vorpal_sword";
pub const PLUS: i32 = 3;
pub const BOSS_DICE: i32 = 6;
pub const DAMAGE_TYPE: &str = "dndclasses:vorpal";
pub const HEADLESS: &str = "dndclasses:headless";
pub const VORPAL_RESISTANT: &str = "dndclasses:vorpal_resistant";
/// Vanilla's bosses (Java `instanceof Boss`); the mod's go in `#dndclasses:vorpal_resistant`.
const BOSSES: &[&str] = &["minecraft:ender_dragon", "minecraft:wither"];

const HEADS: &[(&str, &str)] = &[
    ("minecraft:zombie", "minecraft:zombie_head"),
    ("minecraft:skeleton", "minecraft:skeleton_skull"),
    (
        "minecraft:wither_skeleton",
        "minecraft:wither_skeleton_skull",
    ),
    ("minecraft:creeper", "minecraft:creeper_head"),
    ("minecraft:piglin", "minecraft:piglin_head"),
];

static HEAD_KEYS: OnceLock<HashMap<&'static str, ItemKey>> = OnceLock::new();
/// Beheadings due at the end of the tick: (player, target entity id).
static PENDING: Mutex<Vec<(u128, u32)>> = Mutex::new(Vec::new());

fn boss_like(host: &dyn mod_api::Host, kind: &str) -> bool {
    BOSSES.contains(&kind) || host.entity_type_in_tag(kind, VORPAL_RESISTANT)
}

/// Java `instanceof Boss` for an entity: vanilla's bosses and `#dndclasses:vorpal_resistant`.
pub fn boss_like_entity(host: &dyn mod_api::Host, e: mod_api::EntityRef) -> bool {
    e.kind(host)
        .map(|k| k.id(host))
        .is_some_and(|kind| boss_like(host, &kind))
}

/// Whether a natural 20 takes `target`'s head (Java `VorpalSwordItem.decapitates`).
pub fn decapitates(host: &mut dyn ServerHost, target: mod_api::EntityRef) -> bool {
    let Some(kind) = target.kind(host).map(|k| k.id(host)) else {
        return false;
    };
    kind != "minecraft:player"
        && !boss_like(host, &kind)
        && !host.entity_type_in_tag(&kind, HEADLESS)
}

/// A natural 20 with an active Vorpal Sword (Java `vorpal`). Returns the damage to add to the hit.
pub fn natural_twenty(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    target: mod_api::EntityRef,
) -> f32 {
    if !effects::has(player.entity().id() as i32, VORPAL_SWORD) {
        return 0.0;
    }
    let Some(kind) = target.kind(host).map(|k| k.id(host)) else {
        return 0.0;
    };
    if host.entity_type_in_tag(&kind, HEADLESS) && !boss_like(host, &kind) {
        return 0.0;
    }
    if decapitates(host, target) {
        // The head comes off at the end of the tick, once the swing has landed.
        if let Ok(mut p) = PENDING.lock() {
            p.push((player.uuid(), target.id()));
        }
        return 0.0;
    }
    let extra: i32 = (0..BOSS_DICE).map(|_| die(8)).sum();
    let line = Text::translate(
        "item.dndclasses.vorpal_sword.bites",
        vec![Text::literal(extra.to_string())],
    );
    let _ = player.action_bar(host, colored(line, "light_purple"));
    if let (Some(level), Some(at)) = (target.level(host), target.position(host)) {
        level.play_sound(
            host,
            "minecraft:entity.player.attack.crit",
            at,
            SoundSource::Players,
            1.0,
            0.6,
        );
    }
    extra as f32
}

/// Server tick end: the pending beheadings (Java `VorpalSwordItem.tick`).
pub fn server_tick_end(host: &mut dyn ServerHost) {
    let due = PENDING
        .lock()
        .map(|mut p| std::mem::take(&mut *p))
        .unwrap_or_default();
    for (player, target) in due {
        let (Some(player), Some(target)) = (host.player(player), host.entity(target)) else {
            continue;
        };
        behead(host, player, target);
    }
}

fn behead(host: &mut dyn ServerHost, player: PlayerRef, target: mod_api::EntityRef) {
    let Some(living) = host.living(target) else {
        return;
    };
    if living.alive(host).unwrap_or(false) {
        let max = living.max_health(host).unwrap_or(20.0);
        target.hurt(
            host,
            DAMAGE_TYPE,
            max * 10.0 + 1000.0,
            Some(player.entity()),
            Some(player.entity()),
        );
    }
    if living.alive(host).unwrap_or(false) {
        return;
    }
    let kind = target.kind(host).map(|k| k.id(host)).unwrap_or_default();
    let head = HEADS
        .iter()
        .find(|(k, _)| *k == kind)
        .and_then(|(_, h)| HEAD_KEYS.get()?.get(h).copied());
    if let Some(head) = head {
        let eye = target
            .eye_position(host)
            .zip(target.position(host))
            .map_or(1.5, |(e, p)| (e[1] - p[1]) as f32);
        let _ = target.spawn_at_location(host, ItemStack::of(head), eye);
    }
    if let (Some(level), Some(at)) = (target.level(host), target.position(host)) {
        level.play_sound(
            host,
            "minecraft:entity.slime.squish",
            at,
            SoundSource::Players,
            1.0,
            0.6,
        );
        level.play_sound(
            host,
            "minecraft:entity.player.attack.crit",
            at,
            SoundSource::Players,
            1.0,
            0.8,
        );
    }
    // TODO(horizon-api): block-state particles (Java's redstone-block burst) need a state-carrying
    // ParticleOptions; skipped.
    let name = Text::literal(target.name(host).unwrap_or_default());
    let line = Text::translate("item.dndclasses.vorpal_sword.beheads", vec![name]);
    let _ = player.action_bar(host, colored(line, "dark_red"));
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let keys = HEADS.iter().map(|(_, h)| (*h, r.item_key(h))).collect();
    let _ = HEAD_KEYS.set(keys);
}
