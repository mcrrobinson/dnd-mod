//! The DM panel (Java `DmPanelScreen`, key K): the `/dm` toolkit as buttons, so the DM doesn't type commands
//! mid-session.
//!
//! - Toggles: DM mode, the veil, and freeze all (freezes everything within 24 blocks / unfreezes everything).
//! - Encounters: the encounter files; Spawn puts the selected one at the block under the crosshair, optionally
//!   frozen. Clear all removes every live encounter.
//! - Roll call: check (flat, a save or a skill), DC, normal/advantage/disadvantage and secret, rolled by every
//!   player not in DM mode (`/dm roll @a ...`).
//! - Narrate: a line of narration to everyone (`/dm narrate`).
//!
//! The screen only sends requests ([`super::panel`]); the server checks the player may use `/dm` and runs the
//! matching command, then sends back the new state and the command's feedback, shown at the bottom. Pressing K
//! asks the server first, so it opens only for DMs.

use std::sync::Mutex;

use mod_api::client::widgets::{Button, Outcome, TextField, WidgetId, Widgets};
use mod_api::{ClientHost, DrawContext, Text};

use super::panel::{self, PanelAction, PanelOpen, PanelState};
use crate::client::screens::{self, ModScreen};
use crate::quest::client::ui;
use crate::quest::util::{Color, TextExt, lit, tr};

pub const ID: &str = "dm_panel";

const PANEL_MAX_WIDTH: f32 = 400.0;
const PANEL_MAX_HEIGHT: f32 = 232.0;
const PAD: f32 = 8.0;
const LINE: f32 = 10.0;
const ROW: f32 = 10.0;
const LIST_WIDTH: f32 = 160.0;
const BUTTON: f32 = 16.0;
const BACKGROUND: u32 = 0xE014_1018;
const BORDER: u32 = 0xFFB0_8A3E;
const DIVIDER: u32 = 0x60B0_8A3E;
const SELECTED: u32 = 0x50B0_8A3E;
const HOVER: u32 = 0x30FF_FFFF;
const GOLD: u32 = 0xFFE0_B050;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Advantage,
    Disadvantage,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Mode::Normal => "Normal",
            Mode::Advantage => "Advantage",
            Mode::Disadvantage => "Disadvantage",
        }
    }

    fn option(self) -> Option<&'static str> {
        match self {
            Mode::Normal => None,
            Mode::Advantage => Some("advantage"),
            Mode::Disadvantage => Some("disadvantage"),
        }
    }

    fn next(self) -> Mode {
        match self {
            Mode::Normal => Mode::Advantage,
            Mode::Advantage => Mode::Disadvantage,
            Mode::Disadvantage => Mode::Normal,
        }
    }
}

/// What the server last told us, and the choices kept between openings.
struct Shared {
    state: PanelState,
    /// The state changed since the screen last looked.
    fresh: bool,
    selected: Option<String>,
    spawn_frozen: bool,
    check: String,
    dc: String,
    mode: Mode,
    secret: bool,
    narration: String,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| Shared {
        state: PanelState::default(),
        fresh: false,
        selected: None,
        spawn_frozen: false,
        check: "flat".into(),
        dc: "10".into(),
        mode: Mode::Normal,
        secret: false,
        narration: String::new(),
    }))
}

/// K pressed: ask the server; it opens the panel only for players who may use `/dm`.
pub fn request(host: &mut dyn ClientHost) {
    if screens::is_open(ID) {
        return;
    }
    if let Some(token) = panel::OPEN.get() {
        let _ = token.send(host, &PanelOpen { open: true });
    }
}

/// The server's answer to K, and refreshes after each action.
pub fn received(host: &mut dyn ClientHost, state: PanelState) {
    let open = state.open;
    with(|s| {
        s.state = state;
        s.fresh = true;
    });
    if !screens::is_open(ID) && open && host.local_player().is_some() && host.mod_screen().is_none()
    {
        screens::open_now(host, Box::new(DmPanelScreen::new()));
    }
}

fn send(action: &str, args: Vec<String>) {
    let action = action.to_owned();
    crate::client::outbox::queue(move |host| {
        if let Some(token) = panel::ACTION.get() {
            let _ = token.send(host, &PanelAction { action, args });
        }
    });
}

