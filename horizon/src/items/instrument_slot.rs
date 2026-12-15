//! Every Bard's instrument slot (Java `BardInstrumentSlot` + client `InstrumentSlotHud`): a lute that's always at
//! hand, played with its own key (G). It's virtual, not an inventory slot, so there's no item to drop, move, lose
//! on death or duplicate. The client draws it right of the hotbar and sends `dndclasses:play_bard_instrument` on
//! the key; it shares the lute item's cooldown. An attuned Doss Lute carried takes the slot's place.

use std::sync::OnceLock;

use mod_api::client::hud_layout::PoseOp;
use mod_api::{
    ClientHost, DrawContext, GuiDraw, GuiLayerPlacement, Hand, ItemKey, ItemStack, PayloadCodec,
    PayloadId, PlayerRef, Registrar, ServerHost, Text, ToServer, VarInt,
};

use super::instruments::{self, BUFF_RADIUS, LUTE};
use crate::core::{DndClass, MOD_ID};

pub const PLAY_PAYLOAD: &str = "dndclasses:play_bard_instrument";
/// The vanilla hotbar sprite (182x22): the slot is its left 21 pixels and its 1 pixel right border.
const HOTBAR_SPRITE: &str = "minecraft:hud/hotbar";

#[derive(PayloadCodec, Clone, Debug)]
pub struct PlayPacket {
    pub nothing: VarInt,
}

static PLAY_TOKEN: OnceLock<ToServer<PlayPacket>> = OnceLock::new();
static LUTE_KEY: OnceLock<ItemKey> = OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let _ = LUTE_KEY.set(r.item_key(LUTE));
    let mut payloads = r.payload_handlers();
    let view = payloads.registrar("1");
    let token = view.optional().play_to_server_typed::<PlayPacket>(
        PayloadId(PLAY_PAYLOAD.into()),
        |_, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?;
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            play(host, player);
            Ok(())
        },
    );
    let _ = PLAY_TOKEN.set(token);
    crate::client::keys::on_press(crate::client::keys::PLAY_INSTRUMENT, press);
    crate::client::hud::add_layer(
        "instrument_slot",
        GuiLayerPlacement::Above("minecraft:hotbar".into()),
        draw,
    );
}

/// Java `BardInstrumentSlot.play`.
fn play(host: &mut dyn ServerHost, player: PlayerRef) {
    let entity = player.entity();
    let alive = host
        .living(entity)
        .and_then(|l| l.alive(host))
        .unwrap_or(false);
    if !instruments::is_bard(host, player)
        || entity.spectator(host) == Some(true)
        || !alive
        || player.has_item_cooldown(host, LUTE) == Some(true)
    {
        return;
    }
    if crate::magic::wondrous::lute::has_active_lute(host, player) {
        crate::magic::wondrous::lute::play_empowered(host, player);
        return;
    }
    if let Some(lute) = instruments::instrument(LUTE) {
        instruments::play_as_bard(host, player, lute, 0, BUFF_RADIUS);
    }
}

/// Whether the local player has the slot: a Bard, not spectating.
fn shows(host: &dyn ClientHost) -> bool {
    host.local_player()
        .is_some_and(|p| p.is_spectator(host) != Some(true))
        && crate::client::state::get().character.class == DndClass::Bard
}

fn press(host: &mut dyn ClientHost) {
    if shows(host)
        && let Some(t) = PLAY_TOKEN.get()
    {
        let _ = t.send(host, &PlayPacket { nothing: VarInt(0) });
    }
}

/// The slot's left edge: right of the hotbar, past the offhand slot or the attack indicator when they're on that
/// side.
fn slot_x(width: f32, main_hand_left: bool, offhand_empty: bool, indicator_on_hotbar: bool) -> f32 {
    let mut x = width / 2.0 + 91.0 + 4.0;
    if main_hand_left && !offhand_empty {
        x += 29.0;
    } else if !main_hand_left && indicator_on_hotbar {
        x += 22.0;
    }
    x
}

fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    if !shows(host) {
        return;
    }
    let [w, h] = draw.size();
    let options = host.gui_options();
    let offhand_empty = host.local_held_stack(Hand::Off).is_none();
    let x = slot_x(
        w,
        options.main_hand_left,
        offhand_empty,
        options.attack_indicator == 2,
    );
    let y = h - 22.0;
    draw.sprite(
        HOTBAR_SPRITE,
        [0.0, 0.0, 21.0, 22.0],
        [x, y, 21.0, 22.0],
        None,
    );
    draw.sprite(
        HOTBAR_SPRITE,
        [181.0, 0.0, 1.0, 22.0],
        [x + 21.0, y, 1.0, 22.0],
        None,
    );
    if let Some(stack) = LUTE_KEY.get().and_then(|k| ItemStack::new(*k, 1)) {
        // The icon, then the cooldown shade from the local player's lute cooldown.
        draw.gui_draw_item_with(&stack, [x + 3.0, y + 3.0], None);
    }
    // The key's name, small, in the slot's top left corner.
    let Some(glyph) = host.mod_input_glyph(MOD_ID, crate::client::keys::PLAY_INSTRUMENT) else {
        return;
    };
    let key: String = glyph.label().chars().take(3).collect();
    let _ = draw.gui_paint(&[
        GuiDraw::Push(vec![
            PoseOp::Translate(x + 2.0, y + 2.0),
            PoseOp::Scale(0.5, 0.5),
        ]),
        GuiDraw::Text {
            text: Text::literal(key),
            x: 0,
            y: 0,
            color: 0xFFFF_FFFF,
            shadow: true,
        },
        GuiDraw::Pop,
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_moves_past_offhand_or_indicator() {
        assert_eq!(slot_x(400.0, false, true, false), 295.0);
        assert_eq!(slot_x(400.0, true, false, true), 324.0);
        assert_eq!(slot_x(400.0, true, true, true), 295.0);
        assert_eq!(slot_x(400.0, false, false, true), 317.0);
    }
}
