//! The mana bar (Java `PowerupOverlay`): nine pips right of centre above the food row, the
//! equipped active's cost underlined (gold once it can be used), and the rest charge gems above.
//! Drawn just above the `minecraft:player_health` layer, so it shares its visibility; hidden in
//! creative and spectator like the status bars.

use mod_api::{ClientHost, DrawContext, GuiLayerPlacement};

use crate::core::mana::MANA_ICONS;
use crate::systems::specials;

/// GUI sprites (see the assets contract in STATUS.md): 9x9 pips, 7x7 gems.
pub const FULL_POWER: &str = "dndclasses:power/full";
pub const EMPTY_POWER: &str = "dndclasses:power/empty";
pub const CHARGE_FULL: &str = "dndclasses:power/charge_full";
pub const CHARGE_EMPTY: &str = "dndclasses:power/charge_empty";
pub const CHARGE_TEMP: &str = "dndclasses:power/charge_temp";
const GEM: f32 = 7.0;
/// Right edge of the pips, which the gems line up with.
pub const BAR_RIGHT: f32 = 91.0;

pub fn register() {
    super::hud::add_layer("mana", GuiLayerPlacement::Above("minecraft:player_health".into()), draw);
}

/// What the charge gems show (the rest package fills it in; Java `RestSnapshot.client`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChargeView {
    pub enabled: bool,
    pub charges: i32,
    pub max: i32,
    pub temp: i32,
    /// 0 none, 1 short, 2 long.
    pub session_kind: i32,
    pub session_progress: i32,
    pub session_total: i32,
}

/// Set by the rest package's client side.
pub static CHARGES: std::sync::Mutex<ChargeView> = std::sync::Mutex::new(ChargeView {
    enabled: false,
    charges: 0,
    max: 0,
    temp: 0,
    session_kind: 0,
    session_progress: 0,
    session_total: 0,
});
/// Most gems drawn (Java `Charges.MAX_SHOWN`).
pub const MAX_SHOWN: i32 = 8;

/// Top of the mana row: the first free row above the right-hand status bars (food at h - 39,
/// extra mount heart rows 10px apiece, then the air bubbles while they show).
pub fn bar_y(scaled_height: f32, mount_max_health: Option<f32>, air_showing: bool) -> f32 {
    let mut y = scaled_height - 49.0;
    if let Some(max) = mount_max_health {
        let hearts = (((max + 0.5) as i32) / 2).min(30);
        let rows = (hearts as f32 / 10.0).ceil() as i32;
        if rows > 1 {
            y -= ((rows - 1) * 10) as f32;
        }
    }
    if air_showing {
        y -= 10.0;
    }
    y
}

fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    let Some(player) = host.local_player() else { return };
    if player.is_creative(host) == Some(true) || player.is_spectator(host) == Some(true) {
        return;
    }
    let state = super::state::get();
    let entity = player.entity();
    let mount = entity.vehicle(host).and_then(|v| host.living(v)).and_then(|l| l.max_health(host));
    let air = entity.is_under_water(host) == Some(true)
        || matches!((entity.air_supply(host), entity.max_air_supply(host)), (Some(a), Some(m)) if a < m);
    let [w, h] = draw.size();
    let x = (w / 2.0).floor();
    let y = bar_y(h, mount, air);
    let mana = state.mana;
    for i in 0..MANA_ICONS {
        let sprite = if i < mana.min(MANA_ICONS) { FULL_POWER } else { EMPTY_POWER };
        draw.sprite(sprite, [0.0, 0.0, 9.0, 9.0], [x + (i * 9) as f32 + 10.0, y, 9.0, 9.0], None);
    }
    let rest = *CHARGES.lock().unwrap_or_else(|e| e.into_inner());
    let charges = rest.enabled && rest.max > 0;
    if charges {
        draw_charges(draw, rest, x, y);
    }
    // TODO(merge): classes — the Dragonborn Breath Weapon cooldown icon at x + BAR_RIGHT + 2.
    let progress = state.progress();
    if let Some(active) = progress.active_node() {
        let cost = specials::mana_cost_for(&progress, &active).min(MANA_ICONS);
        let affordable = mana >= cost && (!charges || rest.charges + rest.temp >= active.charge_cost());
        let color = if affordable { 0xFFE0_B040 } else { 0xFF50_5050 };
        // In the 1px gap below the pips.
        draw.fill([x + 10.0, y + 9.0, (cost * 9 - 1) as f32, 1.0], color);
    }
}

/// The charge gems above the pips, right-aligned: full on the right, then empty, then temporary.
fn draw_charges(draw: &mut dyn DrawContext, rest: ChargeView, x: f32, y: f32) {
    let max = rest.max.min(MAX_SHOWN);
    let temp = rest.temp.min(3);
    let full = rest.charges.min(max);
    let gem_y = y - GEM - 1.0;
    let right = x + BAR_RIGHT;
    for i in 0..temp + max {
        let sprite = if i < full { CHARGE_FULL } else if i < max { CHARGE_EMPTY } else { CHARGE_TEMP };
        draw.sprite(sprite, [0.0, 0.0, GEM, GEM], [right - (i + 1) as f32 * (GEM + 1.0) + 1.0, gem_y, GEM, GEM], None);
    }
    if rest.session_kind != 0 && rest.session_total > 0 {
        let bar_right = right - (temp + max) as f32 * (GEM + 1.0) - 2.0;
        let bar_left = x + 10.0;
        if bar_right - bar_left > 10.0 {
            let filled = ((bar_right - bar_left) as i32 * rest.session_progress.min(rest.session_total) / rest.session_total) as f32;
            let bar_y = gem_y + (GEM / 2.0).floor() - 1.0;
            draw.fill([bar_left, bar_y, bar_right - bar_left, 3.0], 0xA000_0000);
            let color = if rest.session_kind == 1 { 0xFFE0_B040 } else { 0xFF60_A0F0 };
            draw.fill([bar_left, bar_y, filled, 3.0], color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_rows() {
        assert_eq!(bar_y(240.0, None, false), 191.0);
        assert_eq!(bar_y(240.0, None, true), 181.0);
        // A 53-health mount: 26 hearts, 3 rows.
        assert_eq!(bar_y(240.0, Some(53.0), false), 171.0);
        assert_eq!(bar_y(240.0, Some(20.0), false), 191.0);
    }
}
