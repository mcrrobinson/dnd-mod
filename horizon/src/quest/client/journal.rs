//! The Journal (key J, Java `QuestJournalScreen`): a Quests tab (quests grouped by chain, active first and
//! finished greyed, with the selected quest's stage, objectives, party and rewards, and Track / Abandon
//! buttons) and a Factions tab (a bar from -1000 to 1000 per faction with the tier boundaries ticked). Reads
//! the client view and rebuilds when a sync arrives while it's open. Track and Abandon run
//! `/quest track|abandon`, so the server checks them like the commands.

use std::sync::{Arc, Mutex};

use mod_api::{ClientHost, DrawContext, Text};

use super::{ClientView, tracker, ui};
use crate::client::screens::{self, ModScreen};
use crate::faction::ReputationTier;
use crate::faction::reputation::FactionView;
use crate::quest::model::{MAX_ACTIVE, role_name};
use crate::quest::sync::{ActiveView, FinishedView};
use crate::quest::util::{Color, TextExt, lit, tr, tr_or};

pub const ID: &str = "quest_journal";

const PANEL_MAX_WIDTH: f32 = 400.0;
const PANEL_MAX_HEIGHT: f32 = 250.0;
const PAD: f32 = 8.0;
const LINE: f32 = 10.0;
const TAB_HEIGHT: f32 = 16.0;
const TAB_WIDTH: f32 = 70.0;
const LIST_WIDTH: f32 = 130.0;
const ENTRY_HEIGHT: f32 = 12.0;
const FACTION_ROW: f32 = 28.0;
const BUTTON_WIDTH: f32 = 70.0;
const BUTTON_HEIGHT: f32 = 20.0;
const BACKGROUND: u32 = 0xE014_1018;
const BORDER: u32 = 0xFFB0_8A3E;
const DIVIDER: u32 = 0x60B0_8A3E;
const SELECTED: u32 = 0x50B0_8A3E;
const HOVER: u32 = 0x30FF_FFFF;
const HINT: u32 = 0xFF88_8888;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Quests,
    Factions,
}

/// Last tab and selection (quest id, finished), kept between openings.
type Remembered = (Option<Tab>, Option<(String, bool)>);
static LAST: Mutex<Remembered> = Mutex::new((None, None));

/// The J key: opens the Journal, or closes it if it's open.
pub fn toggle(host: &mut dyn ClientHost) {
    if screens::is_open(ID) {
        screens::close();
    } else if host.local_player().is_some() && host.mod_screen().is_none() {
        screens::open_now(host, Box::new(JournalScreen::new()));
    }
}

#[derive(Clone)]
enum Entry {
    Active(Box<ActiveView>),
    Finished(Box<FinishedView>),
}

impl Entry {
    fn quest(&self) -> &str {
        match self {
            Entry::Active(a) => &a.quest,
            Entry::Finished(f) => &f.quest,
        }
    }

    fn finished(&self) -> bool {
        matches!(self, Entry::Finished(_))
    }

    fn title(&self) -> &Text {
        match self {
            Entry::Active(a) => &a.title,
            Entry::Finished(f) => &f.title,
        }
    }
}

enum Row {
    Header(Box<Text>),
    Quest(usize),
}

/// Where things were drawn last frame, for the mouse.
#[derive(Clone, Copy, Default)]
struct Layout {
    panel: [f32; 4],
    content_top: f32,
}

impl Layout {
    fn tab_rect(&self, i: usize) -> [f32; 4] {
        [self.panel[0] + PAD + i as f32 * (TAB_WIDTH + 4.0), self.panel[1] + PAD + LINE + 4.0, TAB_WIDTH, TAB_HEIGHT]
    }

    fn bottom(&self) -> f32 {
        self.panel[1] + self.panel[3] - PAD
    }

    fn list_height(&self) -> f32 {
        self.bottom() - self.content_top
    }

    fn visible_rows(&self) -> usize {
        (self.list_height() / ENTRY_HEIGHT).max(0.0) as usize
    }

    fn detail_x(&self) -> f32 {
        self.panel[0] + PAD + LIST_WIDTH + PAD
    }

    fn detail_width(&self) -> f32 {
        self.panel[0] + self.panel[2] - PAD - self.detail_x()
    }