/// Every check the roll caller offers: flat, the six saves, then the skills.
fn checks() -> Vec<String> {
    let mut ids = vec!["flat".to_owned()];
    ids.extend(crate::core::Ability::ALL.iter().map(|a| a.id()));
    ids.extend(
        crate::d20::scores::Skill::ALL
            .iter()
            .map(|s| s.id().to_owned()),
    );
    ids
}

fn check_label(id: &str) -> Text {
    super::rollcall::Check::parse(id).map_or_else(|| lit(id), |c| c.label().to_text())
}

fn on_off(key: &str, on: bool) -> Text {
    tr(key, vec![]).append(lit(": ")).append(if on {
        tr("options.on", vec![]).color(Color::Green)
    } else {
        tr("options.off", vec![]).color(Color::Gray)
    })
}

fn difficulty_color(difficulty: &str) -> u32 {
    match difficulty {
        "easy" => 0xFF80_D080,
        "medium" => 0xFFE0_E0A0,
        "hard" => 0xFFE0_A060,
        "deadly" => 0xFFE0_6060,
        _ => 0xFFE0_E0E0,
    }
}

struct Ids {
    dm: WidgetId,
    veil: WidgetId,
    freeze: WidgetId,
    spawn: WidgetId,
    clear: WidgetId,
    frozen: WidgetId,
    check: WidgetId,
    dc: WidgetId,
    mode: WidgetId,
    secret: WidgetId,
    call: WidgetId,
    narrate_field: WidgetId,
    narrate: WidgetId,
}

/// Where things are this frame.
#[derive(Default, Clone, Copy)]
struct Layout {
    panel: [f32; 4],
    list_top: f32,
    list_bottom: f32,
    right_x: f32,
    feedback_top: f32,
}

struct DmPanelScreen {
    widgets: Widgets,
    ids: Ids,
    layout: Layout,
    list_scroll: usize,
    waiting: bool,
}

impl DmPanelScreen {
    fn new() -> Self {
        let mut widgets = Widgets::new();
        let zero = [0.0; 4];
        let button = |w: &mut Widgets| w.add_button(Button::new(zero, Text::literal("")));
        let ids = Ids {
            dm: button(&mut widgets),
            veil: button(&mut widgets),
            freeze: button(&mut widgets),
            spawn: button(&mut widgets),
            clear: button(&mut widgets),
            frozen: button(&mut widgets),
            check: button(&mut widgets),
            dc: widgets.add_text_field(TextField::new(zero, 2)),
            mode: button(&mut widgets),
            secret: button(&mut widgets),
            call: button(&mut widgets),
            narrate_field: widgets.add_text_field(TextField::new(zero, panel::MAX_TEXT)),
            narrate: button(&mut widgets),
        };
        let (dc, narration) = with(|s| (s.dc.clone(), s.narration.clone()));
        if let Some(f) = widgets.text_field_mut(ids.dc) {
            f.set_value(&dc);
            f.message = "DC".into();
        }
        if let Some(f) = widgets.text_field_mut(ids.narrate_field) {
            f.set_value(&narration);
            f.message = "Narrate".into();
        }
        DmPanelScreen {
            widgets,
            ids,
            layout: Layout::default(),
            list_scroll: 0,
            waiting: false,
        }
    }

    fn act(&mut self, action: &str, args: Vec<String>) {
        self.waiting = true;
        send(action, args);
    }

    fn place(&mut self, id: WidgetId, rect: [f32; 4], label: Option<Text>, active: bool) {
        if let Some(b) = self.widgets.button_mut(id) {
            b.rect = rect;
            b.active = active;
            if let Some(label) = label {
                b.label = label;
            }
        } else if let Some(f) = self.widgets.text_field_mut(id) {
            f.rect = rect;
        }
    }

