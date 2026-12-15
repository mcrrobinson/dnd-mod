//! The Doss Lute (Java `DossLuteItem`): a lute that, for the Bard attuned to it, plays one level
//! higher (Regeneration II) out to 24 blocks; companions that Bard gathers with Animal Friends get
//! +4 max health. Unattuned, or in anyone else's hands, it's an ordinary lute.

use mod_api::{
    AttributeModifier, AttributeOperation, HostSide, Identifier, InteractionResult, ItemPart,
    LivingRef, ModifierLifetime, PlayerRef, ServerHost, Text, TooltipEvent, UseItemEvent,
};

use super::ready;
use crate::items::instruments::{self, DOSS_LUTE, LUTE};
use crate::magic::{attunement, data, inv};

pub const RADIUS: f64 = 24.0;
pub const AMPLIFIER: i32 = 1;
pub const COMPANION_HEALTH: f64 = 4.0;

fn lute() -> &'static instruments::Instrument {
    instruments::instrument(LUTE).expect("the lute is an instrument")
}

/// The empowered song: Regeneration II for everyone within 24 blocks (Java `playEmpowered`).
// TODO(port): the Bard's instrument slot (Java `BardInstrumentSlot`: G key, `play_bard_instrument` C2S,
// `InstrumentSlotHud`) plays this when an attuned Doss Lute is carried.
pub fn play_empowered(host: &mut dyn ServerHost, player: PlayerRef) {
    instruments::play_as_bard(host, player, lute(), AMPLIFIER, RADIUS);
}

/// Whether the player carries a Doss Lute whose magic works for them (Java `activeLute`).
pub fn has_active_lute(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let uuid = player.uuid();
    inv::slots(host, player).into_iter().any(|(_, s)| {
        crate::items::stack::is(host, &s, DOSS_LUTE) && attunement::is_active(host, uuid, &s)
    })
}

/// Animal Friends: a new companion of a Bard carrying an active Doss Lute gets +4 max health
/// (Java `empowerCompanion`). Called by the Bard's Animal Friends (`classes::bard::activate`).
pub fn empower_companion(host: &mut dyn ServerHost, companion: LivingRef, bard: PlayerRef) {
    if !has_active_lute(host, bard) {
        return;
    }
    let id =
        Identifier::from_parts("dndclasses", "doss_lute_companion").expect("valid modifier id");
    let modifier = AttributeModifier::new(id, COMPANION_HEALTH, AttributeOperation::AddValue);
    // Added once: `add` refuses an id the companion already has, so it isn't healed twice.
    if companion.add_attribute_modifier(
        host,
        "minecraft:max_health",
        modifier,
        ModifierLifetime::Permanent,
    ) {
        let _ = companion.heal(host, COMPANION_HEALTH as f32);
    }
}

pub struct DossLute;

#[mod_api::horizon_part]
impl ItemPart for DossLute {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        let bard = instruments::is_bard(host, player);
        if bard && attunement::is_active(host, player.uuid(), event.stack) {
            play_empowered(host, player);
            return Some(InteractionResult::Success);
        }
        if bard {
            // An ordinary lute until a Bard attunes to it; say why.
            ready(host, player, event.stack);
        }
        instruments::play(host, player, lute());
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if !data::is_identified(event.stack) {
            event
                .lines
                .push((instruments::tooltip_line(lute()), u32::MAX));
            return;
        }
        let args = vec![
            Text::translate(lute().buff_key(), vec![]),
            Text::literal((instruments::BUFF_TICKS / 20).to_string()),
            Text::literal((RADIUS as i32).to_string()),
        ];
        let gray = |t| crate::items::colored(t, "gray");
        event.lines.push((
            gray(Text::translate("item.dndclasses.doss_lute.tooltip", args)),
            u32::MAX,
        ));
        let companions = vec![Text::literal((COMPANION_HEALTH as i32).to_string())];
        event.lines.push((
            gray(Text::translate(
                "item.dndclasses.doss_lute.tooltip.companions",
                companions,
            )),
            u32::MAX,
        ));
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let key = r.item_key(DOSS_LUTE);
    r.item_part(key, DossLute);
}
