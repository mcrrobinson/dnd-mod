//! The DM panel's network side (Java `DmPanelPackets`; key K, the screen is [`super::panel_client`]). The panel
//! has no powers of its own: every button sends an action that the server permission-checks (op level 2 or
//! granted, the same test as `/dm`) and then runs as the matching `/dm` command, as the player, so the commands'
//! own checks, feedback and log lines all apply. A refused packet is logged (`[DmPanel] refused ...`) and
//! answered with a chat line.
//!
//! ```text
//! C2S dm_panel_open                      ask for the panel; the server answers with a state packet (open = true)
//! C2S dm_panel_action <name> <args...>   spawn <encounter> [frozen] | clear | roll <check> <dc> [advantage|disadvantage]
//!                                        [secret] | narrate <text> | veil on|off | dm on|off | freeze on|off
//! S2C dm_panel_state                     open flag, DM mode, veiled, frozen count, encounters, live encounters, and
//!                                        the feedback of the last action
//! ```

use std::sync::OnceLock;

use mod_api::{
    PayloadCodec, PayloadId, PermissionLevel, PlayerRef, Registrar, ServerHost, ToClient, ToServer,
    VarInt,
};

use crate::quest::host as qh;
use crate::quest::util::{Color, PlayerId, TextExt, lit};

/// Longest narration the panel sends (the chat box's own limit).
pub const MAX_TEXT: usize = 256;
/// Most string arguments one action packet may carry.
const MAX_ARGS: usize = 8;
/// Feedback lines kept for the panel's status area.
const MAX_FEEDBACK: usize = 4;

/// C2S: "open the panel".
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct PanelOpen {
    pub open: bool,
}

/// C2S: one button.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct PanelAction {
    pub action: String,
    pub args: Vec<String>,
}

/// S2C: what the panel shows. The encounter lists are parallel.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct PanelState {
    pub open: bool,
    pub dm: bool,
    pub veiled: bool,
    pub frozen: VarInt,
    pub encounter_ids: Vec<String>,
    pub encounter_names: Vec<String>,
    pub encounter_difficulties: Vec<String>,
    pub encounter_sizes: Vec<String>,
    pub live: Vec<String>,
    pub feedback: Vec<String>,
}

pub static OPEN: OnceLock<ToServer<PanelOpen>> = OnceLock::new();
pub static ACTION: OnceLock<ToServer<PanelAction>> = OnceLock::new();
pub static STATE: OnceLock<ToClient<PanelState>> = OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let mut view = payloads.registrar("1");
    let open = view.play_to_server_typed::<PanelOpen>(
        PayloadId("dndclasses:dm_panel_open".into()),
        |_, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?.uuid();
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            open_panel(host, player);
            Ok(())
        },
    );
    let action = view.play_to_server_typed::<PanelAction>(
        PayloadId("dndclasses:dm_panel_action".into()),
        |value, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?.uuid();
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            let args: Vec<String> = value.args.iter().take(MAX_ARGS).cloned().collect();
            action(host, player, &value.action, &args);
            Ok(())
        },
    );
    let state = view.play_to_client_typed::<PanelState>(
        PayloadId("dndclasses:dm_panel_state".into()),
        |value, cx| {
            let host = cx.client_host().map_err(|e| format!("{e:?}"))?;
            super::panel_client::received(host, value);
            Ok(())
        },
    );
    let _ = OPEN.set(open);
    let _ = ACTION.set(action);
    let _ = STATE.set(state);
    crate::client::keys::on_press(crate::client::keys::DM_PANEL, super::panel_client::request);
}

fn level_of(host: &dyn ServerHost, player: PlayerRef) -> u8 {
    player.permission_level(host).unwrap_or(0)
}

/// Java `DungeonMaster.canUse`: op level 2, or granted.
fn allowed(host: &mut dyn ServerHost, player: PlayerRef, what: &str) -> bool {
    if level_of(host, player) >= 2 || super::is_granted(host, player.uuid()) {
        return true;
    }
    log::warn!(
        "[DmPanel] refused {what} from {}: not allowed to use /dm",
        qh::name(host, player.uuid())
    );
    qh::tell(
        host,
        player.uuid(),
        lit("Only the Dungeon Master can use the DM panel.").color(Color::Red),
    );
    false
}

fn open_panel(host: &mut dyn ServerHost, uuid: PlayerId) {
    let Some(player) = host.player(uuid) else {
        return;
    };
    if allowed(host, player, "open") {
        log::info!("[DmPanel] {} opened the panel", qh::name(host, uuid));
        send_state(host, player, true, Vec::new());
    }
}

fn action(host: &mut dyn ServerHost, uuid: PlayerId, action: &str, args: &[String]) {
    let Some(player) = host.player(uuid) else {
        return;
    };
    if !allowed(host, player, &format!("{action} {}", args.join(" "))) {
        return;
    }
    let known = |id: &str| super::encounter::get(id).is_some();
    let Some(command) = to_command(action, args, &known) else {
        log::warn!(
            "[DmPanel] bad action from {}: {action} {args:?}",
            qh::name(host, uuid)
        );
        send_state(
            host,
            player,
            false,
            vec![format!("Bad panel action: {action}")],
        );
        return;
    };
    log::info!("[DmPanel] {} runs /{command}", qh::name(host, uuid));
    let level = PermissionLevel::from_level(i32::from(level_of(host, player)));
    // The player's chat gets the command's feedback as usual; the panel keeps a copy.
    let result = player
        .entity()
        .run_command_with_output(host, &command, level);
    send_state(host, player, false, result.feedback);
}