    /// Lays the widgets out for this screen size and refreshes their labels from the state.
    fn lay_out(&mut self, size: [f32; 2]) {
        let width = PANEL_MAX_WIDTH.min(size[0] - 8.0);
        let height = PANEL_MAX_HEIGHT.min(size[1] - 8.0);
        let x0 = ((size[0] - width) / 2.0).floor();
        let y0 = ((size[1] - height) / 2.0).floor();
        let inner = width - 2.0 * PAD;
        let x = x0 + PAD;
        let (dm, veiled, frozen, has_selection, spawn_frozen, check, mode, secret) = with(|s| {
            if s.selected
                .as_ref()
                .is_none_or(|sel| !s.state.encounter_ids.contains(sel))
            {
                s.selected = s.state.encounter_ids.first().cloned();
            }
            (
                s.state.dm,
                s.state.veiled,
                s.state.frozen.0,
                s.selected.is_some(),
                s.spawn_frozen,
                s.check.clone(),
                s.mode,
                s.secret,
            )
        });

        // Toggles
        let toggle_y = y0 + PAD + LINE + 4.0;
        let toggle_w = ((inner - 8.0) / 3.0).floor();
        self.place(
            self.ids.dm,
            [x, toggle_y, toggle_w, BUTTON],
            Some(on_off("dm_panel.dndclasses.dm_mode", dm)),
            true,
        );
        self.place(
            self.ids.veil,
            [x + toggle_w + 4.0, toggle_y, toggle_w, BUTTON],
            Some(on_off("dm_panel.dndclasses.veil", veiled)),
            true,
        );
        let freeze_label = tr(
            if frozen > 0 {
                "dm_panel.dndclasses.unfreeze_all"
            } else {
                "dm_panel.dndclasses.freeze_all"
            },
            vec![],
        );
        self.place(
            self.ids.freeze,
            [
                x + 2.0 * (toggle_w + 4.0),
                toggle_y,
                inner - 2.0 * (toggle_w + 4.0),
                BUTTON,
            ],
            Some(freeze_label),
            true,
        );

        let content_top = toggle_y + BUTTON + 6.0 + LINE + 2.0;
        let feedback_top = y0 + height - PAD - 2.0 * LINE;
        let content_bottom = feedback_top - 4.0;

        // Encounters (left)
        let buttons_y = content_bottom - BUTTON;
        self.place(
            self.ids.spawn,
            [x, buttons_y, 106.0, BUTTON],
            Some(tr("dm_panel.dndclasses.spawn", vec![])),
            has_selection,
        );
        self.place(
            self.ids.clear,
            [x + 110.0, buttons_y, LIST_WIDTH - 110.0, BUTTON],
            Some(tr("dm_panel.dndclasses.clear", vec![])),
            true,
        );
        self.place(
            self.ids.frozen,
            [x, buttons_y - 20.0, LIST_WIDTH, BUTTON],
            Some(on_off("dm_panel.dndclasses.spawn_frozen", spawn_frozen)),
            true,
        );
        let list_bottom = buttons_y - 24.0;

        // Roll call (right)
        let right_x = x + LIST_WIDTH + 2.0 * PAD;
        let right_w = x0 + width - PAD - right_x;
        let mut y = content_top;
        let check_text = tr("dm_panel.dndclasses.check", vec![])
            .append(lit(": "))
            .append(check_label(&check));
        self.place(
            self.ids.check,
            [right_x, y, right_w, BUTTON],
            Some(check_text),
            true,
        );
        y += BUTTON + 4.0;
        let dc_label = 16.0;
        self.place(
            self.ids.dc,
            [right_x + dc_label + 1.0, y + 1.0, 28.0, BUTTON - 2.0],
            None,
            true,
        );
        let mode_x = right_x + dc_label + 34.0;
        self.place(
            self.ids.mode,
            [mode_x, y, right_x + right_w - mode_x, BUTTON],
            Some(lit(mode.label())),
            true,
        );
        y += BUTTON + 4.0;
        self.place(
            self.ids.secret,
            [right_x, y + 2.0, 80.0, BUTTON],
            Some(on_off("dm_panel.dndclasses.secret", secret)),
            true,
        );
        self.place(
            self.ids.call,
            [right_x + right_w - 90.0, y + 2.0, 90.0, BUTTON],
            Some(tr("dm_panel.dndclasses.call_roll", vec![])),
            true,
        );
        y += 20.0 + 8.0 + LINE + 2.0;

        // Narrate (right, below)
        self.place(
            self.ids.narrate_field,
            [right_x + 1.0, y + 1.0, right_w - 2.0, BUTTON - 2.0],
            None,
            true,
        );
        y += BUTTON + 4.0;
        self.place(
            self.ids.narrate,
            [right_x + right_w - 90.0, y, 90.0, BUTTON],
            Some(tr("dm_panel.dndclasses.narrate", vec![])),
            true,
        );

        self.layout = Layout {
            panel: [x0, y0, width, height],
            list_top: content_top,
            list_bottom,
            right_x,
            feedback_top,
        };
        let max = self.max_scroll();
        self.list_scroll = self.list_scroll.min(max);
    }

