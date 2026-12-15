//! The client side of a talk (Java `DialogueScreen`).
//!
//! TODO(horizon-ui): the Java opens a panel with the speaker, the lines and a button per option. Until the
//! panel is ported, a page is printed to this client's chat: the speaker, the lines, and one clickable
//! line per option that runs `/dialogue choose <n>` (the server checks it against the page it showed,
//! like the `dialogue_choose` payload the panel will send).

use mod_api::ClientHost;

use super::net::{self, DialogueOpen};
use crate::quest::util::{Color, TextExt, lit};

pub fn opened(host: &mut dyn ClientHost, page: &DialogueOpen) {
    let _ = host.chat_line(
        lit("— ")
            .append(net::text_in(&page.speaker))
            .append(lit(" —"))
            .color(Color::Gold),
    );
    for line in &page.lines {
        let _ = host.chat_line(net::text_in(line));
    }
    for (i, option) in page.options.iter().enumerate() {
        let text = lit(format!("  {}. ", i + 1))
            .append(net::text_in(option))
            .color(Color::Aqua)
            .on_click_run(format!("/dialogue choose {i}"));
        let _ = host.chat_line(text);
    }
}

pub fn closed(_host: &mut dyn ClientHost) {}