    fn button_rect(&self, right: bool) -> [f32; 4] {
        let x = if right { self.detail_x() + self.detail_width() - BUTTON_WIDTH } else { self.detail_x() };
        [x, self.bottom() - BUTTON_HEIGHT, BUTTON_WIDTH, BUTTON_HEIGHT]
    }

    fn entry_rect(&self, visible_row: usize) -> [f32; 4] {
        [self.panel[0] + PAD, self.content_top + visible_row as f32 * ENTRY_HEIGHT, LIST_WIDTH, ENTRY_HEIGHT]
    }
}

pub struct JournalScreen {
    tab: Tab,
    built: ClientView,
    entries: Vec<Entry>,
    rows: Vec<Row>,
    selected: Option<usize>,
    list_scroll: usize,
    detail_scroll: usize,
    faction_scroll: usize,
    /// The quest asked about in the Abandon confirmation.
    confirm: Option<ActiveView>,
    layout: Layout,
}

impl JournalScreen {
    pub fn new() -> Self {
        let tab = LAST.lock().unwrap_or_else(|e| e.into_inner()).0.unwrap_or(Tab::Quests);
        let mut s = Self {
            tab,
            built: ClientView::default(),
            entries: Vec::new(),
            rows: Vec::new(),
            selected: None,
            list_scroll: 0,
            detail_scroll: 0,
            faction_scroll: 0,
            confirm: None,
            layout: Layout::default(),
        };
        s.rebuild(super::view());
        s
    }

    fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        LAST.lock().unwrap_or_else(|e| e.into_inner()).0 = Some(tab);
    }

    /// Groups quests by chain (chains with active quests first, in the order the server sent them) and keeps
    /// the selection, else selects the tracked quest, else the first.
    fn rebuild(&mut self, view: ClientView) {
        let mut chains: Vec<(String, Vec<Entry>)> = Vec::new();
        let mut push = |chain: &str, e: Entry| match chains.iter_mut().find(|(c, _)| c == chain) {
            Some((_, list)) => list.push(e),
            None => chains.push((chain.to_owned(), vec![e])),
        };
        for a in &view.quests.active {
            push(&a.chain, Entry::Active(Box::new(a.clone())));
        }
        for f in &view.quests.finished {
            push(&f.chain, Entry::Finished(Box::new(f.clone())));
        }
        self.entries.clear();
        self.rows.clear();
        for (chain, list) in chains {
            self.rows.push(Row::Header(Box::new(chain_title(&chain))));
            for e in list {
                self.rows.push(Row::Quest(self.entries.len()));
                self.entries.push(e);
            }
        }
        let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).1.clone();
        let selected = last
            .and_then(|(q, fin)| self.entries.iter().position(|e| e.quest() == q && e.finished() == fin))
            .or_else(|| self.entries.iter().position(|e| matches!(e, Entry::Active(a) if a.tracked)))
            .or(if self.entries.is_empty() { None } else { Some(0) });
        if selected != self.selected {
            self.detail_scroll = 0;
        }
        self.selected = selected;
        self.built = view;
    }

    fn select(&mut self, index: usize) {
        self.selected = Some(index);
        self.detail_scroll = 0;
        if let Some(e) = self.entries.get(index) {
            LAST.lock().unwrap_or_else(|e| e.into_inner()).1 = Some((e.quest().to_owned(), e.finished()));
        }
    }

    fn selected_active(&self) -> Option<&ActiveView> {
        match self.selected.and_then(|i| self.entries.get(i)) {
            Some(Entry::Active(a)) => Some(a),
            _ => None,
        }
    }

    fn clamp_list_scroll(&mut self) {
        let max = self.rows.len().saturating_sub(self.layout.visible_rows());
        self.list_scroll = self.list_scroll.min(max);
    }

    // ---- Detail ----

    fn detail_lines(&self, host: &dyn ClientHost, width: i32) -> Vec<Text> {
        let mut out = Vec::new();
        let mut add = |t: Text| out.extend(ui::wrap(host, &t, width));
        match self.selected.and_then(|i| self.entries.get(i)) {
            Some(Entry::Active(q)) => {
                add(q.title.clone().color(Color::Gold).bold());
                if !q.giver.is_empty() {
                    add(tr("quest.dndclasses.info.giver", vec![role_name(&q.giver)]).color(Color::Gray));
                }
                if !q.description.plain().is_empty() {
                    add(q.description.clone().color(Color::Gray).italic());
                }
                add(lit(""));
                add(tr(
                    "quest.dndclasses.info.stage",
                    vec![lit((q.stage + 1).to_string()), lit(q.stages.to_string()), q.stage_title.clone()],
                )
                .color(Color::Yellow));
                if !q.stage_text.plain().is_empty() {
                    add(q.stage_text.clone().color(Color::White));
                }
                for o in &q.objectives {
                    add(tracker::objective_line(o, true).color(if tracker::done(o) { Color::Green } else { Color::White }));
                }
                add(lit(""));
                let mut party = tr("quest.dndclasses.info.participants", vec![]).color(Color::Aqua);
                for (i, (name, leader)) in q.participants.iter().enumerate() {
                    let sep = if i == 0 { " " } else { ", " };
                    party = party.append(lit(format!("{sep}{}{name}", if *leader { "★" } else { "" })).color(Color::White));
                }
                add(party);
                if !q.rewards.plain().is_empty() {
                    add(tr("quest.dndclasses.info.rewards", vec![])
                        .color(Color::Gold)
                        .append(lit(" "))
                        .append(q.rewards.clone().color(Color::White)));
                }
            }
            Some(Entry::Finished(f)) => {
                add(f.title.clone().color(Color::Gray).bold());
                add(tr("journal.dndclasses.finished", vec![]).color(Color::Green));
                if f.reward_waiting {
                    add(lit(""));
                    add(tr("journal.dndclasses.reward_waiting", vec![]).color(Color::Yellow));
                }
            }
            None => {}
        }
        out
    }

    // ---- Rendering ----

    fn render_quests(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        let l = self.layout;
        let [px, py, pw, _] = l.panel;
        let active = tr("journal.dndclasses.active", vec![lit(format!("{}/{MAX_ACTIVE}", self.built.quests.active.len()))]);
        let w = ui::width(host, &active) as f32;
        ui::text(draw, &active, [px + pw - PAD - w, py + PAD], 0xFFAA_AAAA, false);
        if self.entries.is_empty() {
            let mut y = l.content_top + 4.0;
            for line in ui::wrap(host, &tr("journal.dndclasses.no_quests", vec![]), (pw - 2.0 * PAD) as i32) {
                ui::text(draw, &line, [px + PAD, y], 0xFFAA_AAAA, false);
                y += LINE;
            }
            return;
        }
        let divider_x = px + PAD + LIST_WIDTH + PAD / 2.0;
        draw.fill([divider_x, l.content_top, 1.0, l.bottom() - l.content_top], DIVIDER);
        self.clamp_list_scroll();
        let visible = l.visible_rows();
        for (row_index, row) in self.rows.iter().enumerate().skip(self.list_scroll).take(visible) {
            let rect = l.entry_rect(row_index - self.list_scroll);
            match row {
                Row::Header(title) => {
                    let t = ui::fit(host, &(**title).clone().color(Color::Gold), LIST_WIDTH as i32);
                    ui::text(draw, &t, [rect[0], rect[1] + 2.0], 0xFFFF_FFFF, true);
                }
                Row::Quest(i) => {
                    let e = &self.entries[*i];
                    if self.selected == Some(*i) {
                        draw.fill(rect, SELECTED);
                    } else if ui::contains(rect, mouse) {
                        draw.fill(rect, HOVER);
                    }
                    let (prefix, color) = match e {
                        Entry::Active(a) => (if a.tracked { "» " } else { "  " }, 0xFFFF_FFFF),
                        Entry::Finished(f) if f.reward_waiting => ("! ", 0xFFFF_FF55),
                        Entry::Finished(_) => ("✔ ", 0xFF80_8080),
                    };
                    let label = ui::fit(host, &lit(prefix).append(e.title().clone()), (LIST_WIDTH - 6.0) as i32);
                    ui::text(draw, &label, [rect[0] + 4.0, rect[1] + 2.0], color, true);
                }
            }
        }
        if self.list_scroll > 0 {
            ui::text(draw, &lit("▲"), [divider_x - 8.0, l.content_top], HINT, false);
        }
        if self.rows.len() - self.list_scroll > visible {
            ui::text(draw, &lit("▼"), [divider_x - 8.0, l.bottom() - 8.0], HINT, false);
        }

        let x = l.detail_x();
        let has_buttons = self.selected_active().is_some();
        let bottom = l.bottom() - if has_buttons { 24.0 } else { 0.0 };
        let lines_fit = ((bottom - l.content_top) / LINE).max(0.0) as usize;
        let detail = self.detail_lines(host, l.detail_width() as i32);
        self.detail_scroll = self.detail_scroll.min(detail.len().saturating_sub(lines_fit));
        for (i, line) in detail.iter().skip(self.detail_scroll).take(lines_fit).enumerate() {
            ui::text(draw, line, [x, l.content_top + i as f32 * LINE], 0xFFFF_FFFF, true);
        }
        if detail.len() - self.detail_scroll > lines_fit {
            ui::text(draw, &lit("▼"), [px + pw - PAD - 6.0, bottom - 8.0], HINT, false);
        }
        if let Some(q) = self.selected_active() {
            let track = tr(if q.tracked { "journal.dndclasses.tracked" } else { "journal.dndclasses.track" }, vec![]);
            ui::button(host, draw, l.button_rect(false), &track, !q.tracked, mouse);
            ui::button(host, draw, l.button_rect(true), &tr("journal.dndclasses.abandon", vec![]), true, mouse);
        }
    }

    fn render_factions(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext) {
        let l = self.layout;
        let factions: Arc<Vec<FactionView>> = self.built.factions.clone();
        let left = l.panel[0] + PAD;
        let right = l.panel[0] + l.panel[2] - PAD;
        if factions.is_empty() {
            ui::text(draw, &tr("journal.dndclasses.no_factions", vec![]), [left, l.content_top + 4.0], 0xFFAA_AAAA, false);
            return;
        }
        let visible = ((l.bottom() - l.content_top) / FACTION_ROW).max(0.0) as usize;
        self.faction_scroll = self.faction_scroll.min(factions.len().saturating_sub(visible));
        for (i, f) in factions.iter().skip(self.faction_scroll).take(visible).enumerate() {
            let y = l.content_top + i as f32 * FACTION_ROW;
            let tier = ReputationTier::of(f.value);
            draw.fill([left, y + 1.0, 7.0, 7.0], 0xFF00_0000 | f.color);
            ui::text(draw, &tr(f.name.clone(), vec![]), [left + 11.0, y], 0xFFFF_FFFF, true);
            let standing = tier.display_name().append(lit(format!(" {}", signed(f.value))).color(Color::Gray));
            let w = ui::width(host, &standing) as f32;
            ui::text(draw, &standing, [right - w, y], 0xFFFF_FFFF, true);
            draw_bar(draw, left, right, y + 12.0, f.value, tier);
        }
        if self.faction_scroll + visible < factions.len() {
            ui::text(draw, &lit("▼"), [right - 6.0, l.bottom() - 8.0], HINT, false);
        }
    }

    fn render_confirm(&self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2], quest: &ActiveView) {
        let [sw, sh] = draw.size();
        draw.fill([0.0, 0.0, sw, sh], 0xC010_1010);
        let title = tr("journal.dndclasses.abandon.title", vec![quest.title.clone()]);
        let body = tr(if quest.participants.len() > 1 { "journal.dndclasses.abandon.party" } else { "journal.dndclasses.abandon.solo" }, vec![]);
        let mut y = sh / 2.0 - 40.0;
        for line in ui::wrap(host, &title, (sw - 40.0) as i32) {
            let w = ui::width(host, &line) as f32;
            ui::text(draw, &line, [(sw - w) / 2.0, y], 0xFFFF_FFFF, true);
            y += LINE + 2.0;
        }
        y += 6.0;
        for line in ui::wrap(host, &body, (sw - 40.0) as i32) {
            let w = ui::width(host, &line) as f32;
            ui::text(draw, &line, [(sw - w) / 2.0, y], 0xFFFF_FFFF, true);
            y += LINE;
        }
        let (yes, no) = confirm_buttons(sw, sh);
        ui::button(host, draw, yes, &tr("journal.dndclasses.abandon", vec![]), true, mouse);
        ui::button(host, draw, no, &tr("gui.cancel", vec![]), true, mouse);
    }
}

