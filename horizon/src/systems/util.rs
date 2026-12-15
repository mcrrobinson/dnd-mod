//! Small server helpers the systems share: handles and chat text.

use mod_api::text::TextStyle;
use mod_api::{LivingRef, PlayerRef, ServerHost, Text};

/// A player as a living entity (players always are one while online).
pub fn living(host: &dyn ServerHost, player: PlayerRef) -> Option<LivingRef> {
    host.living(player.entity())
}

/// The online player with this UUID.
pub fn player(host: &dyn ServerHost, uuid: u128) -> Option<PlayerRef> {
    host.player(uuid)
}

/// Every online player, in join order.
pub fn players(host: &dyn ServerHost) -> Vec<PlayerRef> {
    host.players().server_players()
}

/// A literal in a named colour (`"gold"`, `"red"`, ...).
pub fn colored(text: impl Into<String>, color: &str) -> Text {
    style(Text::literal(text), |s| s.color = Some(color.to_owned()))
}

/// A translation in a named colour.
pub fn tr_colored(key: &str, args: Vec<Text>, color: &str) -> Text {
    style(Text::translate(key, args), |s| s.color = Some(color.to_owned()))
}

/// The text with its style edited in place.
pub fn style(text: Text, f: impl FnOnce(&mut TextStyle)) -> Text {
    let mut style = text.style.clone();
    f(&mut style);
    text.with_style(style)
}

/// A chat line to the player.
pub fn tell(host: &mut dyn ServerHost, player: PlayerRef, line: Text) {
    let _ = player.tell(host, line);
}

/// An action-bar line to the player (Java `sendMessage(text, true)`).
pub fn action_bar(host: &mut dyn ServerHost, player: PlayerRef, line: Text) {
    let _ = player.action_bar(host, line);
}

/// The player's account name, or "?" for a stale handle.
pub fn name(host: &dyn ServerHost, player: PlayerRef) -> String {
    player.name(host).unwrap_or_else(|| "?".to_owned())
}
