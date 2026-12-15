//! The Attunement Table's Magic Items tab (Java `MagicItemsTab` + `AttunementSnapshot`), drawn inside
//! the skill tree screen's panel: the player's bonds (carried, missing or cursed, with Unattune /
//! Release), the magic items they carry (Identify, Attune and, for a Forge Cleric, Bless +1), and the
//! 3 s channel bar.
//!
//! The server works out every row's status and buttons ([`snapshot`]) and sends it while the tab is
//! open (the client asks a few times a second); the client only draws it with the stacks from its own
//! inventory. Buttons send requests and the server checks everything again.

use std::sync::Mutex;

use mod_api::{
    ClientHost, DrawContext, IPayloadContext, PayloadCodec, PayloadId, PlayerRef, Registrar,
    ServerHost, Text, ToClient, ToServer, VarInt,
};

use super::tier::MagicKind;
use super::{attunement, data, forge, identify, inv, registry};

pub const SNAPSHOT_PAYLOAD: &str = "dndclasses:attunement_sync";
pub const ACTION_PAYLOAD: &str = "dndclasses:magic_items_action";

const BOND_ROW: f32 = 12.0;
const ITEM_ROW: f32 = 18.0;
const BUTTON_WIDTH: f32 = 46.0;
const GOLD: u32 = 0xFFE0_B040;
const BORDER: u32 = 0xFF6B_4FA0;
const ROW: u32 = 0xFF18_181E;
/// The client asks for a fresh snapshot every this many frames while the tab is drawn.
const REFRESH_FRAMES: u32 = 10;

/// What a button asks the server for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Refresh,
    Attune(u32),
    Identify(u32),
    Bless(u32),
    Release(u128),
}

impl Action {
    fn to_wire(self) -> ActionPacket {
        let (action, slot, uuid) = match self {
            Action::Refresh => (0, 0, 0),
            Action::Attune(s) => (1, s, 0),
            Action::Identify(s) => (2, s, 0),
            Action::Bless(s) => (3, s, 0),
            Action::Release(u) => (4, 0, u),
        };
        ActionPacket {
            action: VarInt(action),
            slot: VarInt(slot as i32),
            uuid: format!("{uuid:032x}"),
        }
    }

    fn from_wire(p: &ActionPacket) -> Option<Action> {
        let slot = u32::try_from(p.slot.0).ok()?;
        Some(match p.action.0 {
            0 => Action::Refresh,
            1 => Action::Attune(slot),
            2 => Action::Identify(slot),
            3 => Action::Bless(slot),
            4 => Action::Release(u128::from_str_radix(&p.uuid, 16).ok()?),
            _ => return None,
        })
    }
}

#[derive(PayloadCodec, Clone, Debug, PartialEq)]
pub struct ActionPacket {
    pub action: VarInt,
    pub slot: VarInt,
    pub uuid: String,
}

/// A bond row's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BondStatus {
    Carried,
    Missing,
    Cursed,
}

/// A carried item row's status (Java's status texts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemStatus {
    None,
    Attuning,
    Attuned,
    Someones,
    NotYourClass,
    NoAttunement,
}

pub const BUTTON_IDENTIFY: u8 = 1;
pub const BUTTON_ATTUNE: u8 = 2;
pub const BUTTON_BLESS: u8 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BondRow {
    pub uuid: u128,
    /// Translation key or custom name (see [`attunement::bond_name`]).
    pub name: String,
    pub status: BondStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRow {
    pub slot: u32,
    pub status: ItemStatus,
    pub buttons: u8,
}

/// Java `AttunementSnapshot`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub slots: usize,
    pub bonds: Vec<BondRow>,
    pub items: Vec<ItemRow>,
    /// The channelling slot and ticks left.
    pub channel: Option<(u32, i64)>,
    /// 0 not a Forge Cleric, 1 the blessing is ready, 2 used until a long rest.
    pub forge: i32,
}

