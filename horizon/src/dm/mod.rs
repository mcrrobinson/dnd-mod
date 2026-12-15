//! Dungeon Master mode (Java `dm/`). A DM in DM mode is invisible to quests and reputation.

use mod_api::{AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, ServerHost};

use crate::core::nbt;
use crate::quest::util::PlayerId;

fn encode(on: &bool) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    nbt::put_int(&mut c, "on", i32::from(*on));
    Ok(c)
}

fn decode(c: &Compound) -> Result<bool, AttachmentError> {
    Ok(nbt::int_or(c, "on", 0) != 0)
}

/// Whether the player is in DM mode (`/dm on`); saved with the player, kept on death and synced
/// so the client can draw the DM HUD.
pub static DM_MODE: AttachmentType<bool> = AttachmentType {
    namespace: "dndclasses",
    name: "dm_mode",
    default: || false,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

/// Java `DungeonMaster.isDm`.
pub fn is_dm(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    DM_MODE.get_existing(host, Holder::Player(player)).ok().flatten().unwrap_or(false)
}
