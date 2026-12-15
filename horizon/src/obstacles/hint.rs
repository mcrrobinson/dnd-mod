//! The crosshair hint (Java `ObstacleHintHud`): looking at a sealed obstacle within [`RANGE`] blocks (12 with a
//! party Scout nearby) shows what it is, how hard it looks and who can deal with it, just above the crosshair.
//! If you can't, it names the classes that can, the fallback, and the nearest party member whose class could.
//!
//! Also the client half of the Fire Curtain's pass-through: the same collision exclusions the server sets.

use std::sync::Mutex;

use mod_api::{
    ClientHost, CrosshairTarget, DrawContext, GuiLayer, GuiLayerPlacement, LevelRef, PlayerRef,
};

use crate::core::DndClass;
use crate::d20::label::Label;
use crate::d20::nbt;
use crate::systems::class_info::PartyRole;
use crate::systems::party::synergies::{self, SCOUT_HINT_RANGE, SCOUT_RADIUS};

use super::groups::ObstacleFields;
use super::hidden::{REVEALED_KEY, uuid_string};
use super::{At, ObstacleState, Tier, craft, state_at, text, type_at};

pub const RANGE: f64 = 5.0;
/// How far away a party member can be and still be suggested ("Ask Mira (Wizard)").
pub const ASK_RANGE: f64 = 32.0;
pub const LAYER: &str = "dndclasses:obstacle_hint";
const LINE_HEIGHT: f32 = 11.0;

#[derive(Clone, Debug, PartialEq)]
struct Line {
    text: Label,
    color: u32,
}

#[derive(Default)]
struct ClientState {
    lines: Vec<Line>,
    /// Whether the fire curtain exclusions are set, so they're cleared once.
    passing: bool,
}

static STATE: Mutex<Option<ClientState>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut ClientState) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(ClientState::default))
}