#[derive(PayloadCodec, Clone, Debug, PartialEq)]
pub struct SnapshotPacket {
    pub slots: VarInt,
    /// "uuid hex\tstatus\tname".
    pub bonds: Vec<String>,
    /// "slot\tstatus\tbuttons".
    pub items: Vec<String>,
    /// -1 when not channelling.
    pub channel_slot: VarInt,
    pub channel_left: VarInt,
    pub forge: VarInt,
}

fn bond_status_id(s: BondStatus) -> u8 {
    match s {
        BondStatus::Carried => 0,
        BondStatus::Missing => 1,
        BondStatus::Cursed => 2,
    }
}

const ITEM_STATUSES: [ItemStatus; 6] = [
    ItemStatus::None,
    ItemStatus::Attuning,
    ItemStatus::Attuned,
    ItemStatus::Someones,
    ItemStatus::NotYourClass,
    ItemStatus::NoAttunement,
];

impl Snapshot {
    pub fn to_wire(&self) -> SnapshotPacket {
        SnapshotPacket {
            slots: VarInt(self.slots as i32),
            bonds: self
                .bonds
                .iter()
                .map(|b| format!("{:032x}\t{}\t{}", b.uuid, bond_status_id(b.status), b.name))
                .collect(),
            items: self
                .items
                .iter()
                .map(|i| {
                    let status = ITEM_STATUSES
                        .iter()
                        .position(|s| *s == i.status)
                        .unwrap_or(0);
                    format!("{}\t{status}\t{}", i.slot, i.buttons)
                })
                .collect(),
            channel_slot: VarInt(self.channel.map_or(-1, |(s, _)| s as i32)),
            channel_left: VarInt(self.channel.map_or(0, |(_, t)| t as i32)),
            forge: VarInt(self.forge),
        }
    }

    pub fn from_wire(p: &SnapshotPacket) -> Snapshot {
        let bonds = p
            .bonds
            .iter()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let uuid = u128::from_str_radix(parts.next()?, 16).ok()?;
                let status = match parts.next()? {
                    "0" => BondStatus::Carried,
                    "1" => BondStatus::Missing,
                    _ => BondStatus::Cursed,
                };
                Some(BondRow {
                    uuid,
                    status,
                    name: parts.next().unwrap_or_default().to_owned(),
                })
            })
            .collect();
        let items = p
            .items
            .iter()
            .filter_map(|line| {
                let mut parts = line.split('\t');
                let slot = parts.next()?.parse().ok()?;
                let status = ITEM_STATUSES
                    .get(parts.next()?.parse::<usize>().ok()?)
                    .copied()?;
                let buttons = parts.next()?.parse().ok()?;
                Some(ItemRow {
                    slot,
                    status,
                    buttons,
                })
            })
            .collect();
        let channel = u32::try_from(p.channel_slot.0)
            .ok()
            .map(|s| (s, i64::from(p.channel_left.0)));
        Snapshot {
            slots: p.slots.0.max(0) as usize,
            bonds,
            items,
            channel,
            forge: p.forge.0,
        }
    }
}

// ---- Server ----

