//! The client side of a talk (Java `DialogueScreen`): the speaker's name, what they say and the player's
//! replies, in a panel along the bottom of the screen so the world and the d20 HUD stay visible. Click a reply
//! or press its number; the choice goes back as `dialogue_choose` (the option index) and the server answers
//! with the next page or `dialogue_close`. Closing the panel sends -1.

use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::{ClientHost, DrawContext, Text, VarInt};

use super::net::{self, DialogueChoose, DialogueOpen};
use crate::client::screens::{self, ModScreen};
use crate::quest::client::ui;
use crate::quest::util::{Color, TextExt, lit};

pub const ID: &str = "dialogue";

const PANEL_MAX_WIDTH: f32 = 360.0;
const PAD: f32 = 8.0;
const LINE: f32 = 10.0;
const BACKGROUND: u32 = 0xE014_1018;
const BORDER: u32 = 0xFFB0_8A3E;
const OPTION_HOVER: u32 = 0x60B0_8A3E;
const SPEECH: u32 = 0xFFE8_E0D0;

/// True while a new page replaces the open one, so the old page's close doesn't end the talk.
static REPLACING: AtomicBool = AtomicBool::new(false);
/// True from the server's `dialogue_close` until the panel has closed.
static SERVER_CLOSED: AtomicBool = AtomicBool::new(false);

pub fn opened(host: &mut dyn ClientHost, page: &DialogueOpen) {
    let screen = DialogueScreen {
        speaker: net::text_in(&page.speaker),
        lines: page.lines.iter().map(|l| net::text_in(l)).collect(),
        options: page.options.iter().map(|o| net::text_in(o)).collect(),
        waiting: false,
        option_rects: Vec::new(),
    };
    log::info!(
        "[Dialogue] client page from {}: {:?} options {:?}",
        screen.speaker.plain(),
        screen.lines.iter().map(Text::plain).collect::<Vec<_>>(),
        screen.options.iter().map(Text::plain).collect::<Vec<_>>()
    );
    SERVER_CLOSED.store(false, Ordering::SeqCst);
    REPLACING.store(true, Ordering::SeqCst);
    screens::open_now(host, Box::new(screen));
    REPLACING.store(false, Ordering::SeqCst);
}

/// The server ended the talk: close the panel without answering.
pub fn closed(_host: &mut dyn ClientHost) {
    if screens::is_open(ID) {
        SERVER_CLOSED.store(true, Ordering::SeqCst);
        screens::close();
    }
}

fn send(index: i32) {
    crate::client::outbox::queue(move |host| {
        if let Some(token) = net::CHOOSE.get() {
            let _ = token.send(host, &DialogueChoose { index: VarInt(index) });
        }
    });
}

struct DialogueScreen {
    speaker: Text,
    lines: Vec<Text>,
    options: Vec<Text>,
    /// Set once a reply is sent, so a double click can't answer the next page by accident.
    waiting: bool,
    /// Where each reply was drawn last frame.
    option_rects: Vec<[f32; 4]>,
}

impl DialogueScreen {
    fn choose(&mut self, index: usize) {
        if self.waiting || index >= self.options.len() {
            return;
        }
        self.waiting = true;
        send(index as i32);
    }
}

impl ModScreen for DialogueScreen {
    fn id(&self) -> &'static str {
        ID
    }

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        let [sw, sh] = draw.size();
        let width = PANEL_MAX_WIDTH.min(sw - 32.0);
        let inner = (width - 2.0 * PAD) as i32;
        let wrapped: Vec<Text> = self.lines.iter().flat_map(|l| ui::wrap(host, l, inner)).collect();
        let options: Vec<Vec<Text>> = self
            .options
            .iter()
            .enumerate()
            .map(|(i, o)| ui::wrap(host, &lit(format!("{}. ", i + 1)).color(Color::Gray).append(o.clone()), inner - 4))
            .collect();
        let options_height: f32 = options.iter().map(|o| o.len() as f32 * LINE + 4.0 + 2.0).sum();
        let height = PAD + LINE + 4.0 + wrapped.len() as f32 * LINE + 6.0 + options_height + PAD - 2.0;
        let x0 = ((sw - width) / 2.0).floor();
        let y0 = (sh - height - 10.0).max(4.0).floor();
        draw.fill([x0, y0, width, height], BACKGROUND);
        ui::frame(draw, [x0, y0, width, height], BORDER);
        ui::text(draw, &self.speaker.clone().color(Color::Gold).bold(), [x0 + PAD, y0 + PAD], 0xFFFF_FFFF, true);
        let mut y = y0 + PAD + LINE + 4.0;
        for line in &wrapped {
            ui::text(draw, line, [x0 + PAD, y], SPEECH, true);
            y += LINE;
        }
        draw.fill([x0 + PAD, y + 2.0, width - 2.0 * PAD, 1.0], 0x60B0_8A3E);
        y += 6.0;
        self.option_rects.clear();
        for lines in &options {
            let rect = [x0 + PAD, y, inner as f32, lines.len() as f32 * LINE + 4.0];
            if ui::contains(rect, mouse) {
                draw.fill(rect, OPTION_HOVER);
            }
            for (i, line) in lines.iter().enumerate() {
                ui::text(draw, line, [rect[0] + 2.0, rect[1] + 2.0 + i as f32 * LINE], 0xFFFF_FFFF, true);
            }
            self.option_rects.push(rect);
            y += rect[3] + 2.0;
        }
        // A check's d20 sits under the crosshair, which the panel may cover: draw it again on top.
        crate::d20::hud::draw(host, crate::d20::hud::MAIN_LAYER, draw);
    }

    fn mouse_pressed(&mut self, _host: &dyn ClientHost, mouse: [f32; 2], button: i32, _modifiers: u32) -> bool {
        if button != 0 {
            return false;
        }
        match self.option_rects.iter().position(|r| ui::contains(*r, mouse)) {
            Some(i) => {
                self.choose(i);
                true
            }
            None => false,
        }
    }

    fn key_pressed(&mut self, _host: &dyn ClientHost, key: &str, _modifiers: u32) -> bool {
        if let Some(n) = key.strip_prefix("key.keyboard.").and_then(|k| k.parse::<usize>().ok())
            && (1..=9).contains(&n)
            && n <= self.options.len()
        {
            self.choose(n - 1);
            return true;
        }
        false
    }

    fn closed(&mut self) {
        // Tell the server the talk is over (it may already know, e.g. after "Goodbye").
        let by_server = SERVER_CLOSED.swap(false, Ordering::SeqCst);
        if !self.waiting && !by_server && !REPLACING.load(Ordering::SeqCst) {
            send(-1);
        }
    }
}
