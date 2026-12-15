//! Showing rolls (Java `D20.show/send`, client `DiceRollHud` and `SaveLaneHud`): the server sends a
//! `dndclasses:d20_roll` payload per roll (save-lane rolls through the throttle in `saves`); the client keeps
//! the big panel under the crosshair and up to three save-lane rows beside it.

use std::sync::{Mutex, OnceLock};

use mod_api::{
    ClientHost, GuiLayer, GuiLayerPlacement, PayloadCodec, PayloadId, PlayerRef, Registrar,
    ServerHost, SoundPlay, Text, ToClient,
};

use crate::core::Ability;

use super::dice::{Advantage, Bonus, Display, Outcome, Roll, RollKind};
use super::label::Label;
use super::scores::{idx, save_translation_key, short_translation_key};

pub const ROLL_PAYLOAD: &str = "dndclasses:d20_roll";
pub const MAIN_LAYER: &str = "dndclasses:d20_roll";
pub const LANE_LAYER: &str = "dndclasses:save_lane";
/// GUI sprite of the die (`assets/dndclasses/textures/gui/d20.png`, 64x64).
const D20_SPRITE: &str = "dndclasses:gui/d20";

#[derive(PayloadCodec, Clone, Debug, PartialEq)]
pub struct BonusPacket {
    pub label: Vec<String>,
    pub amount: i32,
}

/// The wire form of a `Roll`, its detail line and how many identical rolls it stands for.
#[derive(PayloadCodec, Clone, Debug, PartialEq)]
pub struct RollPacket {
    pub label: Vec<String>,
    /// -1 for none.
    pub ability: i32,
    pub kind: i32,
    pub natural: i32,
    pub natural2: i32,
    pub mode: i32,
    pub rerolled: i32,
    pub modifier: i32,
    pub bonuses: Vec<BonusPacket>,
    pub dc: i32,
    pub outcome: i32,
    pub display: i32,
    pub flags: i32,
    pub detail: Vec<String>,
    pub count: i32,
}

impl RollPacket {
    pub fn from_roll(roll: &Roll, detail: &Label, count: i32) -> RollPacket {
        RollPacket {
            label: roll.label.to_wire(),
            ability: roll.ability.map_or(-1, |a| idx(a) as i32),
            kind: roll.kind.ordinal(),
            natural: roll.natural,
            natural2: roll.natural2,
            mode: roll.mode.ordinal(),
            rerolled: roll.rerolled,
            modifier: roll.modifier,
            bonuses: roll
                .bonuses
                .iter()
                .map(|b| BonusPacket {
                    label: b.label.to_wire(),
                    amount: b.amount,
                })
                .collect(),
            dc: roll.dc,
            outcome: roll.outcome.ordinal(),
            display: roll.display.ordinal(),
            flags: roll.flags,
            detail: detail.to_wire(),
            count,
        }
    }

    pub fn to_roll(&self) -> (Roll, Label, i32) {
        let roll = Roll {
            label: Label::from_wire(&self.label),
            ability: usize::try_from(self.ability)
                .ok()
                .and_then(|i| Ability::ALL.get(i).copied()),
            kind: RollKind::from_ordinal(self.kind),
            natural: self.natural,
            natural2: self.natural2,
            mode: Advantage::from_ordinal(self.mode),
            rerolled: self.rerolled,
            modifier: self.modifier,
            bonuses: self
                .bonuses
                .iter()
                .map(|b| Bonus {
                    label: Label::from_wire(&b.label),
                    amount: b.amount,
                })
                .collect(),
            dc: self.dc,
            outcome: Outcome::from_ordinal(self.outcome),
            display: Display::from_ordinal(self.display),
            flags: self.flags,
        };
        (roll, Label::from_wire(&self.detail), self.count.max(1))
    }
}

static ROLL_TOKEN: OnceLock<ToClient<RollPacket>> = OnceLock::new();

/// Rolls received, waiting for the next client tick.
static INBOX: Mutex<Vec<RollPacket>> = Mutex::new(Vec::new());

pub(crate) fn register(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let view = payloads.registrar("1");
    let token = view.optional().play_to_client_typed::<RollPacket>(
        PayloadId(ROLL_PAYLOAD.into()),
        |value, _| {
            INBOX.lock().map_err(|e| e.to_string())?.push(value);
            Ok(())
        },
    );
    let _ = ROLL_TOKEN.set(token);
}

pub(crate) fn register_layers(layers: &mut Vec<GuiLayer>) {
    layers.push(GuiLayer {
        id: MAIN_LAYER.into(),
        placement: GuiLayerPlacement::Above("minecraft:crosshair".into()),
    });
    layers.push(GuiLayer {
        id: LANE_LAYER.into(),
        placement: GuiLayerPlacement::Above(MAIN_LAYER.into()),
    });
}

