//! Tinker's Goggles (Java `Items/racial/TinkersGoggles`, `TinkersGogglesItem`,
//! `Client/Hud/GogglesHud`; docs/items/tinkers-goggles.md). Whoever wears them and looks at a
//! container block within 6 blocks sees its contents beside the crosshair: like items merged,
//! 9 to a row, at most 27 kinds, refreshed twice a second. A sealed container (loot not rolled
//! yet) shows "Sealed" and is never rolled by peeking. Double chests show both halves.
//!
//! Java had the client ask (`goggles_peek`) and the server answer. Here the server looks for
//! each player from [`tick_player`] (it already did its own raycast before answering) and pushes
//! `dndclasses:goggles_contents`; the client draws the last answer on the `dndclasses:goggles`
//! HUD layer.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    BlockEntityRef, Compound, EquipmentSlot, GuiLayer, GuiLayerDrawEvent, GuiLayerPlacement,
    Identifier, ItemPart, LevelRef, PayloadCodec, PayloadId, PlayerRef, RegisterGuiLayersEvent,
    ServerHost, Tag, Text, ToClient, TooltipEvent,
};

use crate::core::DndRace;
use crate::items::stack;

pub const GOGGLES: &str = "dndclasses:tinkers_goggles";
pub const RANGE: f64 = 6.0;
pub const MAX_ENTRIES: usize = 27;
pub const REFRESH_TICKS: u32 = 10;
pub const PER_ROW: usize = 9;
pub const LAYER: &str = "dndclasses:goggles";
pub const PAYLOAD: &str = "dndclasses:goggles_contents";

/// Block entities that keep an `Items` list but aren't containers (Java: not an `Inventory`).
const NOT_CONTAINERS: [&str; 2] = ["minecraft:campfire", "minecraft:soul_campfire"];

/// One answer: what the goggles show. `visible` false clears the panel.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct GogglesContents {
    pub visible: bool,
    /// The block's id, `minecraft:chest`, for the panel title.
    pub block: String,
    pub sealed: bool,
    pub items: Vec<String>,
    pub counts: Vec<i32>,
}

static TOKEN: OnceLock<ToClient<GogglesContents>> = OnceLock::new();

/// Per player: the block last answered and ticks since.
#[derive(Clone, Copy, Default)]
struct Seen {
    target: Option<[i32; 3]>,
    age: u32,
}

static SEEN: OnceLock<Mutex<HashMap<u128, Seen>>> = OnceLock::new();
/// Client side: the latest answer.
static SHOWN: Mutex<Option<GogglesContents>> = Mutex::new(None);

fn seen() -> &'static Mutex<HashMap<u128, Seen>> {
    SEEN.get_or_init(Default::default)
}

/// One item entry of a container's saved `Items`: id, count, components (Java `canCombine` compares
/// item and NBT).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub count: i32,
    pub components: Option<Tag>,
}

/// The saved `Items` list of a container in slot order (26.3 `{Slot, id, count, components}`;
/// 1.19.4's `Count` too).
pub fn entries(data: &Compound) -> Vec<Entry> {
    let Some(Tag::List(list)) = data.get(&"Items".into()) else {
        return Vec::new();
    };
    let mut out: Vec<(i32, Entry)> = list
        .iter()
        .enumerate()
        .filter_map(|(i, tag)| {
            let Tag::Compound(c) = tag else { return None };
            let id = stack::get_string(c, "id")?;
            let count = c
                .get(&"count".into())
                .or_else(|| c.get(&"Count".into()))
                .and_then(stack::tag_int)
                .unwrap_or(1);
            if id == "minecraft:air" || count <= 0 {
                return None;
            }
            let slot = c
                .get(&"Slot".into())
                .and_then(stack::tag_int)
                .unwrap_or(i as i32);
            Some((
                slot,
                Entry {
                    id,
                    count,
                    components: c.get(&"components".into()).cloned(),
                },
            ))
        })
        .collect();
    out.sort_by_key(|(slot, _)| *slot);
    out.into_iter().map(|(_, e)| e).collect()
}

