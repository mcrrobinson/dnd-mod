//! Which character picker the client shows, and the picker screen itself (Java `PickerFlow`,
//! `CharacterCreationHud`, `RaceSelectionHud`, `ClassSelectionHud`).
//!
//! One screen covers the three Java pickers: race and class together when the player needs both
//! (character creation), the race grid (with the Dragonborn ancestry step) when they need only a
//! race, and the class grid when they need only a class. The summary panel on the right shows
//! the combined result, and Confirm sends one `character_pick`. Escape doesn't close it.

use std::sync::Mutex;

use mod_api::{ClientHost, DrawContext, Identifier, Text, VarInt};

use crate::core::{Ability, DndClass, DndRace};
use crate::systems::class_info::{self, DragonAncestry, PartyRole};
use crate::systems::class_stats;
use crate::systems::payloads::{self, CharacterPick, CharacterState};

use super::hud::tr;
use super::screens::{self, ModScreen};

pub const SCREEN_ID: &str = "character_picker";

/// Class buttons in the Java picker's order, with their icon items.
pub const CLASSES: [(DndClass, &str); 15] = [
    (DndClass::Wizard, "minecraft:bamboo"),
    (DndClass::Barbarian, "minecraft:cobweb"),
    (DndClass::Rogue, "minecraft:poisonous_potato"),
    (DndClass::Bard, "minecraft:nether_brick"),
    (DndClass::Cleric, "minecraft:chainmail_chestplate"),
    (DndClass::Druid, "minecraft:glowstone"),
    (DndClass::Fighter, "minecraft:gold_block"),
    (DndClass::Monk, "minecraft:book"),
    (DndClass::Paladin, "minecraft:kelp"),
    (DndClass::Ranger, "minecraft:bow"),
    (DndClass::Necromancer, "minecraft:wither_rose"),
    (DndClass::Warlock, "minecraft:fire_charge"),
    (DndClass::Artificer, "minecraft:crafting_table"),
    (DndClass::BloodHunter, "minecraft:redstone"),
    (DndClass::Alchemist, "minecraft:potion"),
];

const ANCESTRIES: [(DragonAncestry, &str); 3] = [
    (DragonAncestry::Ember, "minecraft:fire_charge"),
    (DragonAncestry::Frost, "minecraft:snowball"),
    (DragonAncestry::Storm, "minecraft:trident"),
];

const WIDE_MIN_WIDTH: f32 = 600.0;
const COLUMNS: usize = 4;
const GAP: f32 = 2.0;
const ROW: f32 = 20.0 + GAP;
const SELECTED: u32 = 0xFFFF_D24A;

// ---- Flow ----

#[derive(Default)]
struct Flow {
    /// Last class the server told us; `None` before the first answer.
    known_class: Option<DndClass>,
    race_prompt: bool,
    /// An answer to our pick is on its way: keep the screen as it is until it comes.
    awaiting: bool,
}

static FLOW: Mutex<Option<Flow>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Race and class together.
    Both,
    RaceOnly,
    ClassOnly,
}

/// Which picker the flags call for.
pub fn wanted(race_prompt: bool, class: Option<DndClass>) -> Option<Mode> {
    let need_class = class == Some(DndClass::None);
    match (race_prompt, need_class) {
        // Before the class is known it follows straight away; wait for it.
        (true, _) if class.is_none() => None,
        (true, true) => Some(Mode::Both),
        (true, false) => Some(Mode::RaceOnly),
        (false, true) => Some(Mode::ClassOnly),
        (false, false) => None,
    }
}

/// The server's class/race state arrived (join, respawn, or the answer to a pick).
pub fn on_state(state: CharacterState) {
    let (want, was_awaiting) = {
        let mut guard = FLOW.lock().unwrap_or_else(|e| e.into_inner());
        let flow = guard.get_or_insert_with(Flow::default);
        flow.known_class = DndClass::from_value(state.class.0);
        flow.race_prompt = state.race_prompt && state.race.0 == DndRace::None.value();
        let was = flow.awaiting;
        flow.awaiting = false;
        (wanted(flow.race_prompt, flow.known_class), was)
    };
    let _ = was_awaiting;
    match want {
        None => {
            if screens::is_open(SCREEN_ID) {
                screens::close();
            }
        }
        Some(mode) => {
            let showing = PICKER_MODE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .filter(|_| screens::is_open(SCREEN_ID));
            if showing != Some(mode) {
                screens::open(Box::new(Picker::new(mode)));
            } else {
                // Same picker: let the player pick again (a refused pick).
                PICKER_RESET.lock().map(|mut r| *r = true).ok();
            }
        }
    }
}