/// Shows the roll on the player's HUD with a line saying what came of it. Silent rolls aren't sent; save-lane
/// rolls go through the throttle.
pub fn show(host: &mut dyn ServerHost, player: PlayerRef, roll: &Roll, detail: Label) {
    match roll.display {
        Display::Silent => {}
        Display::SaveLane => super::saves::send_lane(host, player, roll, detail),
        Display::Main => send(host, player, roll, &detail, 1),
    }
}

/// Sends one roll packet as is.
pub(crate) fn send(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    roll: &Roll,
    detail: &Label,
    count: i32,
) {
    if roll.display == Display::SaveLane {
        super::log(format!(
            "[D20] save lane -> {:032x}: {} {:?} x{count}",
            player.uuid(),
            roll.label.key_or_text(),
            roll.outcome
        ));
    }
    if let Some(token) = ROLL_TOKEN.get() {
        let _ = token.send(host, player, &RollPacket::from_roll(roll, detail, count));
    }
}

// ---------------------------------------------------------------- client

const ROLL_TICKS: u32 = 14;
const SHOW_TICKS: u32 = 60;
const MAIN_FADE_TICKS: u32 = 10;
const MAIN_DIE: f32 = 32.0;

const MAX_ROWS: usize = 3;
const SPIN_TICKS: u32 = 6;
const HOLD_TICKS: u32 = 40;
const FADE_TICKS: u32 = 10;
const LANE_DIE: f32 = 16.0;
const ROW_HEIGHT: f32 = 18.0;
const QUIET: f32 = 0.4;

#[derive(Clone, Debug)]
struct Row {
    roll: Roll,
    detail: Label,
    count: i32,
    age: u32,
}

impl Row {
    fn matches(&self, roll: &Roll) -> bool {
        self.roll.label == roll.label
            && self.roll.ability == roll.ability
            && self.roll.outcome == roll.outcome
    }
}

#[derive(Default)]
struct ClientState {
    main: Option<Row>,
    rows: Vec<Row>,
    ticks: u64,
}

static CLIENT: Mutex<Option<ClientState>> = Mutex::new(None);

fn with_client<R>(f: impl FnOnce(&mut ClientState) -> R) -> R {
    let mut g = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(ClientState::default))
}

fn play(host: &dyn ClientHost, outcome: Outcome, volume: f32) {
    let mut sound = SoundPlay::ui(outcome.sound());
    sound.volume = volume;
    let _ = host.play_local_sound(&sound, 0);
}

fn is_natural(roll: &Roll) -> bool {
    roll.natural == 20 || roll.natural == 1
}

/// Client tick: take received rolls, age rows, play the landing sounds.
pub(crate) fn client_tick(host: &mut dyn ClientHost) {
    let incoming: Vec<RollPacket> = INBOX
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default();
    let mut sounds: Vec<(Outcome, f32)> = Vec::new();
    with_client(|s| {
        s.ticks += 1;
        for p in incoming {
            let (roll, detail, count) = p.to_roll();
            match roll.display {
                // TODO(horizon-api): the `saveRolls` client config (compact/full/off) needs a config file; compact
                // is used meanwhile.
                Display::SaveLane => {
                    if let Some(row) = s.rows.iter_mut().find(|r| r.matches(&roll)) {
                        row.count += count;
                        row.age = SPIN_TICKS;
                        if !roll.secret() {
                            sounds
                                .push((roll.outcome, if is_natural(&roll) { 1.0 } else { QUIET }));
                        }
                        row.roll = roll;
                        row.detail = detail;
                        continue;
                    }
                    if s.rows.len() >= MAX_ROWS {
                        s.rows.remove(0);
                    }
                    s.rows.push(Row {
                        roll,
                        detail,
                        count,
                        age: 0,
                    });
                }
                _ => {
                    s.main = Some(Row {
                        roll,
                        detail,
                        count,
                        age: 0,
                    })
                }
            }
        }
        for row in &mut s.rows {
            row.age += 1;
            if row.age == SPIN_TICKS && !row.roll.secret() {
                sounds.push((
                    row.roll.outcome,
                    if is_natural(&row.roll) { 1.0 } else { QUIET },
                ));
            }
        }
        s.rows
            .retain(|r| r.age <= SPIN_TICKS + HOLD_TICKS + FADE_TICKS);
        if let Some(m) = &mut s.main {
            m.age += 1;
            if m.age == ROLL_TICKS && !m.roll.secret() {
                sounds.push((m.roll.outcome, 1.0));
            }
            if m.age > ROLL_TICKS + SHOW_TICKS + MAIN_FADE_TICKS {
                s.main = None;
            }
        }
    });
    for (o, v) in sounds {
        play(host, o, v);
    }
}

fn tr(host: &dyn ClientHost, label: &Label) -> String {
    host.text_string(&label.to_text())
        .unwrap_or_else(|_| label.text.clone())
}