/// Like items merged, counts summed past a stack, in order of first appearance, at most
/// [`MAX_ENTRIES`] kinds (Java `TinkersGoggles.merge`).
pub fn merge(stacks: impl IntoIterator<Item = Entry>) -> Vec<Entry> {
    let mut merged: Vec<Entry> = Vec::new();
    for s in stacks {
        if let Some(seen) = merged
            .iter_mut()
            .find(|m| m.id == s.id && m.components == s.components)
        {
            seen.count += s.count;
        } else if merged.len() < MAX_ENTRIES {
            merged.push(s);
        }
    }
    merged
}

/// Whether a container's loot table hasn't been rolled yet.
pub fn sealed(data: &Compound) -> bool {
    data.get(&"LootTable".into()).is_some()
}

/// The other half of a double chest from its `type` and `facing` properties (vanilla
/// `ChestBlock.getConnectedDirection`: left -> clockwise of facing, right -> counterclockwise),
/// and whether this half's slots come first (the right half is `DoubleInventory`'s first).
pub fn other_half(pos: [i32; 3], kind: &str, facing: &str) -> Option<([i32; 3], bool)> {
    let clockwise = |f: &str| match f {
        "north" => Some([1, 0]),
        "east" => Some([0, 1]),
        "south" => Some([-1, 0]),
        "west" => Some([0, -1]),
        _ => None,
    };
    let (d, first) = match kind {
        "left" => (clockwise(facing)?, false),
        "right" => {
            let [x, z] = clockwise(facing)?;
            ([-x, -z], true)
        }
        _ => return None,
    };
    Some(([pos[0] + d[0], pos[1], pos[2] + d[1]], first))
}

fn wears(host: &dyn ServerHost, player: PlayerRef) -> bool {
    host.living(player.entity())
        .and_then(|l| l.equipment(host, EquipmentSlot::Head))
        .is_some_and(|s| stack::is(host, &s, GOGGLES))
}

fn container(
    host: &dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
) -> Option<(BlockEntityRef, Compound)> {
    let be = host.block_entity(level, pos)?;
    let kind = be.kind(host)?.id(host);
    let data = be.data(host)?;
    if NOT_CONTAINERS.contains(&kind.as_str())
        || (!data.contains_key(&"Items".into()) && !sealed(&data))
    {
        // TODO(horizon-api): no "is this block entity a Container" query; an empty container that
        // doesn't save an `Items` list reads as not a container.
        return None;
    }
    Some((be, data))
}

/// What `player` sees, `None` when the goggles show nothing (Java `peek`).
fn look(host: &dyn ServerHost, player: PlayerRef) -> Option<([i32; 3], GogglesContents)> {
    let entity = player.entity();
    if !wears(host, player) || entity.spectator(host) == Some(true) {
        return None;
    }
    let level = entity.level(host)?;
    let hit = entity.pick(host, RANGE)?;
    if hit.miss {
        return None;
    }
    let pos = hit.block;
    let (_, data) = container(host, level, pos)?;
    let block = level
        .block(host, pos)
        .map(|b| b.id(host))
        .unwrap_or_default();
    let is_sealed = sealed(&data);
    let mut contents = GogglesContents {
        visible: true,
        block,
        sealed: is_sealed,
        ..Default::default()
    };
    if !is_sealed {
        let mut stacks = entries(&data);
        let kind = level.block_property(host, pos, "type");
        let facing = level.block_property(host, pos, "facing");
        if let (Some(kind), Some(facing)) = (kind, facing)
            && let Some((other, first)) = other_half(pos, &kind, &facing)
            && let Some((_, other_data)) = container(host, level, other)
            && level.block(host, other).map(|b| b.id(host)) == Some(contents.block.clone())
        {
            let rest = entries(&other_data);
            stacks = if first {
                stacks.into_iter().chain(rest).collect()
            } else {
                rest.into_iter().chain(stacks).collect()
            };
        }
        for e in merge(stacks) {
            contents.items.push(e.id);
            contents.counts.push(e.count);
        }
    }
    Some((pos, contents))
}