/// The `/dm` command for a panel action (without the slash), or None if the arguments are bad. `known` says
/// whether an encounter id is loaded.
pub fn to_command(action: &str, args: &[String], known: &dyn Fn(&str) -> bool) -> Option<String> {
    let first = args.first().map(String::as_str);
    match action {
        "spawn" => {
            let raw = first?;
            let id = if raw.contains(':') {
                raw.to_owned()
            } else {
                format!("dndclasses:{raw}")
            };
            if !known(&id) {
                return None;
            }
            let frozen = args.get(1).is_some_and(|a| a == "frozen");
            Some(format!(
                "dm encounter spawn {id}{}",
                if frozen { " frozen" } else { "" }
            ))
        }
        "clear" => Some("dm encounter clear all".to_owned()),
        "roll" => {
            let check = args.first()?.to_ascii_lowercase();
            super::rollcall::Check::parse(&check)?;
            let dc: i32 = args.get(1)?.trim().parse().ok()?;
            if !(1..=40).contains(&dc) {
                return None;
            }
            let mut command = format!("dm roll @a {check} {dc}");
            // The /dm roll usages take the options in this order.
            let options = &args[2..];
            for (word, short) in [
                ("advantage", "adv"),
                ("disadvantage", "dis"),
                ("secret", "secret"),
            ] {
                if options.iter().any(|o| o == word) {
                    command.push(' ');
                    command.push_str(short);
                }
            }
            if options
                .iter()
                .any(|o| !matches!(o.as_str(), "advantage" | "disadvantage" | "secret"))
            {
                return None;
            }
            Some(command)
        }
        "narrate" => {
            let text = clean(first.unwrap_or(""));
            (!text.is_empty()).then(|| format!("dm narrate {text}"))
        }
        "veil" | "dm" => {
            let on_off = first.filter(|a| matches!(*a, "on" | "off"))?;
            Some(if action == "veil" {
                format!("dm veil {on_off}")
            } else {
                format!("dm {on_off}")
            })
        }
        "freeze" => match first? {
            "on" => Some("dm freeze radius".to_owned()),
            "off" => Some("dm unfreeze all".to_owned()),
            _ => None,
        },
        _ => None,
    }
}

/// One line of plain text: no control characters or line breaks, trimmed, at most [`MAX_TEXT`] characters.
pub fn clean(text: &str) -> String {
    let out: String = text
        .chars()
        .take(MAX_TEXT)
        .map(|c| if c.is_control() || c == '§' { ' ' } else { c })
        .collect();
    out.trim().to_owned()
}

/// Sends the panel what it shows: toggles, encounter files, live encounters and the last action's feedback.
pub fn send_state(host: &mut dyn ServerHost, player: PlayerRef, open: bool, feedback: Vec<String>) {
    let uuid = player.uuid();
    let mut encounters = super::encounter::all();
    encounters.sort_by_key(|e| e.name.to_lowercase());
    let live: Vec<String> = super::with_state(|s| {
        s.encounters
            .iter()
            .map(|r| format!("#{} {}", r.number, r.name))
            .collect()
    });
    let skip = feedback.len().saturating_sub(MAX_FEEDBACK);
    let state = PanelState {
        open,
        dm: super::is_dm(host, uuid),
        veiled: super::is_veiled(host, uuid),
        frozen: VarInt(super::command::tagged(host, super::freeze::TAG).len() as i32),
        encounter_ids: encounters.iter().map(|e| e.id.clone()).collect(),
        encounter_names: encounters.iter().map(|e| e.name.clone()).collect(),
        encounter_difficulties: encounters.iter().map(|e| e.difficulty.clone()).collect(),
        encounter_sizes: encounters.iter().map(|e| e.size_label()).collect(),
        live,
        feedback: feedback.into_iter().skip(skip).collect(),
    };
    if let Some(token) = STATE.get() {
        let _ = token.send(host, player, &state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn actions_become_dm_commands() {
        let known = |id: &str| id == "dndclasses:goblin_patrol";
        assert_eq!(
            to_command("spawn", &args(&["goblin_patrol", "frozen"]), &known).as_deref(),
            Some("dm encounter spawn dndclasses:goblin_patrol frozen")
        );
        assert_eq!(to_command("spawn", &args(&["nope"]), &known), None);
        assert_eq!(
            to_command("roll", &args(&["dex", "14", "secret", "advantage"]), &known).as_deref(),
            Some("dm roll @a dex 14 adv secret")
        );
        assert_eq!(to_command("roll", &args(&["dex", "41"]), &known), None);
        assert_eq!(
            to_command("roll", &args(&["dex", "10", "loud"]), &known),
            None
        );
        assert_eq!(
            to_command("freeze", &args(&["off"]), &known).as_deref(),
            Some("dm unfreeze all")
        );
        assert_eq!(
            to_command("dm", &args(&["on"]), &known).as_deref(),
            Some("dm on")
        );
        assert_eq!(to_command("narrate", &args(&["  \n "]), &known), None);
        assert_eq!(to_command("explode", &[], &known), None);
    }

    #[test]
    fn narration_is_one_clean_line() {
        assert_eq!(clean(" The torches\ngutter§a "), "The torches gutter a");
        assert_eq!(clean(&"x".repeat(300)).len(), MAX_TEXT);
    }
}
