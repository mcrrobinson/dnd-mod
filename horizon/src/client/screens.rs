//! The mod's own screens. Horizon gives each mod one screen slot (`mod_screen_open`), drawn and
//! driven through the global screen hooks; this keeps the one [`ModScreen`] that is open and
//! routes those hooks to it. Features open theirs with [`open`] from any client hook.

use std::sync::Mutex;

use mod_api::{ClientHost, DrawContext, ScreenView};

use crate::core::MOD_ID;

/// One of the mod's screens. Coordinates are GUI pixels; `size` is the GUI size.
pub trait ModScreen: Send {
    /// A name for logs and for [`is_open`] checks ("character_creation").
    fn id(&self) -> &'static str;

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]);

    /// True when the press was taken.
    fn mouse_pressed(
        &mut self,
        host: &dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        modifiers: u32,
    ) -> bool {
        let _ = (host, mouse, button, modifiers);
        false
    }

    fn mouse_released(&mut self, host: &dyn ClientHost, mouse: [f32; 2], button: i32) -> bool {
        let _ = (host, mouse, button);
        false
    }

    fn mouse_scrolled(&mut self, host: &dyn ClientHost, mouse: [f32; 2], scroll: [f64; 2]) -> bool {
        let _ = (host, mouse, scroll);
        false
    }

    /// `key` is the key's name (`key.keyboard.escape`). Return true to take it.
    fn key_pressed(&mut self, host: &dyn ClientHost, key: &str, modifiers: u32) -> bool {
        let _ = (host, key, modifiers);
        false
    }

    fn char_typed(&mut self, host: &dyn ClientHost, c: char) -> bool {
        let _ = (host, c);
        false
    }

    /// Whether Escape may close it (the Java `shouldCloseOnEsc`).
    fn closes_on_escape(&self) -> bool {
        true
    }

    /// The screen was closed (Escape, another screen, or [`close`]).
    fn closed(&mut self) {}
}

static OPEN: Mutex<Option<Box<dyn ModScreen>>> = Mutex::new(None);

/// Opens `screen` at the next client tick, replacing the mod's screen if one is open.
pub fn open(screen: Box<dyn ModScreen>) {
    super::outbox::queue(move |host| open_now(host, screen));
}

/// Opens `screen` now (needs `&mut`; from a client tick or payload handler).
pub fn open_now(host: &mut dyn ClientHost, screen: Box<dyn ModScreen>) {
    let replacing = OPEN.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(mut old) = replacing {
        old.closed();
    }
    if host.mod_screen() == Some(MOD_ID) || host.mod_screen_open(MOD_ID) {
        *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(screen);
    } else {
        crate::systems::log::debug!("couldn't open the {} screen now", screen.id());
    }
}

/// Closes the mod's screen if it is open.
pub fn close() {
    super::outbox::queue(|host| host.mod_screen_close(MOD_ID));
}

/// The id of the open mod screen.
pub fn open_id() -> Option<&'static str> {
    OPEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|s| s.id())
}

pub fn is_open(id: &str) -> bool {
    open_id() == Some(id)
}

fn ours(host: &dyn ClientHost, screen: &ScreenView<'_>) -> bool {
    screen.id == "mod" && host.mod_screen() == Some(MOD_ID)
}

fn with<R>(
    host: &dyn ClientHost,
    screen: &ScreenView<'_>,
    f: impl FnOnce(&mut dyn ModScreen) -> R,
) -> Option<R> {
    if !ours(host, screen) {
        return None;
    }
    let mut guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_mut().map(|s| f(s.as_mut()))
}

// ---- Hook delegates (lib.rs) ----

pub fn render(host: &dyn ClientHost, draw: &mut dyn DrawContext, screen: &ScreenView<'_>) {
    with(host, screen, |s| s.render(host, draw, screen.mouse));
}

pub fn mouse_pressed(
    host: &dyn ClientHost,
    screen: &ScreenView<'_>,
    button: i32,
    modifiers: u32,
) -> bool {
    with(host, screen, |s| {
        s.mouse_pressed(host, screen.mouse, button, modifiers)
    })
    .unwrap_or(false)
}

pub fn mouse_released(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32) -> bool {
    with(host, screen, |s| {
        s.mouse_released(host, screen.mouse, button)
    })
    .unwrap_or(false)
}

pub fn mouse_scrolled(host: &dyn ClientHost, screen: &ScreenView<'_>, scroll: [f64; 2]) -> bool {
    with(host, screen, |s| {
        s.mouse_scrolled(host, screen.mouse, scroll)
    })
    .unwrap_or(false)
}

pub fn key_pressed(
    host: &dyn ClientHost,
    screen: &ScreenView<'_>,
    key: &str,
    modifiers: u32,
) -> bool {
    with(host, screen, |s| {
        if key == "key.keyboard.escape" && !s.closes_on_escape() {
            return true;
        }
        s.key_pressed(host, key, modifiers)
    })
    .unwrap_or(false)
}

pub fn char_typed(host: &dyn ClientHost, screen: &ScreenView<'_>, c: char) -> bool {
    with(host, screen, |s| s.char_typed(host, c)).unwrap_or(false)
}

pub fn closing(host: &dyn ClientHost, screen: &ScreenView<'_>) {
    if screen.id != "mod" || host.mod_screen() != Some(MOD_ID) {
        return;
    }
    let closed = OPEN.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(mut s) = closed {
        s.closed();
    }
}
