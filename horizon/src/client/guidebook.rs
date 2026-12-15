//! The class guidebook's book (Java `ClassGuidebookScreen`): pages built from `class_info.json`
//! and `race_info.json`, laid out to the vanilla book page (114 px wide, 14 lines) so long
//! entries carry on onto the next page. Opened by using the guidebook item.
//!
//! The feats and Obstacle Codex sections come from their packages through [`set_feat_entries`]
//! and [`set_codex`].

use std::sync::RwLock;

use mod_api::client::hud_layout::Blend;
use mod_api::text::TextContent;
use mod_api::{ClientHost, DrawContext, GuiDraw, HostSide, Identifier, RightClickItemEvent, Text};

use super::picker::role_text;
use super::screens::{self, ModScreen};
use super::{keys, state};
use crate::core::{Ability, DndClass};
use crate::systems::class_info::{self, ClassInfo, DragonAncestry, RaceInfo};
use crate::systems::guidebook::ITEM_ID;
use crate::systems::progression::progress::{
    ASI_LEVELS, ASI_POINTS_PER_LEVEL, ClassProgress, FEAT_COST, FEAT_LEVEL, SUBCLASS_LEVEL,
};
use crate::systems::util;

pub const SCREEN_ID: &str = "dndclasses:class_guidebook";
const PAGE_WIDTH: i32 = 114;
const PAGE_LINES: usize = 128 / 9;
/// Abilities stop growing naturally here (Java `Contribution.NATURAL_CAP`).
const NATURAL_CAP: i32 = 20;
const BOOK_SIZE: f32 = 192.0;

/// A feat for the Feats pages: name, description, and whether the reader has taken it.
pub struct FeatEntry {
    pub name: String,
    pub description: String,
    pub taken: bool,
}

/// The feats package lists its feats (Java `Feat.values()`).
pub type FeatEntries = fn(&ClassProgress) -> Vec<FeatEntry>;
/// The obstacles package's Obstacle Codex: one block of paragraphs per obstacle type, given the
/// reader's class (Java `ObstacleCodex`).
pub type Codex = fn(&dyn ClientHost, Option<DndClass>) -> Vec<Vec<Text>>;

static FEATS: RwLock<Option<FeatEntries>> = RwLock::new(None);
static CODEX: RwLock<Option<Codex>> = RwLock::new(None);