/// Forget everything when leaving a world.
pub fn reset() {
    *FLOW.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

static PICKER_MODE: Mutex<Option<Mode>> = Mutex::new(None);
static PICKER_RESET: Mutex<bool> = Mutex::new(false);

// ---- The screen ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub race: DndRace,
    pub ancestry: DragonAncestry,
    pub class: DndClass,
    pub ancestry_step: bool,
    pub sent: bool,
}

impl Choice {
    pub fn complete(&self, mode: Mode) -> bool {
        let race_ok = self.race != DndRace::None
            && self.race.has_ancestry() == (self.ancestry != DragonAncestry::None);
        let class_ok = self.class != DndClass::None;
        match mode {
            Mode::Both => race_ok && class_ok,
            Mode::RaceOnly => race_ok,
            Mode::ClassOnly => class_ok,
        }
    }
}

#[derive(Clone, Copy)]
enum Target {
    Race(DndRace),
    Ancestry(DragonAncestry),
    Back,
    Class(DndClass),
    Confirm,
}

struct Picker {
    mode: Mode,
    choice: Choice,
    /// Hit boxes from the last frame.
    buttons: Vec<([f32; 4], Target)>,
}

impl Picker {
    fn new(mode: Mode) -> Self {
        *PICKER_MODE.lock().unwrap_or_else(|e| e.into_inner()) = Some(mode);
        Self {
            mode,
            choice: Choice::default(),
            buttons: Vec::new(),
        }
    }

    fn click(&mut self, target: Target) {
        match target {
            Target::Race(race) => {
                if self.choice.race != race {
                    self.choice.ancestry = DragonAncestry::None;
                }
                self.choice.race = race;
                self.choice.ancestry_step = race.has_ancestry();
            }
            Target::Ancestry(a) => self.choice.ancestry = a,
            Target::Back => self.choice.ancestry_step = false,
            Target::Class(c) => self.choice.class = c,
            Target::Confirm => {
                if self.choice.complete(self.mode) && !self.choice.sent {
                    self.choice.sent = true;
                    if let Some(flow) = FLOW.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                        flow.awaiting = true;
                    }
                    let pick = CharacterPick {
                        race: VarInt(if self.mode == Mode::ClassOnly {
                            0
                        } else {
                            self.choice.race.value()
                        }),
                        ancestry: VarInt(if self.mode == Mode::ClassOnly {
                            0
                        } else {
                            self.choice.ancestry.value()
                        }),
                        class: VarInt(if self.mode == Mode::RaceOnly {
                            0
                        } else {
                            self.choice.class.value()
                        }),
                    };
                    super::outbox::queue(move |host| payloads::send_character_pick(host, pick));
                }
            }
        }
    }
}

fn item_icon(host: &dyn ClientHost, draw: &mut dyn DrawContext, id: &str, at: [f32; 2]) {
    if let Some(key) = Identifier::parse(id).ok().and_then(|id| host.item_key(&id)) {
        draw.item(key, at, 16.0);
    }
}

/// `minecraft:textures/item/wheat.png` -> `minecraft:wheat` (race_info.json icons).
pub fn icon_item(texture: &str) -> String {
    let (ns, path) = texture.split_once(':').unwrap_or(("minecraft", texture));
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_end_matches(".png");
    let name = name.strip_suffix("_front").unwrap_or(name);
    format!("{ns}:{name}")
}

fn frame(draw: &mut dyn DrawContext, r: [f32; 4]) {
    let [x, y, w, h] = r;
    draw.fill([x - 1.0, y - 1.0, w + 2.0, 1.0], SELECTED);
    draw.fill([x - 1.0, y + h, w + 2.0, 1.0], SELECTED);
    draw.fill([x - 1.0, y, 1.0, h], SELECTED);
    draw.fill([x + w, y, 1.0, h], SELECTED);
}

fn over(r: [f32; 4], m: [f32; 2]) -> bool {
    m[0] >= r[0] && m[0] < r[0] + r[2] && m[1] >= r[1] && m[1] < r[1] + r[3]
}

