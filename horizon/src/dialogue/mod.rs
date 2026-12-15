//! NPC dialogue (Java `quest/dialogue/`): NPCs with a role (command tag `dndclasses.role.<role>`)
//! greet the player by standing, offer quests, ask after the ones in progress, take deliveries, pay
//! rewards and run d20 checks.
//!
//! - `model`: the data files and their merge by role (`Dialogue`, `Dialogues`).
//! - `rules`: when an option shows.
//! - `manager`: sessions, pages and choices (`DialogueManager`, `DialogueEvents`).
//! - `net`: the open / close / choose payloads.
//! - `client`: the dialogue panel (`DialogueScreen`).
//! - `d20`: stand-ins for the d20 package's rolls.

pub mod client;
pub mod d20;
pub mod manager;
pub mod model;
pub mod net;
pub mod rules;

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

pub use model::Dialogue;

static DIALOGUES: RwLock<BTreeMap<String, Arc<Dialogue>>> = RwLock::new(BTreeMap::new());

/// The merged dialogue of `role`, if any file names it.
pub fn get(role: &str) -> Option<Arc<Dialogue>> {
    DIALOGUES.read().ok()?.get(role).cloned()
}

pub fn publish(dialogues: BTreeMap<String, Dialogue>) {
    if let Ok(mut d) = DIALOGUES.write() {
        *d = dialogues
            .into_iter()
            .map(|(k, v)| (k, Arc::new(v)))
            .collect();
    }
}

/// `/dialogue choose <n>`: the same as the panel's `dialogue_choose` payload (see `client`), for scripts and tests.
pub fn register_commands(commands: &mut Vec<mod_api::Command>) {
    commands.push(mod_api::Command::new("dialogue choose <index:integer>"));
}

pub fn run_command(
    host: &mut dyn mod_api::ServerHost,
    source: &mod_api::CommandSource,
    command: &mod_api::CommandInvocation,
) -> mod_api::Flow {
    use crate::quest::host as qh;
    if !qh::literals_are(command, &["dialogue", "choose"]) {
        return mod_api::Flow::Continue;
    }
    if let (Some(p), Some(i)) = (qh::source_player(source), qh::arg_int(command, "index")) {
        manager::choose(host, p.uuid(), i);
    }
    mod_api::Flow::Cancel
}

/// The reload listener's prepare step for `data/<ns>/dialogue/**.json` (registered after quests).
pub fn reload(files: Vec<(String, Vec<u8>)>) -> Box<dyn FnOnce() + Send> {
    let loaded = model::load(&files);
    Box::new(move || publish(loaded))
}

#[cfg(test)]
mod data_tests {
    /// Every dialogue file the Java ships parses, and the merge keeps them all.
    #[test]
    fn shipped_dialogue_parses() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../src/main/resources/data/dndclasses/dialogue");
        let mut files = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "json") {
                    let rel = path.strip_prefix(&root).unwrap().with_extension("");
                    files.push((
                        format!("dndclasses:{}", rel.to_string_lossy()),
                        std::fs::read(&path).unwrap(),
                    ));
                }
            }
        }
        assert!(files.len() >= 17, "found {} files", files.len());
        for (id, bytes) in &files {
            let json = crate::quest::util::parse_object(bytes).unwrap();
            super::model::Part::parse(id, &json).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
        let merged = super::model::load(&files);
        for role in [
            "innkeeper",
            "dwarf_king",
            "hobbit_elder",
            "duergar_factor",
            "elf_speaker",
        ] {
            assert!(merged.contains_key(role), "{role}");
        }
        let inn = &merged["innkeeper"];
        assert!(
            inn.topics
                .iter()
                .any(|t| t.key == "innkeeper/advance"
                    && t.check.as_ref().is_some_and(|c| c.dc == 14))
        );
        // Every goto and check branch names a node of its role (or the hub).
        for d in merged.values() {
            let options = d
                .topics
                .iter()
                .chain(d.nodes.values().flat_map(|n| n.options.iter()));
            for o in options {
                let targets = [
                    o.go.as_ref(),
                    o.check.as_ref().and_then(|c| c.success.as_ref()),
                    o.check.as_ref().and_then(|c| c.failure.as_ref()),
                ];
                for t in targets.into_iter().flatten() {
                    assert!(
                        t == super::model::HUB || d.nodes.contains_key(t),
                        "{}: {} -> {t}",
                        d.role,
                        o.key
                    );
                }
            }
        }
    }
}