fn tr_text(host: &dyn ClientHost, text: Text) -> String {
    host.text_string(&text).unwrap_or_default()
}

/// "DEX save" for a plain save, "Fire breath (DEX)" for a named one.
fn lane_label(host: &dyn ClientHost, roll: &Roll, with_ability: bool) -> String {
    let Some(a) = roll.ability else {
        return tr(host, &roll.label);
    };
    let short = Label::tr(short_translation_key(a));
    if roll.kind == RollKind::Save
        && roll.label.translate
        && roll.label.text == save_translation_key(a)
    {
        return tr(
            host,
            &Label::tr_args("save.dndclasses.lane.save", vec![short]),
        );
    }
    if !with_ability {
        return tr(host, &roll.label);
    }
    format!("{} ({})", tr(host, &roll.label), tr(host, &short))
}

/// Coloured segments of one lane line, most detailed first; `compact` 0..=4 drops parts as in Java.
fn lane_segments(
    host: &dyn ClientHost,
    row: &Row,
    landed: bool,
    compact: u8,
) -> Vec<(String, u32)> {
    let roll = &row.roll;
    let mut out = vec![(lane_label(host, roll, compact < 2), 0xFFFFFF)];
    if !landed {
        out.push((" ...".into(), 0xAAAAAA));
        return out;
    }
    let color = roll.outcome.color();
    let detail = tr(host, &row.detail);
    if roll.natural <= 0 {
        if roll.dc > 0 && !roll.secret() && compact < 3 {
            out.push((
                tr_text(
                    host,
                    Text::translate(
                        "save.dndclasses.lane.vs",
                        vec![Text::literal(roll.dc.to_string())],
                    ),
                ),
                0xD0D0D0,
            ));
        }
        let mut tail = " \u{2718}".to_string();
        if compact < 1 && !detail.is_empty() {
            tail.push(' ');
            tail.push_str(&detail);
        }
        out.push((tail, color));
    } else {
        out.push((format!(" {}", roll.natural), 0xD0D0D0));
        if roll.natural2 > 0 && compact < 3 {
            let word = if roll.mode == Advantage::Advantage {
                "adv"
            } else {
                "dis"
            };
            out.push((format!("({} {word})", roll.natural2), 0x555555));
        }
        let mut sum = format!(
            "{}{}={}",
            if roll.modifier < 0 { "-" } else { "+" },
            roll.modifier.abs(),
            roll.total()
        );
        if roll.dc > 0 && !roll.secret() && compact < 3 {
            sum.push_str(&tr_text(
                host,
                Text::translate(
                    "save.dndclasses.lane.vs",
                    vec![Text::literal(roll.dc.to_string())],
                ),
            ));
        }
        out.push((sum, 0xD0D0D0));
        if roll.rerolled > 0 {
            out.push((" \u{2618}".into(), 0x55FF55));
        }
        if !roll.secret() {
            let mut tail = if roll.succeeded() {
                " \u{2714}"
            } else {
                " \u{2718}"
            }
            .to_string();
            if matches!(roll.outcome, Outcome::Critical | Outcome::Fumble) && compact < 4 {
                tail.push(' ');
                tail.push_str(&tr(
                    host,
                    &Label::tr(format!("save.dndclasses.lane.{}", roll.outcome.id())),
                ));
            }
            if compact < 1 && !detail.is_empty() {
                tail.push(' ');
                tail.push_str(&detail);
            }
            out.push((tail, color));
        }
    }
    if row.count > 1 {
        out.push((format!(" \u{00d7}{}", row.count), 0xFFD23F));
    }
    out
}

fn alpha(fade: f32) -> u32 {
    (((fade.clamp(0.0, 1.0) * 255.0) as u32).max(8)) << 24
}