impl ModScreen for Picker {
    fn id(&self) -> &'static str {
        SCREEN_ID
    }

    fn closes_on_escape(&self) -> bool {
        false
    }

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        if std::mem::take(&mut *PICKER_RESET.lock().unwrap_or_else(|e| e.into_inner())) {
            self.choice.sent = false;
        }
        let [sw, sh] = draw.size();
        let wide = sw >= WIDE_MIN_WIDTH;
        let button_w = if wide { 98.0 } else { 20.0 };
        let grid_w = COLUMNS as f32 * button_w + (COLUMNS as f32 - 1.0) * GAP;
        let show_race = self.mode != Mode::ClassOnly;
        let show_class = self.mode != Mode::RaceOnly;
        let summary_w = (sw - grid_w - 34.0).clamp(140.0, if wide { 230.0 } else { 200.0 });
        let race_rows = if show_race { 2.0 * ROW + 16.0 } else { 0.0 };
        let class_rows = if show_class { 4.0 * ROW + 12.0 } else { 0.0 };
        let total_w = grid_w + 8.0 + summary_w;
        let total_h = 14.0 + race_rows + class_rows + 24.0;
        let x0 = ((sw - total_w) / 2.0).floor();
        let y0 = ((sh - total_h) / 2.0).max(4.0).floor();
        draw.draw_menu_background([0.0, 0.0, sw, sh], true);
        self.buttons.clear();
        let title = match self.mode {
            Mode::Both => tr(host, "gui.dndclasses.character_picker.title"),
            Mode::RaceOnly => tr(host, "gui.dndclasses.race_picker.title"),
            // The Java class picker's literal heading.
            Mode::ClassOnly => "Classes".to_owned(),
        };
        draw.text(&title, [x0, y0], 0xFFFF_FFFF, true);
        let mut tooltip: Option<Vec<Text>> = None;
        let mut y = y0 + 14.0;
        if show_race {
            let label = if !self.choice.ancestry_step {
                "gui.dndclasses.character_picker.race"
            } else {
                "gui.dndclasses.race_picker.ancestry"
            };
            draw.text(&tr(host, label), [x0, y], 0xFFE0_E0E0, false);
            let race_y = y + 12.0;
            if self.choice.ancestry_step {
                let w = ((grid_w - 2.0 * GAP) / 3.0).floor();
                for (i, (a, icon)) in ANCESTRIES.iter().enumerate() {
                    let r = [x0 + i as f32 * (w + GAP), race_y, w, 20.0];
                    let key = format!("race.dndclasses.ancestry.{}", a.id());
                    let label = if wide {
                        Text::translate(&key, vec![])
                    } else {
                        Text::literal("")
                    };
                    let _ = draw.widget_button(r, &label, true, over(r, mouse));
                    item_icon(host, draw, icon, [r[0] + 2.0, r[1] + 2.0]);
                    if self.choice.ancestry == *a {
                        frame(draw, r);
                    }
                    if over(r, mouse) {
                        tooltip = Some(vec![
                            Text::translate(&key, vec![]),
                            Text::translate(format!("{key}.tooltip"), vec![]),
                        ]);
                    }
                    self.buttons.push((r, Target::Ancestry(*a)));
                }
                let r = [
                    x0,
                    race_y + ROW,
                    if wide { button_w } else { 2.0 * button_w + GAP },
                    20.0,
                ];
                let _ = draw.widget_button(
                    r,
                    &Text::translate("gui.back", vec![]),
                    true,
                    over(r, mouse),
                );
                self.buttons.push((r, Target::Back));
            } else {
                for (i, info) in class_info::races().iter().enumerate() {
                    let r = [
                        x0 + (i % COLUMNS) as f32 * (button_w + GAP),
                        race_y + (i / COLUMNS) as f32 * ROW,
                        button_w,
                        20.0,
                    ];
                    let label = if wide {
                        Text::translate(format!("race.dndclasses.{}", info.id.id()), vec![])
                    } else {
                        Text::literal("")
                    };
                    let _ = draw.widget_button(r, &label, true, over(r, mouse));
                    item_icon(host, draw, &icon_item(&info.icon), [r[0] + 2.0, r[1] + 2.0]);
                    if self.choice.race == info.id {
                        frame(draw, r);
                    }
                    if over(r, mouse) {
                        tooltip = Some(race_tooltip(info));
                    }
                    self.buttons.push((r, Target::Race(info.id)));
                }
            }
            y = race_y + 2.0 * ROW + 4.0;
        }
        if show_class {
            draw.text(
                &tr(host, "gui.dndclasses.character_picker.class"),
                [x0, y],
                0xFFE0_E0E0,
                false,
            );
            let class_y = y + 12.0;
            for (i, (class, icon)) in CLASSES.iter().enumerate() {
                let r = [
                    x0 + (i % COLUMNS) as f32 * (button_w + GAP),
                    class_y + (i / COLUMNS) as f32 * ROW,
                    button_w,
                    20.0,
                ];
                let label = if wide {
                    Text::translate(format!("class.dndclasses.{}", class.id()), vec![])
                } else {
                    Text::literal("")
                };
                let _ = draw.widget_button(r, &label, true, over(r, mouse));
                item_icon(host, draw, icon, [r[0] + 2.0, r[1] + 2.0]);
                if wide && let Some(info) = class_info::class(*class) {
                    role_icon(draw, info.role, [r[0] + r[2] - 9.0, r[1] + 2.0]);
                }
                if self.choice.class == *class {
                    frame(draw, r);
                }
                if over(r, mouse) {
                    tooltip = class_info::class(*class).map(class_tooltip);
                }
                self.buttons.push((r, Target::Class(*class)));
            }
            y = class_y + 4.0 * ROW - GAP;
        }
        // Summary panel.
        let sx = x0 + grid_w + 8.0;
        let top = y0 + 14.0;
        let panel = [sx, top, summary_w, y - top];
        draw.fill(panel, 0xFF8B_8B8B);
        draw.fill(
            [sx + 1.0, top + 1.0, summary_w - 2.0, y - top - 2.0],
            0xFF1E_1E1E,
        );
        let mut lines = summary(&self.choice, true);
        let wrap = (summary_w - 8.0) as i32;
        let mut wrapped = wrap_all(host, &lines, wrap);
        if wrapped.len() as f32 * 10.0 > panel[3] - 8.0 {
            lines = summary(&self.choice, false);
            wrapped = wrap_all(host, &lines, wrap);
        }
        let mut ly = top + 4.0;
        for line in wrapped {
            if ly + 9.0 > top + panel[3] - 4.0 {
                break;
            }
            let _ = draw.gui_paint(&[mod_api::GuiDraw::Text {
                text: line,
                x: (sx + 4.0) as i32,
                y: ly as i32,
                color: 0xFFFF_FFFF,
                shadow: true,
            }]);
            ly += 10.0;
        }
        if over(panel, mouse)
            && (self.choice.race != DndRace::None || self.choice.class != DndClass::None)
        {
            tooltip = Some(summary(&self.choice, true));
        }
        let confirm = [sx, y + 4.0, summary_w, 20.0];
        let active = self.choice.complete(self.mode) && !self.choice.sent;
        let _ = draw.widget_button(
            confirm,
            &Text::translate("gui.dndclasses.character_picker.confirm", vec![]),
            active,
            active && over(confirm, mouse),
        );
        if active {
            self.buttons.push((confirm, Target::Confirm));
        }
        if wide && self.mode == Mode::Both {
            draw.text(
                &tr(host, "gui.dndclasses.character_picker.hint"),
                [x0, y + 10.0],
                0xFFA0_A0A0,
                false,
            );
        }
        if let Some(lines) = tooltip {
            let lines = wrap_all(host, &lines, 200);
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
        if let Some((_, target)) = self.buttons.iter().find(|(r, _)| over(*r, mouse)).copied() {
            self.click(target);
            return true;
        }
        false
    }

    fn closed(&mut self) {
        *PICKER_MODE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn wrap_all(host: &dyn ClientHost, lines: &[Text], width: i32) -> Vec<Text> {
    lines
        .iter()
        .flat_map(|l| {
            host.text_split(l, width)
                .unwrap_or_else(|_| vec![l.clone()])
        })
        .collect()
}

/// Role icons: 7x7 cells of `textures/gui/roles.png` (see the assets contract in the report).
pub(crate) fn role_icon(draw: &mut dyn DrawContext, role: PartyRole, at: [f32; 2]) {
    let s = PartyRole::ICON_SIZE as f32;
    draw.sprite(
        "dndclasses:gui/roles",
        [role.icon_u() as f32, 0.0, s, s],
        [at[0], at[1], s, s],
        None,
    );
}

fn styled(text: Text, color: &str) -> Text {
    crate::systems::util::style(text, |s| s.color = Some(color.to_owned()))
}

pub fn role_text(role: PartyRole) -> Text {
    styled(
        Text::translate(role.translation_key(), vec![]),
        &format!("#{:06X}", role.color()),
    )
}

fn race_tooltip(info: &class_info::RaceInfo) -> Vec<Text> {
    let mut lines = vec![
        crate::systems::util::style(styled(Text::literal(&info.name), "gold"), |s| {
            s.bold = Some(true)
        }),
        crate::systems::util::style(styled(Text::literal(&info.summary), "gray"), |s| {
            s.italic = Some(true)
        }),
        styled(
            Text::translate(
                "gui.dndclasses.race_picker.abilities",
                vec![Text::literal(info.ability_text())],
            ),
            "aqua",
        ),
    ];
    for stat in info.stats.describe() {
        lines.push(styled(Text::literal(stat), "green"));
    }
    lines.push(styled(
        Text::translate("gui.dndclasses.race_picker.traits", vec![]),
        "dark_purple",
    ));
    for t in info.traits_for_game() {
        lines.push(styled(Text::literal(format!("• {t}")), "light_purple"));
    }
    lines
}

/// The class picker's tooltip (Java `RoleButton`): name, roles, pros, cons, special.
fn class_tooltip(info: &class_info::ClassInfo) -> Vec<Text> {
    let mut lines = vec![
        crate::systems::util::style(styled(Text::literal(&info.name), "gold"), |s| {
            s.bold = Some(true)
        }),
        styled(
            Text::translate(
                "gui.dndclasses.class_picker.role",
                vec![role_text(info.role), role_text(info.secondary_role)],
            ),
            "gray",
        ),
    ];
    if !info.role_blurb.is_empty() {
        lines.push(crate::systems::util::style(
            styled(Text::literal(&info.role_blurb), "gray"),
            |s| s.italic = Some(true),
        ));
    }
    for p in &info.pros {
        lines.push(styled(
            Text::literal(format!("+ {}", class_info::for_game(p))),
            "green",
        ));
    }
    for c in &info.cons {
        lines.push(styled(
            Text::literal(format!("- {}", class_info::for_game(c))),
            "red",
        ));
    }
    for s in &info.special {
        lines.push(styled(
            Text::literal(format!("★ {}", class_info::for_game(s))),
            "yellow",
        ));
    }
    lines
}

/// "**Darkvision**: caves are dim" -> "Darkvision".
pub fn trait_name(t: &str) -> String {
    match t
        .find("**")
        .and_then(|s| t[s + 2..].find("**").map(|e| (s, s + 2 + e)))
    {
        Some((s, e)) => t[s + 2..e].to_owned(),
        None => class_info::for_game(t),
    }
}

fn number(v: f64) -> String {
    if v == v.floor() {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// D&D ability modifier.
pub fn modifier(score: i32) -> i32 {
    (score - 10).div_euclid(2)
}

/// The summary panel's lines; `full` false shows only trait names.
pub fn summary(choice: &Choice, full: bool) -> Vec<Text> {
    let mut lines = Vec::new();
    let race = class_info::race(choice.race);
    let class = class_info::class(choice.class);
    if race.is_none() && class.is_none() {
        lines.push(styled(
            Text::translate("gui.dndclasses.character_picker.empty", vec![]),
            "gray",
        ));
    } else {
        let race_name = race.map_or_else(
            || "?".to_owned(),
            |r| class_info::race_display_name(r, choice.ancestry),
        );
        let class_name = class.map_or_else(|| "?".to_owned(), |c| c.name.clone());
        lines.push(crate::systems::util::style(
            styled(Text::literal(format!("{race_name} {class_name}")), "gold"),
            |s| s.bold = Some(true),
        ));
    }
    if let Some(c) = class {
        lines.push(styled(
            Text::translate(
                "gui.dndclasses.class_picker.role",
                vec![role_text(c.role), role_text(c.secondary_role)],
            ),
            "gray",
        ));
    }
    let stats = race.map(|r| r.stats).unwrap_or_default();
    let hearts = (class_stats::max_health(choice.class) + stats.max_health) / 2.0;
    let speed = (class_stats::movement_speed(choice.class) * (1.0 + stats.speed)
        / class_stats::movement_speed(DndClass::None)
        * 100.0)
        .round() as i64
        - 100;
    lines.push(styled(
        Text::translate(
            "gui.dndclasses.character_picker.body",
            vec![
                Text::literal(number(hearts)),
                Text::literal(format!("{}{speed}", if speed >= 0 { "+" } else { "" })),
            ],
        ),
        "green",
    ));
    for extra in stats.describe() {
        if !extra.starts_with("Speed") && !extra.starts_with("Max health") {
            lines.push(styled(Text::literal(extra), "green"));
        }
    }
    lines.push(styled(
        Text::translate("gui.dndclasses.character_picker.abilities", vec![]),
        "white",
    ));
    let mut row = Text::literal("");
    for (n, ability) in Ability::ALL.iter().enumerate() {
        let bonus = race
            .and_then(|r| {
                r.ability_bonuses
                    .iter()
                    .find(|(a, _)| a == ability.short_key())
                    .map(|(_, b)| *b)
            })
            .unwrap_or(0);
        // TODO(merge): d20 — the Java reads `ClassAbilities.of(class).score`, which defaults the
        // array for a classless pick; this uses class_info.json's array, 10 when absent.
        let base = class
            .and_then(|c| c.abilities.get(ability.short_key()).copied())
            .unwrap_or(10);
        let score = base + bonus;
        let m = modifier(score);
        row = row.append(styled(
            Text::literal(format!(
                "{} {score} ({}{m})",
                ability.short_key(),
                if m >= 0 { "+" } else { "" }
            )),
            if bonus > 0 { "aqua" } else { "gray" },
        ));
        if (n + 1) % 3 == 0 {
            lines.push(row);
            row = Text::literal("");
        } else {
            row = row.append(Text::literal("  "));
        }
    }
    if let Some(r) = race {
        lines.push(styled(
            Text::translate("gui.dndclasses.race_picker.traits", vec![]),
            "dark_purple",
        ));
        for t in &r.traits {
            let text = if full {
                class_info::for_game(t)
            } else {
                trait_name(t)
            };
            lines.push(styled(Text::literal(format!("• {text}")), "light_purple"));
        }
    }
    if let Some(c) = class
        && let Some(first) = c.special.first()
    {
        let text = if full {
            class_info::for_game(first)
        } else {
            trait_name(first)
        };
        lines.push(styled(Text::literal(format!("★ {text}")), "yellow"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wanted_picker() {
        assert_eq!(wanted(true, None), None);
        assert_eq!(wanted(true, Some(DndClass::None)), Some(Mode::Both));
        assert_eq!(wanted(true, Some(DndClass::Bard)), Some(Mode::RaceOnly));
        assert_eq!(wanted(false, Some(DndClass::None)), Some(Mode::ClassOnly));
        assert_eq!(wanted(false, Some(DndClass::Bard)), None);
        assert_eq!(wanted(false, None), None);
    }

    #[test]
    fn choice_completion() {
        let mut c = Choice {
            race: DndRace::Dragonborn,
            class: DndClass::Bard,
            ..Default::default()
        };
        assert!(!c.complete(Mode::Both));
        assert!(c.complete(Mode::ClassOnly));
        c.ancestry = DragonAncestry::Storm;
        assert!(c.complete(Mode::Both));
    }

    #[test]
    fn summary_numbers() {
        let c = Choice {
            race: DndRace::Elf,
            class: DndClass::Barbarian,
            ..Default::default()
        };
        let lines: Vec<String> = summary(&c, false).iter().map(Text::plain).collect();
        assert_eq!(lines[0], "Elf Barbarian");
        // Barbarian STR 15, Elf DEX 13+2.
        assert!(
            lines
                .iter()
                .any(|l| l.contains("STR 15 (+2)") && l.contains("DEX 15 (+2)"))
        );
    }

    #[test]
    fn helpers() {
        assert_eq!(
            icon_item("minecraft:textures/item/wheat.png"),
            "minecraft:wheat"
        );
        assert_eq!(
            icon_item("minecraft:textures/block/crafting_table_front.png"),
            "minecraft:crafting_table"
        );
        assert_eq!(trait_name("**Darkvision**: caves are dim"), "Darkvision");
        assert_eq!(modifier(9), -1);
        assert_eq!(modifier(15), 2);
    }
}
