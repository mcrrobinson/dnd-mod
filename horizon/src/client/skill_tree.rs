//! The skill tree (O) and Attunement Table screen (Java `SkillTreeScreen`): the class tree with
//! subclass banners, and the bestiary for classes with one. At a table (`attuning`) clicks unlock,
//! equip, rank up (right-click) and choose a subclass; elsewhere only unlocking works.
//!
//! The Character and Magic Items tabs belong to other packages: they add themselves with
//! [`add_tab`] (Java `CharacterSheetPanel`, `MagicItemsTab`).

use std::sync::RwLock;

use mod_api::{ClientHost, DrawContext, Identifier, Text};

use super::screens::{self, ModScreen};
use super::{keys, outbox, state};
use crate::systems::class_info;
use crate::systems::payloads::{SkillAction, send_skill_action};
use crate::systems::progression::progress::{LEVEL_XP, MAX_LEVEL, PASSIVE_SLOTS, SUBCLASS_LEVEL};
use crate::systems::progression::{
    ClassProgress, RankUp, SkillNode, Subclass, SubclassLock, name, ranks, tree,
};
use crate::systems::rest::charges;
use crate::systems::specials;

pub const SCREEN_ID: &str = "dndclasses:skill_tree";

const PANEL_WIDTH: f32 = 260.0;
const PANEL_HEIGHT: f32 = 226.0;
const NODE_SIZE: f32 = 22.0;
const COL_SPACING: f32 = 80.0;
const ROW_SPACING: f32 = 32.0;
const PANEL_COLOR: u32 = 0xE010_1018;
const PANEL_BORDER: u32 = 0xFF6B_4FA0;
const GOLD: u32 = 0xFFE0_B040;
const GREEN: u32 = 0xFF50_E070;
const LINE_OFF: u32 = 0xFF40_4048;
const PIP_ON: u32 = 0xFFE0_B040;
const PIP_OFF: u32 = 0xFF50_5058;
const TAB_HEIGHT: f32 = 11.0;
const BESTIARY_TOP: f32 = 52.0;
const BESTIARY_COLUMNS: usize = 2;
const BESTIARY_ROWS: usize = 7;
const CELL_WIDTH: f32 = 118.0;
const CELL_HEIGHT: f32 = 18.0;
const HEADER_WIDTH: f32 = 96.0;
const HEADER_TOP: f32 = 48.0;
const HEADER_HEIGHT: f32 = 32.0;
const PADLOCK: u32 = 0xFFB0_B0B8;

/// Another package's tab (Character, Magic Items). `render` draws inside the panel and returns
/// tooltip lines; `click` handles a press. `at_table_only` tabs show only at a table.
/// Draws an extra tab inside `panel` and returns tooltip lines (`attuning` last).
pub type TabRender =
    fn(&dyn ClientHost, &mut dyn DrawContext, [f32; 4], [f32; 2], bool) -> Vec<Text>;
/// A press on an extra tab: panel, mouse, button, attuning.
pub type TabClick = fn(&dyn ClientHost, [f32; 4], [f32; 2], i32, bool) -> bool;
/// The mouse wheel over an extra tab (positive is up); true when used.
pub type TabScroll = fn(f64) -> bool;

#[derive(Clone, Copy)]
pub struct ExtraTab {
    pub label: &'static str,
    pub at_table_only: bool,
    pub render: TabRender,
    pub click: TabClick,
    pub scroll: Option<TabScroll>,
}

static EXTRA_TABS: RwLock<Vec<ExtraTab>> = RwLock::new(Vec::new());

/// Adds a tab after Skills (Character: `client::character_tab`; TODO(merge): magic — `MagicItemsTab`).
pub fn add_tab(tab: ExtraTab) {
    EXTRA_TABS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(tab);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Tree,
    Extra(usize),
    Bestiary,
}

pub fn register() {
    keys::on_press(keys::SKILL_TREE, |_| {
        screens::open(Box::new(SkillTree::new(false)))
    });
}

/// The server opened an Attunement Table for us.
pub fn open_attunement() {
    screens::open(Box::new(SkillTree::new(true)));
}

pub struct SkillTree {
    attuning: bool,
    tab: Tab,
    bestiary_scroll: usize,
    left: f32,
    top: f32,
    /// A banner clicked once: click again to confirm (Java's `ConfirmScreen`).
    confirming: Option<String>,
}

