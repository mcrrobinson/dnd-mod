//! The owner's hirelings, one compact row each under the party HUD (Java `HirelingHud`, fed by the
//! `hireling_hud` packet every 10 ticks): role icon, first name, a health bar, a heart with loyalty (gold when
//! Devoted), days left in the purse, and KO / away / wait tags. Here the rows are the synced
//! `dndclasses:hireling_hud` player attachment.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, ClientHost, Compound, DrawContext,
    GuiLayerPlacement, Holder, ServerHost, Tag,
};

use super::model::Role;
use super::{entity, state};
use crate::core::nbt;

pub const WAITING: u8 = 1;
pub const KNOCKED_OUT: u8 = 2;
pub const DEVOTED: u8 = 4;
/// Not loaded right now (left behind, or in an unloaded area).
pub const AWAY: u8 = 8;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub role: i32,
    pub health: f32,
    pub max_health: f32,
    pub loyalty: i32,
    pub days_paid: i32,
    pub flags: u8,
    /// The hireling's entity id while loaded, -1 when away.
    pub entity_id: i32,
}

impl Row {
    pub fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
}

#[allow(clippy::ptr_arg)] // the codec's signature
fn encode(rows: &Vec<Row>) -> Result<Compound, AttachmentError> {
    let list = rows
        .iter()
        .map(|r| {
            let mut c = Compound::new();
            c.insert("name".into(), Tag::String(r.name.as_str().into()));
            c.insert("role".into(), Tag::Int(r.role));
            c.insert("health".into(), Tag::Float(r.health.to_bits()));
            c.insert("max".into(), Tag::Float(r.max_health.to_bits()));
            c.insert("loyalty".into(), Tag::Int(r.loyalty));
            c.insert("days".into(), Tag::Int(r.days_paid));
            c.insert("flags".into(), Tag::Int(i32::from(r.flags)));
            c.insert("entity".into(), Tag::Int(r.entity_id));
            Tag::Compound(c)
        })
        .collect();
    let mut c = Compound::new();
    c.insert("rows".into(), Tag::List(list));
    Ok(c)
}

fn float(c: &Compound, key: &str) -> f32 {
    match c.get(&key.into()) {
        Some(Tag::Float(bits)) => f32::from_bits(*bits),
        _ => 0.0,
    }
}

fn decode(c: &Compound) -> Result<Vec<Row>, AttachmentError> {
    let Some(Tag::List(list)) = c.get(&"rows".into()) else {
        return Ok(Vec::new());
    };
    Ok(list
        .iter()
        .filter_map(|t| match t {
            Tag::Compound(r) => Some(Row {
                name: nbt::string(r, "name").unwrap_or_default(),
                role: nbt::int_or(r, "role", 0),
                health: float(r, "health"),
                max_health: float(r, "max"),
                loyalty: nbt::int_or(r, "loyalty", 0),
                days_paid: nbt::int_or(r, "days", 0),
                flags: nbt::int_or(r, "flags", 0) as u8,
                entity_id: nbt::int_or(r, "entity", -1),
            }),
            _ => None,
        })
        .collect())
}

pub static HUD_VIEW: AttachmentType<Vec<Row>> = AttachmentType {
    namespace: "dndclasses",
    name: "hireling_hud",
    default: Vec::new,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: true,
};

/// What each owner was last sent, so unchanged rows aren't sent again.
static SENT: Mutex<Option<HashMap<u128, Vec<Row>>>> = Mutex::new(None);

pub fn forget(player: u128) {
    if let Some(m) = SENT.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(&player);
    }
}

