//! The Burglar's Ring item (Java `BurglarsRingItem`): always carries the Ring's Call curse, known
//! once the Ring is identified. Its hiding is in `magic::effects`.

use mod_api::{ItemPart, ItemStack, TooltipEvent};

use super::plain_tooltip;
use crate::magic::curse::Curse;
use crate::magic::data;
use crate::magic::effects::BURGLARS_RING;

/// Puts the Ring's Call on a Ring without a curse (creative tab, `/give`). True when it changed.
pub fn ensure_curse(stack: &mut ItemStack) -> bool {
    if !data::curse(stack).is_empty() {
        return false;
    }
    let known = data::is_identified(stack);
    data::set_curse(stack, Curse::RingsCall.id());
    data::set_curse_known(stack, known);
    true
}

pub struct BurglarsRing;

#[mod_api::horizon_part]
impl ItemPart for BurglarsRing {
    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        plain_tooltip(event, BURGLARS_RING);
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let key = r.item_key(BURGLARS_RING);
    r.item_part(key, BurglarsRing);
}