/// Every server player, every tick (from `player_tick_post`): answers when the target changes or
/// every [`REFRESH_TICKS`], and clears the panel when the player looks away.
pub fn tick_player(host: &mut dyn ServerHost, player: PlayerRef) {
    let seen_now = look(host, player);
    let send = {
        let mut map = seen().lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(player.uuid()).or_default();
        match &seen_now {
            None if entry.target.is_none() => None,
            None => {
                *entry = Seen::default();
                Some(GogglesContents::default())
            }
            Some((pos, contents)) => {
                entry.age += 1;
                if entry.target != Some(*pos) || entry.age >= REFRESH_TICKS {
                    *entry = Seen {
                        target: Some(*pos),
                        age: 0,
                    };
                    Some(contents.clone())
                } else {
                    None
                }
            }
        }
    };
    if let (Some(value), Some(token)) = (send, TOKEN.get()) {
        let _ = token.send(host, player, &value);
    }
}

pub fn forget(player: u128) {
    seen()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&player);
}

/// Client: the panel's layer, above the crosshair.
pub fn register_gui_layers(event: &mut RegisterGuiLayersEvent<'_>) {
    event.layers.push(GuiLayer {
        id: LAYER.into(),
        placement: GuiLayerPlacement::Above("minecraft:crosshair".into()),
    });
}

/// The panel's grid rows for `kinds` items (0 for sealed or empty, which show one text line).
pub fn rows(kinds: usize, sealed: bool) -> usize {
    if sealed || kinds == 0 {
        0
    } else {
        kinds.div_ceil(PER_ROW)
    }
}

/// Client: draws the panel to the right of the crosshair (Java `GogglesHud.render`).
pub fn gui_layer_draw(host: &dyn mod_api::ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
    if event.layer != LAYER {
        return;
    }
    let Some(shown) = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return;
    };
    if !shown.visible {
        return;
    }
    // TODO(horizon-api): Java also hid the panel while a screen is open or the HUD is hidden (F1).
    let draw = &mut *event.draw;
    let [w, h] = draw.size();
    let x = (w / 2.0).floor() + 12.0;
    let y = (h / 2.0).floor() - 8.0;
    let title_key = match shown.block.split_once(':') {
        Some((ns, path)) => format!("block.{ns}.{path}"),
        None => shown.block.clone(),
    };
    let title = host
        .text_string(&Text::translate(title_key, vec![]))
        .unwrap_or_else(|_| shown.block.clone());
    let n = shown.items.len();
    let rows = rows(n, shown.sealed) as f32;
    let width = draw.text_width(&title).max((n.min(PER_ROW) * 18) as f32) + 6.0;
    let height = 13.0 + if rows == 0.0 { 10.0 } else { rows * 18.0 };
    draw.fill([x - 3.0, y - 3.0, x + width, y + height], 0xB010_1418);
    draw.fill([x - 3.0, y - 3.0, x + width, y - 2.0], 0xFFC0_8A3A);
    // Java `formatted(Formatting.GOLD)`.
    draw.text(&title, [x, y], 0xFFFF_AA00, true);
    let line = |key: &str, fallback: &str| {
        host.text_string(&Text::translate(key, vec![]))
            .unwrap_or_else(|_| fallback.into())
    };
    if shown.sealed {
        draw.text(
            &line("hud.dndclasses.goggles.sealed", "Sealed"),
            [x, y + 12.0],
            0xFFA0_A0A0,
            true,
        );
        return;
    }
    if n == 0 {
        draw.text(
            &line("hud.dndclasses.goggles.empty", "Empty"),
            [x, y + 12.0],
            0xFFA0_A0A0,
            true,
        );
        return;
    }
    for (i, (id, count)) in shown.items.iter().zip(&shown.counts).enumerate() {
        let ix = x + ((i % PER_ROW) * 18) as f32;
        let iy = y + 11.0 + ((i / PER_ROW) * 18) as f32;
        if let Some(key) = Identifier::parse(id).ok().and_then(|id| host.item_key(&id)) {
            draw.item(key, [ix, iy], 16.0);
        }
        if *count > 1 {
            // Vanilla's count overlay: bottom-right of the slot, white with shadow.
            let s = count.to_string();
            let tw = draw.text_width(&s);
            draw.text(&s, [ix + 17.0 - tw, iy + 9.0], 0xFFFF_FFFF, true);
        }
    }
}

