//! The Character tab of the skill tree / Attunement Table screen (Java `CharacterSheetPanel`): the
//! synced d20 sheet as six ability boxes (score, modifier, a gold corner for a proficient save),
//! saving throws, a scrollable skill list (● proficient, ◆ expertise, ½ half) and passive scores,
//! with the sheet's breakdown in each tooltip. At an Attunement Table with ability points left,
//! "+" buttons on the boxes spend them (`dndclasses:ability_increase`; the server checks again).
//! The Feats box under the boxes lists the class's feats, and at a table with a feat slot or 2
//! ability points a "Choose a feat" button opens the [`feat_picker`](super::feat_picker).

use std::sync::atomic::{AtomicUsize, Ordering};

use mod_api::client::hud_layout::Blend;
use mod_api::{ClientHost, DrawContext, GuiDraw, Text};

use super::skill_tree::{self, ExtraTab};
use super::{feat_picker, outbox, screens, state};
use crate::core::Ability;
use crate::d20::dice::Advantage;
use crate::d20::feats::Feat;
use crate::d20::scores::{
    CharacterSheet, Line, NATURAL_CAP, PASSIVE_TAG, Proficiency, RollQuery, Skill,
    save_translation_key, short_translation_key,
};
use crate::d20::sheet;
use crate::systems::payloads::{SkillAction, send_skill_action};
use crate::systems::progression::progress::{ASI_LEVELS, FEAT_COST, FEAT_LEVEL};
use crate::systems::progression::{ClassProgress, FeatChoice, FeatSource};
use crate::systems::util;

pub const LABEL: &str = "Character";

pub(crate) const GOLD: u32 = 0xFFE0_B040;
pub(crate) const BORDER: u32 = 0xFF6B_4FA0;
pub(crate) const BOX_BG: u32 = 0xFF1C_1A28;
pub(crate) const BOX_HOVER: u32 = 0xFF2C_2840;

const BOX_W: f32 = 46.0;
const BOX_H: f32 = 34.0;
const BOX_GAP: f32 = 4.0;
const BOXES_LEFT: f32 = 8.0;
const BOXES_TOP: f32 = 44.0;
const PLUS: f32 = 9.0;

const RIGHT_LEFT: f32 = 110.0;
const RIGHT_WIDTH: f32 = 142.0;
const SAVES_TOP: f32 = 44.0;
const ROW: f32 = 10.0;
const SKILLS_TOP: f32 = 104.0;
const SKILL_ROWS: usize = 7;
/// Passive scores: three rows under the skills, in the right column.
const PASSIVES_TOP: f32 = SKILLS_TOP + SKILL_ROWS as f32 * ROW + 3.0;
const PASSIVES: [Skill; 3] = [Skill::Perception, Skill::Insight, Skill::Stealth];
/// The Feats box, under the ability boxes.
const FEATS_TOP: f32 = 162.0;
const FEAT_ROWS: usize = 3;
const FEATURES_TOP: f32 = 204.0;
pub(crate) const FEAT_ICONS: &str = "dndclasses:gui/feats";
pub(crate) const FEAT_CELL: i32 = 16;
const CHOOSE_FEAT: &str = "Choose a feat";

static SKILL_SCROLL: AtomicUsize = AtomicUsize::new(0);

pub fn register() {
    skill_tree::add_tab(ExtraTab {
        label: LABEL,
        at_table_only: false,
        render,
        click,
        scroll: Some(scroll),
    });
    super::guidebook::set_feat_entries(feat_entries);
}

/// The guidebook's Feats pages: every feat, marked when taken (Java `Feat.values()`).
fn feat_entries(progress: &ClassProgress) -> Vec<super::guidebook::FeatEntry> {
    Feat::ALL
        .iter()
        .map(|f| super::guidebook::FeatEntry {
            name: f.display_name().to_owned(),
            description: f.description().to_owned(),
            taken: progress.has_feat(f.id(), None),
        })
        .collect()
}

fn max_skill_scroll() -> usize {
    Skill::ALL.len().saturating_sub(SKILL_ROWS)
}

fn index(a: Ability) -> usize {
    Ability::ALL.iter().position(|x| *x == a).unwrap_or(0)
}

