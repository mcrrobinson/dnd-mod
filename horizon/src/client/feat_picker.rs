//! The feat picker (Java `FeatPickerScreen`), opened from the Character tab's "Choose a feat"
//! button at an Attunement Table: a 3x3 grid of feat cards (icon, name, two summary lines; greyed
//! "Taken" when owned). Clicking one opens a confirm panel saying what pays for it; Resilient first
//! asks for an ability. Confirming sends `dndclasses:choose_feat` (d20's payload) and the server
//! checks the table, the slot or points and the feat again. Back and Escape return to the tab.

use mod_api::{ClientHost, DrawContext, Text};

use super::character_tab::{
    self, BORDER, BOX_BG, BOX_HOVER, GOLD, feat_icon, gray, over, title, tr_string, trim,
};
use super::screens::{self, ModScreen};
use super::skill_tree::SkillTree;
use super::{outbox, state};
use crate::core::Ability;
use crate::d20::feats::{self, Feat};
use crate::d20::scores::{NATURAL_CAP, short_translation_key};
use crate::d20::sheet;
use crate::systems::progression::progress::{FEAT_COST, FEAT_LEVEL};
use crate::systems::progression::{ClassProgress, FeatSource};
use crate::systems::util;

pub const SCREEN_ID: &str = "dndclasses:feat_picker";

const PANEL_COLOR: u32 = 0xE010_1018;
const CARD_TAKEN: u32 = 0xFF14_1218;
const COLUMNS: usize = 3;
const CARD_H: f32 = 44.0;
const GAP: f32 = 4.0;
const HEADER: f32 = 30.0;
const FOOTER: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Back,
    Ability(Ability),
    Take,
    Cancel,
}

pub struct FeatPicker {
    attuning: bool,
    card_w: f32,
    left: f32,
    top: f32,
    panel_w: f32,
    panel_h: f32,
    /// The feat being confirmed, or `None` on the grid.
    selected: Option<Feat>,
    /// Resilient's ability, once picked.
    ability: Option<Ability>,
    buttons: Vec<([f32; 4], Button, bool)>,
}

impl FeatPicker {
    pub fn new(attuning: bool) -> Self {
        FeatPicker {
            attuning,
            card_w: 0.0,
            left: 0.0,
            top: 0.0,
            panel_w: 0.0,
            panel_h: 0.0,
            selected: None,
            ability: None,
            buttons: Vec::new(),
        }
    }

    fn layout(&mut self, size: [f32; 2]) {
        let [w, h] = size;
        self.card_w =
            136.0_f32.min(((w - 16.0 - (COLUMNS - 1) as f32 * GAP) / COLUMNS as f32).floor());
        self.panel_w = COLUMNS as f32 * self.card_w + (COLUMNS - 1) as f32 * GAP + 12.0;
        let rows = Feat::ALL.len().div_ceil(COLUMNS) as f32;
        self.panel_h = HEADER + rows * CARD_H + (rows - 1.0) * GAP + FOOTER;
        self.left = ((w - self.panel_w) / 2.0).floor();
        self.top = ((h - self.panel_h) / 2.0).floor().max(2.0);
    }

    fn card(&self, i: usize) -> [f32; 4] {
        [
            self.left + 6.0 + (i % COLUMNS) as f32 * (self.card_w + GAP),
            self.top + HEADER + (i / COLUMNS) as f32 * (CARD_H + GAP),
            self.card_w,
            CARD_H,
        ]
    }

    /// Top of the confirm panel's buttons.
    fn buttons_y(&self) -> f32 {
        self.top + self.panel_h - FOOTER - 26.0
    }

    fn back(&mut self) {
        self.selected = None;
        self.ability = None;
    }

    fn close(&self) {
        screens::open(Box::new(SkillTree::on_tab(
            self.attuning,
            character_tab::LABEL,
        )));
    }

    fn confirm(&self) {
        let Some(feat) = self.selected else { return };
        let ability = self.ability;
        outbox::queue(move |host| feats::send_choice(host, feat, ability));
        self.close();
    }

