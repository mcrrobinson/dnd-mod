//! The DM's storytelling commands (Java `DmNarration`):
//!
//! ```text
//! /dm narrate [to <players>] <text>              gold italic "✦" chat line with a page-turn sound; *word* is bold
//! /dm title [to <players>] <title> [| <subtitle>] on-screen title with a low drum hit
//! /dm say <entity> <text>                        "<Name> text" in the speaker's faction colour, speech bubble over it
//! /dm mood combat|tavern|dungeon|boss|off        (op only) force a music track for players within 96 blocks
//! ```
//!
//! Narration and titles go to every player unless given `to <players>`. The Java parses a leading target
//! selector out of the text (`/dm narrate @a[distance=..20] ...`); Horizon has no selector parser for free
//! text, so the audience is a separate `to <players>` argument.

use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, CommandSource, PlayerRef, ServerHost,
    SoundSource, Text,
};

use crate::quest::host as qh;
use crate::quest::util::{self, Color, TextExt, lit};

pub const TITLE_FADE_IN: i32 = 10;
pub const TITLE_STAY: i32 = 70;
pub const TITLE_FADE_OUT: i32 = 20;
pub const MOOD_RANGE: f64 = 96.0;

/// Forced music tracks. Each plays like a boss fight track: straight away, looping, over everything else.
pub const MOODS: [(&str, Option<&str>); 5] = [
    ("combat", Some("dndclasses:music.goblin_raid")),
    ("tavern", Some("dndclasses:instrument.lute")),
    ("dungeon", Some("dndclasses:music.dungeon")),
    ("boss", Some("dndclasses:music.dragon_fight")),
    ("off", None),
];

pub fn register(commands: &mut Vec<Command>) {
    for usage in [
        "dm narrate <text:text>",
        "dm narrate to <targets:players> <text:text>",
        "dm title <text:text>",
        "dm title to <targets:players> <text:text>",
        "dm say <entity:entity> <text:text>",
    ] {
        commands.push(Command::new(usage));
    }
    for (mood, _) in MOODS {
        commands.push(Command::op(&format!("dm mood {mood}"), 2));
    }
}

/// Handles `narrate`, `title`, `say` and `mood`; false for anything else.
pub fn run(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
    words: &[&str],
) -> bool {
    match words.first() {
        Some(&"narrate") => narrate(host, command),
        Some(&"title") => title(host, command),
        Some(&"say") => say(host, command),
        Some(&"mood") => mood(host, source, words.get(1).copied().unwrap_or("off")),
        _ => return false,
    }
    true
}

/// The players a line goes to and its text, or an error already reported.
fn audience(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
) -> Option<(Vec<PlayerRef>, String)> {
    let text = qh::arg_string(command, "text")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let players = if command.argument("targets").is_some() {
        qh::arg_players(command, "targets")
    } else {
        host.players().server_players()
    };
    if text.is_empty() {
        qh::feedback_error(host, lit("Nothing to say"));
        return None;
    }
    if players.is_empty() {
        qh::feedback_error(host, lit("No players to tell"));
        return None;
    }
    Some((players, text))
}

fn count(n: usize) -> String {
    format!("{n} {}", if n == 1 { "player" } else { "players" })
}