    fn visible_rows(&self) -> usize {
        (((self.layout.list_bottom - self.layout.list_top) / ROW) as usize).max(1)
    }

    fn max_scroll(&self) -> usize {
        with(|s| s.state.encounter_ids.len()).saturating_sub(self.visible_rows())
    }

    fn row_at(&self, mouse: [f32; 2]) -> Option<usize> {
        let x = self.layout.panel[0] + PAD;
        let l = self.layout;
        if mouse[0] < x
            || mouse[0] >= x + LIST_WIDTH
            || mouse[1] < l.list_top
            || mouse[1] >= l.list_bottom
        {
            return None;
        }
        let row = ((mouse[1] - l.list_top) / ROW) as usize;
        let index = row + self.list_scroll;
        (row < self.visible_rows() && index < with(|s| s.state.encounter_ids.len()))
            .then_some(index)
    }

    fn pressed(&mut self, id: WidgetId) {
        let ids = &self.ids;
        let (dm, veiled, frozen) = with(|s| (s.state.dm, s.state.veiled, s.state.frozen.0));
        let on_off = |on: bool| vec![if on { "off" } else { "on" }.to_owned()];
        if id == ids.dm {
            self.act("dm", on_off(dm));
        } else if id == ids.veil {
            self.act("veil", on_off(veiled));
        } else if id == ids.freeze {
            self.act("freeze", on_off(frozen > 0));
        } else if id == ids.spawn {
            if let Some((sel, frozen)) =
                with(|s| s.selected.clone().map(|sel| (sel, s.spawn_frozen)))
            {
                let mut args = vec![sel];
                if frozen {
                    args.push("frozen".into());
                }
                self.act("spawn", args);
            }
        } else if id == ids.clear {
            self.act("clear", Vec::new());
        } else if id == ids.frozen {
            with(|s| s.spawn_frozen = !s.spawn_frozen);
        } else if id == ids.check {
            with(|s| {
                let all = checks();
                let i = all
                    .iter()
                    .position(|c| *c == s.check)
                    .map_or(0, |i| (i + 1) % all.len());
                s.check = all[i].clone();
            });
        } else if id == ids.mode {
            with(|s| s.mode = s.mode.next());
        } else if id == ids.secret {
            with(|s| s.secret = !s.secret);
        } else if id == ids.call {
            self.call_roll();
        } else if id == ids.narrate {
            self.narrate();
        }
    }

    fn call_roll(&mut self) {
        let args = with(|s| {
            let mut args = vec![
                s.check.clone(),
                if s.dc.is_empty() {
                    "10".into()
                } else {
                    s.dc.clone()
                },
            ];
            if let Some(o) = s.mode.option() {
                args.push(o.into());
            }
            if s.secret {
                args.push("secret".into());
            }
            args
        });
        self.act("roll", args);
    }

    fn narrate(&mut self) {
        let text = with(|s| s.narration.trim().to_owned());
        if text.is_empty() {
            return;
        }
        self.act("narrate", vec![text]);
        with(|s| s.narration.clear());
        if let Some(f) = self.widgets.text_field_mut(self.ids.narrate_field) {
            f.set_value("");
        }
    }

    fn changed(&mut self, id: WidgetId) {
        if id == self.ids.dc
            && let Some(f) = self.widgets.text_field_mut(self.ids.dc)
        {
            // Two digits at most.
            let digits: String = f
                .value()
                .chars()
                .filter(char::is_ascii_digit)
                .take(2)
                .collect();
            if digits != f.value() {
                f.set_value(&digits);
            }
            with(|s| s.dc = digits);
        } else if id == self.ids.narrate_field
            && let Some(f) = self.widgets.text_field(self.ids.narrate_field)
        {
            let text = f.value().to_owned();
            with(|s| s.narration = text);
        }
    }

