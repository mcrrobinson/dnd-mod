//! The Hobbit Tavern (Java `tavern/*`): the bounty board and its notices, rented rooms, ale, the
//! innkeeper's prices and rumours that start quests. Block and item behaviour lives in Parts attached in
//! [`register`]; the declarations (`dndclasses:bounty_board`, `bounty_notice`, `room_key`, `ale`,
//! `quest_lead`) come from the assets package.

pub mod ale;
pub mod board;
pub mod bounty;
pub mod dungeon;
pub mod innkeeper;
pub mod notice;
pub mod quest_lead;
pub mod rooms;

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, Hand, Holder, ItemStack, PlayerRef, Registrar,
    ServerHost, Tag,
};

use crate::quest::util::PlayerId;

pub const BOUNTY_BOARD: &str = "dndclasses:bounty_board";
pub const BOUNTY_NOTICE: &str = "dndclasses:bounty_notice";
pub const ROOM_KEY: &str = "dndclasses:room_key";
pub const ALE: &str = "dndclasses:ale";
pub const QUEST_LEAD: &str = "dndclasses:quest_lead";
pub const INNKEEPER: &str = "dndclasses:innkeeper";

/// Attaches the tavern's block and item Parts.
pub fn register(r: &mut dyn Registrar) {
    let board = r.block_key(BOUNTY_BOARD);
    r.block_part(board, board::BoardPart);
    let notice = r.item_key(BOUNTY_NOTICE);
    r.item_part(notice, notice::NoticePart);
    let lead = r.item_key(QUEST_LEAD);
    r.item_part(lead, quest_lead::LeadPart);
    rooms::register_rests();
}

/// The server tick: expedition checks for exploration notices.
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    notice::expedition_tick(host, tick);
}

/// A kill credited to `player`: hunt notices.
pub fn on_kill(
    host: &mut dyn ServerHost,
    player: PlayerId,
    killed: mod_api::EntityRef,
    kind: &str,
) {
    notice::on_kill(host, player, killed, kind);
}

// ------------------------------------------------------------------ item data (Java stack NBT)

const CUSTOM_DATA: &str = "minecraft:custom_data";

/// The stack's own data (Java `stack.getNbt()`), empty when it has none.
pub fn item_data(stack: &ItemStack) -> Compound {
    stack
        .components()
        .and_then(|c| match c.as_nbt().get(&CUSTOM_DATA.into()) {
            Some(Tag::Compound(data)) => Some(data.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Replaces the stack's own data.
pub fn set_item_data(stack: &mut ItemStack, data: Compound) {
    let mut patch = Compound::new();
    patch.insert(CUSTOM_DATA.into(), Tag::Compound(data));
    let _ = stack.apply_components(&patch);
}

pub fn is_item(host: &dyn mod_api::Host, stack: &ItemStack, id: &str) -> bool {
    crate::quest::host::item_id(host, stack) == id
}

pub fn long(data: &Compound, key: &str) -> Option<i64> {
    match data.get(&key.into()) {
        Some(Tag::Long(v)) => Some(*v),
        Some(Tag::Int(v)) => Some(i64::from(*v)),
        _ => None,
    }
}

pub fn put_long(data: &mut Compound, key: &str, value: i64) {
    data.insert(key.into(), Tag::Long(value));
}

/// The inventory slot a hand holds: the selected hotbar slot, or 40 for the off hand.
pub fn hand_slot(host: &dyn ServerHost, player: PlayerRef, hand: Hand) -> Option<u32> {
    match hand {
        Hand::Off => Some(OFF_HAND_SLOT),
        _ => player.selected_slot(host).map(|s| s as u32),
    }
}

pub const OFF_HAND_SLOT: u32 = 40;

/// The stack in a slot, None when it is empty.
pub fn slot_stack(host: &dyn ServerHost, player: PlayerRef, slot: u32) -> Option<ItemStack> {
    player
        .inventory_slots(host)
        .unwrap_or_default()
        .into_iter()
        .find(|(s, _)| *s == slot)
        .map(|(_, stack)| stack)
}

// ------------------------------------------------------------------ per-player tavern data
//
// Java keeps these in the player's persistent data (`IEntityDataSaver`): the expedition visits and the
// day a room was last rented.

fn encode(c: &Compound) -> Result<Compound, mod_api::AttachmentError> {
    Ok(c.clone())
}

fn decode(c: &Compound) -> Result<Compound, mod_api::AttachmentError> {
    Ok(c.clone())
}

pub static PLAYER_DATA: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "tavern",
    default: Compound::new,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: false,
};

pub fn player_data(host: &mut dyn ServerHost, player: PlayerId) -> Compound {
    PLAYER_DATA
        .get(host, Holder::Player(player))
        .unwrap_or_default()
}

pub fn set_player_data(host: &mut dyn ServerHost, player: PlayerId, data: Compound) {
    let _ = PLAYER_DATA.set(host, Holder::Player(player), data);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longs_read_back() {
        let mut c = Compound::new();
        put_long(&mut c, "Day", 42);
        assert_eq!(long(&c, "Day"), Some(42));
        assert_eq!(long(&c, "Missing"), None);
    }
}
