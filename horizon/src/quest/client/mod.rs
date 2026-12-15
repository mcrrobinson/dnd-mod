//! The quest client (Java `ClientQuests`, `ClientReputation`, `QuestJournalScreen`, `QuestTrackerHud`,
//! `QuestToasts`): the Journal (J), the tracked quest's HUD and the quest toasts, all read from the synced
//! `QUEST_VIEW` and `REPUTATION` attachments.

pub mod journal;
pub mod toasts;
pub mod tracker;
pub mod ui;

use std::sync::{Arc, Mutex};

use mod_api::{ClientHost, Holder};

use super::sync::{QUEST_VIEW, QuestView};
use crate::faction::reputation::{FactionView, REPUTATION};

/// What the client last received (Java `ClientQuests.active/finished`, `ClientReputation.entries`). A new
/// sync makes a new `Arc`, so screens can tell by pointer whether to rebuild.
#[derive(Clone, Default)]
pub struct ClientView {
    pub quests: Arc<QuestView>,
    pub factions: Arc<Vec<FactionView>>,
}

static VIEW: Mutex<Option<ClientView>> = Mutex::new(None);

pub fn view() -> ClientView {
    VIEW.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// From `Hooks::register`: the J key and the HUD layers.
pub fn register() {
    crate::client::keys::on_press(crate::client::keys::JOURNAL, journal::toggle);
    tracker::register();
    toasts::register();
}

/// Each client tick: picks up a new sync (toasting what changed) and ages the toasts.
pub fn client_tick(host: &mut dyn ClientHost) {
    let Some(player) = host.local_player() else {
        *VIEW.lock().unwrap_or_else(|e| e.into_inner()) = None;
        toasts::clear();
        return;
    };
    let holder = Holder::Player(player.uuid());
    let quests = QUEST_VIEW.get_existing(host, holder).ok().flatten().unwrap_or_default();
    let factions = REPUTATION.get_existing(host, holder).ok().flatten().map(|r| r.view).unwrap_or_default();
    let mut guard = VIEW.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_mut() {
        Some(old) => {
            if *old.quests != quests {
                toasts::on_sync(&old.quests, &quests);
                old.quests = Arc::new(quests);
            }
            if *old.factions != factions {
                old.factions = Arc::new(factions);
            }
        }
        // The first view after joining is what the player already had: no toasts for it.
        None => *guard = Some(ClientView { quests: Arc::new(quests), factions: Arc::new(factions) }),
    }
    drop(guard);
    toasts::tick();
}