fn names(host: &dyn ServerHost, players: &[PlayerRef]) -> String {
    players
        .iter()
        .map(|p| p.name(host).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(", ")
}

/// "✦ text" in gold italics, with `*emphasis*` in bold.
pub fn narration(text: &str) -> Text {
    let mut line = lit("✦ ");
    for (i, part) in text.split('*').enumerate() {
        if part.is_empty() {
            continue;
        }
        let piece = lit(part);
        line = line.append(if i % 2 == 1 { piece.bold() } else { piece });
    }
    line.color(Color::Gold).italic()
}

fn narrate(host: &mut dyn ServerHost, command: &CommandInvocation) {
    let Some((players, text)) = audience(host, command) else {
        return;
    };
    let line = narration(&text);
    for p in &players {
        let _ = p.tell(host, line.clone());
        p.play_sound(
            host,
            "minecraft:item.book.page_turn",
            SoundSource::Master,
            1.0,
            0.9,
        );
    }
    util::log_info(
        "DM",
        format!("narrate to {}: {text}", names(host, &players)),
    );
    qh::feedback(
        host,
        lit(format!("Narrated to {}", count(players.len()))).color(Color::Gray),
    );
}

/// Splits "Title | subtitle".
pub fn split_title(text: &str) -> (String, Option<String>) {
    match text.split_once('|') {
        Some((t, s)) => (
            t.trim().to_owned(),
            Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
        ),
        None => (text.trim().to_owned(), None),
    }
}

fn title(host: &mut dyn ServerHost, command: &CommandInvocation) {
    let Some((players, text)) = audience(host, command) else {
        return;
    };
    let (title, subtitle) = split_title(&text);
    let title_json = crate::quest::sync::text_to_json(&lit(&title).color(Color::Gold)).to_string();
    let subtitle_json = subtitle.as_ref().map(|s| {
        crate::quest::sync::text_to_json(&lit(s).color(Color::Yellow).italic()).to_string()
    });
    for p in &players {
        let uuid = util::uuid_string(p.uuid());
        // TODO(horizon-api): no title packet call on a player; sent through `/title`.
        let commands = host.commands();
        commands.run_command(&format!(
            "title {uuid} times {TITLE_FADE_IN} {TITLE_STAY} {TITLE_FADE_OUT}"
        ));
        if let Some(s) = &subtitle_json {
            commands.run_command(&format!("title {uuid} subtitle {s}"));
        }
        commands.run_command(&format!("title {uuid} title {title_json}"));
        // A low drum hit, with a deeper one under it.
        p.play_sound(
            host,
            "minecraft:block.note_block.basedrum",
            SoundSource::Master,
            1.0,
            0.5,
        );
        p.play_sound(
            host,
            "minecraft:entity.warden.heartbeat",
            SoundSource::Master,
            1.0,
            0.6,
        );
    }
    let shown = subtitle
        .as_ref()
        .map_or_else(String::new, |s| format!(" | {s}"));
    util::log_info(
        "DM",
        format!("title to {}: {title}{shown}", names(host, &players)),
    );
    qh::feedback(
        host,
        lit(format!("Title shown to {}", count(players.len()))).color(Color::Gray),
    );
}

fn say(host: &mut dyn ServerHost, command: &CommandInvocation) {
    let Some(CommandArgumentValue::Entity(speaker)) = command.argument("entity").cloned() else {
        return;
    };
    let text = qh::arg_string(command, "text")
        .unwrap_or_default()
        .trim()
        .to_owned();
    if text.is_empty() {
        qh::feedback_error(host, lit("Nothing to say"));
        return;
    }
    let plain = speaker.name(host).unwrap_or_default();
    // The speaker's name in its faction's colour (yellow for anyone outside a faction).
    let faction =
        qh::LiveEntity::of(host, speaker).and_then(|facts| crate::faction::faction_of(&facts));
    let name = match faction {
        Some(f) => lit(&plain).rgb(f.color),
        None => lit(&plain).color(Color::Yellow),
    };
    let line = lit("<").append(name).append(lit("> ")).append(lit(&text));
    for p in host.players().server_players() {
        let _ = p.tell(host, line.clone());
    }
    if let (Some(pos), Some(level), Some(dims)) = (
        speaker.position(host),
        speaker.level(host),
        speaker.dimensions(host),
    ) {
        crate::classes::fx::particles_in(
            host,
            level,
            crate::classes::particles::SPEECH_BUBBLE,
            [pos[0], pos[1] + dims[1] + 0.6, pos[2]],
            1,
            [0.0; 3],
            0.0,
        );
    }
    util::log_info("DM", format!("say as {plain}: {text}"));
}

fn mood(host: &mut dyn ServerHost, source: &CommandSource, mood: &str) {
    let Some(track) = MOODS.iter().find(|(m, _)| *m == mood).map(|(_, t)| *t) else {
        return;
    };
    let center =
        qh::source_player(source).and_then(|p| Some((p.entity().position(host)?, p.level(host)?)));
    let mut players = Vec::new();
    for p in host.players().server_players() {
        // Off reaches everyone, so nobody keeps a mood after walking away.
        let in_range = center.is_some_and(|(c, level)| {
            p.level(host) == Some(level)
                && p.entity().position(host).is_some_and(|q| {
                    (q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2) + (q[2] - c[2]).powi(2)
                        <= MOOD_RANGE * MOOD_RANGE
                })
        });
        if track.is_none() || in_range {
            crate::music::set_bar_track(host, p.uuid(), crate::music::MOOD_BAR, track);
            players.push(p);
        }
    }
    util::log_info(
        "DM",
        format!(
            "mood {mood} ({}) for {}",
            track.unwrap_or("none"),
            names(host, &players)
        ),
    );
    let msg = if track.is_none() {
        "Mood music off".to_owned()
    } else {
        format!("Mood {mood} for {}", count(players.len()))
    };
    qh::feedback(host, lit(msg).color(Color::Gray));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emphasis_and_titles() {
        let t = narration("The *door* creaks");
        assert_eq!(t.plain(), "✦ The door creaks");
        assert_eq!(
            split_title("Act I | The Road"),
            ("Act I".to_owned(), Some("The Road".to_owned()))
        );
        assert_eq!(split_title("Act I |"), ("Act I".to_owned(), None));
        assert_eq!(split_title("Act I"), ("Act I".to_owned(), None));
    }
}