fn box_pos(left: f32, top: f32, a: Ability) -> [f32; 2] {
    let i = index(a);
    [
        left + BOXES_LEFT + (i % 2) as f32 * (BOX_W + BOX_GAP),
        top + BOXES_TOP + (i / 2) as f32 * (BOX_H + BOX_GAP),
    ]
}

fn plus_rect(left: f32, top: f32, a: Ability) -> [f32; 4] {
    let [x, y] = box_pos(left, top, a);
    [x + BOX_W - PLUS - 1.0, y + 1.0, PLUS, PLUS]
}

fn feat_button(left: f32, top: f32) -> [f32; 4] {
    [
        left + BOXES_LEFT,
        top + FEATS_TOP - 2.0,
        2.0 * BOX_W + BOX_GAP,
        ROW + 1.0,
    ]
}

pub(crate) fn over(r: [f32; 4], m: [f32; 2]) -> bool {
    m[0] >= r[0] && m[0] < r[0] + r[2] && m[1] >= r[1] && m[1] < r[1] + r[3]
}

pub(crate) fn signed(n: i32) -> String {
    if n < 0 {
        n.to_string()
    } else {
        format!("+{n}")
    }
}

/// Whether a "+" shows on the ability's box.
fn can_increase(
    attuning: bool,
    progress: &ClassProgress,
    sheet: &CharacterSheet,
    a: Ability,
) -> bool {
    attuning && progress.asi_points() > 0 && sheet.below_cap(a)
}

/// Whether the "Choose a feat" button shows: at a table, with a free slot or enough ability points.
fn can_choose_feat(attuning: bool, progress: &ClassProgress) -> bool {
    attuning && progress.can_afford_feat()
}

pub(crate) fn tr_string(host: &dyn ClientHost, key: &str) -> String {
    host.text_string(&Text::translate(key, vec![]))
        .unwrap_or_else(|_| key.to_owned())
}

pub(crate) fn trim(draw: &dyn DrawContext, text: &str, width: f32) -> String {
    if draw.text_width(text) <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    for c in text.chars() {
        out.push(c);
        if draw.text_width(&out) > width {
            out.pop();
            break;
        }
    }
    out
}

fn centered(draw: &mut dyn DrawContext, text: &str, cx: f32, y: f32, argb: u32) {
    let w = draw.text_width(text);
    draw.text(text, [cx - w / 2.0, y], argb, true);
}

/// One feat icon from the feats strip, `size` pixels square.
pub(crate) fn feat_icon(draw: &mut dyn DrawContext, feat: Feat, x: f32, y: f32, size: f32) {
    let _ = draw.gui_paint(&[GuiDraw::Blit {
        texture: FEAT_ICONS.into(),
        blend: Blend::Textured,
        x: x as i32,
        y: y as i32,
        w: size as i32,
        h: size as i32,
        uv: [(feat.icon() as i32 * FEAT_CELL) as f32, 0.0],
        src: [FEAT_CELL, FEAT_CELL],
        tex: [FEAT_CELL * Feat::ALL.len() as i32, FEAT_CELL],
        color: 0xFFFF_FFFF,
    }]);
}

pub(crate) fn feat_label(choice: &FeatChoice) -> String {
    let name = Feat::by_id(&choice.feat)
        .map_or_else(|| choice.feat.clone(), |f| f.display_name().to_owned());
    match choice.ability {
        Some(a) => format!("{name} ({})", a.short_key()),
        None => name,
    }
}

pub(crate) fn title(line: impl Into<String>) -> Text {
    util::style(util::colored(line, "white"), |s| s.bold = Some(true))
}

pub(crate) fn gray(line: impl Into<String>) -> Text {
    util::colored(line, "gray")
}

fn advantage_mark(a: Advantage) -> &'static str {
    match a {
        Advantage::Advantage => " A",
        Advantage::Disadvantage => " D",
        Advantage::Normal => "",
    }
}

fn draw_symbol(draw: &mut dyn DrawContext, prof: Proficiency, x: f32, y: f32) {
    let color = match prof {
        Proficiency::None => return,
        Proficiency::Expertise => 0xFF60_E0E0,
        Proficiency::Proficient => 0xFFE0_B040,
        Proficiency::Half => 0xFFA0_A0A0,
    };
    draw.text(prof.symbol(), [x, y], color, true);
}

