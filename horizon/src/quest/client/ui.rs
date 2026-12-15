//! Small drawing helpers shared by the Journal, the tracker and the toasts.

use mod_api::{ClientHost, DrawContext, GuiDraw, Text};

use crate::quest::util::{Color, TextExt, lit};

/// Draws styled `text` at `[x, y]`; `color` applies where the text has no colour of its own.
pub fn text(draw: &mut dyn DrawContext, text: &Text, at: [f32; 2], color: u32, shadow: bool) {
    let _ = draw.gui_paint(&[GuiDraw::Text { text: text.clone(), x: at[0] as i32, y: at[1] as i32, color, shadow }]);
}

pub fn width(host: &dyn ClientHost, text: &Text) -> i32 {
    host.text_width(text).unwrap_or(0)
}

/// The text cut to fit `width`, with "..." when it doesn't (Java `QuestTrackerHud.fit`). The cut line keeps
/// only the top-level style.
pub fn fit(host: &dyn ClientHost, line: &Text, max: i32) -> Text {
    if width(host, line) <= max {
        return line.clone();
    }
    let plain = host.text_string(line).unwrap_or_default();
    let room = max - width(host, &lit("..."));
    let mut cut = String::new();
    for c in plain.chars() {
        cut.push(c);
        if width(host, &lit(cut.as_str())) > room {
            cut.pop();
            break;
        }
    }
    let mut out = lit(format!("{cut}..."));
    out.style = line.style.clone();
    out
}

/// `text` wrapped to `max` pixels (Java `TextRenderer.wrapLines`).
pub fn wrap(host: &dyn ClientHost, text: &Text, max: i32) -> Vec<Text> {
    host.text_split(text, max.max(1)).unwrap_or_else(|_| vec![text.clone()])
}

pub fn colored(text: Text, color: Color) -> Text {
    text.color(color)
}

pub fn contains(rect: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= rect[0] && p[0] < rect[0] + rect[2] && p[1] >= rect[1] && p[1] < rect[1] + rect[3]
}

/// A vanilla button: the widget sprite with its label centred.
pub fn button(host: &dyn ClientHost, draw: &mut dyn DrawContext, rect: [f32; 4], label: &Text, active: bool, mouse: [f32; 2]) {
    let hovered = active && contains(rect, mouse);
    let sprite = if !active {
        "widget/button_disabled"
    } else if hovered {
        "widget/button_highlighted"
    } else {
        "widget/button"
    };
    draw.gui_nine_slice(sprite, rect, 0xFFFF_FFFF);
    let label = fit(host, label, rect[2] as i32 - 6);
    let w = width(host, &label) as f32;
    let color = if active { 0xFFFF_FFFF } else { 0xFFA0_A0A0 };
    text(draw, &label, [rect[0] + (rect[2] - w) / 2.0, rect[1] + (rect[3] - 8.0) / 2.0], color, true);
}

/// A 1-pixel frame around `rect`.
pub fn frame(draw: &mut dyn DrawContext, rect: [f32; 4], color: u32) {
    let [x, y, w, h] = rect;
    draw.fill([x, y, w, 1.0], color);
    draw.fill([x, y + h - 1.0, w, 1.0], color);
    draw.fill([x, y, 1.0, h], color);
    draw.fill([x + w - 1.0, y, 1.0, h], color);
}