pub(crate) fn draw(host: &dyn ClientHost, layer: &str, draw: &mut dyn mod_api::DrawContext) {
    let [w, h] = draw.size();
    let (main, rows, ticks) = with_client(|s| (s.main.clone(), s.rows.clone(), s.ticks));
    if layer == LANE_LAYER {
        let min_x = w / 2.0 + 8.0;
        let max_right = w - 3.0;
        let max_text = max_right - min_x - LANE_DIE - 4.0;
        let top = h / 2.0 - 8.0;
        for (i, row) in rows.iter().enumerate() {
            let spinning = row.age < SPIN_TICKS;
            let fade = (SPIN_TICKS + HOLD_TICKS + FADE_TICKS).saturating_sub(row.age) as f32
                / FADE_TICKS as f32;
            let a = alpha(fade);
            let y = top + i as f32 * ROW_HEIGHT;
            let mut segs = lane_segments(host, row, !spinning, 0);
            for compact in 1..=4 {
                if segs.iter().map(|(t, _)| draw.text_width(t)).sum::<f32>() <= max_text {
                    break;
                }
                segs = lane_segments(host, row, !spinning, compact);
            }
            let width = LANE_DIE + 4.0 + segs.iter().map(|(t, _)| draw.text_width(t)).sum::<f32>();
            let x = min_x.max((w / 2.0 + 22.0).min(max_right - width));
            draw.fill(
                [x - 2.0, y - 1.0, width + 5.0, LANE_DIE + 2.0],
                (((fade.clamp(0.0, 1.0)) * 128.0) as u32) << 24,
            );
            draw.sprite(
                D20_SPRITE,
                [0.0, 0.0, 64.0, 64.0],
                [x, y, LANE_DIE, LANE_DIE],
                Some(a | 0xFFFFFF),
            );
            let face = if spinning {
                (1 + (ticks as i32 * 7 + i as i32 * 3) % 20).to_string()
            } else if row.roll.natural <= 0 {
                "-".into()
            } else {
                row.roll.natural.to_string()
            };
            let face_color = match row.roll.natural {
                20 if !spinning => 0xFFE066,
                1 if !spinning => 0x202020,
                _ => 0xFFFFFF,
            };
            draw.text(
                &face,
                [x + LANE_DIE / 2.0 - draw.text_width(&face) / 2.0, y + 4.0],
                face_color | a,
                true,
            );
            let mut tx = x + LANE_DIE + 4.0;
            for (t, c) in segs {
                draw.text(&t, [tx, y + 4.0], c | a, true);
                tx += draw.text_width(&t);
            }
        }
    } else if layer == MAIN_LAYER
        && let Some(m) = main
    {
        let landed = m.age >= ROLL_TICKS;
        let fade = (ROLL_TICKS + SHOW_TICKS + MAIN_FADE_TICKS).saturating_sub(m.age) as f32
            / MAIN_FADE_TICKS as f32;
        let a = alpha(fade);
        let cx = w / 2.0;
        let y = h / 2.0 + 16.0;
        let title = tr(host, &m.roll.label);
        draw.text(
            &title,
            [cx - draw.text_width(&title) / 2.0, y],
            0xFFFFFF | a,
            true,
        );
        let die_y = y + 11.0;
        draw.sprite(
            D20_SPRITE,
            [0.0, 0.0, 64.0, 64.0],
            [cx - MAIN_DIE / 2.0, die_y, MAIN_DIE, MAIN_DIE],
            Some(a | 0xFFFFFF),
        );
        let face = if landed {
            m.roll.natural.max(0).to_string()
        } else {
            (1 + (ticks as i32 * 7) % 20).to_string()
        };
        draw.text(
            &face,
            [cx - draw.text_width(&face) / 2.0, die_y + 12.0],
            0xFFFFFF | a,
            true,
        );
        if landed {
            let mut sum = format!(
                "{} {} {} = {}",
                m.roll.natural,
                if m.roll.modifier < 0 { "-" } else { "+" },
                m.roll.modifier.abs(),
                m.roll.total()
            );
            if m.roll.dc > 0 && !m.roll.secret() {
                sum.push_str(&format!("  DC {}", m.roll.dc));
            }
            let line_y = die_y + MAIN_DIE + 3.0;
            draw.text(
                &sum,
                [cx - draw.text_width(&sum) / 2.0, line_y],
                0xD0D0D0 | a,
                true,
            );
            let mut line_y = line_y + 10.0;
            if !m.roll.secret() {
                let outcome = tr(host, &Label::tr(m.roll.outcome.translation_key()));
                draw.text(
                    &outcome,
                    [cx - draw.text_width(&outcome) / 2.0, line_y],
                    m.roll.outcome.color() | a,
                    true,
                );
                line_y += 10.0;
            }
            let detail = tr(host, &m.detail);
            if !detail.is_empty() {
                draw.text(
                    &detail,
                    [cx - draw.text_width(&detail) / 2.0, line_y],
                    0xAAAAAA | a,
                    true,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_round_trips() {
        let roll = Roll {
            label: Label::tr("save.dndclasses.poison"),
            ability: Some(Ability::Con),
            kind: RollKind::Save,
            natural: 17,
            natural2: 5,
            mode: Advantage::Advantage,
            rerolled: 1,
            modifier: 4,
            bonuses: vec![Bonus {
                label: Label::tr("aura"),
                amount: 2,
            }],
            dc: 12,
            outcome: Outcome::Success,
            display: Display::SaveLane,
            flags: 0,
        };
        let detail = Label::tr("save.dndclasses.effect.half_damage");
        let (back, d, n) = RollPacket::from_roll(&roll, &detail, 3).to_roll();
        assert_eq!(back, roll);
        assert_eq!(d, detail);
        assert_eq!(n, 3);
    }
}