// ---- Render ----

fn render(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    panel: [f32; 4],
    mouse: [f32; 2],
    attuning: bool,
) -> Vec<Text> {
    let [left, top, width, height] = panel;
    let sheet = sheet::client_sheet();
    let progress = state::get().progress();
    let cx = left + width / 2.0;
    let mut tooltip = Vec::new();

    // Summary: proficiency, attack, crit range, then ability points.
    let summary = format!(
        "Proficiency {}   Attack {}   Crit {}-20",
        signed(sheet.proficiency_bonus),
        signed(sheet.attack_bonus()),
        sheet.crit_range
    );
    centered(draw, &summary, cx, top + 20.0, 0xFFFF_FFFF);
    let (points, points_color) = points_text(&progress, attuning);
    centered(draw, &points, cx, top + 31.0, points_color);

    // Ability boxes.
    for a in Ability::ALL {
        let [x, y] = box_pos(left, top, a);
        let hover = over([x, y, BOX_W, BOX_H], mouse);
        draw.fill(
            [x - 1.0, y - 1.0, BOX_W + 2.0, BOX_H + 2.0],
            if hover { GOLD } else { BORDER },
        );
        draw.fill([x, y, BOX_W, BOX_H], if hover { BOX_HOVER } else { BOX_BG });
        if sheet.save_proficiency(a) != Proficiency::None {
            // Gold corner: proficient in this save.
            draw.fill([x + 2.0, y + 2.0, 4.0, 4.0], GOLD);
        }
        centered(
            draw,
            &tr_string(host, &short_translation_key(a)),
            x + BOX_W / 2.0,
            y + 3.0,
            0xFFA0_A0A0,
        );
        centered(
            draw,
            &sheet.score(a).to_string(),
            x + BOX_W / 2.0,
            y + 14.0,
            0xFFFF_FFFF,
        );
        let m = sheet.modifier(a);
        let color = if m > 0 {
            0xFF80_E080
        } else if m < 0 {
            0xFFE0_8080
        } else {
            0xFFA0_A0A0
        };
        centered(draw, &signed(m), x + BOX_W / 2.0, y + 25.0, color);
        if can_increase(attuning, &progress, &sheet, a) {
            let r = plus_rect(left, top, a);
            let [px, py, _, _] = r;
            draw.fill(
                r,
                if over(r, mouse) {
                    0xFF70_D070
                } else {
                    0xFF3A_8A3A
                },
            );
            draw.fill([px + 2.0, py + 4.0, PLUS - 4.0, 1.0], 0xFFFF_FFFF);
            draw.fill([px + 4.0, py + 2.0, 1.0, PLUS - 4.0], 0xFFFF_FFFF);
        }
        if hover {
            tooltip = ability_tooltip(host, &sheet, &progress, a, attuning);
        }
    }

    // Saving throws: two columns of three.
    let right_x = left + RIGHT_LEFT;
    draw.text(
        "Saving throws",
        [right_x, top + SAVES_TOP],
        0xFFA0_A0A0,
        true,
    );
    let col = RIGHT_WIDTH / 2.0;
    for a in Ability::ALL {
        let i = index(a);
        let x = right_x + (i % 2) as f32 * col;
        let y = top + SAVES_TOP + 11.0 + (i / 2) as f32 * ROW;
        let prof = sheet.save_proficiency(a);
        if over([x, y - 1.0, col - 4.0, ROW], mouse) {
            draw.fill([x - 1.0, y - 1.0, col - 3.0, ROW], BOX_HOVER);
            tooltip = save_tooltip(host, &sheet, a);
        }
        draw_symbol(draw, prof, x, y);
        let short = tr_string(host, &short_translation_key(a));
        draw.text(
            &short,
            [x + 8.0, y],
            if prof == Proficiency::None {
                0xFFA0_A0A0
            } else {
                0xFFFF_FFFF
            },
            true,
        );
        let total = format!(
            "{}{}",
            signed(sheet.save(a)),
            advantage_mark(sheet.advantage(None, &RollQuery::save(a, &[])))
        );
        let w = draw.text_width(&total);
        draw.text(&total, [x + col - 6.0 - w, y], 0xFFFF_FFFF, true);
    }

    // Skills, scrollable.
    let sep_y = top + SKILLS_TOP - 14.0;
    draw.fill([right_x, sep_y, RIGHT_WIDTH, 1.0], BORDER);
    draw.text(
        "Skills",
        [right_x, top + SKILLS_TOP - 11.0],
        0xFFA0_A0A0,
        true,
    );
    let scroll = SKILL_SCROLL.load(Ordering::Relaxed).min(max_skill_scroll());
    SKILL_SCROLL.store(scroll, Ordering::Relaxed);
    if max_skill_scroll() > 0 {
        let n = Skill::ALL.len();
        let line = format!("{}-{}/{n} (scroll)", scroll + 1, n.min(scroll + SKILL_ROWS));
        let w = draw.text_width(&line);
        draw.text(
            &line,
            [right_x + RIGHT_WIDTH - w, top + SKILLS_TOP - 11.0],
            0xFF60_6060,
            true,
        );
    }
    for (row, s) in Skill::ALL.iter().skip(scroll).take(SKILL_ROWS).enumerate() {
        let y = top + SKILLS_TOP + row as f32 * ROW;
        let prof = sheet.skill_proficiency(*s);
        if over([right_x, y - 1.0, RIGHT_WIDTH, ROW], mouse) {
            draw.fill([right_x - 1.0, y - 1.0, RIGHT_WIDTH + 1.0, ROW], BOX_HOVER);
            tooltip = skill_tooltip(host, &sheet, *s);
        }
        draw_symbol(draw, prof, right_x, y);
        let total = signed(sheet.check(*s));
        let total_x = right_x + RIGHT_WIDTH - 2.0 - draw.text_width(&total);
        let name = trim(
            draw,
            &tr_string(host, &s.translation_key()),
            total_x - right_x - 12.0,
        );
        draw.text(
            &name,
            [right_x + 8.0, y],
            if prof == Proficiency::None {
                0xFFA0_A0A0
            } else {
                0xFFFF_FFFF
            },
            true,
        );
        draw.text(&total, [total_x, y], 0xFFFF_FFFF, true);
    }

    // Passive scores, under the skills.
    let passive_sep = top + PASSIVES_TOP - 2.0;
    draw.fill([right_x, passive_sep, RIGHT_WIDTH, 1.0], BORDER);
    for (i, s) in PASSIVES.iter().enumerate() {
        let y = top + PASSIVES_TOP + 1.0 + i as f32 * ROW;
        if over([right_x, y - 1.0, RIGHT_WIDTH, ROW], mouse) {
            draw.fill([right_x - 1.0, y - 1.0, RIGHT_WIDTH + 1.0, ROW], BOX_HOVER);
            tooltip = passive_tooltip(host, &sheet, *s);
        }
        draw.text("Passive ", [right_x + 8.0, y], 0xFFA0_A0A0, true);
        let off = draw.text_width("Passive ");
        draw.text(
            &tr_string(host, &s.translation_key()),
            [right_x + 8.0 + off, y],
            0xFFFF_FFFF,
            true,
        );
        let value = sheet.passive(None, *s).to_string();
        let w = draw.text_width(&value);
        draw.text(
            &value,
            [right_x + RIGHT_WIDTH - 2.0 - w, y],
            0xFFFF_FFFF,
            true,
        );
    }

    // Feats, under the ability boxes.
    let feat_tip = render_feats(draw, &progress, left, top, mouse, attuning);
    if !feat_tip.is_empty() {
        tooltip = feat_tip;
    }

    // Features that work outside the numbers (advantage, Evasion...), listed in a tooltip.
    let features = feature_lines(&sheet);
    if !features.is_empty() {
        let label = format!("Features ({})", features.len());
        let (x, y) = (left + BOXES_LEFT, top + FEATURES_TOP);
        let w = draw.text_width(&label);
        draw.text(&label, [x, y], 0xFF55_FFFF, true);
        draw.fill([x, y + 9.0, w, 1.0], 0xFF55_FFFF);
        if over([x, y - 1.0, w, ROW], mouse) {
            tooltip = features_tooltip(&features);
        }
    }

    centered(
        draw,
        hint(&progress, attuning),
        cx,
        top + height - 11.0,
        0xFF55_5555,
    );
    tooltip
        .iter()
        .flat_map(|l| host.text_split(l, 220).unwrap_or_else(|_| vec![l.clone()]))
        .collect()
}