/// Builds the player's snapshot (Java `AttunementSnapshot.of` + the tab's per-row checks).
pub fn snapshot(host: &mut dyn ServerHost, player: PlayerRef) -> Snapshot {
    let me = player.uuid();
    let carried: Vec<(u32, mod_api::ItemStack)> = inv::slots(host, player);
    let bonds = attunement::bonds(host, me)
        .into_iter()
        .map(|b| {
            let status = if b.cursed {
                BondStatus::Cursed
            } else if carried.iter().any(|(_, s)| data::uuid(s) == Some(b.uuid)) {
                BondStatus::Carried
            } else {
                BondStatus::Missing
            };
            BondRow {
                uuid: b.uuid,
                name: b.name,
                status,
            }
        })
        .collect();
    let forge = forge::table_state(host, player);
    let channel = attunement::channel_of(host, me);
    let mut items = Vec::new();
    for (slot, stack) in &carried {
        let info = registry::info(host, stack);
        let magic = info.as_ref().is_some_and(|i| {
            !matches!(
                i.kind,
                MagicKind::Potion | MagicKind::Consumable | MagicKind::Scroll
            )
        });
        let blessable = forge == 1 && forge::can_bless(host, player, *slot, stack);
        if !magic && !blessable {
            continue;
        }
        let channeling = channel.is_some_and(|(s, _)| s == *slot);
        let mut buttons = 0;
        let identified = data::is_identified(stack);
        if info.is_some() && !identified && !channeling {
            buttons |= BUTTON_IDENTIFY;
        }
        let status = match &info {
            _ if channeling => ItemStatus::Attuning,
            Some(i) if i.attunement => match data::attuned_to(stack) {
                Some(owner) if owner == me => ItemStatus::Attuned,
                Some(_) => ItemStatus::Someones,
                None if !attunement::class_allowed(host, me, i) => ItemStatus::NotYourClass,
                None => {
                    buttons |= BUTTON_ATTUNE;
                    ItemStatus::None
                }
            },
            Some(_) if identified => ItemStatus::NoAttunement,
            _ => ItemStatus::None,
        };
        if blessable {
            buttons |= BUTTON_BLESS;
        }
        items.push(ItemRow {
            slot: *slot,
            status,
            buttons,
        });
    }
    Snapshot {
        slots: attunement::slots(host, me),
        bonds,
        items,
        channel,
        forge,
    }
}

fn send_snapshot(host: &mut dyn ServerHost, player: PlayerRef) {
    let packet = snapshot(host, player).to_wire();
    if let Some(token) = SNAPSHOT_TOKEN.get() {
        let _ = token.send(host, player, &packet);
    }
}

/// A request from the tab. Only at a table; the called functions check the rest again.
fn handle(host: &mut dyn ServerHost, player: PlayerRef, action: Action) {
    if !attunement::at_attunement_table(host, player) {
        return;
    }
    match action {
        Action::Refresh => {}
        Action::Attune(slot) => attunement::start_channel(host, player, slot),
        Action::Identify(slot) => identify::identify_at_table(host, player, slot),
        Action::Bless(slot) => {
            forge::bless(host, player, slot);
        }
        Action::Release(uuid) => {
            attunement::release(host, player, uuid, false);
        }
    }
    send_snapshot(host, player);
}

static SNAPSHOT_TOKEN: std::sync::OnceLock<ToClient<SnapshotPacket>> = std::sync::OnceLock::new();
static ACTION_TOKEN: std::sync::OnceLock<ToServer<ActionPacket>> = std::sync::OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let mut view = payloads.registrar("1");
    let _ = SNAPSHOT_TOKEN.set(view.play_to_client_typed::<SnapshotPacket>(
        PayloadId(SNAPSHOT_PAYLOAD.into()),
        |p, _| {
            *CLIENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Snapshot::from_wire(&p));
            Ok(())
        },
    ));
    let _ = ACTION_TOKEN.set(view.play_to_server_typed::<ActionPacket>(
        PayloadId(ACTION_PAYLOAD.into()),
        |p, cx: &mut dyn IPayloadContext| {
            let Some(action) = Action::from_wire(&p) else {
                return Ok(());
            };
            let player = cx.player().map_err(|e| format!("{e:?}"))?;
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            handle(host, player, action);
            Ok(())
        },
    ));
    crate::client::skill_tree::add_tab(crate::client::skill_tree::ExtraTab {
        label: "Magic Items",
        at_table_only: true,
        render,
        click,
        scroll: Some(scroll),
    });
}

// ---- Client ----

static CLIENT: Mutex<Option<Snapshot>> = Mutex::new(None);

#[derive(Default)]
struct View {
    buttons: Vec<([f32; 4], Action)>,
    page: usize,
    pages: usize,
    pager: Option<([f32; 4], [f32; 4])>,
    frames: u32,
}

static VIEW: Mutex<Option<View>> = Mutex::new(None);

fn view<R>(f: impl FnOnce(&mut View) -> R) -> R {
    f(VIEW
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(View::default))
}

fn request(action: Action) {
    crate::client::outbox::queue(move |host| {
        if let Some(token) = ACTION_TOKEN.get() {
            let _ = token.send(host, &action.to_wire());
        }
    });
}

