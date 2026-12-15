//! Showing rolls (Java `D20.show/send`, client `DiceRollHud` and `SaveLaneHud`): the server sends a
//! `dndclasses:d20_roll` payload per roll (save-lane rolls through the throttle in `saves`); the client keeps
//! the big panel under the crosshair and up to three save-lane rows beside it.

use std::sync::{Mutex, OnceLock, RwLock};

use mod_api::client::hud_layout::{Blend, PoseOp};
use mod_api::{
    ClientHost, GuiDraw, GuiLayer, GuiLayerPlacement, PayloadCodec, PayloadId, PlayerRef,
    Registrar, ServerHost, SoundPlay, Text, ToClient, ToServer, VarInt,
};

use crate::core::Ability;
use crate::items::config::SaveRolls;

use super::dice::{Advantage, Bonus, Display, Outcome, Roll, RollKind};
use super::label::Label;
use super::scores::{idx, save_translation_key, short_translation_key};

pub const ROLL_PAYLOAD: &str = "dndclasses:d20_roll";
/// S2C: a DM roll call's prompt (Java `DmRollCalls.S2C_PROMPT`); `ticks` 0 clears it.
pub const PROMPT_PAYLOAD: &str = "dndclasses:roll_prompt";
/// C2S, empty: "roll my pending DM call now" (Java `DmRollCalls.C2S_ANSWER`).
pub const ANSWER_PAYLOAD: &str = "dndclasses:roll_answer";
/// Java `ModSounds.DICE_ROLL`.
const DICE_ROLL_SOUND: &str = "dndclasses:dice.roll";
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

/// A DM roll call waiting for the roll key: what to roll, who called it, DC (0 hidden), mode and ticks left
/// (0 clears the prompt).
#[derive(PayloadCodec, Clone, Debug, PartialEq)]
pub struct PromptPacket {
    pub label: Vec<String>,
    pub caller: Vec<String>,
    pub dc: i32,
    pub mode: i32,
    pub ticks: i32,
}

#[derive(PayloadCodec, Clone, Debug)]
pub struct AnswerPacket {
    pub nothing: VarInt,
}

/// The server's answer to the roll key (the DM roll calls).
pub type AnswerHandler = fn(&mut dyn ServerHost, PlayerRef);

static ROLL_TOKEN: OnceLock<ToClient<RollPacket>> = OnceLock::new();
static PROMPT_TOKEN: OnceLock<ToClient<PromptPacket>> = OnceLock::new();
static ANSWER_TOKEN: OnceLock<ToServer<AnswerPacket>> = OnceLock::new();
static ANSWER: RwLock<Option<AnswerHandler>> = RwLock::new(None);

/// Rolls received, waiting for the next client tick.
static INBOX: Mutex<Vec<RollPacket>> = Mutex::new(Vec::new());
/// Prompts received, waiting for the next client tick.
static PROMPT_INBOX: Mutex<Vec<PromptPacket>> = Mutex::new(Vec::new());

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
    let prompt = view.optional().play_to_client_typed::<PromptPacket>(
        PayloadId(PROMPT_PAYLOAD.into()),
        |value, _| {
            PROMPT_INBOX.lock().map_err(|e| e.to_string())?.push(value);
            Ok(())
        },
    );
    let _ = PROMPT_TOKEN.set(prompt);
    let answer = view.optional().play_to_server_typed::<AnswerPacket>(
        PayloadId(ANSWER_PAYLOAD.into()),
        |_, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?;
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            if let Some(f) = *ANSWER.read().unwrap_or_else(|e| e.into_inner()) {
                f(host, player);
            }
            Ok(())
        },
    );
    let _ = ANSWER_TOKEN.set(answer);
    crate::client::keys::on_press(crate::client::keys::ROLL, answer_prompt);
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

/// What the roll key does on the server (the DM roll calls set it).
pub fn set_answer_handler(handler: AnswerHandler) {
    *ANSWER.write().unwrap_or_else(|e| e.into_inner()) = Some(handler);
}

/// Puts a roll call prompt on the player's d20 HUD for `ticks` (0 clears it). `dc` 0 hides the DC (secret).
pub fn prompt(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    label: &Label,
    caller: &Label,
    dc: i32,
    mode: Advantage,
    ticks: i32,
) {
    if let Some(token) = PROMPT_TOKEN.get() {
        let _ = token.send(
            host,
            player,
            &PromptPacket {
                label: label.to_wire(),
                caller: caller.to_wire(),
                dc,
                mode: mode.ordinal(),
                ticks,
            },
        );
    }
}

// ---------------------------------------------------------------- client

/// The roll call's timeout (Java `DmRollCalls.TIMEOUT_TICKS`), for dropping a prompt never answered.
const PROMPT_TIMEOUT_TICKS: u32 = 400;
const PROMPT_DIE: f32 = 24.0;
const PROMPT_SMALL_DIE: f32 = 16.0;