/// Set by `client::character_tab` from d20's `Feat::ALL`.
pub fn set_feat_entries(f: FeatEntries) {
    *FEATS.write().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// Set by `obstacles::register` (`obstacles::codex::guidebook_blocks`).
pub fn set_codex(f: Codex) {
    *CODEX.write().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

fn styled(text: Text, color: &str, bold: bool, italic: bool) -> Text {
    util::style(text, |s| {
        s.color = Some(color.to_owned());
        if bold {
            s.bold = Some(true);
        }
        if italic {
            s.italic = Some(true);
        }
    })
}

fn bold(text: Text) -> Text {
    util::style(text, |s| s.bold = Some(true))
}

fn tr(key: &str) -> Text {
    Text::translate(key, vec![])
}

fn blank() -> Text {
    Text::literal("")
}

/// Packs paragraphs onto pages, each section starting on a fresh page (Java `Pages`).
struct Pages<'a> {
    host: &'a dyn ClientHost,
    pages: Vec<Vec<Text>>,
    current: Vec<Text>,
}

impl<'a> Pages<'a> {
    fn new(host: &'a dyn ClientHost) -> Self {
        Pages {
            host,
            pages: Vec::new(),
            current: Vec::new(),
        }
    }

    fn wrap(&self, paragraph: &Text) -> Vec<Text> {
        let lines = self
            .host
            .text_split(paragraph, PAGE_WIDTH)
            .unwrap_or_else(|_| vec![paragraph.clone()]);
        if lines.is_empty() {
            vec![blank()]
        } else {
            lines
        }
    }

    fn section(&mut self, paragraphs: Vec<Text>) {
        self.new_page();
        for p in paragraphs {
            let lines = self.wrap(&p);
            if !self.current.is_empty() && self.current.len() + lines.len() > PAGE_LINES {
                self.new_page();
            }
            self.current.extend(lines);
        }
    }

    /// Paragraphs kept together on one page, after a blank line if the page has something.
    fn block(&mut self, paragraphs: Vec<Text>) {
        let lines: Vec<Text> = paragraphs.iter().flat_map(|p| self.wrap(p)).collect();
        if !self.current.is_empty() && self.current.len() + 1 + lines.len() > PAGE_LINES {
            self.new_page();
        }
        if !self.current.is_empty() {
            self.current.push(blank());
        }
        self.current.extend(lines);
    }

    fn new_page(&mut self) {
        if !self.current.is_empty() {
            // A paragraph longer than a page spills over.
            for chunk in std::mem::take(&mut self.current).chunks(PAGE_LINES) {
                self.pages.push(chunk.to_vec());
            }
        }
    }

    fn finish(mut self) -> Vec<Vec<Text>> {
        self.new_page();
        self.pages
    }
}

/// A point's text, keeping a leading `**bold**` name bold (Java `withBold`).
pub fn with_bold(point: &str) -> Text {
    let text = point.replace(" (done)", "").replace("(done)", "");
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("**")
        && let Some(end) = rest.find("**")
        && end > 0
    {
        return bold(Text::literal(&rest[..end]))
            .append(Text::literal(rest[end + 2..].replace('*', "")));
    }
    Text::literal(class_info::for_game(text))
}

fn bullet_list(header: &str, color: &str, points: &[String]) -> Vec<Text> {
    let mut lines = vec![styled(tr(header), color, true, false)];
    lines.extend(
        points
            .iter()
            .map(|p| Text::literal("• ").append(with_bold(p))),
    );
    lines
}

fn build_pages(host: &dyn ClientHost) -> Vec<Vec<Text>> {
    let snapshot = state::get();
    let info = class_info::class(snapshot.character.class);
    let race = class_info::race(snapshot.character.race);
    let progress = snapshot.progress();
    let mut pages = Pages::new(host);
    match info {
        None => {
            pages.section(vec![
                bold(tr("book.dndclasses.class_guidebook.title")),
                blank(),
                tr("book.dndclasses.class_guidebook.no_class"),
            ]);
            for each in class_info::classes() {
                class_pages(&mut pages, each, false, &progress);
            }
        }
        Some(info) => class_pages(&mut pages, info, true, &progress),
    }
    if let Some(race) = race {
        heritage_pages(&mut pages, race, snapshot.ancestry);
    }
    codex_pages(&mut pages, info.map(|i| i.id));
    pages.finish()
}

fn class_pages(pages: &mut Pages<'_>, info: &ClassInfo, yours: bool, progress: &ClassProgress) {
    let mut intro = vec![styled(Text::literal(&info.name), "dark_blue", true, false)];
    if yours {
        intro.push(util::style(
            tr("book.dndclasses.class_guidebook.your_class"),
            |s| s.italic = Some(true),
        ));
        intro.push(blank());
        intro.push(tr("book.dndclasses.class_guidebook.intro"));
    }
    intro.push(blank());
    intro.extend(bullet_list(
        "book.dndclasses.class_guidebook.pros",
        "dark_green",
        &info.pros,
    ));
    pages.section(intro);
    pages.section(bullet_list(
        "book.dndclasses.class_guidebook.cons",
        "dark_red",
        &info.cons,
    ));
    let mut special = bullet_list(
        "book.dndclasses.class_guidebook.special",
        "dark_purple",
        &info.special,
    );
    special.push(blank());
    if info.special_on_key {
        let key = styled(
            Text::new(TextContent::Keybind(keys::label(keys::POWER_UP))),
            "dark_purple",
            true,
            false,
        );
        special.push(Text::translate(
            "book.dndclasses.class_guidebook.key",
            vec![key],
        ));
        special.push(blank());
        special.push(styled(
            tr("book.dndclasses.class_guidebook.rebind"),
            "gray",
            false,
            false,
        ));
    } else {
        special.push(tr("book.dndclasses.class_guidebook.passive"));
    }
    pages.section(special);
    role_pages(pages, info);
    if yours {
        abilities_pages(pages, info);
        feats_pages(pages, progress);
    }
    if !info.subclasses.is_empty() {
        pages.section(vec![
            styled(
                tr("book.dndclasses.class_guidebook.subclasses"),
                "dark_aqua",
                true,
                false,
            ),
            Text::translate(
                "book.dndclasses.class_guidebook.subclasses_intro",
                vec![Text::literal(SUBCLASS_LEVEL.to_string())],
            ),
        ]);
        for sub in &info.subclasses {
            let mut lines = vec![styled(Text::literal(&sub.name), "dark_purple", true, false)];
            if yours && progress.class == info.id && progress.has_subclass(&sub.id) {
                lines.push(styled(
                    tr("book.dndclasses.class_guidebook.your_subclass"),
                    "dark_green",
                    false,
                    true,
                ));
            }
            if !sub.flavour.is_empty() {
                lines.push(util::style(Text::literal(&sub.flavour), |s| {
                    s.italic = Some(true)
                }));
            }
            lines.push(blank());
            lines.push(Text::translate(
                "book.dndclasses.class_guidebook.subclass_feature",
                vec![bold(Text::literal(&sub.feature_name))],
            ));
            lines.push(Text::literal(format!("{}.", sub.feature_description)));
            pages.section(lines);
        }
    }
}

fn role_pages(pages: &mut Pages<'_>, info: &ClassInfo) {
    let mut role = vec![
        styled(
            tr("book.dndclasses.class_guidebook.role"),
            "dark_aqua",
            true,
            false,
        ),
        Text::translate(
            "book.dndclasses.class_guidebook.role.primary",
            vec![bold(role_text(info.role))],
        ),
        Text::translate(
            "book.dndclasses.class_guidebook.role.secondary",
            vec![role_text(info.secondary_role)],
        ),
    ];
    if !info.role_blurb.is_empty() {
        role.push(blank());
        role.push(Text::literal(format!(
            "{}.",
            class_info::for_game(&info.role_blurb)
        )));
    }
    role.push(blank());
    role.push(styled(
        tr(&format!("{}.description", info.role.translation_key())),
        "gray",
        false,
        false,
    ));
    role.push(blank());
    role.push(styled(
        tr("book.dndclasses.class_guidebook.role.party"),
        "dark_aqua",
        true,
        false,
    ));
    role.push(tr(&format!("{}.synergy", info.role.translation_key())));
    pages.section(role);
    if !info.obstacles.is_empty() {
        let mut obstacles = bullet_list(
            "book.dndclasses.class_guidebook.obstacles",
            "gold",
            &info.obstacles,
        );
        obstacles.push(blank());
        obstacles.push(styled(
            tr("book.dndclasses.class_guidebook.obstacles.note"),
            "gray",
            false,
            false,
        ));
        pages.section(obstacles);
    }
}

/// D&D ability modifier: (score - 10) / 2, rounded down.
pub fn modifier(score: i32) -> i32 {
    (score - 10).div_euclid(2)
}

fn skill_name(skill: &str) -> Text {
    tr(&format!("skill.dndclasses.{}", skill.to_ascii_lowercase()))
}

fn abilities_pages(pages: &mut Pages<'_>, info: &ClassInfo) {
    let mut lines = vec![styled(
        tr("book.dndclasses.class_guidebook.your_abilities"),
        "dark_aqua",
        true,
        false,
    )];
    for a in Ability::ALL {
        let score = info.abilities.get(a.short_key()).copied().unwrap_or(10);
        let m = modifier(score);
        let value = format!("{score} ({}{m})", if m < 0 { "" } else { "+" });
        lines.push(
            tr(&a.translation_key())
                .append(Text::literal(" "))
                .append(bold(Text::literal(value))),
        );
    }
    lines.push(blank());
    let saves: Vec<Text> = info
        .saves
        .iter()
        .map(|s| {
            tr(&format!(
                "ability.dndclasses.{}.short",
                s.to_ascii_lowercase()
            ))
        })
        .collect();
    lines.push(styled(
        Text::translate("book.dndclasses.class_guidebook.saves", vec![join(saves)]),
        "dark_green",
        false,
        false,
    ));
    // Java lists them in `Skill.values()` order, expertise marked.
    let skills: Vec<Text> = crate::d20::scores::Skill::ALL
        .iter()
        .filter_map(|skill| {
            let has = |list: &[String]| list.iter().any(|s| s.eq_ignore_ascii_case(skill.id()));
            let name = skill_name(skill.id());
            if has(&info.expertise) {
                Some(name.append(Text::literal(" ◆")))
            } else {
                has(&info.skills).then_some(name)
            }
        })
        .collect();
    lines.push(styled(
        Text::translate("book.dndclasses.class_guidebook.skills", vec![join(skills)]),
        "dark_purple",
        false,
        false,
    ));
    pages.section(lines);
    pages.section(vec![Text::translate(
        "book.dndclasses.class_guidebook.ability_points",
        [
            ASI_POINTS_PER_LEVEL,
            ASI_LEVELS[0],
            ASI_LEVELS[1],
            NATURAL_CAP,
        ]
        .iter()
        .map(|n| Text::literal(n.to_string()))
        .collect(),
    )]);
}

/// "a, b, c", or "-" for none.
fn join(parts: Vec<Text>) -> Text {
    if parts.is_empty() {
        return Text::literal("-");
    }
    let mut out = Text::literal("");
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            out = out.append(Text::literal(", "));
        }
        out = out.append(p);
    }
    out
}