/// Every 10 ticks: each owner's rows.
pub fn sync(host: &mut dyn ServerHost) {
    for p in crate::quest::host::online(host) {
        let uuid = p.uuid();
        let records = state::with_registry(|r| r.of(uuid).to_vec());
        let had = SENT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|m| m.contains_key(&uuid));
        if records.is_empty() && !had {
            continue;
        }
        let mut rows = Vec::new();
        for record in &records {
            let loaded =
                super::by_uuid(host, record.uuid).and_then(|e| entity::get(e.id()).map(|s| (e, s)));
            let row = match loaded {
                Some((e, s)) => {
                    let living = host.living(e);
                    let mut flags = 0;
                    if s.waiting {
                        flags |= WAITING;
                    }
                    if s.knocked_out {
                        flags |= KNOCKED_OUT;
                    }
                    if s.is_devoted() {
                        flags |= DEVOTED;
                    }
                    Row {
                        name: s.name.clone(),
                        role: s.role.ordinal() as i32,
                        health: living.and_then(|l| l.health(host)).unwrap_or(0.0),
                        max_health: living
                            .and_then(|l| l.max_health(host))
                            .unwrap_or(s.role.health()),
                        loyalty: s.loyalty,
                        days_paid: entity::days_paid(host, &s),
                        flags,
                        entity_id: e.id() as i32,
                    }
                }
                // TODO(horizon-api): Java reads an unloaded hireling's snapshot for its health, loyalty and
                // purse; without entity snapshots only the record's name and mode are known.
                None => Row {
                    name: record.name.clone(),
                    flags: AWAY | if record.waiting { WAITING } else { 0 },
                    entity_id: -1,
                    ..Row::default()
                },
            };
            rows.push(row);
        }
        let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
        let map = sent.get_or_insert_with(HashMap::new);
        if map.get(&uuid) == Some(&rows) {
            continue;
        }
        if rows.is_empty() {
            map.remove(&uuid);
        } else {
            map.insert(uuid, rows.clone());
        }
        drop(sent);
        let _ = HUD_VIEW.set(host, Holder::Player(uuid), rows);
    }
}

// ---- Client ----

const X: f32 = 4.0;
const WIDTH: f32 = 120.0;
const ROW_HEIGHT: f32 = 15.0;
const BAR_HEIGHT: f32 = 3.0;
/// Space between the party rows and these.
const GAP: f32 = 2.0;

pub fn register() {
    crate::client::hud::add_layer(
        "hirelings",
        GuiLayerPlacement::Above("minecraft:boss_overlay".into()),
        draw,
    );
}

/// The rows last synced, read once a client tick.
static ROWS: Mutex<Vec<Row>> = Mutex::new(Vec::new());

pub fn client_tick(host: &mut dyn ClientHost) {
    let rows = match host.local_player() {
        Some(player) => HUD_VIEW
            .get_existing(host, Holder::Player(player.uuid()))
            .ok()
            .flatten()
            .unwrap_or_default(),
        None => Vec::new(),
    };
    *ROWS.lock().unwrap_or_else(|e| e.into_inner()) = rows;
}

/// Whether one of the local player's conscious hirelings of `role` is within `radius` of them (Java
/// `HirelingHud.roleNear`).
pub fn role_near(
    host: &dyn ClientHost,
    me: mod_api::PlayerRef,
    role: super::model::Role,
    radius: f64,
) -> bool {
    let Some(at) = me.entity().position(host) else {
        return false;
    };
    rows(host).iter().any(|row| {
        row.role == role.ordinal() as i32
            && row.entity_id >= 0
            && !row.has(KNOCKED_OUT)
            && host
                .entity(row.entity_id as u32)
                .and_then(|e| e.position(host))
                .is_some_and(|p| {
                    (0..3).map(|i| (p[i] - at[i]).powi(2)).sum::<f64>() <= radius * radius
                })
    })
}