impl SkillTree {
    pub fn new(attuning: bool) -> Self {
        SkillTree {
            attuning,
            tab: Tab::Tree,
            bestiary_scroll: 0,
            left: 0.0,
            top: 0.0,
            confirming: None,
        }
    }

    /// Opened on the extra tab labelled `label` (back from the feat picker).
    pub fn on_tab(attuning: bool, label: &str) -> Self {
        let mut screen = Self::new(attuning);
        if let Some(i) = EXTRA_TABS
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .position(|t| t.label == label)
        {
            screen.tab = Tab::Extra(i);
        }
        screen
    }

    fn node_pos(&self, node: &SkillNode) -> [f32; 2] {
        [
            self.left + PANEL_WIDTH / 2.0 + (node.col - 1) as f32 * COL_SPACING - NODE_SIZE / 2.0,
            self.top + 52.0 + node.row as f32 * ROW_SPACING,
        ]
    }

    fn header_rect(&self, sub: &Subclass) -> [f32; 4] {
        let x =
            self.left + PANEL_WIDTH / 2.0 + (sub.col - 1) as f32 * COL_SPACING - HEADER_WIDTH / 2.0;
        [x, self.top + HEADER_TOP, HEADER_WIDTH, HEADER_HEIGHT]
    }

    fn tabs(&self, progress: &ClassProgress) -> Vec<(Tab, String)> {
        let mut tabs = vec![(Tab::Tree, "Skills".to_owned())];
        for (i, extra) in EXTRA_TABS
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .enumerate()
        {
            if self.attuning || !extra.at_table_only {
                tabs.push((Tab::Extra(i), extra.label.to_owned()));
            }
        }
        if progress.uses_bestiary() {
            tabs.push((Tab::Bestiary, "Bestiary".to_owned()));
        }
        tabs
    }

    fn tab_rects(&self, draw: &dyn DrawContext, tabs: &[(Tab, String)]) -> Vec<(Tab, [f32; 4])> {
        let mut x = self.left + 4.0;
        tabs.iter()
            .map(|(tab, label)| {
                let w = draw.text_width(label) + 8.0;
                let r = [x, self.top - TAB_HEIGHT, w, TAB_HEIGHT];
                x += w + 2.0;
                (*tab, r)
            })
            .collect()
    }

    fn panel(&self) -> [f32; 4] {
        [self.left, self.top, PANEL_WIDTH, PANEL_HEIGHT]
    }
}

fn over(r: [f32; 4], m: [f32; 2]) -> bool {
    m[0] >= r[0] && m[0] < r[0] + r[2] && m[1] >= r[1] && m[1] < r[1] + r[3]
}

fn centered(draw: &mut dyn DrawContext, text: &str, cx: f32, y: f32, argb: u32) {
    let w = draw.text_width(text);
    draw.text(text, [cx - w / 2.0, y], argb, true);
}

fn colored(text: impl Into<String>, color: &str) -> Text {
    crate::systems::util::colored(text, color)
}

fn subclass_term(progress: &ClassProgress) -> String {
    class_info::class(progress.class)
        .map_or_else(|| "subclass".to_owned(), |c| c.subclass_term.clone())
}

fn send(action: SkillAction, id: &str) {
    let id = id.to_owned();
    outbox::queue(move |host| send_skill_action(host, action, &id));
}

fn charge_suffix(node: &SkillNode) -> String {
    let rest = state::get().rest;
    let cost = charges::cost(Some(node));
    if cost > 0 && rest.enabled && rest.max > 0 {
        format!(", {cost} charge{}", if cost == 1 { "" } else { "s" })
    } else {
        String::new()
    }
}

fn charge_line(node: &SkillNode) -> Option<Text> {
    let rest = state::get().rest;
    let cost = charges::cost(Some(node));
    if !node.is_active() || cost <= 0 || !rest.enabled || rest.max <= 0 {
        return None;
    }
    let line = format!(
        "Costs {cost} charge{}, recharges on a {}",
        if cost == 1 { "" } else { "s" },
        rest.group_label()
    );
    Some(colored(line, "light_purple"))
}

fn padlock(draw: &mut dyn DrawContext, x: f32, y: f32) {
    draw.fill([x + 1.0, y, 4.0, 1.0], PADLOCK);
    draw.fill([x + 1.0, y, 1.0, 3.0], PADLOCK);
    draw.fill([x + 4.0, y, 1.0, 3.0], PADLOCK);
    draw.fill([x, y + 3.0, 6.0, 5.0], PADLOCK);
    draw.fill([x + 2.0, y + 5.0, 2.0, 1.0], 0xFF30_3038);
}