impl Default for JournalScreen {
    fn default() -> Self {
        Self::new()
    }
}

/// The Abandon / Cancel buttons of the confirmation (vanilla `ConfirmScreen` places them under the text).
fn confirm_buttons(sw: f32, sh: f32) -> ([f32; 4], [f32; 4]) {
    let y = sh / 6.0 * 4.0;
    ([sw / 2.0 - 155.0, y, 150.0, 20.0], [sw / 2.0 + 5.0, y, 150.0, 20.0])
}

/// A bar from -1000 to 1000: dark track, filled from 0 to the value in the tier's colour, ticks between tiers.
fn draw_bar(draw: &mut dyn DrawContext, left: f32, right: f32, y: f32, value: i32, tier: ReputationTier) {
    let height = 6.0;
    draw.fill([left - 1.0, y - 1.0, right - left + 2.0, height + 2.0], 0xFF00_0000);
    draw.fill([left, y, right - left, height], 0xFF2A_2A2A);
    let zero = bar_x(left, right, 0);
    let at = bar_x(left, right, value);
    let fill = 0xFF00_0000 | tier.color().rgb();
    if at >= zero {
        draw.fill([zero, y, (at - zero).max(1.0), height], fill);
    } else {
        draw.fill([at, y, zero - at, height], fill);
    }
    // Tier boundaries (where Unfriendly, Neutral, Friendly, Honored and Exalted begin).
    for t in ReputationTier::ALL.iter().skip(1) {
        let tick = bar_x(left, right, ReputationTier::min(*t));
        draw.fill([tick, y - 2.0, 1.0, height + 4.0], 0xFFD0_D0D0);
    }
    // The player's mark.
    draw.fill([at - 1.0, y - 3.0, 2.0, height + 6.0], 0xFFFF_FFFF);
}