fn over(rect: [f32; 4], mouse: [f32; 2]) -> bool {
    mouse[0] >= rect[0]
        && mouse[0] < rect[0] + rect[2]
        && mouse[1] >= rect[1]
        && mouse[1] < rect[1] + rect[3]
}

fn centered(draw: &mut dyn DrawContext, text: &str, cx: f32, y: f32, argb: u32) {
    let w = draw.text_width(text);
    draw.text(text, [cx - w / 2.0, y], argb, true);
}

fn trim(draw: &mut dyn DrawContext, text: &str, width: f32) -> String {
    let mut s = text.to_owned();
    while !s.is_empty() && draw.text_width(&s) > width {
        s.pop();
    }
    s
}

fn button(
    draw: &mut dyn DrawContext,
    v: &mut View,
    x: f32,
    y: f32,
    label: &str,
    mouse: [f32; 2],
    action: Action,
) {
    let rect = [x, y, BUTTON_WIDTH, 11.0];
    let hover = over(rect, mouse);
    draw.fill(rect, if hover { GOLD } else { BORDER });
    draw.fill(
        [x + 1.0, y + 1.0, BUTTON_WIDTH - 2.0, 9.0],
        if hover { 0xFF3A_3020 } else { 0xFF24_1C36 },
    );
    centered(
        draw,
        label,
        x + BUTTON_WIDTH / 2.0,
        y + 2.0,
        if hover { 0xFFFF_E080 } else { 0xFFE0_E0E0 },
    );
    v.buttons.push((rect, action));
}

fn bond_label(host: &dyn ClientHost, name: &str) -> String {
    if name.starts_with("item.") || name.starts_with("block.") {
        host.translate(name).unwrap_or_else(|| name.to_owned())
    } else {
        name.to_owned()
    }
}

/// Draws the tab; returns the hovered item's tooltip lines.
fn render(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    panel: [f32; 4],
    mouse: [f32; 2],
    _attuning: bool,
) -> Vec<Text> {
    let snapshot = CLIENT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    view(|v| {
        v.buttons.clear();
        v.pager = None;
        if v.frames % REFRESH_FRAMES == 0 {
            request(Action::Refresh);
        }
        v.frames = v.frames.wrapping_add(1);
        let Some(snapshot) = snapshot else {
            centered(
                draw,
                "Reading your bonds...",
                panel[0] + panel[2] / 2.0,
                panel[1] + 40.0,
                0xFFA0_A0A0,
            );
            return Vec::new();
        };
        draw_tab(host, draw, v, &snapshot, panel, mouse)
    })
}