fn pulse(ticks: u64) -> f32 {
    ((ticks as f32 / 4.0).sin() * 0.5 + 0.5).clamp(0.0, 1.0)
}

impl SkillTree {
    fn render_header(&self, draw: &mut dyn DrawContext, progress: &ClassProgress, cx: f32) {
        let level = progress.level();
        let title = format!(
            "{} - Level {level}{}",
            name(progress.class),
            if level == MAX_LEVEL { " (max)" } else { "" }
        );
        centered(draw, &title, cx, self.top + 6.0, 0xFFFF_FFFF);
        let bar_w = 160.0;
        let bar_x = cx - bar_w / 2.0;
        let bar_y = self.top + 19.0;
        let (fraction, xp_text) = if level < MAX_LEVEL {
            let from = LEVEL_XP[level as usize];
            let to = LEVEL_XP[level as usize + 1];
            (
                (progress.xp - from) as f32 / (to - from) as f32,
                format!("{} / {to} XP", progress.xp),
            )
        } else {
            (1.0, format!("{} XP", progress.xp))
        };
        draw.fill([bar_x, bar_y, bar_w, 5.0], 0xFF00_0000);
        draw.fill(
            [bar_x, bar_y, bar_w * fraction.clamp(0.0, 1.0), 5.0],
            0xFF7F_D040,
        );
        centered(draw, &xp_text, cx, bar_y + 8.0, 0xFFA0_A0A0);
        let points = progress.points();
        let line = format!("{points} skill point{}", if points == 1 { "" } else { "s" });
        centered(
            draw,
            &line,
            cx,
            self.top + 38.0,
            if points > 0 { 0xFFFF_FF55 } else { 0xFFAA_AAAA },
        );
    }

    fn render_footer(&self, draw: &mut dyn DrawContext, progress: &ClassProgress, cx: f32) {
        let y = self.top + PANEL_HEIGHT - 42.0;
        draw.fill(
            [self.left + 10.0, y - 4.0, PANEL_WIDTH - 20.0, 1.0],
            PANEL_BORDER,
        );
        if let Some(active) = progress.active_node() {
            let cost = specials::mana_cost_for(progress, &active);
            let line = format!(
                "Active: {} ({cost} mana{})",
                active.name,
                charge_suffix(&active)
            );
            draw.text(&line, [self.left + 12.0, y], 0xFF55_FFFF, true);
        }
        let names: Vec<String> = (0..PASSIVE_SLOTS)
            .map(|i| {
                progress
                    .passives
                    .get(i)
                    .and_then(|id| tree::node(id))
                    .map_or_else(|| "-".to_owned(), |n| n.name)
            })
            .collect();
        draw.text(
            &format!("Passives: {}", names.join(", ")),
            [self.left + 12.0, y + 11.0],
            0xFF55_FF55,
            true,
        );
        let hint = if let Some(pending) = &self.confirming {
            let title = tree::subclass(pending)
                .map(|s| s.info().name)
                .unwrap_or_default();
            format!("Click {title} again to choose it. The other branch will be sealed.")
        } else if self.tab == Tab::Bestiary {
            if self.attuning {
                "Click a learned creature to unlock it."
            } else {
                "Creatures are unlocked at an Attunement Table."
            }
            .to_owned()
        } else if progress.can_choose_subclass() {
            if self.attuning {
                "Choose your subclass: click a branch's banner."
            } else {
                "Choose your subclass at an Attunement Table."
            }
            .to_owned()
        } else if self.attuning {
            "Click to equip, right-click to rank up.".to_owned()
        } else {
            "Loadouts are changed at an Attunement Table.".to_owned()
        };
        centered(draw, &hint, cx, y + 25.0, 0xFF80_8080);
    }

    fn draw_link(&self, draw: &mut dyn DrawContext, from: &SkillNode, to: &SkillNode, color: u32) {
        let [ax, ay] = self.node_pos(from);
        let [bx, by] = self.node_pos(to);
        let (x1, y1, x2, y2) = (
            ax + NODE_SIZE / 2.0,
            ay + NODE_SIZE / 2.0,
            bx + NODE_SIZE / 2.0,
            by + NODE_SIZE / 2.0,
        );
        draw.fill([x1 - 1.0, y1.min(y2), 2.0, (y1 - y2).abs() + 1.0], color);
        draw.fill([x1.min(x2), y2 - 1.0, (x1 - x2).abs() + 1.0, 2.0], color);
    }

