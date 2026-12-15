//! Magic items (Java `mattonfire.dnd.magic`): tiers, +N gear, attunement, identification and
//! curses.

pub mod attunement;
pub mod commands;
pub mod corrosion;
pub mod curse;
pub mod data;
pub mod effects;
pub mod forge;
pub mod gear;
pub mod identify;
pub mod inv;
pub mod loot;
pub mod names;
pub mod registry;
pub mod remove_curse;
pub mod scrolls;
pub mod table_tab;
pub mod tier;
pub mod wondrous;

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use mod_api::{ParticleKey, PlayerRef, ServerHost};

pub(crate) static ENCHANT: OnceLock<ParticleKey> = OnceLock::new();
pub(crate) static END_ROD: OnceLock<ParticleKey> = OnceLock::new();

/// A fresh random id for a bond (Java `UUID.randomUUID`), from the std hasher's random keys and
/// a counter. TODO(horizon-api): no host random/UUID source outside level randoms.
pub fn fresh_uuid() -> u128 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let half = |salt: u64| {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(n ^ salt);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.finish()
    };
    let raw =
        (u128::from(half(0x9E37_79B9_7F4A_7C15)) << 64) | u128::from(half(0xC2B2_AE3D_27D4_EB4F));
    // Version 4, variant 1, like UUID.randomUUID.
    (raw & !(0xF << 76) | (0x4 << 76)) & !(0x3 << 62) | (0x2 << 62)
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = ENCHANT.set(r.particle_key("minecraft:enchant"));
    let _ = END_ROD.set(r.particle_key("minecraft:end_rod"));
    let vorpal = r.item_key("dndclasses:vorpal_sword");
    let _ = data::FIXED_PLUS.set(vec![(vorpal, 3)]);
    scrolls::register(r);
    loot::register(r);
    wondrous::register(r);
    forge::register(r);
    table_tab::register(r);
    crate::systems::rest::add_after_rest(after_rest);
    crate::d20::attacks::set_weapon_bonus(|host, stack| gear::attack_bonus(host, stack));
    effects::register_hooks();
    curse::register_hooks();
}

/// Java's `RestEvents.AFTER_REST` listeners in Identify, Attunement, BossItems, SendingStones and
/// WondrousItems.
fn after_rest(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    kind: crate::systems::rest::RestKind,
    _source: crate::systems::rest::RestSource,
) {
    use crate::systems::rest::RestKind;
    match kind {
        RestKind::Short => {
            identify::short_rest(host, player);
            attunement::short_rest_attune(host, player);
        }
        RestKind::Long => {
            forge::long_rest(host, player);
            wondrous::long_rest(host, player);
        }
    }
}

/// Once a second per player (Java `MagicEffects.secondTick`): stale bonds, lore identification,
/// curses.
pub fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    attunement::second_tick(host, player);
    identify::second_tick(host, player);
    curse::second_tick(host, player);
    effects::second_tick(host, player);
    wondrous::second_tick(host, player);
    forge::second_tick(host, player);
}

/// From `player_tick_post` on the server.
pub fn player_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let tick = player
        .entity()
        .level(host)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0);
    // Spread players over the second by their id, as each Java player ticks on its own counter.
    let offset = (player.uuid() % 20) as i64;
    if (tick + offset) % 20 == 0 {
        second_tick(host, player);
    }
    effects::tick(host, player, tick);
    wondrous::holding::player_tick(host, player);
}

pub fn player_logged_in(host: &mut dyn ServerHost, player: PlayerRef) {
    curse::on_bonds_changed(host, player);
}

pub fn player_logged_out(host: &mut dyn ServerHost, player: u128) {
    if let Some(p) = host.player(player) {
        effects::forget(host, p);
    }
    attunement::forget(player);
    curse::forget(player);
    remove_curse::prune(host);
}

#[cfg(test)]
mod tests {
    #[test]
    fn fresh_uuids_are_v4_and_distinct() {
        let a = super::fresh_uuid();
        let b = super::fresh_uuid();
        assert_ne!(a, b);
        assert_eq!((a >> 76) & 0xF, 4);
        assert_eq!((a >> 62) & 0x3, 2);
    }
}