#[derive(Clone, Debug)]
struct Prompt {
    label: Label,
    caller: Label,
    dc: i32,
    mode: Advantage,
    /// Ticks left on the timer (the server rolls for us at 0).
    ticks: u32,
    /// The key was pressed; waiting for the server's roll.
    answered: bool,
    age: u32,
    face: i32,
}

/// Roll key: answers a waiting prompt.
fn answer_prompt(host: &mut dyn ClientHost) {
    let answer = with_client(|s| match &mut s.prompt {
        Some(p) if !p.answered => {
            p.answered = true;
            true
        }
        _ => false,
    });
    if answer && let Some(t) = ANSWER_TOKEN.get() {
        let _ = t.send(host, &AnswerPacket { nothing: VarInt(0) });
    }
}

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
    prompt: Option<Prompt>,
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
    let prompts: Vec<PromptPacket> = PROMPT_INBOX
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default();
    let paused = host.is_paused();
    let save_rolls = if incoming.is_empty() {
        SaveRolls::Compact
    } else {
        crate::items::config::save_rolls(host)
    };
    let mut sounds: Vec<(Outcome, f32)> = Vec::new();
    let mut prompted = false;
    with_client(|s| {
        s.ticks += 1;
        for p in prompts {
            if p.ticks <= 0 {
                s.prompt = None;
                continue;
            }
            s.prompt = Some(Prompt {
                label: Label::from_wire(&p.label),
                caller: Label::from_wire(&p.caller),
                dc: p.dc,
                mode: Advantage::from_ordinal(p.mode),
                ticks: p.ticks as u32,
                answered: false,
                age: 0,
                face: 1,
            });
            prompted = true;
        }
        if let Some(p) = &mut s.prompt
            && !paused
        {
            p.age += 1;
            // The server rolls for us when its timer runs out; this only drives the countdown.
            p.ticks = p.ticks.saturating_sub(1);
            if p.answered && p.age.is_multiple_of(2) {
                p.face = 1 + ((s.ticks as i32).wrapping_mul(7) + p.age as i32).rem_euclid(20);
            }
            if p.ticks == 0 && p.age > PROMPT_TIMEOUT_TICKS + 100 {
                // Never heard back (left the server's view): drop it.
                s.prompt = None;
            }
        }
        for p in incoming {
            let (roll, detail, count) = p.to_roll();
            match roll.display {
                // The `save_rolls` setting (Java `SaveRollsMode`): full puts saves on the big panel unless it's
                // showing a check; off shows nothing but natural 20s and 1s still sound.
                Display::SaveLane
                    if save_rolls == SaveRolls::Full
                        && s.main
                            .as_ref()
                            .is_none_or(|m| m.roll.display == Display::SaveLane) =>
                {
                    s.main = Some(Row {
                        roll,
                        detail,
                        count,
                        age: 0,
                    })
                }
                Display::SaveLane if save_rolls == SaveRolls::Off => {
                    if is_natural(&roll) && !roll.secret() {
                        sounds.push((roll.outcome, 1.0));
                    }
                }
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
    if prompted {
        let mut sound = SoundPlay::ui(DICE_ROLL_SOUND);
        sound.pitch = 0.7;
        let _ = host.play_local_sound(&sound, 0);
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

/// The roll call prompt (Java `DiceRollHud.renderPrompt`): the idle die, who calls for what, and "[Y] Roll" with
/// the seconds left.
fn draw_prompt(host: &dyn ClientHost, draw: &mut dyn mod_api::DrawContext, p: &Prompt) {
    let [w, h] = draw.size();
    let life = p.age as f32 + draw.game_time_delta_ticks();
    let caller = p.caller.to_text();
    let label = p.label.to_text();
    let title = if p.dc > 0 {
        Text::translate(
            "dm.dndclasses.roll.prompt",
            vec![caller, label, Text::literal(p.dc.to_string())],
        )
    } else {
        Text::translate("dm.dndclasses.roll.prompt_secret", vec![caller, label])
    };
    let title = tr_text(host, title);
    let mode_line = match p.mode {
        Advantage::Normal => String::new(),
        Advantage::Advantage => tr(host, &Label::tr("dm.dndclasses.roll.prompt_advantage")),
        Advantage::Disadvantage => tr(host, &Label::tr("dm.dndclasses.roll.prompt_disadvantage")),
    };
    let mut action: Vec<(String, u32)> = Vec::new();
    if p.answered {
        action.push((tr(host, &Label::tr("skill.dndclasses.rolling")), 0xD0D0D0));
    } else {
        let key = host
            .mod_input_glyph(crate::core::MOD_ID, crate::client::keys::ROLL)
            .map_or_else(|| "?".to_owned(), |g| g.label().to_uppercase());
        let seconds = p.ticks.div_ceil(20);
        let flash = seconds <= 5 && (p.age / 5).is_multiple_of(2);
        action.push((
            tr_text(
                host,
                Text::translate("dm.dndclasses.roll.prompt_key", vec![Text::literal(key)]),
            ),
            0xFFFF55,
        ));
        action.push((
            format!("  {seconds}s"),
            if flash { 0xFF5555 } else { 0xAAAAAA },
        ));
    }
    let action_width: f32 = action.iter().map(|(t, _)| draw.text_width(t)).sum();
    let two_dice = p.mode != Advantage::Normal;
    let dice_width = if two_dice {
        PROMPT_DIE + 2.0 + PROMPT_SMALL_DIE
    } else {
        PROMPT_DIE
    };
    // Bold glyphs are a pixel wider each.
    let title_width = draw.text_width(&title) + title.chars().count() as f32;
    let text_width = title_width
        .max(draw.text_width(&mode_line))
        .max(action_width);
    let width = dice_width + 6.0 + text_width;
    let left = ((w - width) / 2.0).floor();
    let top = (h / 2.0 + 20.0).floor();
    draw.fill(
        [left - 4.0, top - 3.0, width + 8.0, PROMPT_DIE + 6.0],
        0x9000_0000,
    );
    // A soft gold edge marks it as waiting on you.
    let edge = if p.answered { 0x60FF_FFFF } else { 0xC0FF_D23F };
    draw.fill([left - 4.0, top - 3.0, 1.0, PROMPT_DIE + 6.0], edge);
    let mut draws = Vec::new();
    for die in 0..if two_dice { 2 } else { 1 } {
        let (size, cx, cy) = if die == 0 {
            (PROMPT_DIE, left + PROMPT_DIE / 2.0, top + PROMPT_DIE / 2.0)
        } else {
            (
                PROMPT_SMALL_DIE,
                left + PROMPT_DIE + 2.0 + PROMPT_SMALL_DIE / 2.0,
                top + PROMPT_DIE / 2.0 + 3.0,
            )
        };
        let angle = if p.answered {
            life * 40.0
        } else {
            6.0 * (life * 0.15 + die as f32).sin()
        };
        let angle = if die == 0 { angle } else { -angle };
        let shade: u32 = if die == 0 { 0xFF } else { 0xB3 };
        let face = if p.answered {
            (if die == 0 { p.face } else { 21 - p.face }).to_string()
        } else {
            "?".to_owned()
        };
        let half = (size / 2.0) as i32;
        draws.push(GuiDraw::Push(vec![
            PoseOp::Translate(cx, cy),
            PoseOp::Rotate(angle.to_radians()),
        ]));
        draws.push(GuiDraw::Sprite {
            sprite: D20_SPRITE.into(),
            x: -half,
            y: -half,
            w: size as i32,
            h: size as i32,
            region: None,
            color: 0xFF00_0000 | shade << 16 | shade << 8 | shade,
            blend: Blend::Textured,
        });
        draws.push(GuiDraw::Text {
            text: Text::literal(face.clone()),
            x: (-draw.text_width(&face) / 2.0 + 0.5) as i32,
            y: if die == 0 { -2 } else { -4 },
            color: if die == 0 { 0xFFFF_FFFF } else { 0xFFB0_B0B0 },
            shadow: true,
        });
        draws.push(GuiDraw::Pop);
    }
    let text_left = left + dice_width + 6.0;
    draws.push(GuiDraw::Text {
        text: crate::systems::util::style(Text::literal(title), |s| s.bold = Some(true)),
        x: text_left as i32,
        y: (top + 1.0) as i32,
        color: 0xFFFF_D23F,
        shadow: true,
    });
    let _ = draw.gui_paint(&draws);
    let action_y = if mode_line.is_empty() {
        top + 12.0
    } else {
        draw.text(&mode_line, [text_left, top + 12.0], 0xFFAA_AAAA, true);
        top + 23.0
    };
    let mut x = text_left;
    for (t, c) in action {
        draw.text(&t, [x, action_y], 0xFF00_0000 | c, true);
        x += draw.text_width(&t);
    }
}

pub(crate) fn draw(host: &dyn ClientHost, layer: &str, draw: &mut dyn mod_api::DrawContext) {
    let [w, h] = draw.size();
    let (main, rows, ticks, prompt) =
        with_client(|s| (s.main.clone(), s.rows.clone(), s.ticks, s.prompt.clone()));
    if layer == MAIN_LAYER
        && let Some(p) = &prompt
    {
        // While a prompt is up it takes the panel over any other roll.
        draw_prompt(host, draw, p);
        return;
    }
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
