//! Top-right: the tracked quest's title and up to [`MAX_OBJECTIVES`] objectives of its current stage with
//! progress (Java `QuestTrackerHud`). Moves down below the status effect icons when they show and keeps
//! clear of the boss bar.

use mod_api::{ClientHost, DrawContext, EffectCategory, GuiLayerPlacement, Text};

use super::ui;
use crate::quest::sync::ObjectiveView;
use crate::quest::util::{Color, TextExt, lit};

pub const MAX_OBJECTIVES: usize = 3;
const MARGIN: f32 = 4.0;
const MAX_WIDTH: i32 = 150;
/// Half the vanilla boss bar's width plus a gap: the tracker never reaches into the centre.
const BOSS_BAR_HALF: i32 = 91 + 6;
const LINE: f32 = 10.0;

pub fn register() {
    crate::client::hud::add_layer("quest_tracker", GuiLayerPlacement::Above("minecraft:boss_overlay".into()), draw);
}

pub fn done(o: &ObjectiveView) -> bool {
    o.progress >= o.count
}

/// "✔ " or "- ", the objective and its progress (`progress/count` when there is more than one, or done).
pub fn objective_line(o: &ObjectiveView, always_count: bool) -> Text {
    let count = if always_count || o.count > 1 || done(o) { format!(" {}/{}", o.progress, o.count) } else { String::new() };
    lit(if done(o) { "✔ " } else { "- " }).append(o.text.clone()).append(lit(count))
}

fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    let view = super::view();
    let Some(quest) = view.quests.tracked() else { return };
    let [screen_width, _] = draw.size();
    let max_width = MAX_WIDTH.min(screen_width as i32 / 2 - BOSS_BAR_HALF - MARGIN as i32);
    if max_width < 60 {
        return;
    }
    let mut lines = vec![(ui::fit(host, &quest.title.clone().color(Color::Gold), max_width), 0xFFFF_FFFFu32)];
    for o in quest.objectives.iter().take(MAX_OBJECTIVES) {
        let color = if done(o) { 0xFF55_FF55 } else { 0xFFE0_E0E0 };
        lines.push((ui::fit(host, &objective_line(o, false), max_width), color));
    }
    let width = lines.iter().map(|(l, _)| ui::width(host, l)).max().unwrap_or(0) as f32;
    let x = screen_width - MARGIN - width;
    let y = top(host);
    draw.fill([x - 3.0, y - 3.0, width + 6.0, lines.len() as f32 * LINE + 4.0], 0x8000_0000);
    for (i, (line, color)) in lines.iter().enumerate() {
        ui::text(draw, line, [x, y + i as f32 * LINE], *color, true);
    }
}

/// Below the status effect icons (good ones at y 1, bad ones a row lower), if any show
/// (Java `QuestTrackerHud.top`).
pub fn top(host: &dyn ClientHost) -> f32 {
    let (mut good, mut bad) = (false, false);
    let effects = host
        .local_player()
        .and_then(|p| host.living(p.entity()))
        .and_then(|l| l.effects(host))
        .unwrap_or_default();
    for e in effects.iter().filter(|e| e.show_icon) {
        if e.id.category(host) == Some(EffectCategory::Beneficial) {
            good = true;
        } else {
            bad = true;
        }
    }
    if bad {
        1.0 + 26.0 + 26.0 + MARGIN
    } else if good {
        1.0 + 26.0 + MARGIN
    } else {
        MARGIN + 2.0
    }
}