fn feats_pages(pages: &mut Pages<'_>, progress: &ClassProgress) {
    let mut lines = vec![
        styled(
            tr("book.dndclasses.class_guidebook.feats"),
            "dark_aqua",
            true,
            false,
        ),
        Text::translate(
            "book.dndclasses.class_guidebook.feats_intro",
            [FEAT_LEVEL, ASI_LEVELS[0], ASI_LEVELS[1], FEAT_COST]
                .iter()
                .map(|n| Text::literal(n.to_string()))
                .collect(),
        ),
    ];
    let feats = *FEATS.read().unwrap_or_else(|e| e.into_inner());
    for feat in feats.map(|f| f(progress)).unwrap_or_default() {
        lines.push(blank());
        let title = format!("{}{}", feat.name, if feat.taken { " (taken)" } else { "" });
        lines.push(styled(
            Text::literal(title),
            if feat.taken {
                "dark_green"
            } else {
                "dark_purple"
            },
            true,
            false,
        ));
        for sentence in split_sentences(&feat.description) {
            lines.push(Text::literal(sentence));
        }
    }
    pages.section(lines);
}

/// Splits after each ". " (Java `split("(?<=\\.) ")`).
pub fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(". ") {
        out.push(rest[..=i].to_owned());
        rest = &rest[i + 2..];
    }
    if !rest.is_empty() {
        out.push(rest.to_owned());
    }
    out
}