    fn outcome(&mut self, outcome: Outcome) -> bool {
        match outcome {
            Outcome::Pressed(id) => self.pressed(id),
            Outcome::Changed(id) => self.changed(id),
            // Enter in the narrate box narrates.
            Outcome::Submitted(id) if id == self.ids.narrate_field => self.narrate(),
            _ => {}
        }
        outcome.handled()
    }
}

impl ModScreen for DmPanelScreen {
    fn id(&self) -> &'static str {
        ID
    }

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        if with(|s| std::mem::take(&mut s.fresh)) {
            self.waiting = false;
        }
        self.lay_out(draw.size());
        let l = self.layout;
        let [x, y, w, h] = l.panel;
        draw.fill(l.panel, BACKGROUND);
        ui::frame(draw, l.panel, BORDER);
        ui::text(
            draw,
            &tr("dm_panel.dndclasses.title", vec![]),
            [x + PAD, y + PAD],
            GOLD,
            true,
        );
        let (state, selected) = with(|s| (s.state.clone(), s.selected.clone()));
        let status = tr(
            "dm_panel.dndclasses.status",
            vec![
                lit(state.live.len().to_string()),
                lit(state.frozen.0.to_string()),
            ],
        );
        ui::text(
            draw,
            &status,
            [x + w - PAD - ui::width(host, &status) as f32, y + PAD],
            0xFFA0_A0A0,
            true,
        );

        let header_y = l.list_top - LINE - 2.0;
        let left_x = x + PAD;
        draw.fill([left_x, header_y - 4.0, w - 2.0 * PAD, 1.0], DIVIDER);
        ui::text(
            draw,
            &tr("dm_panel.dndclasses.encounters", vec![]),
            [left_x, header_y],
            GOLD,
            true,
        );
        ui::text(
            draw,
            &tr("dm_panel.dndclasses.roll_call", vec![]),
            [l.right_x, header_y],
            GOLD,
            true,
        );
        draw.fill(
            [
                l.right_x - PAD,
                header_y - 3.0,
                1.0,
                l.feedback_top - 4.0 - (header_y - 3.0),
            ],
            DIVIDER,
        );

        // Encounter rows
        if state.encounter_ids.is_empty() {
            ui::text(
                draw,
                &tr("dm_panel.dndclasses.no_encounters", vec![]),
                [left_x, l.list_top],
                0xFF80_8080,
                true,
            );
        }
        let hovered = self.row_at(mouse);
        let rows = self.visible_rows();
        for i in 0..rows {
            let index = i + self.list_scroll;
            let Some(id) = state.encounter_ids.get(index) else {
                break;
            };
            let row_y = l.list_top + i as f32 * ROW;
            if selected.as_ref() == Some(id) {
                draw.fill([left_x, row_y, LIST_WIDTH, ROW], SELECTED);
            } else if hovered == Some(index) {
                draw.fill([left_x, row_y, LIST_WIDTH, ROW], HOVER);
            }
            let size = lit(state
                .encounter_sizes
                .get(index)
                .cloned()
                .unwrap_or_default());
            let size_w = ui::width(host, &size) as f32;
            let name = ui::fit(
                host,
                &lit(state
                    .encounter_names
                    .get(index)
                    .cloned()
                    .unwrap_or_default()),
                (LIST_WIDTH - size_w - 8.0) as i32,
            );
            let color = difficulty_color(
                state
                    .encounter_difficulties
                    .get(index)
                    .map_or("", String::as_str),
            );
            ui::text(draw, &name, [left_x + 2.0, row_y + 1.0], color, true);
            ui::text(
                draw,
                &size,
                [left_x + LIST_WIDTH - 2.0 - size_w, row_y + 1.0],
                0xFF90_9090,
                true,
            );
        }
        if self.max_scroll() > 0 {
            let total = state.encounter_ids.len();
            let more = lit(format!(
                "{}-{}/{total}",
                self.list_scroll + 1,
                total.min(self.list_scroll + rows)
            ));
            ui::text(
                draw,
                &more,
                [
                    left_x + LIST_WIDTH - ui::width(host, &more) as f32,
                    header_y,
                ],
                0xFF80_8080,
                true,
            );
        }

        // DC label and the Narrate header
        let dc_y = self
            .widgets
            .text_field(self.ids.dc)
            .map_or(0.0, |f| f.rect[1]);
        ui::text(draw, &lit("DC"), [l.right_x, dc_y + 3.0], 0xFFE0_E0E0, true);
        let narrate_y = self
            .widgets
            .text_field(self.ids.narrate_field)
            .map_or(0.0, |f| f.rect[1]);
        ui::text(
            draw,
            &tr("dm_panel.dndclasses.narrate", vec![]),
            [l.right_x, narrate_y - LINE - 2.0],
            GOLD,
            true,
        );
        // The narrate box's placeholder.
        let empty = self
            .widgets
            .text_field(self.ids.narrate_field)
            .is_some_and(|f| f.value().is_empty());
        if let Some(f) = self.widgets.text_field_mut(self.ids.narrate_field) {
            f.suggestion = empty.then(|| {
                host.text_string(&tr("dm_panel.dndclasses.narrate_hint", vec![]))
                    .unwrap_or_default()
            });
        }

        // Feedback from the last action
        draw.fill([left_x, l.feedback_top - 3.0, w - 2.0 * PAD, 1.0], DIVIDER);
        if self.waiting {
            ui::text(
                draw,
                &lit("..."),
                [left_x, l.feedback_top],
                0xFF80_8080,
                true,
            );
        } else {
            let skip = state.feedback.len().saturating_sub(2);
            for (i, line) in state.feedback.iter().skip(skip).enumerate() {
                let text = ui::fit(host, &lit(line.clone()), (w - 2.0 * PAD) as i32);
                ui::text(
                    draw,
                    &text,
                    [left_x, l.feedback_top + i as f32 * LINE],
                    0xFFE0_E0E0,
                    true,
                );
            }
        }
        let _ = h;
        let _ = self.widgets.draw(draw, host, mouse);
    }

    fn mouse_pressed(
        &mut self,
        host: &dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        modifiers: u32,
    ) -> bool {
        if button == 0
            && let Some(row) = self.row_at(mouse)
        {
            let id = with(|s| s.state.encounter_ids.get(row).cloned());
            with(|s| s.selected = id);
            return true;
        }
        let outcome = self.widgets.mouse_pressed(host, mouse, button, modifiers);
        self.outcome(outcome)
    }

    fn mouse_released(&mut self, _host: &dyn ClientHost, _mouse: [f32; 2], button: i32) -> bool {
        self.widgets.mouse_released(button).handled()
    }

    fn mouse_scrolled(
        &mut self,
        _host: &dyn ClientHost,
        mouse: [f32; 2],
        scroll: [f64; 2],
    ) -> bool {
        if mouse[0] < self.layout.panel[0] + PAD + LIST_WIDTH {
            let max = self.max_scroll();
            self.list_scroll = if scroll[1] > 0.0 {
                self.list_scroll.saturating_sub(1)
            } else {
                (self.list_scroll + 1).min(max)
            };
            return true;
        }
        false
    }

    fn key_pressed(&mut self, host: &dyn ClientHost, key: &str, modifiers: u32) -> bool {
        let outcome = self.widgets.key_pressed(host, key, modifiers);
        self.outcome(outcome)
    }

    fn char_typed(&mut self, host: &dyn ClientHost, c: char) -> bool {
        let outcome = self.widgets.char_typed(host, c);
        self.outcome(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_start_flat_then_saves_then_skills() {
        let all = checks();
        assert_eq!(all[0], "flat");
        assert!(all.len() > 7);
        assert!(
            all.iter()
                .all(|c| super::super::rollcall::Check::parse(c).is_some())
        );
    }

    #[test]
    fn modes_cycle() {
        assert!(Mode::Disadvantage.next() == Mode::Normal);
        assert_eq!(Mode::Advantage.option(), Some("advantage"));
    }
}
