//! What being Downed looks like for the local player, and for a player helping one (Java
//! `DownedHud`, `DownedClient`, `StabiliseClient`):
//!
//! - a red edge that pulses, faster with each fail and slow once stable
//! - a panel above the crosshair: "DOWNED" (or "STABLE"), three pass gems and three fail skulls,
//!   "Next save in 4 s" (or "Standing up in 22 s"), and "Hold Z to give up" (a bar while held)
//! - a stabilise progress bar while someone holds use on a Downed player
//!
//! Holding the power-up key while Downed tells the server you're giving up; holding use on a
//! player tells it who you're helping.

use std::sync::Mutex;

use mod_api::{ClientHost, CrosshairTarget, DrawContext, GuiLayerPlacement, Text};

use super::{keys, state};
use crate::core::MOD_ID;
use crate::systems::downed::stabilise::HOLD_TICKS;
use crate::systems::downed::{GIVE_UP_TICKS, Snapshot};
use crate::systems::payloads;

/// `textures/gui/death_saves.png`: pass, empty pass, fail, empty fail (9x9 each).
pub const PIPS: &str = "dndclasses:gui/death_saves";
const PIP: f32 = 9.0;
const LINE: f32 = 11.0;
const BAR_WIDTH: f32 = 90.0;

pub fn register() {
    super::hud::add_layer(
        "downed",
        GuiLayerPlacement::Above("minecraft:crosshair".into()),
        draw,
    );
}

struct Sent {
    holding: bool,
    target: i32,
    since: u32,
}

static SENT: Mutex<Sent> = Mutex::new(Sent {
    holding: false,
    target: -1,
    since: 0,
});

/// Client tick: the give-up hold and the help hold.
pub fn client_tick(host: &mut dyn ClientHost) {
    if host.local_player().is_none() {
        *SENT.lock().unwrap_or_else(|e| e.into_inner()) = Sent {
            holding: false,
            target: -1,
            since: 0,
        };
        return;
    }
    let snapshot = state::get();
    let downed = snapshot.downed.downed();
    if downed
        && host
            .current_screen()
            .is_some_and(|s| s.menu.is_some() || s.id == "inventory")
    {
        // TODO(horizon-api): Java closes only container screens (`HandledScreen`).
        let _ = host.close_screen();
    }
    let holding = downed && host.is_down(MOD_ID, keys::POWER_UP);
    let use_down = host
        .mapping("key.use")
        .ok()
        .flatten()
        .is_some_and(|m| m.down);
    let target = if !downed && use_down && host.current_screen().is_none() {
        match host.crosshair_target() {
            // The server ignores entities that aren't Downed players.
            Some(CrosshairTarget::Entity { entity, .. }) => entity.id() as i32,
            _ => -1,
        }
    } else {
        -1
    };
    let (send_hold, send_target) = {
        let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
        let send_hold = (holding != sent.holding).then_some(holding);
        sent.holding = holding;
        sent.since += 1;
        let send_target =
            (target != sent.target || target >= 0 && sent.since >= 20).then_some(target);
        if send_target.is_some() {
            sent.target = target;
            sent.since = 0;
        }
        (send_hold, send_target)
    };
    if let Some(h) = send_hold {
        payloads::send_give_up(host, h);
    }
    if let Some(t) = send_target {
        payloads::send_help_hold(host, t);
    }
}

fn centred(draw: &mut dyn DrawContext, text: &str, centre: f32, y: f32, color: u32) {
    let w = draw.text_width(text);
    draw.text(text, [centre - w / 2.0, y], color, true);
}

fn bar(draw: &mut dyn DrawContext, centre: f32, y: f32, value: i32, total: i32, color: u32) {
    let left = centre - BAR_WIDTH / 2.0;
    let filled = BAR_WIDTH * value.clamp(0, total) as f32 / total as f32;
    draw.fill([left, y, BAR_WIDTH, 3.0], 0xFF30_3030);
    draw.fill([left, y, filled, 3.0], color);
}

fn tr(host: &dyn ClientHost, key: &str, args: &[String]) -> String {
    let text = Text::translate(key, args.iter().map(|a| Text::literal(a.clone())).collect());
    host.text_string(&text).unwrap_or_else(|_| key.to_owned())
}

fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    let snapshot = state::get();
    if snapshot.downed.downed() {
        vignette(draw, &snapshot.downed, snapshot.ticks);
        draw_downed(host, draw, &snapshot.downed);
    } else if !snapshot.helping.target.is_empty() {
        let h = &snapshot.helping;
        let key = if h.stable {
            "hud.dndclasses.downed.helping_up"
        } else {
            "hud.dndclasses.downed.helping"
        };
        let label = tr(host, key, std::slice::from_ref(&h.target));
        let width = BAR_WIDTH.max(draw.text_width(&label));
        let [w, hgt] = draw.size();
        let centre = (w / 2.0).floor();
        let top = (hgt / 2.0).floor() - 16.0 - (LINE + 4.0);
        draw.fill(
            [
                centre - width / 2.0 - 4.0,
                top - 3.0,
                width + 8.0,
                LINE + 8.0,
            ],
            0x9000_0000,
        );
        centred(draw, &label, centre, top, 0xFFFF_FF55);
        bar(
            draw,
            centre,
            top + LINE - 1.0,
            h.ticks,
            HOLD_TICKS,
            0xFF40_C040,
        );
    }
}

