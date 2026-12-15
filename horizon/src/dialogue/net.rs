//! The dialogue payloads (Java `dialogue_open`, `dialogue_close`, `dialogue_choose`). Texts cross as
//! JSON text components so the client resolves them in its own language.

use std::sync::OnceLock;

use mod_api::serde_json::{self, Value};
use mod_api::{PayloadCodec, PayloadId, Registrar, Text, ToClient, ToServer, VarInt};

use crate::quest::util;

/// S2C: one page.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct DialogueOpen {
    pub speaker: String,
    pub lines: Vec<String>,
    pub options: Vec<String>,
}

/// S2C: the talk is over.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct DialogueClose {
    pub closed: bool,
}

/// C2S: the option index picked on the shown page (-1: the screen was closed).
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct DialogueChoose {
    pub index: VarInt,
}

pub static OPEN: OnceLock<ToClient<DialogueOpen>> = OnceLock::new();
pub static CLOSE: OnceLock<ToClient<DialogueClose>> = OnceLock::new();
pub static CHOOSE: OnceLock<ToServer<DialogueChoose>> = OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let mut view = payloads.registrar("1");
    let open = view.play_to_client_typed::<DialogueOpen>(
        PayloadId("dndclasses:dialogue_open".into()),
        |value, cx| {
            let host = cx.client_host().map_err(|e| format!("{e:?}"))?;
            super::client::opened(host, &value);
            Ok(())
        },
    );
    let close = view.play_to_client_typed::<DialogueClose>(
        PayloadId("dndclasses:dialogue_close".into()),
        |_, cx| {
            let host = cx.client_host().map_err(|e| format!("{e:?}"))?;
            super::client::closed(host);
            Ok(())
        },
    );
    let choose = view.play_to_server_typed::<DialogueChoose>(
        PayloadId("dndclasses:dialogue_choose".into()),
        |value, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?.uuid();
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            super::manager::choose(host, player, value.index.0);
            Ok(())
        },
    );
    let _ = OPEN.set(open);
    let _ = CLOSE.set(close);
    let _ = CHOOSE.set(choose);
}

pub fn text_out(text: &Text) -> String {
    crate::quest::sync::text_to_json(text).to_string()
}

pub fn text_in(json: &str) -> Text {
    serde_json::from_str::<Value>(json)
        .ok()
        .and_then(|v| util::json_text(Some(&v), "dialogue").ok())
        .unwrap_or_else(|| util::lit(json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::util::{Color, TextExt};

    #[test]
    fn texts_round_trip() {
        let t = util::tr(
            "dialogue.dndclasses.option.offer",
            vec![util::lit("Trouble")],
        )
        .color(Color::Gold);
        let back = text_in(&text_out(&t));
        assert_eq!(back.style.color.as_deref(), Some("gold"));
        assert_eq!(text_in("not json").plain(), "not json");
    }
}