pub fn register_gui_layers(layers: &mut Vec<GuiLayer>) {
    layers.push(GuiLayer {
        id: LAYER.into(),
        placement: GuiLayerPlacement::Above("minecraft:crosshair".into()),
    });
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn eye(host: &dyn ClientHost, player: PlayerRef) -> [f64; 3] {
    let p = player.entity().position(host).unwrap_or([0.0; 3]);
    [
        p[0],
        p[1] + player.entity().eye_height(host).unwrap_or(1.62),
        p[2],
    ]
}

/// The obstacle block's saved fields as this client has them.
fn client_fields(host: &dyn ClientHost, at: At) -> Option<ObstacleFields> {
    host.block_entity(at.level, at.pos)?
        .data(host)
        .map(|c| ObstacleFields::decode(&c))
}

/// Scout: in a party, a Utility-primary party member (or you) within [`SCOUT_RADIUS`] blocks.
// TODO(merge): entities — the Java also counted your own Utility hireling (a Guide) near you, party or not; the
// client has no hireling role view here yet.
fn scouted(host: &dyn ClientHost, me: PlayerRef, class: DndClass) -> bool {
    let party = crate::client::state::get().party;
    if party.is_empty() {
        return false;
    }
    if synergies::class_role(class) == Some(PartyRole::Utility) {
        return true;
    }
    let at = me.entity().position(host).unwrap_or([0.0; 3]);
    party.iter().any(|m| {
        synergies::class_role(DndClass::from_value(m.class).unwrap_or_default())
            == Some(PartyRole::Utility)
            && host.player(m.uuid).is_some_and(|p| {
                !p.is_spectator(host).unwrap_or(false)
                    && p.entity()
                        .position(host)
                        .is_some_and(|q| dist_sq(q, at) <= SCOUT_RADIUS * SCOUT_RADIUS)
            })
    })
}

/// The nearest party member within [`ASK_RANGE`] whose class could attempt it: (name, class).
fn nearby_solver(
    host: &dyn ClientHost,
    me: PlayerRef,
    t: &dyn super::ObstacleType,
) -> Option<(String, DndClass)> {
    let at = me.entity().position(host)?;
    crate::client::state::get()
        .party
        .iter()
        .filter_map(|m| {
            let class = DndClass::from_value(m.class)?;
            if m.uuid == me.uuid() || !t.eligibility(class).can_try() {
                return None;
            }
            let p = host.player(m.uuid)?;
            if p.is_spectator(host).unwrap_or(false) {
                return None;
            }
            let d = dist_sq(p.entity().position(host)?, at);
            (d < ASK_RANGE * ASK_RANGE).then(|| (d, m.name.clone(), class))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, name, class)| (name, class))
}

/// The hint's lines for what the local player looks at, or none.
fn lines(host: &dyn ClientHost) -> Vec<Line> {
    let Some(me) = host.local_player() else {
        return Vec::new();
    };
    let Some(level) = me.entity().level(host) else {
        return Vec::new();
    };
    let snapshot = crate::client::state::get();
    if host.current_screen().is_some()
        || me.is_spectator(host).unwrap_or(false)
        || snapshot.downed.downed()
    {
        return Vec::new();
    }
    let class = snapshot.character.class;
    let eye = eye(host, me);
    let mut range = RANGE;
    let mut target = match host.crosshair_target() {
        Some(CrosshairTarget::Block { pos, hit, .. }) => Some(([pos.x, pos.y, pos.z], hit.point)),
        _ => None,
    };
    // A block within reach is what a longer ray would hit first anyway, so the party scan only runs on a miss
    if host.crosshair_target().is_none() && scouted(host, me, class) {
        range = SCOUT_HINT_RANGE;
        target = host
            .raycast(range as f32)
            .map(|h| ([h.block_x, h.block_y, h.block_z], [h.x, h.y, h.z]));
    }
    let Some((pos, hit)) = target else {
        return Vec::new();
    };
    let d = dist_sq(hit, eye);
    if d > range * range {
        return Vec::new();
    }
    let far = d > RANGE * RANGE;
    hint_for(host, me, level, pos, class, far)
}

fn hint_for(
    host: &dyn ClientHost,
    me: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    class: DndClass,
    far: bool,
) -> Vec<Line> {
    let at = At { level, pos };
    let Some(t) = type_at(host, at) else {
        return Vec::new();
    };
    if state_at(host, at) != Some(ObstacleState::Sealed) {
        return Vec::new();
    }
    let fields = client_fields(host, at);
    if t.disguised()
        && !fields
            .as_ref()
            .is_some_and(|f| nbt::strings(&f.data, REVEALED_KEY).contains(&uuid_string(me.uuid())))
    {
        // A hidden door you haven't found is just a wall
        return Vec::new();
    }
    let tier = fields.map_or(Tier::Medium, |f| f.tier());
    let mut out = vec![Line {
        text: text::name(&*t, tier),
        color: 0xC89BFF,
    }];
    let eligibility = t.eligibility(class);
    // TODO(horizon-api): `skill_for` needs the server (the Guardian Beast's Bard check reads the class); the
    // client asks with its own class through `skill_for_class`.
    let skill = skill_for_class(&*t, class);
    if me.is_creative(host).unwrap_or(false) {
        out.push(Line {
            text: Label::tr("obstacle.dndclasses.hint.creative"),
            color: 0xA0A0A0,
        });
    } else if eligibility.can_try() && skill.is_none() && t.interactive() {
        out.push(Line {
            text: text::you(&*t),
            color: 0x9CE89C,
        });
        if t.own_who_text() {
            out.push(Line {
                text: text::who(&*t),
                color: 0xA0A0A0,
            });
        }
    } else if eligibility.can_try() && skill.is_none() {
        out.push(Line {
            text: text::who(&*t),
            color: 0x9CE89C,
        });
    } else if let (true, Some(skill)) = (eligibility.can_try(), skill) {
        // The synced character sheet: the same bonus the server rolls with
        let modifier = crate::d20::sheet::client_sheet().check(skill);
        out.push(Line {
            text: text::you(&*t),
            color: 0x9CE89C,
        });
        let key = if t.allows_take_your_time(tier) {
            "obstacle.dndclasses.hint.roll"
        } else {
            "obstacle.dndclasses.hint.roll_only"
        };
        let sign = if modifier < 0 { "" } else { "+" };
        out.push(Line {
            text: Label::tr_args(
                key,
                vec![
                    Label::tr(skill.translation_key()),
                    Label::literal(format!("{sign}{modifier}")),
                    Label::literal(tier.dc().to_string()),
                ],
            ),
            color: 0xA0A0A0,
        });
    } else {
        out.push(Line {
            text: text::who(&*t),
            color: 0xE0E0E0,
        });
        out.push(Line {
            text: text::fallback(&*t),
            color: 0xA0A0A0,
        });
        if let Some((name, c)) = nearby_solver(host, me, &*t) {
            out.push(Line {
                text: Label::tr_args(
                    "obstacle.dndclasses.hint.ask",
                    vec![Label::literal(name), Label::literal(text::class_name(c))],
                ),
                color: 0xFFD23F,
            });
        }
    }
    if far {
        out.push(Line {
            text: Label::tr("obstacle.dndclasses.hint.scout"),
            color: PartyRole::Utility.color(),
        });
    }
    out
}

/// The skill a class would roll: the Guardian Beast's Bard rolls Performance, everyone else the type's skill.
fn skill_for_class(
    t: &dyn super::ObstacleType,
    class: DndClass,
) -> Option<crate::d20::scores::Skill> {
    if t.id() == super::nature::GUARDIAN_BEAST_ID && class == DndClass::Bard {
        return Some(crate::d20::scores::Skill::Performance);
    }
    t.skill()
}

/// The Fire Curtain's client exclusions, matching [`craft::FireCurtain`]'s server ones.
fn fire_curtain(host: &mut dyn ClientHost) {
    let Some(me) = host.local_player() else {
        return;
    };
    let Some(level) = me.entity().level(host) else {
        return;
    };
    let class = crate::client::state::get().character.class;
    let centre = me
        .entity()
        .position(host)
        .map(|p| {
            [
                p[0].floor() as i32,
                p[1].floor() as i32,
                p[2].floor() as i32,
            ]
        })
        .unwrap_or([0; 3]);
    let boxes = if craft::passes(host, me, class) {
        craft::pass_boxes(host, level, centre)
    } else {
        Vec::new()
    };
    let was = with(|s| s.passing);
    if boxes.is_empty() && !was {
        return;
    }
    let _ = host.set_collision_exclusions(&boxes);
    with(|s| s.passing = !boxes.is_empty());
}

pub fn client_tick(host: &mut dyn ClientHost) {
    fire_curtain(host);
    let lines = lines(host);
    with(|s| s.lines = lines);
}

pub fn draw(host: &dyn ClientHost, layer: &str, draw: &mut dyn DrawContext) {
    if layer != LAYER {
        return;
    }
    let lines = with(|s| s.lines.clone());
    if lines.is_empty() {
        return;
    }
    let texts: Vec<(String, u32)> = lines
        .iter()
        .map(|l| {
            (
                host.text_string(&l.text.to_text()).unwrap_or_default(),
                l.color,
            )
        })
        .collect();
    let width = texts
        .iter()
        .map(|(t, _)| draw.text_width(t))
        .fold(0.0_f32, f32::max);
    let [w, h] = draw.size();
    let left = (w - width) / 2.0;
    let height = texts.len() as f32 * LINE_HEIGHT;
    // Above the crosshair, clear of the d20 panel, the chat and the action bar below it
    let top = h / 2.0 - 16.0 - height;
    draw.fill(
        [left - 4.0, top - 3.0, width + 8.0, height + 4.0],
        0x9000_0000,
    );
    for (i, (t, color)) in texts.iter().enumerate() {
        let x = left + (width - draw.text_width(t)) / 2.0;
        draw.text(
            t,
            [x, top + i as f32 * LINE_HEIGHT],
            color | 0xFF00_0000,
            true,
        );
    }
}