/// A red edge, stronger with each fail and pulsing like a heartbeat.
///
/// TODO(horizon-api): Java blends vanilla's vignette texture and plays a heartbeat sound; fills
/// stand in and there is no client sound.
fn vignette(draw: &mut dyn DrawContext, s: &Snapshot, ticks: u64) {
    let period = if s.stable() {
        50
    } else {
        (34 - 6 * s.fails).max(18)
    } as u64;
    let since = ticks % period;
    let beat = (1.0 - since as f32 / 8.0).max(0.0);
    let strength = ((if s.stable() {
        0.35
    } else {
        0.6 + 0.08 * s.fails as f32
    }) + 0.25 * beat)
        .clamp(0.0, 1.0);
    let [w, h] = draw.size();
    for i in 0..6 {
        let alpha = ((strength * 0x50 as f32) * (1.0 - i as f32 / 6.0)) as u32;
        let color = alpha << 24 | 0x80_0000;
        let inset = i as f32 * 6.0;
        draw.fill([inset, inset, w - 2.0 * inset, 6.0], color);
        draw.fill([inset, h - inset - 6.0, w - 2.0 * inset, 6.0], color);
        draw.fill([inset, inset + 6.0, 6.0, h - 2.0 * inset - 12.0], color);
        draw.fill(
            [w - inset - 6.0, inset + 6.0, 6.0, h - 2.0 * inset - 12.0],
            color,
        );
    }
}

fn draw_downed(host: &dyn ClientHost, draw: &mut dyn DrawContext, s: &Snapshot) {
    let stable = s.stable();
    let title = super::hud::tr(
        host,
        if stable {
            "hud.dndclasses.downed.stable"
        } else {
            "hud.dndclasses.downed.title"
        },
    );
    let seconds = (s.ticks_left + 19) / 20;
    let timer = tr(
        host,
        if stable {
            "hud.dndclasses.downed.standing_up"
        } else {
            "hud.dndclasses.downed.next_save"
        },
        &[seconds.to_string()],
    );
    let giving_up = s.give_up_held > 0;
    let key = host
        .mod_key(MOD_ID, keys::POWER_UP)
        .map(|(k, _)| k.rsplit('.').next().unwrap_or("z").to_uppercase())
        .unwrap_or_else(|| "Z".into());
    let give_up = if giving_up {
        super::hud::tr(host, "hud.dndclasses.downed.giving_up")
    } else {
        tr(host, "hud.dndclasses.downed.give_up", &[key])
    };
    let help = (!s.helper.is_empty()).then(|| {
        tr(
            host,
            if stable {
                "hud.dndclasses.downed.helped_up"
            } else {
                "hud.dndclasses.downed.helped"
            },
            std::slice::from_ref(&s.helper),
        )
    });
    let pips_width = 6.0 * (PIP + 1.0) + 4.0;
    let mut width = [
        BAR_WIDTH,
        draw.text_width(&title),
        pips_width,
        draw.text_width(&timer),
        draw.text_width(&give_up),
    ]
    .into_iter()
    .fold(0.0, f32::max);
    if let Some(h) = &help {
        width = width.max(draw.text_width(h));
    }
    let height = LINE
        + if stable { 0.0 } else { PIP + 3.0 }
        + LINE
        + LINE
        + if giving_up { 4.0 } else { 0.0 }
        + if help.is_some() { LINE + 4.0 } else { 0.0 };
    let [w, h] = draw.size();
    let centre = (w / 2.0).floor();
    let left = centre - width / 2.0;
    // Above the crosshair, clear of the boss bar at the top and the d20 panel below.
    let top = 24.0f32.max((h / 2.0).floor() - 16.0 - height);
    draw.fill(
        [left - 4.0, top - 3.0, width + 8.0, height + 4.0],
        0x9000_0000,
    );
    let mut y = top;
    centred(
        draw,
        &title,
        centre,
        y,
        if stable { 0xFFFF_FF55 } else { 0xFFFF_5555 },
    );
    y += LINE;
    if !stable {
        let mut x = centre - pips_width / 2.0;
        for i in 0..3 {
            let u = if i < s.passes { 0.0 } else { PIP };
            draw.sprite(
                PIPS,
                [u, 0.0, PIP, PIP],
                [x + i as f32 * (PIP + 1.0), y, PIP, PIP],
                None,
            );
        }
        x += 3.0 * (PIP + 1.0) + 4.0;
        for i in 0..3 {
            let u = if i < s.fails { 2.0 * PIP } else { 3.0 * PIP };
            draw.sprite(
                PIPS,
                [u, 0.0, PIP, PIP],
                [x + i as f32 * (PIP + 1.0), y, PIP, PIP],
                None,
            );
        }
        y += PIP + 3.0;
    }
    centred(draw, &timer, centre, y, 0xFFAA_AAAA);
    y += LINE;
    centred(
        draw,
        &give_up,
        centre,
        y,
        if giving_up { 0xFFAA_0000 } else { 0xFF55_5555 },
    );
    y += LINE;
    if giving_up {
        bar(
            draw,
            centre,
            y - 1.0,
            s.give_up_held,
            GIVE_UP_TICKS,
            0xFF80_1010,
        );
        y += 4.0;
    }
    if let Some(help) = help {
        centred(draw, &help, centre, y, 0xFFFF_FF55);
        bar(
            draw,
            centre,
            y + LINE - 1.0,
            s.helper_ticks,
            HOLD_TICKS,
            0xFF40_C040,
        );
    }
}