    fn draw_node(
        &self,
        host: &dyn ClientHost,
        draw: &mut dyn DrawContext,
        progress: &ClassProgress,
        node: &SkillNode,
        ticks: u64,
    ) {
        let [x, y] = self.node_pos(node);
        let unlocked = progress.is_unlocked(&node.id);
        let equipped = equipped(progress, node);
        let available = progress.can_unlock(node);
        let border = if equipped {
            GREEN
        } else if unlocked {
            GOLD
        } else if available {
            let shade = 0x90 + (pulse(ticks) * 0x6F as f32) as u32;
            0xFF00_0000 | shade << 16 | shade << 8 | shade
        } else {
            0xFF30_3038
        };
        let frame = if node.is_active() { 2.0 } else { 1.0 };
        draw.fill(
            [
                x - frame,
                y - frame,
                NODE_SIZE + 2.0 * frame,
                NODE_SIZE + 2.0 * frame,
            ],
            border,
        );
        draw.fill(
            [x, y, NODE_SIZE, NODE_SIZE],
            if unlocked { 0xFF2A_2440 } else { 0xFF18_181E },
        );
        if let Some(key) = Identifier::parse(&node.icon)
            .ok()
            .and_then(|id| host.item_key(&id))
        {
            draw.item(key, [x + 3.0, y + 3.0], 16.0);
        }
        if !unlocked {
            draw.fill(
                [x, y, NODE_SIZE, NODE_SIZE],
                if available { 0x6000_0000 } else { 0xB000_0000 },
            );
            if progress.subclass_lock(node) == SubclassLock::OtherSubclass {
                padlock(draw, x + NODE_SIZE - 7.0, y + 1.0);
            }
        }
        let max_rank = node.max_rank();
        if max_rank > 1 {
            let rank = if unlocked { progress.rank(&node.id) } else { 0 };
            let pips_w = (max_rank * 3 - 1) as f32;
            let pip_x = x + (NODE_SIZE - pips_w) / 2.0;
            for i in 0..max_rank {
                draw.fill(
                    [pip_x + (i * 3) as f32, y + NODE_SIZE - 3.0, 2.0, 2.0],
                    if i < rank { PIP_ON } else { PIP_OFF },
                );
            }
        }
    }