fn points_text(progress: &ClassProgress, attuning: bool) -> (String, u32) {
    let points = progress.asi_points();
    let slots = progress.free_feat_slots_left();
    if points > 0 || slots > 0 {
        let suffix = if attuning {
            ""
        } else {
            " (at an Attunement Table)"
        };
        return (
            format!("Ability points: {points} \u{b7} Feat slots: {slots}{suffix}"),
            0xFFFF_FF55,
        );
    }
    let level = progress.level();
    let gray = 0xFFAA_AAAA;
    if level < ASI_LEVELS[0] {
        return (
            format!("Next: ability points or a feat at level {}", ASI_LEVELS[0]),
            gray,
        );
    }
    if level < FEAT_LEVEL {
        return (format!("Next: a free feat at level {FEAT_LEVEL}"), gray);
    }
    if let Some(next) = ASI_LEVELS.iter().find(|l| level < **l) {
        return (
            format!("Next: ability points or a feat at level {next}"),
            gray,
        );
    }
    ("All ability points and feats chosen".to_owned(), gray)
}

/// The Feats box; the hovered row's tooltip, or empty.
fn render_feats(
    draw: &mut dyn DrawContext,
    progress: &ClassProgress,
    left: f32,
    top: f32,
    mouse: [f32; 2],
    attuning: bool,
) -> Vec<Text> {
    let mut tooltip = Vec::new();
    let (x, y) = (left + BOXES_LEFT, top + FEATS_TOP);
    let width = 2.0 * BOX_W + BOX_GAP;
    if can_choose_feat(attuning, progress) {
        // The gold button takes the header's place.
        let r = feat_button(left, top);
        let hover = over(r, mouse);
        draw.fill(
            [x, y - 2.0, width, ROW + 1.0],
            if hover { 0xFFF0_C860 } else { GOLD },
        );
        let w = draw.text_width(CHOOSE_FEAT);
        draw.text(CHOOSE_FEAT, [x + (width - w) / 2.0, y], 0xFF2A_1E08, false);
        if hover {
            let paid = if progress.next_feat_source() == Some(FeatSource::Free) {
                format!("Paid with your level {FEAT_LEVEL} feat.")
            } else {
                format!("Costs {FEAT_COST} ability points.")
            };
            tooltip = vec![title(CHOOSE_FEAT), gray(paid)];
        }
    } else {
        draw.text("Feats", [x, y], 0xFFA0_A0A0, true);
    }
    let feats = &progress.feats;
    if feats.is_empty() {
        let line = if progress.level() >= ASI_LEVELS[0] {
            "None yet".to_owned()
        } else {
            format!("From level {}", ASI_LEVELS[0])
        };
        draw.text(&line, [x, y + 11.0], 0xFF55_5555, true);
        return tooltip;
    }
    let shown = if feats.len() > FEAT_ROWS {
        FEAT_ROWS - 1
    } else {
        feats.len()
    };
    for (i, choice) in feats.iter().take(shown).enumerate() {
        let ry = y + 11.0 + i as f32 * ROW;
        if over([x, ry - 1.0, width, ROW], mouse) {
            draw.fill([x - 1.0, ry - 1.0, width + 1.0, ROW], BOX_HOVER);
            tooltip = feat_tooltip(choice);
        }
        if let Some(feat) = Feat::by_id(&choice.feat) {
            feat_icon(draw, feat, x, ry, 8.0);
        }
        let label = trim(draw, &feat_label(choice), width - 11.0);
        draw.text(&label, [x + 11.0, ry], 0xFFFF_FFFF, true);
    }
    if shown < feats.len() {
        let ry = y + 11.0 + shown as f32 * ROW;
        draw.text(
            &format!("+{} more", feats.len() - shown),
            [x + 11.0, ry],
            0xFF55_FFFF,
            true,
        );
        if over([x, ry - 1.0, width, ROW], mouse) {
            tooltip = std::iter::once(title("Feats"))
                .chain(feats.iter().map(|c| gray(feat_label(c))))
                .collect();
        }
    }
    tooltip
}

