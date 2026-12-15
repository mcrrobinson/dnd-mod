//! The local player's synced mod state, copied from the attachments each client tick so draw
//! and screen hooks (which only get `&dyn ClientHost`) can read it.

use std::sync::Mutex;

use mod_api::{ClientHost, Holder};

use crate::core::{CHARACTER, Character, mana};
use crate::systems::class_info::DragonAncestry;
use crate::systems::downed::stabilise::{HELPING, Helping};
use crate::systems::downed::{DOWNED, Snapshot as DownedSnapshot};
use crate::systems::lifecycle::ANCESTRY;
use crate::systems::party::events::{MemberView, PARTY_VIEW};
use crate::systems::progression::{AllProgress, ClassProgress, PROGRESSION};
use crate::systems::rest::{REST_VIEW, RestView};

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// None outside a world.
    pub player: Option<u128>,
    pub character: Character,
    pub ancestry: DragonAncestry,
    pub mana: i32,
    pub progression: AllProgress,
    /// The other party members (empty with no party).
    pub party: Vec<MemberView>,
    /// The local player's Downed tally (default when up).
    pub downed: DownedSnapshot,
    /// The Downed player the local player is helping up, if any.
    pub helping: Helping,
    /// Charges, Hit Dice and the rest in progress (Java `RestSnapshot.client`).
    pub rest: RestView,
    /// Client ticks in this world, for animations.
    pub ticks: u64,
}

impl Snapshot {
    /// Progress in the current class (Java `ClassProgress.client`).
    pub fn progress(&self) -> ClassProgress {
        self.progression.get(self.character.class)
    }
}

static STATE: Mutex<Option<Snapshot>> = Mutex::new(None);

/// The last snapshot (default outside a world).
pub fn get() -> Snapshot {
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let Some(player) = host.local_player() else {
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return;
    };
    let uuid = player.uuid();
    let holder = Holder::Player(uuid);
    let snapshot = Snapshot {
        player: Some(uuid),
        character: CHARACTER
            .get_existing(host, holder)
            .ok()
            .flatten()
            .unwrap_or_default(),
        ancestry: ANCESTRY
            .get_existing(host, holder)
            .ok()
            .flatten()
            .unwrap_or_default(),
        mana: mana::MANA
            .get_existing(host, holder)
            .ok()
            .flatten()
            .unwrap_or(mana::MANA_ICONS),
        progression: PROGRESSION
            .get_existing(host, holder)
            .ok()
            .flatten()
            .unwrap_or_default(),
        party: PARTY_VIEW
            .get_existing(host, holder)
            .ok()
            .flatten()
            .unwrap_or_default(),
        downed: DOWNED
            .get_existing(host, holder)
            .ok()
            .flatten()
            .unwrap_or_default(),
        helping: HELPING
            .get_existing(host, holder)
            .ok()
            .flatten()
            .unwrap_or_default(),
        rest: REST_VIEW
            .get_existing(host, holder)
            .ok()
            .flatten()
            .unwrap_or_default(),
        ticks: get().ticks + 1,
    };
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(snapshot);
}