    fn tooltip(&self, progress: &ClassProgress, node: &SkillNode) -> Vec<Text> {
        let mut lines = vec![crate::systems::util::style(
            colored(node.name.clone(), "white"),
            |s| s.bold = Some(true),
        )];
        lines.push(if node.is_active() {
            colored(
                format!("Active - {} mana", specials::mana_cost_for(progress, node)),
                "aqua",
            )
        } else {
            colored("Passive", "green")
        });
        if let Some(line) = charge_line(node) {
            lines.push(line);
        }
        lines.push(colored(node.description.clone(), "gray"));
        let owner = tree::subclass_of(&node.id);
        if let Some(owner) = &owner {
            lines.push(colored(owner.info().name, "light_purple"));
        } else if tree::is_shared(node) {
            lines.push(colored(
                format!("Any {}", subclass_term(progress)),
                "light_purple",
            ));
        }
        self.rank_lines(&mut lines, progress, node);
        let lock = progress.subclass_lock(node);
        let status = if equipped(progress, node) {
            colored(
                if self.attuning && !node.is_active() {
                    "Equipped - click to unequip"
                } else {
                    "Equipped"
                },
                "green",
            )
        } else if progress.is_unlocked(&node.id) {
            colored(
                if self.attuning {
                    "Click to equip"
                } else {
                    "Unlocked - equip at an Attunement Table"
                },
                "gold",
            )
        } else if lock == SubclassLock::NeedsSubclass {
            let term = subclass_term(progress);
            let article = if term.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an "
            } else {
                "a "
            };
            colored(
                format!("Needs {article}{term} (level {SUBCLASS_LEVEL})"),
                "red",
            )
        } else if lock == SubclassLock::OtherSubclass {
            colored(
                format!("{} only", owner.map(|o| o.info().name).unwrap_or_default()),
                "red",
            )
        } else if progress.can_unlock(node) {
            colored(format!("Click to unlock ({})", cost(node)), "yellow")
        } else if progress.is_reachable(node) {
            colored(format!("Needs {}", cost(node)), "red")
        } else {
            let names: Vec<String> = node
                .requires
                .iter()
                .filter_map(|id| tree::node(id))
                .map(|n| n.name)
                .collect();
            colored(format!("Unlock {} first", names.join(" or ")), "dark_gray")
        };
        lines.push(status);
        if let Some(rank) = self.rank_status(progress, node) {
            lines.push(rank);
        }
        lines
    }

    fn rank_lines(&self, lines: &mut Vec<Text>, progress: &ClassProgress, node: &SkillNode) {
        let max_rank = node.max_rank();
        if max_rank <= 1 {
            return;
        }
        let rank = progress.rank(&node.id);
        lines.push(colored(
            format!("Rank {}/{}", ranks::roman(rank), ranks::roman(max_rank)),
            "gold",
        ));
        let Some(r) = tree::ranks(&node.id) else {
            return;
        };
        let now = r.describe(rank);
        if !now.is_empty() {
            lines.push(colored(format!("Now: {now}"), "white"));
        }
        if rank < max_rank {
            let next = r.describe(rank + 1);
            let cost = format!(
                "level {}, {} point{}",
                tree::level_for(&node.id, rank + 1),
                ranks::POINT_COST,
                if ranks::POINT_COST == 1 { "" } else { "s" }
            );
            let next = if next.is_empty() {
                String::new()
            } else {
                format!("{next} ")
            };
            lines.push(colored(format!("Next: {next}({cost})"), "dark_aqua"));
        }
    }

    fn rank_status(&self, progress: &ClassProgress, node: &SkillNode) -> Option<Text> {
        if node.max_rank() <= 1 || !progress.is_unlocked(&node.id) {
            return None;
        }
        Some(match progress.can_rank_up(node) {
            RankUp::MaxRank => colored("Max rank", "gold"),
            RankUp::Level => colored(
                format!(
                    "Next rank needs level {}",
                    tree::level_for(&node.id, progress.rank(&node.id) + 1)
                ),
                "red",
            ),
            RankUp::Points => colored(
                format!("Next rank needs {} point", ranks::POINT_COST),
                "red",
            ),
            _ if self.attuning => colored("Right-click to rank up", "yellow"),
            _ => colored("Rank up at an Attunement Table", "gold"),
        })
    }

    fn draw_header(
        &self,
        draw: &mut dyn DrawContext,
        progress: &ClassProgress,
        sub: &Subclass,
        mouse: [f32; 2],
        ticks: u64,
    ) {
        let r = self.header_rect(sub);
        let info = sub.info();
        let chosen = progress.has_subclass(&sub.id);
        let other = !chosen && !progress.subclass.is_empty();
        let (border, name_color, status, status_color) = if chosen {
            (GREEN, GOLD, info.feature_name.clone(), 0xFF55_FFFF)
        } else if other {
            (0xFF30_3038, 0xFF60_6060, "Sealed".to_owned(), 0xFF55_5555)
        } else if progress.can_choose_subclass() {
            let p = pulse(ticks);
            let red = 0x90 + (p * 0x50 as f32) as u32;
            let green = 0x70 + (p * 0x40 as f32) as u32;
            let status = if self.attuning {
                "Click to choose"
            } else {
                "Choose at a table"
            };
            (
                0xFF00_0000 | red << 16 | green << 8 | 0x30,
                GOLD,
                status.to_owned(),
                0xFFFF_FF55,
            )
        } else {
            (
                0xFF40_4048,
                0xFFA0_A0A0,
                format!("Level {SUBCLASS_LEVEL}"),
                0xFFAA_AAAA,
            )
        };
        let hover = over(r, mouse);
        let [x, y, w, h] = r;
        draw.fill([x - 1.0, y - 1.0, w + 2.0, h + 2.0], border);
        draw.fill(
            r,
            if hover {
                0xFF26_2636
            } else if chosen {
                0xFF20_1C30
            } else {
                0xFF14_141A
            },
        );
        let cx = x + w / 2.0;
        centered(draw, &info.name, cx, y + 6.0, name_color);
        centered(draw, &status, cx, y + 18.0, status_color);
    }

    fn subclass_tooltip(&self, progress: &ClassProgress, sub: &Subclass) -> Vec<Text> {
        let info = sub.info();
        let mut lines = vec![crate::systems::util::style(
            colored(info.name.clone(), "white"),
            |s| s.bold = Some(true),
        )];
        if !info.flavour.is_empty() {
            lines.push(crate::systems::util::style(
                colored(info.flavour.clone(), "gray"),
                |s| s.italic = Some(true),
            ));
        }
        lines.push(colored(
            format!("Subclass feature: {}", info.feature_name),
            "aqua",
        ));
        lines.push(colored(info.feature_description.clone(), "gray"));
        if !info.feature_ready {
            lines.push(colored("(not active yet)", "dark_gray"));
        }
        lines.push(colored(
            "Free, and doesn't use a passive slot.",
            "dark_aqua",
        ));
        lines.push(if progress.has_subclass(&sub.id) {
            colored(format!("Your {}", subclass_term(progress)), "green")
        } else if !progress.subclass.is_empty() {
            let chosen = progress
                .chosen_subclass()
                .map(|s| s.info().name)
                .unwrap_or_default();
            colored(format!("Sealed: you chose {chosen}"), "dark_gray")
        } else if progress.level() < SUBCLASS_LEVEL {
            colored(format!("Choose at class level {SUBCLASS_LEVEL}"), "red")
        } else if self.attuning {
            colored(
                "Click to choose. The other branch's upper nodes will be sealed.",
                "yellow",
            )
        } else {
            colored("Choose at an Attunement Table", "gold")
        });
        lines
    }

    // ---- Bestiary ----

    fn bestiary_entries(progress: &ClassProgress) -> Vec<String> {
        let mut all = progress.learned.clone();
        all.sort();
        all
    }

    fn cell_rect(&self, index: usize) -> [f32; 4] {
        let col = index % BESTIARY_COLUMNS;
        let row = index / BESTIARY_COLUMNS;
        [
            self.left + 10.0 + col as f32 * (CELL_WIDTH + 4.0),
            self.top + BESTIARY_TOP + row as f32 * CELL_HEIGHT,
            CELL_WIDTH,
            CELL_HEIGHT - 2.0,
        ]
    }

    fn bestiary_at(&self, progress: &ClassProgress, mouse: [f32; 2]) -> Option<String> {
        let entries = Self::bestiary_entries(progress);
        let start = self.bestiary_scroll * BESTIARY_COLUMNS;
        (0..BESTIARY_COLUMNS * BESTIARY_ROWS)
            .find(|i| start + i < entries.len() && over(self.cell_rect(*i), mouse))
            .map(|i| entries[start + i].clone())
    }

    fn render_bestiary(
        &self,
        host: &dyn ClientHost,
        draw: &mut dyn DrawContext,
        progress: &ClassProgress,
        mouse: [f32; 2],
    ) -> Option<String> {
        let entries = Self::bestiary_entries(progress);
        if entries.is_empty() {
            centered(
                draw,
                "Kill creatures to learn them.",
                self.left + PANEL_WIDTH / 2.0,
                self.top + 100.0,
                0xFFAA_AAAA,
            );
            return None;
        }
        let start = self.bestiary_scroll * BESTIARY_COLUMNS;
        let mut hovered = None;
        for i in 0..BESTIARY_COLUMNS * BESTIARY_ROWS {
            let Some(id) = entries.get(start + i) else {
                break;
            };
            let r = self.cell_rect(i);
            let unlocked = progress.bestiary.contains(id);
            let can = progress.can_unlock_bestiary(id);
            let hover = over(r, mouse);
            draw.fill(
                r,
                if hover {
                    0xFF26_2636
                } else if unlocked {
                    0xFF20_1C30
                } else {
                    0xFF14_141A
                },
            );
            let egg = format!("{id}_spawn_egg");
            if let Some(key) = Identifier::parse(&egg)
                .ok()
                .and_then(|id| host.item_key(&id))
            {
                draw.item(key, [r[0] + 1.0, r[1]], 16.0);
            }
            let label = host
                .text_string(&entity_name(id))
                .unwrap_or_else(|_| id.clone());
            let color = if unlocked {
                GOLD
            } else if can {
                0xFFFF_FFFF
            } else {
                0xFF80_8080
            };
            draw.text(&label, [r[0] + 19.0, r[1] + 4.0], color, true);
            if hover {
                hovered = Some(id.clone());
            }
        }
        hovered
    }

    fn bestiary_tooltip(&self, progress: &ClassProgress, id: &str) -> Vec<Text> {
        let mut lines = vec![crate::systems::util::style(entity_name(id), |s| {
            s.bold = Some(true)
        })];
        let rank = progress.bestiary_rank(id);
        if progress.bestiary.iter().any(|e| e == id) {
            lines.push(colored("Unlocked", "green"));
        } else if progress.can_unlock_bestiary(id) {
            lines.push(colored(
                if self.attuning {
                    "Click to unlock"
                } else {
                    "Unlock at an Attunement Table"
                },
                "yellow",
            ));
        } else {
            let root = tree::root(progress.class)
                .map(|n| n.name)
                .unwrap_or_default();
            lines.push(colored(
                format!("Needs {root} rank {}", ranks::roman(rank)),
                "red",
            ));
        }
        lines
    }
}

