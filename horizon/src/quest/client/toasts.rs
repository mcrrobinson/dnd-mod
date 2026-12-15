//! Toasts (top-right, like advancements) when a quest starts, a stage is completed or a quest is finished
//! (Java `QuestToasts`). Worked out on the client by comparing one sync with the next; no sound of their own.
//!
//! TODO(horizon-api): mods can't add toasts to the game's toast queue (`toast_add` only filters), so these
//! are drawn on a HUD layer with the vanilla toast's slide and 5 s life; they hide with the HUD (F1).

use std::sync::Mutex;

use mod_api::{ClientHost, DrawContext, GuiLayerPlacement, Identifier, Text};

use super::ui;
use crate::quest::sync::{ActiveView, QuestView};
use crate::quest::util::{Color, TextExt};

const WIDTH: f32 = 160.0;
const HEIGHT: f32 = 32.0;
/// 5000 ms.
const LIFE_TICKS: u32 = 100;
/// Vanilla's 600 ms slide.
const SLIDE_TICKS: f32 = 12.0;
/// Vanilla shows at most 5 at once.
const VISIBLE: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Started,
    Stage,
    Finished,
}

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Kind::Started => "quest.dndclasses.toast.started",
            Kind::Stage => "quest.dndclasses.toast.stage",
            Kind::Finished => "quest.dndclasses.toast.finished",
        }
    }

    fn color(self) -> u32 {
        match self {
            Kind::Started => 0xFFFF_FF55,
            Kind::Stage => 0xFF55_FF55,
            Kind::Finished => 0xFFFF_AA00,
        }
    }

    fn icon(self) -> &'static str {
        if self == Kind::Finished { "minecraft:emerald" } else { "minecraft:writable_book" }
    }
}

struct Toast {
    kind: Kind,
    title: Text,
    age: u32,
}

static TOASTS: Mutex<Vec<Toast>> = Mutex::new(Vec::new());

pub fn register() {
    crate::client::hud::add_layer("quest_toasts", GuiLayerPlacement::Above("dndclasses:quest_tracker".into()), draw);
}

pub fn clear() {
    TOASTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The toasts one sync to the next calls for, oldest first.
pub fn changes(before: &QuestView, after: &QuestView) -> Vec<(Kind, Text)> {
    let find = |list: &[ActiveView], instance: i32| list.iter().find(|q| q.instance == instance).cloned();
    let mut out = Vec::new();
    for quest in &after.active {
        match find(&before.active, quest.instance) {
            // A fork (leaving the party) gets a new instance of a quest you already had: no toast for that.
            None if !before.active.iter().any(|o| o.quest == quest.quest) => out.push((Kind::Started, quest.title.clone())),
            Some(old) if quest.stage > old.stage => out.push((Kind::Stage, old.stage_title.clone())),
            _ => {}
        }
    }
    for old in &before.active {
        if find(&after.active, old.instance).is_none()
            && !after.active.iter().any(|q| q.quest == old.quest)
            && after.finished.iter().any(|d| d.quest == old.quest)
        {
            out.push((Kind::Finished, old.title.clone()));
        }
    }
    out
}

pub fn on_sync(before: &QuestView, after: &QuestView) {
    let mut toasts = TOASTS.lock().unwrap_or_else(|e| e.into_inner());
    for (kind, title) in changes(before, after) {
        log::info!("[Quests] toast: {kind:?} {}", title.plain());
        toasts.push(Toast { kind, title, age: 0 });
    }
}

/// Ages the shown toasts and drops the finished ones; the queue waits behind the visible five.
pub fn tick() {
    let mut toasts = TOASTS.lock().unwrap_or_else(|e| e.into_inner());
    for t in toasts.iter_mut().take(VISIBLE) {
        t.age += 1;
    }
    toasts.retain(|t| t.age < LIFE_TICKS + SLIDE_TICKS as u32);
}

fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    let toasts = TOASTS.lock().unwrap_or_else(|e| e.into_inner());
    let [screen_width, _] = draw.size();
    for (slot, t) in toasts.iter().take(VISIBLE).enumerate() {
        // Slides in over the first 600 ms and out after the life.
        let shown = if t.age < SLIDE_TICKS as u32 {
            t.age as f32 / SLIDE_TICKS
        } else if t.age >= LIFE_TICKS {
            1.0 - (t.age - LIFE_TICKS) as f32 / SLIDE_TICKS
        } else {
            1.0
        };
        let x = screen_width - WIDTH * shown.clamp(0.0, 1.0);
        let y = slot as f32 * HEIGHT;
        draw.gui_nine_slice("toast/advancement", [x, y, WIDTH, HEIGHT], 0xFFFF_FFFF);
        ui::text(draw, &Text::translate(t.kind.key(), vec![]), [x + 30.0, y + 7.0], t.kind.color(), false);
        let line = ui::fit(host, &t.title.clone().color(Color::White), (WIDTH - 30.0 - 6.0) as i32);
        ui::text(draw, &line, [x + 30.0, y + 18.0], 0xFFFF_FFFF, false);
        if let Some(item) = Identifier::parse(t.kind.icon()).ok().and_then(|id| host.item_key(&id)) {
            draw.item(item, [x + 8.0, y + 8.0], 16.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::sync::FinishedView;
    use crate::quest::util::lit;

    fn active(instance: i32, quest: &str, stage: i32) -> ActiveView {
        ActiveView { instance, quest: quest.into(), title: lit(quest), stage, stage_title: lit(format!("{quest} {stage}")), ..Default::default() }
    }

    #[test]
    fn toasts_follow_the_java_rules() {
        let before = QuestView { active: vec![active(1, "a", 0), active(2, "b", 1)], finished: vec![] };
        let after = QuestView {
            active: vec![active(1, "a", 1), active(3, "c", 0)],
            finished: vec![FinishedView { quest: "b".into(), ..Default::default() }],
        };
        let kinds: Vec<(Kind, String)> = changes(&before, &after).into_iter().map(|(k, t)| (k, t.plain())).collect();
        assert_eq!(kinds, vec![(Kind::Stage, "a 0".into()), (Kind::Started, "c".into()), (Kind::Finished, "b".into())]);
        // A fork: a new instance of a quest already held is no new quest.
        let fork = QuestView { active: vec![active(9, "a", 0), active(2, "b", 1)], finished: vec![] };
        assert!(changes(&before, &fork).is_empty());
    }
}