fn draw_tab(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    v: &mut View,
    snapshot: &Snapshot,
    panel: [f32; 4],
    mouse: [f32; 2],
) -> Vec<Text> {
    let [left, top, width, height] = panel;
    let cx = left + width / 2.0;
    let mut y = top + 20.0;
    centered(
        draw,
        &format!("Bonds {}/{}", snapshot.bonds.len(), snapshot.slots),
        cx,
        y,
        0xFFFF_55FF,
    );
    y += 12.0;
    for i in 0..snapshot.slots {
        let row_y = y + i as f32 * BOND_ROW;
        draw.fill([left + 8.0, row_y - 1.0, width - 16.0, BOND_ROW - 1.0], ROW);
        let Some(bond) = snapshot.bonds.get(i) else {
            draw.text("- empty -", [left + 12.0, row_y + 1.0], 0xFF55_5555, true);
            continue;
        };
        let (status, color) = match bond.status {
            BondStatus::Cursed => ("cursed", 0xFFAA_0000),
            BondStatus::Carried => ("carried", 0xFF55_FF55),
            BondStatus::Missing => ("missing", 0xFFFF_5555),
        };
        let status_x = left + width - 12.0 - BUTTON_WIDTH - 4.0 - draw.text_width(status);
        let name = trim(draw, &bond_label(host, &bond.name), status_x - left - 16.0);
        draw.text(&name, [left + 12.0, row_y + 1.0], 0xFFFF_FFFF, true);
        draw.text(status, [status_x, row_y + 1.0], color, true);
        if bond.status != BondStatus::Cursed {
            let label = if bond.status == BondStatus::Carried {
                "Unattune"
            } else {
                "Release"
            };
            button(
                draw,
                v,
                left + width - 12.0 - BUTTON_WIDTH,
                row_y - 1.0,
                label,
                mouse,
                Action::Release(bond.uuid),
            );
        }
    }
    y += snapshot.slots as f32 * BOND_ROW + 2.0;
    draw.fill([left + 10.0, y, width - 20.0, 1.0], BORDER);
    y += 4.0;
    draw.text("Carried magic items", [left + 10.0, y], 0xFFAA_AAAA, true);
    y += 11.0;

    let list_top = y;
    let list_bottom = top + height - 30.0;
    let visible = (((list_bottom - list_top) / ITEM_ROW) as usize).max(1);
    v.pages = snapshot.items.len().div_ceil(visible).max(1);
    v.page = v.page.min(v.pages - 1);
    if snapshot.items.is_empty() {
        centered(draw, "You carry no magic items.", cx, y + 8.0, 0xFF55_5555);
    }
    let as_host: &dyn mod_api::Host = host;
    let stacks: Vec<(u32, mod_api::ItemStack)> = host
        .local_player()
        .map(|p| inv::slots(as_host, p))
        .unwrap_or_default();
    let mut tooltip = Vec::new();
    for (row, item) in snapshot
        .items
        .iter()
        .skip(v.page * visible)
        .take(visible)
        .enumerate()
    {
        let Some((_, stack)) = stacks.iter().find(|(s, _)| *s == item.slot) else {
            continue;
        };
        let row_y = list_top + row as f32 * ITEM_ROW;
        let channeling = item.status == ItemStatus::Attuning;
        draw.fill(
            [left + 8.0, row_y, width - 16.0, ITEM_ROW - 1.0],
            if channeling { 0xFF2A_2440 } else { ROW },
        );
        draw.item_stack(stack, [left + 10.0, row_y], 16.0);
        let mut right = left + width - 12.0;
        for (bit, label, action) in [
            (BUTTON_IDENTIFY, "Identify", Action::Identify(item.slot)),
            (BUTTON_ATTUNE, "Attune", Action::Attune(item.slot)),
            (BUTTON_BLESS, "Bless +1", Action::Bless(item.slot)),
        ] {
            if item.buttons & bit != 0 {
                right -= BUTTON_WIDTH;
                button(draw, v, right, row_y + 2.0, label, mouse, action);
                right -= 4.0;
            }
        }
        let status = match item.status {
            ItemStatus::Attuning => Some(("attuning...", 0xFFFF_55FF)),
            ItemStatus::Attuned => Some(("Attuned", 0xFF55_FFFF)),
            ItemStatus::Someones => Some(("someone's", 0xFFAA_AAAA)),
            ItemStatus::NotYourClass => Some(("not your class", 0xFFFF_5555)),
            ItemStatus::NoAttunement => Some(("no attunement", 0xFF55_5555)),
            ItemStatus::None => None,
        };
        if let Some((text, color)) = status {
            right -= draw.text_width(text);
            draw.text(text, [right, row_y + 5.0], color, true);
            right -= 4.0;
        }
        let full = stack.display_name_plain(as_host).unwrap_or_default();
        let name = trim(draw, &full, right - left - 30.0);
        draw.text(&name, [left + 28.0, row_y + 5.0], 0xFFFF_FFFF, true);
        if over([left + 8.0, row_y, 20.0, ITEM_ROW - 1.0], mouse) {
            tooltip.push(Text::literal(full));
        }
    }
    if v.pages > 1 {
        let label = format!("{}/{}", v.page + 1, v.pages);
        let w = draw.text_width(&label);
        let (lx, ty) = (left + width - 22.0 - w, list_top - 11.0);
        let prev = [lx - 10.0, ty, 8.0, 9.0];
        let next = [left + width - 18.0, ty, 8.0, 9.0];
        draw.text(
            "<",
            [prev[0], ty],
            if over(prev, mouse) { GOLD } else { 0xFFA0_A0A0 },
            true,
        );
        draw.text(&label, [lx, ty], 0xFF55_5555, true);
        draw.text(
            ">",
            [next[0], ty],
            if over(next, mouse) { GOLD } else { 0xFFA0_A0A0 },
            true,
        );
        v.pager = Some((prev, next));
    }

    let bar_y = top + height - 24.0;
    draw.fill([left + 10.0, bar_y - 4.0, width - 20.0, 1.0], BORDER);
    if let Some((_, left_ticks)) = snapshot.channel {
        let progress = 1.0 - (left_ticks as f32 / attunement::CHANNEL_TICKS as f32).clamp(0.0, 1.0);
        let bar_x = cx - 80.0;
        draw.fill([bar_x, bar_y + 1.0, 160.0, 5.0], 0xFF00_0000);
        draw.fill([bar_x, bar_y + 1.0, 160.0 * progress, 5.0], 0xFFB0_70F0);
        centered(
            draw,
            "Attuning... stay near the table",
            cx,
            bar_y + 9.0,
            0xFFFF_55FF,
        );
    } else {
        centered(
            draw,
            "Attuning takes 3 s at the table.",
            cx,
            bar_y,
            0xFFAA_AAAA,
        );
        let (second, color) = match snapshot.forge {
            1 => ("Blessing of the Forge: ready", 0xFFFF_AA00),
            2 => ("Blessing of the Forge: used until a long rest", 0xFF55_5555),
            _ => ("A short rest also attunes one item.", 0xFF55_5555),
        };
        centered(draw, second, cx, bar_y + 11.0, color);
    }
    tooltip
}