fn heritage_pages(pages: &mut Pages<'_>, race: &RaceInfo, ancestry: DragonAncestry) {
    let mut lines = vec![
        styled(
            Text::literal(class_info::race_display_name(race, ancestry)),
            "dark_blue",
            true,
            false,
        ),
        util::style(tr("book.dndclasses.class_guidebook.your_heritage"), |s| {
            s.italic = Some(true)
        }),
        blank(),
        Text::literal(format!("{}.", race.summary)),
        blank(),
        styled(
            Text::translate(
                "book.dndclasses.class_guidebook.abilities",
                vec![Text::literal(race.ability_text())],
            ),
            "dark_aqua",
            false,
            false,
        ),
    ];
    let stats = race.stats.describe();
    if !stats.is_empty() {
        lines.push(styled(
            Text::literal(stats.join(", ")),
            "dark_green",
            false,
            false,
        ));
    }
    pages.section(lines);
    pages.section(bullet_list(
        "book.dndclasses.class_guidebook.traits",
        "dark_purple",
        &race.traits,
    ));
}

fn codex_pages(pages: &mut Pages<'_>, yours: Option<DndClass>) {
    pages.section(vec![
        styled(
            tr("book.dndclasses.class_guidebook.codex"),
            "dark_aqua",
            true,
            false,
        ),
        blank(),
        tr("book.dndclasses.class_guidebook.codex.intro"),
        blank(),
        styled(
            tr("book.dndclasses.class_guidebook.codex.key"),
            "gray",
            false,
            false,
        ),
    ]);
    let codex = *CODEX.read().unwrap_or_else(|e| e.into_inner());
    for block in codex.map(|f| f(pages.host, yours)).unwrap_or_default() {
        pages.block(block);
    }
}

// ---- The screen ----

pub struct Guidebook {
    pages: Option<Vec<Vec<Text>>>,
    page: usize,
    origin: [f32; 2],
}

impl Guidebook {
    pub fn new() -> Self {
        Guidebook {
            pages: None,
            page: 0,
            origin: [0.0, 0.0],
        }
    }

    fn forward(&self) -> [f32; 4] {
        [self.origin[0] + 116.0, self.origin[1] + 157.0, 23.0, 13.0]
    }

    fn backward(&self) -> [f32; 4] {
        [self.origin[0] + 43.0, self.origin[1] + 157.0, 23.0, 13.0]
    }

    fn count(&self) -> usize {
        self.pages.as_ref().map_or(0, Vec::len)
    }
}

impl Default for Guidebook {
    fn default() -> Self {
        Self::new()
    }
}

