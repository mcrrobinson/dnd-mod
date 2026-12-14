//! Item behaviour: armor sets, racial weapons, staffs, instruments, Tinker's Goggles, potions.
//! The item declarations themselves are data (`data/dndclasses/horizon/item/`); parts attach here.

pub mod armor;
pub mod combat;
pub mod gear;
pub mod stack;
pub mod staffs;
pub mod weapons;

use mod_api::text::TextContent;
use mod_api::{HostSide, PlayerTickPostEvent, Text};

/// `text` in a named colour (`gold`, `gray`).
pub fn colored(mut text: Text, color: &str) -> Text {
    text.style.color = Some(color.into());
    text
}

/// A translatable line with an English fallback, for keys the Java hard-coded (they need adding to
/// the lang file).
pub fn tr_or(key: &str, fallback: &str) -> Text {
    Text::new(TextContent::Translatable { key: key.into(), fallback: Some(fallback.into()), arguments: vec![] })
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    armor::register(r);
    staffs::register(r);
    weapons::register(r);
}

/// Every server player, every tick: set bonuses, the gear cache, Featherfall's slow fall.
pub fn player_tick_post(host: HostSide, event: &PlayerTickPostEvent) {
    let HostSide::Server(host) = host else { return };
    armor::tick_player(host, event.player);
    let level = gear::get(event.player.entity().id() as i32).map_or(0, |g| g.featherfall);
    crate::enchantments::featherfall::tick_player(host, event.player, level);
}

pub fn player_logged_out(player: u128) {
    gear::forget_uuid(player);
    crate::enchantments::featherfall::forget(player);
}
