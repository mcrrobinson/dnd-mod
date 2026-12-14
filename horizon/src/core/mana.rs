//! Mana pips (Java `ManaManager`): 0..=MANA_ICONS, full by default, synced to the owner's client.
//! The regeneration tick and HUD live in the systems package; this is the shared API.

use mod_api::{AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, ServerHost};

/// A player UUID as hooks hand it over.
pub type PlayerId = u128;

use super::nbt;

/// Java `DnDClasses.MANA_ICONS`.
pub const MANA_ICONS: i32 = 9;

fn encode(v: &i32) -> Result<Compound, AttachmentError> {
    let mut data = Compound::new();
    nbt::put_int(&mut data, "mana", *v);
    Ok(data)
}

fn decode(data: &Compound) -> Result<i32, AttachmentError> {
    Ok(nbt::int_or(data, "mana", MANA_ICONS).clamp(0, MANA_ICONS))
}

pub static MANA: AttachmentType<i32> = AttachmentType {
    namespace: "dndclasses",
    name: "mana",
    default: || MANA_ICONS,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: true,
};

pub fn get(host: &mut dyn ServerHost, player: PlayerId) -> i32 {
    MANA.get(host, Holder::Player(player)).unwrap_or(MANA_ICONS)
}

pub fn set(host: &mut dyn ServerHost, player: PlayerId, amount: i32) {
    let _ = MANA.set(host, Holder::Player(player), amount.clamp(0, MANA_ICONS));
}

pub fn has_full(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    get(host, player) >= MANA_ICONS
}

/// Spends `cost` pips if the player has them; returns whether it did.
pub fn try_spend(host: &mut dyn ServerHost, player: PlayerId, cost: i32) -> bool {
    let mana = get(host, player);
    if mana < cost {
        return false;
    }
    set(host, player, mana - cost);
    true
}

/// One pip back, up to full (Java `regenerateMana`).
pub fn regenerate(host: &mut dyn ServerHost, player: PlayerId) {
    let mana = get(host, player);
    if mana < MANA_ICONS {
        set(host, player, mana + 1);
    }
}