fn hint(progress: &ClassProgress, attuning: bool) -> &'static str {
    if can_choose_feat(attuning, progress) && progress.free_feat_slots_left() > 0 {
        return "Choose your level 6 feat: click \"Choose a feat\".";
    }
    if progress.asi_points() > 0 {
        return if attuning {
            "Click + to raise a score (max 20), or take a feat."
        } else {
            "Ability points are spent at an Attunement Table."
        };
    }
    "Hover a number to see where it comes from."
}

// ---- Tooltips ----

pub(crate) fn feat_tooltip(choice: &FeatChoice) -> Vec<Text> {
    let mut lines = vec![title(feat_label(choice))];
    if let Some(feat) = Feat::by_id(&choice.feat) {
        lines.push(gray(feat.description()));
    }
    let paid = if choice.source == FeatSource::Asi {
        "2 ability points"
    } else {
        "the level 6 feat"
    };
    lines.push(util::colored(format!("Paid with: {paid}"), "dark_aqua"));
    lines
}

fn breakdown(out: &mut Vec<Text>, sheet: &CharacterSheet, target: &str) {
    for line in sheet.lines_for(target) {
        out.push(
            gray(format!("{}: ", line.source)).append(util::colored(line.detail.clone(), "white")),
        );
    }
}

fn prof_text(prof: Proficiency, bonus: i32) -> String {
    let b = signed(prof.bonus(bonus));
    match prof {
        Proficiency::None => String::new(),
        Proficiency::Half => format!("Half proficiency {b}"),
        Proficiency::Proficient => format!("Proficient {b}"),
        Proficiency::Expertise => format!("Expertise {b}"),
    }
}

