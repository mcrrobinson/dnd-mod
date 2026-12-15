//! Top-left list of the other party members (Java `PartyHud`): role icon, name and a health bar
//! each. A Downed member shows "DOWNED" in red, or "STABLE" in yellow, in place of their HP, and
//! their death saves on a pulsing bar. While a boss bar shows, the rows stop short of it and long
//! names are cut. The rows come from the synced `PARTY_VIEW` attachment.

use mod_api::{ClientHost, DrawContext, GuiLayerPlacement};

use super::state;
use crate::core::DndClass;
use crate::systems::class_info::PartyRole;
use crate::systems::party::events::MemberView;
use crate::systems::party::synergies::class_role;

const X: f32 = 4.0;
const Y: f32 = 4.0;
const BAR_WIDTH: f32 = 81.0;
const BAR_HEIGHT: f32 = 5.0;
const ROW_HEIGHT: f32 = 18.0;
/// Vanilla boss bars are 182 wide, centred.
const BOSS_BAR_HALF_WIDTH: f32 = 91.0;
/// Narrowest the rows get when making room for a boss bar.
const MIN_WIDTH: f32 = 50.0;
/// Space kept between the rows and a boss bar.
const BOSS_BAR_GAP: f32 = 8.0;

pub fn register() {
    super::hud::add_layer(
        "party",
        GuiLayerPlacement::Above("minecraft:boss_overlay".into()),
        draw,
    );
}

/// The first free line below the party rows (where the hireling HUD starts).
pub fn bottom() -> f32 {
    Y + state::get().party.len() as f32 * ROW_HEIGHT
}

/// Whether the local player is in a party with anyone else.
pub fn in_party() -> bool {
    !state::get().party.is_empty()
}

/// Class of another party member (other players' classes aren't otherwise synced).
pub fn member_class(uuid: u128) -> Option<DndClass> {
    state::get()
        .party
        .iter()
        .find(|m| m.uuid == uuid)
        .and_then(|m| class_of(m.class))
}

/// Primary role of another party member.
pub fn member_role(uuid: u128) -> Option<PartyRole> {
    member_class(uuid).and_then(class_role)
}

/// Whether this player is in the local player's party (not counting the local player).
pub fn is_member(uuid: u128) -> bool {
    state::get().party.iter().any(|m| m.uuid == uuid)
}

fn class_of(value: i32) -> Option<DndClass> {
    DndClass::from_value(value).filter(|c| *c != DndClass::None)
}

fn is_downed(m: &MemberView) -> bool {
    m.online && m.downed
}

fn name_of(m: &MemberView) -> String {
    format!("{}{}", if m.leader { "★ " } else { "" }, m.name)
}

/// The status text and its colour.
fn status_of(host: &dyn ClientHost, m: &MemberView) -> (String, u32) {
    if is_downed(m) {
        let (key, color) = if m.stable {
            ("hud.dndclasses.party.stable", 0xFFFF_FF55)
        } else {
            ("hud.dndclasses.party.downed", 0xFFFF_5555)
        };
        return (super::hud::tr(host, key), color);
    }
    let text = if !m.online {
        "offline".to_owned()
    } else if m.health <= 0.0 {
        "dead".to_owned()
    } else {
        format!(
            "{}/{}",
            m.health.round() as i32,
            m.max_health.round() as i32
        )
    };
    (text, if m.online { 0xFFFF_5555 } else { 0xFF55_5555 })
}

/// A Downed member's death saves: "●●○" passes, "✕○○" fails.
pub fn saves_of(m: &MemberView) -> (String, String) {
    let passes = m.passes.clamp(0, 3) as usize;
    let fails = m.fails.clamp(0, 3) as usize;
    (
        "●".repeat(passes) + &"○".repeat(3 - passes),
        format!(" {}{}", "✕".repeat(fails), "○".repeat(3 - fails)),
    )
}

fn health_color(fraction: f32) -> u32 {
    if fraction > 0.5 {
        0xFF3F_BF3F
    } else if fraction > 0.25 {
        0xFFE0_C030
    } else {
        0xFFD0_3030
    }
}

/// `name`, cut to `max_width` with "..." if it's wider.
fn trim(draw: &dyn DrawContext, name: &str, max_width: f32) -> String {
    if draw.text_width(name) <= max_width {
        return name.to_owned();
    }
    let room = (max_width - draw.text_width("...")).max(0.0);
    let mut out = String::new();
    for ch in name.chars() {
        let next = format!("{out}{ch}");
        if draw.text_width(&next) > room {
            break;
        }
        out = next;
    }
    out + "..."
}

fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    let snapshot = state::get();
    let members = &snapshot.party;
    if members.is_empty() || host.local_player().is_none() {
        return;
    }
    let icon = (PartyRole::ICON_SIZE + 2) as f32;
    // Rows share one width, wide enough that no name runs into its health text.
    let rows: Vec<_> = members
        .iter()
        .map(|m| {
            let role = class_of(m.class).and_then(class_role);
            let (status, status_color) = status_of(host, m);
            let name = name_of(m);
            let natural = if role.is_some() { icon } else { 0.0 }
                + draw.text_width(&name)
                + 6.0
                + draw.text_width(&status)
                - 2.0;
            (m, role, name, status, status_color, natural)
        })
        .collect();
    let mut width = rows.iter().map(|r| r.5).fold(BAR_WIDTH, f32::max);
    if host
        .client_session()
        .client_boss_bars()
        .is_some_and(|b| !b.is_empty())
    {
        let boss_left = draw.size()[0] / 2.0 - BOSS_BAR_HALF_WIDTH;
        width = MIN_WIDTH.max(width.min(boss_left - BOSS_BAR_GAP - X));
    }
    let mut y = Y;
    for (m, role, name, status, status_color, _) in rows {
        let status_width = draw.text_width(&status);
        let icon_width = if role.is_some() { icon } else { 0.0 };
        let name = trim(draw, &name, width + 2.0 - status_width - 4.0 - icon_width);
        let name_color = if !m.online {
            0xFF77_7777
        } else if m.nearby {
            0xFFFF_FFFF
        } else {
            0xFFAA_AAAA
        };
        let mut name_x = X;
        if let Some(role) = role {
            super::picker::role_icon(draw, role, [X, y]);
            name_x += icon;
        }
        draw.text(&name, [name_x, y], name_color, true);
        draw.text(
            &status,
            [X + width + 2.0 - status_width, y],
            status_color,
            true,
        );

        let bar_y = y + 10.0;
        draw.fill(
            [X - 1.0, bar_y - 1.0, width + 2.0, BAR_HEIGHT + 2.0],
            0xC000_0000,
        );
        if m.online && m.max_health > 0.0 {
            let fraction = (m.health / m.max_health).clamp(0.0, 1.0);
            if is_downed(m) {
                // A dim red strip that pulses (yellow once stable); the saves sit at its left end.
                let mut bar_start = X;
                if !m.stable {
                    let (passes, fails) = saves_of(m);
                    let saves_width = draw.text_width(&passes) + draw.text_width(&fails);
                    draw.fill(
                        [X - 1.0, bar_y - 2.0, saves_width + 2.0, BAR_HEIGHT + 4.0],
                        0xE000_0000,
                    );
                    draw.text(&passes, [X, bar_y - 1.0], 0xFF55_FF55, true);
                    draw.text(
                        &fails,
                        [X + draw.text_width(&passes), bar_y - 1.0],
                        0xFFFF_5555,
                        true,
                    );
                    bar_start = X + saves_width + 3.0;
                }
                let pulse = 0.5 + 0.5 * (snapshot.ticks as f32 * 0.3).sin();
                let alpha = 0x60 + (0x9F as f32 * pulse) as u32;
                let rgb = if m.stable { 0xE0C030 } else { 0xC02020 };
                draw.fill(
                    [bar_start, bar_y, X + width - bar_start, BAR_HEIGHT],
                    alpha << 24 | rgb,
                );
                y += ROW_HEIGHT;
                continue;
            }
            draw.fill(
                [X, bar_y, (width * fraction).round(), BAR_HEIGHT],
                health_color(fraction),
            );
            if m.absorption > 0.0 {
                let extra = (width * (m.absorption / m.max_health).min(1.0)).round();
                draw.fill([X, bar_y + BAR_HEIGHT - 2.0, extra, 2.0], 0xFFFF_CC33);
            }
        }
        y += ROW_HEIGHT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_text() {
        let m = MemberView {
            passes: 2,
            fails: 1,
            ..MemberView::default()
        };
        assert_eq!(saves_of(&m), ("●●○".to_owned(), " ✕○○".to_owned()));
        assert_eq!(health_color(0.6), 0xFF3F_BF3F);
        assert_eq!(health_color(0.3), 0xFFE0_C030);
        assert_eq!(health_color(0.1), 0xFFD0_3030);
    }
}