fn over(r: [f32; 4], m: [f32; 2]) -> bool {
    m[0] >= r[0] && m[0] < r[0] + r[2] && m[1] >= r[1] && m[1] < r[1] + r[3]
}

impl ModScreen for Guidebook {
    fn id(&self) -> &'static str {
        SCREEN_ID
    }

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        if self.pages.is_none() {
            self.pages = Some(build_pages(host));
        }
        let [sw, _] = draw.size();
        self.origin = [((sw - BOOK_SIZE) / 2.0).floor(), 2.0];
        let [x, y] = self.origin;
        let (xi, yi) = (x as i32, y as i32);
        let mut draws = vec![GuiDraw::Blit {
            texture: "minecraft:gui/book".into(),
            blend: Blend::Textured,
            x: xi,
            y: yi,
            w: 192,
            h: 192,
            uv: [0.0, 0.0],
            src: [192, 192],
            tex: [256, 256],
            color: 0xFFFF_FFFF,
        }];
        let count = self.count().max(1);
        let indicator = host
            .text_string(&Text::translate(
                "book.pageIndicator",
                vec![
                    Text::literal((self.page + 1).to_string()),
                    Text::literal(count.to_string()),
                ],
            ))
            .unwrap_or_default();
        let width = draw.text_width(&indicator);
        draws.push(GuiDraw::Text {
            text: Text::literal(indicator),
            x: xi + 192 - 44 - width as i32,
            y: yi + 18,
            color: 0xFF00_0000,
            shadow: false,
        });
        if let Some(page) = self.pages.as_ref().and_then(|p| p.get(self.page)) {
            for (i, line) in page.iter().enumerate() {
                draws.push(GuiDraw::Text {
                    text: line.clone(),
                    x: xi + 36,
                    y: yi + 32 + i as i32 * 9,
                    color: 0xFF00_0000,
                    shadow: false,
                });
            }
        }
        for (rect, shown, sprite) in [
            (self.forward(), self.page + 1 < count, "widget/page_forward"),
            (self.backward(), self.page > 0, "widget/page_backward"),
        ] {
            if shown {
                let sprite = if over(rect, mouse) {
                    format!("{sprite}_highlighted")
                } else {
                    sprite.to_owned()
                };
                draws.push(GuiDraw::AtlasSprite {
                    sprite: format!("minecraft:{sprite}").into(),
                    x: rect[0] as i32,
                    y: rect[1] as i32,
                    w: 23,
                    h: 13,
                    color: 0xFFFF_FFFF,
                });
            }
        }
        let _ = draw.gui_paint(&draws);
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
        if over(self.forward(), mouse) && self.page + 1 < self.count() {
            self.page += 1;
            return true;
        }
        if over(self.backward(), mouse) && self.page > 0 {
            self.page -= 1;
            return true;
        }
        false
    }

    fn key_pressed(&mut self, _host: &dyn ClientHost, key: &str, _modifiers: u32) -> bool {
        match key {
            "key.keyboard.page.up" | "key.keyboard.left" if self.page > 0 => {
                self.page -= 1;
                true
            }
            "key.keyboard.page.down" | "key.keyboard.right" if self.page + 1 < self.count() => {
                self.page += 1;
                true
            }
            _ => false,
        }
    }
}

/// From `right_click_item` on the client: using the guidebook opens it (Java
/// `ClassGuidebookItem.clientOpener`).
pub fn right_click_item(host: &HostSide<'_>, event: &RightClickItemEvent<'_>) -> bool {
    let HostSide::Client(host) = host else {
        return false;
    };
    let is_book = Identifier::parse(ITEM_ID)
        .ok()
        .and_then(|id| host.item_key(&id))
        == Some(event.click.stack.item());
    if is_book {
        screens::open(Box::new(Guidebook::new()));
    }
    is_book
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers() {
        assert_eq!(modifier(10), 0);
        assert_eq!(modifier(15), 2);
        assert_eq!(modifier(8), -1);
        assert_eq!(modifier(7), -2);
    }

    #[test]
    fn sentences() {
        assert_eq!(
            split_sentences("One. Two. Three"),
            vec!["One.", "Two.", "Three"]
        );
        assert_eq!(split_sentences("No split"), vec!["No split"]);
    }

    #[test]
    fn bold_names() {
        let t = with_bold("**Rage** (done) hits hard");
        assert_eq!(t.plain(), "Rage hits hard");
    }
}