fn advantage_line(adv: Advantage, yes: &str, no: &str) -> Option<Text> {
    match adv {
        Advantage::Advantage => Some(util::colored(yes, "green")),
        Advantage::Disadvantage => Some(util::colored(no, "red")),
        Advantage::Normal => None,
    }
}

fn ability_tooltip(
    host: &dyn ClientHost,
    sheet: &CharacterSheet,
    progress: &ClassProgress,
    a: Ability,
    attuning: bool,
) -> Vec<Text> {
    let name = tr_string(host, &a.translation_key());
    let mut lines = vec![title(format!(
        "{name} {} ({})",
        sheet.score(a),
        signed(sheet.modifier(a))
    ))];
    breakdown(&mut lines, sheet, a.short_key());
    let proficient = if sheet.save_proficiency(a) == Proficiency::None {
        ""
    } else {
        " (proficient)"
    };
    lines.push(gray(format!("Save {}{proficient}", signed(sheet.save(a)))));
    if !sheet.below_cap(a) {
        lines.push(util::colored(
            format!("Improvements can't raise it past {NATURAL_CAP}"),
            "dark_gray",
        ));
    } else if can_increase(attuning, progress, sheet, a) {
        lines.push(util::colored("Click + to raise it by 1", "yellow"));
    }
    lines
}

fn save_tooltip(host: &dyn ClientHost, sheet: &CharacterSheet, a: Ability) -> Vec<Text> {
    let mut lines = vec![title(format!(
        "{} {}",
        tr_string(host, &save_translation_key(a)),
        signed(sheet.save(a))
    ))];
    lines.push(gray(format!(
        "{} modifier {}",
        a.short_key(),
        signed(sheet.modifier(a))
    )));
    let prof = prof_text(sheet.save_proficiency(a), sheet.proficiency_bonus);
    if !prof.is_empty() {
        lines.push(gray(prof));
    }
    breakdown(&mut lines, sheet, &format!("save:{}", a.short_key()));
    breakdown(&mut lines, sheet, "save:ALL");
    lines.extend(advantage_line(
        sheet.advantage(None, &RollQuery::save(a, &[])),
        "Advantage (A)",
        "Disadvantage (D)",
    ));
    lines
}

fn skill_tooltip(host: &dyn ClientHost, sheet: &CharacterSheet, s: Skill) -> Vec<Text> {
    let a = s.ability();
    let name = tr_string(host, &s.translation_key());
    let mut lines = vec![title(format!(
        "{name} ({}) {}",
        a.short_key(),
        signed(sheet.check(s))
    ))];
    lines.push(gray(format!(
        "{} modifier {}",
        a.short_key(),
        signed(sheet.modifier(a))
    )));
    let prof = prof_text(sheet.skill_proficiency(s), sheet.proficiency_bonus);
    if !prof.is_empty() {
        lines.push(gray(prof));
    }
    breakdown(&mut lines, sheet, &format!("skill:{}", s.upper()));
    breakdown(&mut lines, sheet, &format!("check:{}", a.short_key()));
    breakdown(&mut lines, sheet, "check:ALL");
    lines
}