fn answer(value: GogglesContents) {
    // Java logged each new answer (`[Goggles]`) for the devscripts.
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
}

/// The goggles' tooltip: "Made for Gnomes", then what they do.
struct GogglesPart;

#[mod_api::horizon_part]
impl ItemPart for GogglesPart {
    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if let Some(line) = crate::items::armor::made_for_line(&[DndRace::Gnome]) {
            event.lines.push((line, u32::MAX));
        }
        // TODO(port): Java shows the description only with `FAConfig.showDescriptions()` (the mod config).
        let desc = crate::items::colored(
            Text::translate("item.dndclasses.tinkers_goggles.tooltip", vec![]),
            "gray",
        );
        event.lines.push((desc, u32::MAX));
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let key = r.item_key(GOGGLES);
    r.item_part(key, GogglesPart);
    let mut payloads = r.payload_handlers();
    let mut view = payloads.registrar("1");
    let token =
        view.play_to_client_typed::<GogglesContents>(PayloadId(PAYLOAD.into()), |value, _cx| {
            answer(value);
            Ok(())
        });
    let _ = TOKEN.set(token);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(slot: i8, id: &str, count: i32) -> Tag {
        let mut c = Compound::new();
        c.insert("Slot".into(), Tag::Byte(slot));
        c.insert("id".into(), Tag::String(id.into()));
        c.insert("count".into(), Tag::Int(count));
        Tag::Compound(c)
    }

    fn e(id: &str, count: i32) -> Entry {
        Entry {
            id: id.into(),
            count,
            components: None,
        }
    }

    #[test]
    fn reads_items_in_slot_order() {
        let mut data = Compound::new();
        data.insert(
            "Items".into(),
            Tag::List(vec![
                item(5, "minecraft:dirt", 3),
                item(1, "minecraft:stone", 64),
            ]),
        );
        let got = entries(&data);
        assert_eq!(got, vec![e("minecraft:stone", 64), e("minecraft:dirt", 3)]);
        assert!(!sealed(&data));
    }

    #[test]
    fn merges_past_a_stack_in_first_order() {
        let got = merge([e("a:x", 64), e("a:y", 1), e("a:x", 64)]);
        assert_eq!(got, vec![e("a:x", 128), e("a:y", 1)]);
    }

    #[test]
    fn different_components_stay_apart() {
        let named = Entry {
            components: Some(Tag::Int(1)),
            ..e("a:x", 1)
        };
        assert_eq!(merge([e("a:x", 1), named.clone()]).len(), 2);
    }

    #[test]
    fn caps_kinds_but_still_counts_seen_ones() {
        let mut stacks: Vec<Entry> = (0..30).map(|i| e(&format!("a:i{i}"), 1)).collect();
        stacks.push(e("a:i0", 5));
        let got = merge(stacks);
        assert_eq!(got.len(), MAX_ENTRIES);
        assert_eq!(got[0].count, 6);
    }

    #[test]
    fn double_chest_halves() {
        // Facing north, the left half's partner is east, and the right half comes first.
        assert_eq!(
            other_half([0, 0, 0], "left", "north"),
            Some(([1, 0, 0], false))
        );
        assert_eq!(
            other_half([1, 0, 0], "right", "north"),
            Some(([0, 0, 0], true))
        );
        assert_eq!(
            other_half([0, 0, 0], "left", "east"),
            Some(([0, 0, 1], false))
        );
        assert_eq!(other_half([0, 0, 0], "single", "north"), None);
    }

    #[test]
    fn panel_rows() {
        assert_eq!(rows(0, false), 0);
        assert_eq!(rows(9, false), 1);
        assert_eq!(rows(10, false), 2);
        assert_eq!(rows(27, false), 3);
        assert_eq!(rows(5, true), 0);
    }
}