fn entity_name(id: &str) -> Text {
    crate::systems::progression::actions::entity_name(id)
}

fn equipped(progress: &ClassProgress, node: &SkillNode) -> bool {
    if node.is_active() {
        progress.active_node().is_some_and(|a| a.id == node.id)
    } else {
        progress.has_passive(&node.id)
    }
}

fn cost(node: &SkillNode) -> String {
    format!(
        "{} point{}",
        node.point_cost,
        if node.point_cost == 1 { "" } else { "s" }
    )
}

impl ModScreen for SkillTree {
    fn id(&self) -> &'static str {
        SCREEN_ID
    }

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        let [sw, sh] = draw.size();
        self.left = ((sw - PANEL_WIDTH) / 2.0).floor();
        self.top = ((sh - PANEL_HEIGHT) / 2.0).floor().max(4.0 + TAB_HEIGHT);
        let snapshot = state::get();
        let progress = snapshot.progress();
        let ticks = snapshot.ticks;
        let [l, t, w, h] = self.panel();
        draw.fill([l - 1.0, t - 1.0, w + 2.0, h + 2.0], PANEL_BORDER);
        draw.fill([l, t, w, h], PANEL_COLOR);
        let cx = l + w / 2.0;
        if progress.class == crate::core::DndClass::None {
            centered(
                draw,
                "Pick a class first.",
                cx,
                t + h / 2.0 - 4.0,
                0xFFFF_FFFF,
            );
            return;
        }
        let tabs = self.tabs(&progress);
        if !tabs.iter().any(|(tab, _)| *tab == self.tab) {
            self.tab = Tab::Tree;
        }
        if tabs.len() > 1 {
            for ((tab, rect), (_, label)) in self.tab_rects(draw, &tabs).into_iter().zip(&tabs) {
                let selected = tab == self.tab;
                let color = if selected {
                    PANEL_BORDER
                } else if over(rect, mouse) {
                    0xFF3A_3050
                } else {
                    0xFF20_2028
                };
                draw.fill(rect, color);
                draw.text(
                    label,
                    [rect[0] + 4.0, rect[1] + 2.0],
                    if selected { 0xFFFF_FFFF } else { 0xFFA0_A0A0 },
                    false,
                );
            }
        }
        if let Tab::Extra(i) = self.tab {
            let extra = EXTRA_TABS
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(i)
                .copied();
            if let Some(extra) = extra {
                let lines = (extra.render)(host, draw, self.panel(), mouse, self.attuning);
                if !lines.is_empty() {
                    let _ = draw.gui_tooltip(&lines, mouse);
                }
            }
            return;
        }
        self.render_header(draw, &progress, cx);
        if self.tab == Tab::Bestiary {
            let hovered = self.render_bestiary(host, draw, &progress, mouse);
            self.render_footer(draw, &progress, cx);
            if let Some(id) = hovered {
                let _ = draw.gui_tooltip(&self.bestiary_tooltip(&progress, &id), mouse);
            }
            return;
        }
        let nodes = tree::get(progress.class).nodes.clone();
        if nodes.is_empty() {
            centered(
                draw,
                "This class's skill tree is coming soon.",
                cx,
                t + h / 2.0,
                0xFFAA_AAAA,
            );
            return;
        }
        for node in &nodes {
            for req in &node.requires {
                if let Some(from) = tree::node(req) {
                    let lit = progress.is_unlocked(&from.id) && progress.is_unlocked(&node.id);
                    self.draw_link(draw, &from, node, if lit { GOLD } else { LINE_OFF });
                }
            }
        }
        let mut hovered = None;
        for node in &nodes {
            self.draw_node(host, draw, &progress, node, ticks);
            let [x, y] = self.node_pos(node);
            if over([x, y, NODE_SIZE, NODE_SIZE], mouse) {
                hovered = Some(node.clone());
            }
        }
        let mut hovered_sub = None;
        for sub in tree::subclasses(progress.class) {
            self.draw_header(draw, &progress, &sub, mouse, ticks);
            if over(self.header_rect(&sub), mouse) {
                hovered_sub = Some(sub);
            }
        }
        self.render_footer(draw, &progress, cx);
        let lines = match (hovered, hovered_sub) {
            (Some(node), _) => self.tooltip(&progress, &node),
            (None, Some(sub)) => self.subclass_tooltip(&progress, &sub),
            _ => Vec::new(),
        };
        if !lines.is_empty() {
            let lines: Vec<Text> = lines
                .iter()
                .flat_map(|l| host.text_split(l, 200).unwrap_or_else(|_| vec![l.clone()]))
                .collect();
            let _ = draw.gui_tooltip(&lines, mouse);
        }
    }

    fn mouse_pressed(
        &mut self,
        host: &dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        _modifiers: u32,
    ) -> bool {
        let progress = state::get().progress();
        let tabs = self.tabs(&progress);
        if button == 0 && tabs.len() > 1 {
            let mut x = self.left + 4.0;
            for (tab, label) in &tabs {
                let w = host.text_width(&Text::literal(label.clone())).unwrap_or(0) as f32 + 8.0;
                if over([x, self.top - TAB_HEIGHT, w, TAB_HEIGHT], mouse) {
                    self.tab = *tab;
                    self.confirming = None;
                    return true;
                }
                x += w + 2.0;
            }
        }
        if let Tab::Extra(i) = self.tab {
            let extra = EXTRA_TABS
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(i)
                .copied();
            return extra
                .is_some_and(|e| (e.click)(host, self.panel(), mouse, button, self.attuning));
        }
        if self.tab == Tab::Bestiary {
            let id = self.bestiary_at(&progress, mouse);
            if let Some(id) = &id
                && button == 0
                && self.attuning
                && progress.can_unlock_bestiary(id)
            {
                send(SkillAction::BestiaryUnlock, id);
            }
            return id.is_some();
        }
        if button == 0 {
            for sub in tree::subclasses(progress.class) {
                if over(self.header_rect(&sub), mouse) {
                    if self.attuning && progress.can_choose_subclass() {
                        if self.confirming.as_deref() == Some(sub.id.as_str()) {
                            send(SkillAction::ChooseSubclass, &sub.id);
                            self.confirming = None;
                        } else {
                            self.confirming = Some(sub.id.clone());
                        }
                    }
                    return true;
                }
            }
        }
        self.confirming = None;
        if button == 0 || button == 1 {
            for node in tree::get(progress.class).nodes.iter() {
                let [x, y] = self.node_pos(node);
                if !over([x, y, NODE_SIZE, NODE_SIZE], mouse) {
                    continue;
                }
                if button == 1 {
                    // The server explains a refusal; only ask for unlocked nodes with ranks left.
                    if self.attuning
                        && progress.is_unlocked(&node.id)
                        && progress.rank(&node.id) < node.max_rank()
                    {
                        send(SkillAction::RankUp, &node.id);
                    }
                } else if progress.can_unlock(node) {
                    send(SkillAction::Unlock, &node.id);
                } else if self.attuning && progress.is_unlocked(&node.id) {
                    send(SkillAction::Equip, &node.id);
                }
                return true;
            }
        }
        false
    }

    fn mouse_scrolled(
        &mut self,
        _host: &dyn ClientHost,
        _mouse: [f32; 2],
        scroll: [f64; 2],
    ) -> bool {
        if let Tab::Extra(i) = self.tab {
            let extra = EXTRA_TABS
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(i)
                .copied();
            return extra.and_then(|e| e.scroll).is_some_and(|f| f(scroll[1]));
        }
        if self.tab != Tab::Bestiary {
            return false;
        }
        let progress = state::get().progress();
        let rows = Self::bestiary_entries(&progress)
            .len()
            .div_ceil(BESTIARY_COLUMNS);
        let max = rows.saturating_sub(BESTIARY_ROWS);
        if scroll[1] > 0.0 {
            self.bestiary_scroll = self.bestiary_scroll.saturating_sub(1);
        } else if scroll[1] < 0.0 {
            self.bestiary_scroll = (self.bestiary_scroll + 1).min(max);
        }
        true
    }
}