pub fn bar_x(left: f32, right: f32, value: i32) -> f32 {
    let clamped = value.clamp(-1000, 1000) as f32;
    left + ((right - 1.0 - left) * (clamped + 1000.0) / 2000.0).round()
}

fn signed(value: i32) -> String {
    if value > 0 { format!("+{value}") } else { value.to_string() }
}

/// "The Goblin Menace" from `quest.dndclasses.goblin_menace.title`, else the path in words.
pub fn chain_title(chain: &str) -> Text {
    let (ns, path) = chain.split_once(':').unwrap_or(("minecraft", chain));
    let last = path.rsplit('/').next().unwrap_or(path).replace('_', " ");
    let mut words = if last.is_empty() { path.to_owned() } else { last };
    if let Some(first) = words.get(0..1) {
        words = first.to_uppercase() + &words[1..];
    }
    tr_or(format!("quest.{ns}.{}.title", path.replace('/', ".")), words, vec![])
}

/// Runs `/command` as the player (Java `sendCommand`).
fn run(command: String) {
    log::info!("[Journal] /{command}");
    crate::client::outbox::queue(move |host| {
        let _ = host.send_chat(&format!("/{command}"));
    });
}

impl ModScreen for JournalScreen {
    fn id(&self) -> &'static str {
        ID
    }

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        let view = super::view();
        if !Arc::ptr_eq(&view.quests, &self.built.quests) || !Arc::ptr_eq(&view.factions, &self.built.factions) {
            self.rebuild(view);
        }
        let [sw, sh] = draw.size();
        let w = PANEL_MAX_WIDTH.min(sw - 16.0);
        let h = PANEL_MAX_HEIGHT.min(sh - 16.0);
        let panel = [((sw - w) / 2.0).floor(), ((sh - h) / 2.0).floor(), w, h];
        self.layout = Layout { panel, content_top: panel[1] + PAD + LINE + 4.0 + TAB_HEIGHT + 4.0 };
        let l = self.layout;
        draw.fill([0.0, 0.0, sw, sh], 0x8010_1010);
        draw.fill(panel, BACKGROUND);
        ui::frame(draw, panel, BORDER);
        ui::text(draw, &tr("journal.dndclasses.title", vec![]).color(Color::Gold).bold(), [panel[0] + PAD, panel[1] + PAD], 0xFFFF_FFFF, true);
        let tabs = [("journal.dndclasses.tab.quests", Tab::Quests), ("journal.dndclasses.tab.factions", Tab::Factions)];
        for (i, (key, tab)) in tabs.iter().enumerate() {
            ui::button(host, draw, l.tab_rect(i), &tr(*key, vec![]), self.tab != *tab, mouse);
        }
        draw.fill([panel[0] + PAD, l.content_top - 3.0, panel[2] - 2.0 * PAD, 1.0], DIVIDER);
        // The confirmation takes the mouse: nothing under it highlights.
        let under = if self.confirm.is_some() { [-1.0, -1.0] } else { mouse };
        match self.tab {
            Tab::Quests => self.render_quests(host, draw, under),
            Tab::Factions => self.render_factions(host, draw),
        }
        if let Some(q) = &self.confirm {
            self.render_confirm(host, draw, mouse, q);
        }
    }

    fn mouse_pressed(&mut self, _host: &dyn ClientHost, mouse: [f32; 2], button: i32, _modifiers: u32) -> bool {
        if button != 0 {
            return false;
        }
        let l = self.layout;
        if let Some(q) = self.confirm.take() {
            let size = [l.panel[0] * 2.0 + l.panel[2], l.panel[1] * 2.0 + l.panel[3]];
            let (yes, no) = confirm_buttons(size[0], size[1]);
            if ui::contains(yes, mouse) {
                run(format!("quest abandon {}", q.quest));
            } else if !ui::contains(no, mouse) {
                self.confirm = Some(q);
            }
            return true;
        }
        for (i, tab) in [Tab::Quests, Tab::Factions].into_iter().enumerate() {
            if self.tab != tab && ui::contains(l.tab_rect(i), mouse) {
                self.set_tab(tab);
                return true;
            }
        }
        if self.tab != Tab::Quests {
            return false;
        }
        for visible_row in 0..l.visible_rows() {
            if let Some(Row::Quest(i)) = self.rows.get(self.list_scroll + visible_row)
                && ui::contains(l.entry_rect(visible_row), mouse)
            {
                let i = *i;
                self.select(i);
                return true;
            }
        }
        if let Some(q) = self.selected_active().cloned() {
            if !q.tracked && ui::contains(l.button_rect(false), mouse) {
                run(format!("quest track {}", q.quest));
                return true;
            }
            if ui::contains(l.button_rect(true), mouse) {
                self.confirm = Some(q);
                return true;
            }
        }
        false
    }

    fn mouse_scrolled(&mut self, _host: &dyn ClientHost, mouse: [f32; 2], scroll: [f64; 2]) -> bool {
        if self.confirm.is_some() || scroll[1] == 0.0 {
            return true;
        }
        let down = scroll[1] < 0.0;
        let step = |v: usize| if down { v + 1 } else { v.saturating_sub(1) };
        if self.tab == Tab::Factions {
            self.faction_scroll = step(self.faction_scroll);
        } else if mouse[0] < self.layout.detail_x() - PAD / 2.0 {
            self.list_scroll = step(self.list_scroll);
            self.clamp_list_scroll();
        } else {
            self.detail_scroll = step(self.detail_scroll);
        }
        true
    }

    fn key_pressed(&mut self, _host: &dyn ClientHost, key: &str, _modifiers: u32) -> bool {
        if self.confirm.is_some() {
            if key == "key.keyboard.escape" {
                self.confirm = None;
            }
            return true;
        }
        // TODO(horizon-api): no read of a key mapping's bound key, so J closes it at its default only.
        if key == "key.keyboard.j" {
            screens::close();
            return true;
        }
        if key == "key.keyboard.tab" {
            self.set_tab(if self.tab == Tab::Quests { Tab::Factions } else { Tab::Quests });
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_titles_fall_back_to_words() {
        let t = chain_title("dndclasses:goblin_menace");
        assert_eq!(t.plain(), "Goblin menace");
        let t = chain_title("dndclasses:side/lost_cat");
        assert_eq!(t.plain(), "Lost cat");
    }

    #[test]
    fn bar_spans_the_range() {
        assert_eq!(bar_x(0.0, 201.0, -1000), 0.0);
        assert_eq!(bar_x(0.0, 201.0, 0), 100.0);
        assert_eq!(bar_x(0.0, 201.0, 1000), 200.0);
        assert_eq!(bar_x(0.0, 201.0, 5000), 200.0);
    }
}