fn passive_tooltip(host: &dyn ClientHost, sheet: &CharacterSheet, s: Skill) -> Vec<Text> {
    let name = tr_string(host, &s.translation_key());
    let mut lines = vec![title(format!("Passive {name} {}", sheet.passive(None, s)))];
    lines.push(gray(format!("10 + {name} {}", signed(sheet.check(s)))));
    let adv = sheet.advantage(None, &RollQuery::check(s, &[PASSIVE_TAG]));
    lines.extend(advantage_line(adv, "Advantage: +5", "Disadvantage: -5"));
    let what = match s {
        Skill::Perception => "Spots mimics and hidden things nearby",
        Skill::Stealth => "How close mobs notice you while sneaking",
        _ => "Used when you don't roll",
    };
    lines.push(util::colored(what, "dark_gray"));
    lines
}

fn feature_lines(sheet: &CharacterSheet) -> Vec<Line> {
    sheet
        .lines
        .iter()
        .filter(|l| {
            matches!(
                l.target.as_str(),
                "feature" | "adv" | "dis" | "reroll" | "crit"
            )
        })
        .cloned()
        .collect()
}

fn features_tooltip(features: &[Line]) -> Vec<Text> {
    let mut lines = vec![title("Features")];
    for line in features {
        let prefix = match line.target.as_str() {
            "adv" => "Advantage: ",
            "dis" => "Disadvantage: ",
            _ => "",
        };
        lines.push(
            gray(format!("{}: ", line.source))
                .append(util::colored(format!("{prefix}{}", line.detail), "white")),
        );
    }
    lines
}

// ---- Input ----

/// A press: "Choose a feat" opens the picker, a "+" sends an ability increase.
fn click(
    _host: &dyn ClientHost,
    panel: [f32; 4],
    mouse: [f32; 2],
    button: i32,
    attuning: bool,
) -> bool {
    if button != 0 {
        return false;
    }
    let [left, top, _, _] = panel;
    let progress = state::get().progress();
    if can_choose_feat(attuning, &progress) && over(feat_button(left, top), mouse) {
        screens::open(Box::new(feat_picker::FeatPicker::new(attuning)));
        return true;
    }
    let sheet = sheet::client_sheet();
    for a in Ability::ALL {
        if can_increase(attuning, &progress, &sheet, a) && over(plus_rect(left, top, a), mouse) {
            outbox::queue(move |host| {
                send_skill_action(host, SkillAction::IncreaseAbility, a.short_key())
            });
            return true;
        }
    }
    false
}

fn scroll(amount: f64) -> bool {
    let current = SKILL_SCROLL.load(Ordering::Relaxed);
    let next = if amount > 0.0 {
        current.saturating_sub(1)
    } else if amount < 0.0 {
        (current + 1).min(max_skill_scroll())
    } else {
        current
    };
    SKILL_SCROLL.store(next, Ordering::Relaxed);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_sit_in_two_columns() {
        assert_eq!(box_pos(0.0, 0.0, Ability::Str), [BOXES_LEFT, BOXES_TOP]);
        assert_eq!(
            box_pos(0.0, 0.0, Ability::Dex),
            [BOXES_LEFT + BOX_W + BOX_GAP, BOXES_TOP]
        );
        assert_eq!(
            box_pos(0.0, 0.0, Ability::Cha),
            [
                BOXES_LEFT + BOX_W + BOX_GAP,
                BOXES_TOP + 2.0 * (BOX_H + BOX_GAP)
            ]
        );
    }

    #[test]
    fn signs() {
        assert_eq!(signed(0), "+0");
        assert_eq!(signed(3), "+3");
        assert_eq!(signed(-1), "-1");
    }

    #[test]
    fn points_line_names_the_next_level() {
        let progress = ClassProgress::new(crate::core::DndClass::Fighter);
        assert_eq!(
            points_text(&progress, true).0,
            "Next: ability points or a feat at level 4"
        );
    }
}