/// The wheel turns the pages (Java `MagicItemsTab.mouseScrolled` scrolled by rows; this tab pages).
fn scroll(amount: f64) -> bool {
    view(|v| {
        if v.pages <= 1 || amount == 0.0 {
            return false;
        }
        v.page = if amount > 0.0 {
            v.page.saturating_sub(1)
        } else {
            (v.page + 1).min(v.pages - 1)
        };
        true
    })
}

fn click(
    _host: &dyn ClientHost,
    _panel: [f32; 4],
    mouse: [f32; 2],
    button: i32,
    _attuning: bool,
) -> bool {
    if button != 0 {
        return false;
    }
    view(|v| {
        if let Some((prev, next)) = v.pager {
            if over(prev, mouse) {
                v.page = v.page.saturating_sub(1);
                return true;
            }
            if over(next, mouse) {
                v.page = (v.page + 1).min(v.pages.saturating_sub(1));
                return true;
            }
        }
        let hit = v
            .buttons
            .iter()
            .find(|(r, _)| over(*r, mouse))
            .map(|(_, a)| *a);
        if let Some(action) = hit {
            request(action);
        }
        hit.is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_round_trip() {
        let s = Snapshot {
            slots: 3,
            bonds: vec![
                BondRow {
                    uuid: 0xABCD,
                    name: "item.dndclasses.vorpal_sword".into(),
                    status: BondStatus::Carried,
                },
                BondRow {
                    uuid: 7,
                    name: "My\tblade".into(),
                    status: BondStatus::Cursed,
                },
            ],
            items: vec![ItemRow {
                slot: 4,
                status: ItemStatus::NotYourClass,
                buttons: BUTTON_IDENTIFY | BUTTON_BLESS,
            }],
            channel: Some((4, 30)),
            forge: 2,
        };
        assert_eq!(Snapshot::from_wire(&s.to_wire()), s);
        assert_eq!(
            Snapshot::from_wire(&Snapshot::default().to_wire()),
            Snapshot::default()
        );
    }

    #[test]
    fn actions_round_trip() {
        for a in [
            Action::Refresh,
            Action::Attune(3),
            Action::Identify(40),
            Action::Bless(1),
            Action::Release(u128::MAX),
        ] {
            assert_eq!(Action::from_wire(&a.to_wire()), Some(a));
        }
    }
}