fn rows(host: &dyn ClientHost) -> Vec<Row> {
    if host.local_player().is_none() {
        return Vec::new();
    }
    ROWS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The tag after the name and its colour.
pub fn tag_of(row: &Row) -> (&'static str, u32) {
    if row.has(KNOCKED_OUT) {
        ("KO", 0xFFFF_5555)
    } else if row.has(AWAY) {
        ("away", 0xFF8F_D3FF)
    } else if row.has(WAITING) {
        ("wait", 0xFF8F_D3FF)
    } else {
        ("", 0)
    }
}

fn bar_color(row: &Row, fraction: f32) -> u32 {
    if row.has(KNOCKED_OUT) {
        0xFF7A_2020
    } else if fraction > 0.5 {
        0xFF3F_BF3F
    } else if fraction > 0.25 {
        0xFFE0_C030
    } else {
        0xFFD0_3030
    }
}

fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    let current = rows(host);
    if current.is_empty() {
        return;
    }
    let in_party = crate::client::party_hud::in_party();
    let mut y = crate::client::party_hud::bottom() + if in_party { GAP } else { 0.0 };
    let icon = (crate::systems::class_info::PartyRole::ICON_SIZE + 2) as f32;
    for row in &current {
        let role = Role::by_ordinal(row.role).party_role();
        crate::client::picker::role_icon(draw, role, [X, y]);
        let name_x = X + icon;
        let loyalty = format!("❤{}", row.loyalty);
        let days = format!(" {}d", row.days_paid);
        let right_width = draw.text_width(&loyalty) + draw.text_width(&days);
        let right = X + WIDTH;
        draw.text(
            &loyalty,
            [right - right_width, y],
            if row.has(DEVOTED) {
                0xFFFF_C83C
            } else {
                0xFFFF_6B6B
            },
            true,
        );
        draw.text(
            &days,
            [right - draw.text_width(&days), y],
            if row.days_paid > 0 {
                0xFFE8_C14A
            } else {
                0xFFFF_5555
            },
            true,
        );
        let (tag, tag_color) = tag_of(row);
        let tag_width = if tag.is_empty() {
            0.0
        } else {
            draw.text_width(tag) + 3.0
        };
        let mut name = super::model::first_name(&row.name).to_owned();
        let room = WIDTH - (name_x - X) - right_width - tag_width - 3.0;
        if draw.text_width(&name) > room {
            let budget = (room - draw.text_width("...")).max(0.0);
            let mut cut = String::new();
            for ch in name.chars() {
                let next = format!("{cut}{ch}");
                if draw.text_width(&next) > budget {
                    break;
                }
                cut = next;
            }
            name = cut + "...";
        }
        draw.text(
            &name,
            [name_x, y],
            if row.has(AWAY) {
                0xFFAA_AAAA
            } else {
                0xFFFF_FFFF
            },
            true,
        );
        if !tag.is_empty() {
            draw.text(
                tag,
                [name_x + draw.text_width(&name) + 3.0, y],
                tag_color,
                true,
            );
        }
        let bar_y = y + 10.0;
        draw.fill(
            [X - 1.0, bar_y - 1.0, WIDTH + 2.0, BAR_HEIGHT + 2.0],
            0xC000_0000,
        );
        let fraction = if row.max_health > 0.0 {
            (row.health / row.max_health).clamp(0.0, 1.0)
        } else {
            0.0
        };
        draw.fill(
            [X, bar_y, (WIDTH * fraction).round(), BAR_HEIGHT],
            bar_color(row, fraction),
        );
        y += ROW_HEIGHT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_round_trip() {
        let rows = vec![Row {
            name: "Brannoc Ashdown".into(),
            role: 1,
            health: 12.5,
            max_health: 28.0,
            loyalty: 85,
            days_paid: 2,
            flags: DEVOTED | WAITING,
            entity_id: 42,
        }];
        assert_eq!(decode(&encode(&rows).unwrap()).unwrap(), rows);
    }

    #[test]
    fn tags() {
        assert_eq!(
            tag_of(&Row {
                flags: KNOCKED_OUT | AWAY,
                ..Row::default()
            })
            .0,
            "KO"
        );
        assert_eq!(
            tag_of(&Row {
                flags: AWAY | WAITING,
                ..Row::default()
            })
            .0,
            "away"
        );
        assert_eq!(tag_of(&Row::default()).0, "");
    }
}