    /// Lays out this frame's buttons (the Java `init`).
    fn place_buttons(&mut self, progress: &ClassProgress) {
        self.buttons.clear();
        let Some(feat) = self.selected else {
            self.buttons.push((
                [self.left + self.panel_w - 46.0, self.top + 4.0, 40.0, 14.0],
                Button::Back,
                true,
            ));
            return;
        };
        let cx = self.left + self.panel_w / 2.0;
        let y = self.buttons_y();
        if feat.per_ability() && self.ability.is_none() {
            // Resilient: pick an ability first; the ones already taken are disabled.
            let bw = 40.0;
            let x0 = cx - (Ability::ALL.len() as f32 * (bw + 4.0) - 4.0) / 2.0;
            for (i, a) in Ability::ALL.iter().enumerate() {
                let active = !progress.has_feat(feat.id(), Some(*a));
                self.buttons.push((
                    [x0 + i as f32 * (bw + 4.0), y - 26.0, bw, 20.0],
                    Button::Ability(*a),
                    active,
                ));
            }
            self.buttons
                .push(([cx - 40.0, y, 80.0, 20.0], Button::Cancel, true));
            return;
        }
        self.buttons
            .push(([cx - 84.0, y, 80.0, 20.0], Button::Take, true));
        self.buttons
            .push(([cx + 4.0, y, 80.0, 20.0], Button::Cancel, true));
    }

    fn render_confirm(&self, draw: &mut dyn DrawContext, progress: &ClassProgress, feat: Feat) {
        let cx = self.left + self.panel_w / 2.0;
        let box_w = (self.panel_w - 24.0).min(280.0);
        let box_top = self.top + HEADER + 4.0;
        let box_bottom = self.top + self.panel_h - 6.0;
        let bx = cx - box_w / 2.0;
        draw.fill(
            [
                bx - 1.0,
                box_top - 1.0,
                box_w + 2.0,
                box_bottom - box_top + 2.0,
            ],
            GOLD,
        );
        draw.fill([bx, box_top, box_w, box_bottom - box_top], BOX_BG);
        feat_icon(draw, feat, bx + 6.0, box_top + 6.0, 16.0);
        let mut y = box_top + 10.0;
        let heading = if feat.per_ability() && self.ability.is_none() {
            format!("{}: which ability?", feat.display_name())
        } else {
            let suffix = self
                .ability
                .map(|a| format!(" ({})", a.short_key()))
                .unwrap_or_default();
            format!("Take {}{suffix}?", feat.display_name())
        };
        centered(draw, &heading, cx, y, 0xFFFF_AA00);
        y += 14.0;
        for line in wrap(draw, feat.description(), box_w - 16.0) {
            if y > self.buttons_y() - 36.0 {
                break;
            }
            draw.text(&line, [bx + 8.0, y], 0xFFAA_AAAA, false);
            y += 9.0;
        }
        if !feat.per_ability() || self.ability.is_some() {
            let mut paid = if progress.next_feat_source() == Some(FeatSource::Asi) {
                format!("Paid with {FEAT_COST} ability points.")
            } else {
                format!("Paid with your level {FEAT_LEVEL} feat.")
            };
            if let Some(a) = self.ability
                && !sheet::client_sheet().below_cap(a)
            {
                paid.push_str(&format!(
                    " {} is already {NATURAL_CAP}: only the saves improve.",
                    a.short_key()
                ));
            }
            let by = self.buttons_y();
            centered(draw, &paid, cx, by - 22.0, 0xFFFF_FF55);
            centered(
                draw,
                "Only a Tome of Clear Thought can undo this.",
                cx,
                by - 11.0,
                0xFF55_5555,
            );
        }
    }
}

fn centered(draw: &mut dyn DrawContext, text: &str, cx: f32, y: f32, argb: u32) {
    let w = draw.text_width(text);
    draw.text(text, [cx - w / 2.0, y], argb, true);
}

/// Greedy word wrap to `width` GUI pixels.
fn wrap(draw: &dyn DrawContext, text: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if draw.text_width(&candidate) > width && !line.is_empty() {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn payment_line(progress: &ClassProgress) -> (String, u32) {
    match progress.next_feat_source() {
        Some(FeatSource::Free) => (
            format!("Paid with your level {FEAT_LEVEL} feat"),
            0xFFFF_FF55,
        ),
        Some(FeatSource::Asi) => (
            format!(
                "Costs {FEAT_COST} of your {} ability points",
                progress.asi_points()
            ),
            0xFFFF_FF55,
        ),
        None => (
            format!("You need a feat slot (level {FEAT_LEVEL}) or {FEAT_COST} ability points"),
            0xFFFF_5555,
        ),
    }
}

fn taken(progress: &ClassProgress, feat: Feat) -> bool {
    !progress.feat_available(feat.id(), feat.per_ability(), None)
}

impl ModScreen for FeatPicker {
    fn id(&self) -> &'static str {
        SCREEN_ID
    }

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        let size = draw.size();
        self.layout(size);
        let progress = state::get().progress();
        self.place_buttons(&progress);
        draw.fill([0.0, 0.0, size[0], size[1]], 0x8010_1010);
        let (l, t, w, h) = (self.left, self.top, self.panel_w, self.panel_h);
        draw.fill([l - 1.0, t - 1.0, w + 2.0, h + 2.0], BORDER);
        draw.fill([l, t, w, h], PANEL_COLOR);
        let cx = l + w / 2.0;
        centered(draw, "Choose a feat", cx, t + 6.0, 0xFFFF_AA00);
        let (line, color) = payment_line(&progress);
        centered(draw, &line, cx, t + 17.0, color);

        let mut tooltip = Vec::new();
        match self.selected {
            None => {
                for (i, feat) in Feat::ALL.iter().enumerate() {
                    let r = self.card(i);
                    let [x, y, cw, _] = r;
                    let is_taken = taken(&progress, *feat);
                    let hover = !is_taken && over(r, mouse);
                    draw.fill(
                        [x - 1.0, y - 1.0, cw + 2.0, CARD_H + 2.0],
                        if hover { GOLD } else { BORDER },
                    );
                    draw.fill(
                        r,
                        if is_taken {
                            CARD_TAKEN
                        } else if hover {
                            BOX_HOVER
                        } else {
                            BOX_BG
                        },
                    );
                    feat_icon(draw, *feat, x + 4.0, y + 4.0, 16.0);
                    if is_taken {
                        draw.fill([x + 4.0, y + 4.0, 16.0, 16.0], 0xA010_1018);
                    }
                    let name = trim(draw, feat.display_name(), cw - 28.0);
                    draw.text(
                        &name,
                        [x + 24.0, y + 5.0],
                        if is_taken { 0xFF70_7070 } else { 0xFFFF_FFFF },
                        true,
                    );
                    if is_taken {
                        draw.text("Taken", [x + 24.0, y + 14.0], 0xFF60_A060, true);
                    } else if feat.per_ability() && progress.has_feat(feat.id(), None) {
                        draw.text("Again", [x + 24.0, y + 14.0], 0xFFA0_A060, true);
                    }
                    let summary_color = if is_taken { 0xFF50_5050 } else { 0xFFA0_A0A0 };
                    let (s1, s2) = feat.summary();
                    let s1 = trim(draw, s1, cw - 8.0);
                    let s2 = trim(draw, s2, cw - 8.0);
                    draw.text(&s1, [x + 4.0, y + 24.0], summary_color, false);
                    draw.text(&s2, [x + 4.0, y + 34.0], summary_color, false);
                    if over(r, mouse) {
                        tooltip = vec![title(feat.display_name()), gray(feat.description())];
                    }
                }
                centered(
                    draw,
                    "Click a feat to take it. Hover for the full rules.",
                    cx,
                    t + h - 12.0,
                    0xFF55_5555,
                );
            }
            Some(feat) => self.render_confirm(draw, &progress, feat),
        }
        for (r, button, active) in &self.buttons {
            let label = match button {
                Button::Back => Text::literal("Back"),
                Button::Ability(a) => Text::literal(tr_string(host, &short_translation_key(*a))),
                Button::Take => util::colored("Take it", "gold"),
                Button::Cancel => Text::literal("Cancel"),
            };
            let _ = draw.widget_button(*r, &label, *active, *active && over(*r, mouse));
        }
        if !tooltip.is_empty() {
            let lines: Vec<Text> = tooltip
                .iter()
                .flat_map(|l| host.text_split(l, 220).unwrap_or_else(|_| vec![l.clone()]))
                .collect();
            let _ = draw.gui_tooltip(&lines, mouse);
        }
    }

    fn mouse_pressed(
        &mut self,
        _host: &dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        _modifiers: u32,
    ) -> bool {
        if button != 0 {
            return false;
        }
        if let Some((_, b, _)) = self
            .buttons
            .iter()
            .find(|(r, _, active)| *active && over(*r, mouse))
            .copied()
        {
            match b {
                Button::Back => self.close(),
                Button::Ability(a) => self.ability = Some(a),
                Button::Take => self.confirm(),
                Button::Cancel => self.back(),
            }
            return true;
        }
        if self.selected.is_none() {
            let progress = state::get().progress();
            for (i, feat) in Feat::ALL.iter().enumerate() {
                if over(self.card(i), mouse)
                    && !taken(&progress, *feat)
                    && progress.can_afford_feat()
                {
                    self.selected = Some(*feat);
                    self.ability = None;
                    return true;
                }
            }
        }
        false
    }

    fn key_pressed(&mut self, _host: &dyn ClientHost, key: &str, _modifiers: u32) -> bool {
        if key != "key.keyboard.escape" {
            return false;
        }
        if self.selected.is_some() {
            self.back();
        } else {
            self.close();
        }
        true
    }

    fn closes_on_escape(&self) -> bool {
        false
    }
}
