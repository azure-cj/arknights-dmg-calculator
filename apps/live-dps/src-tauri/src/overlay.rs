//! The panel that floats over the game on PC: a small see-through window
//! that stays on top and lets every click through to the game under it.
//! Its page (`ui/overlay.html`) listens to the same `live-update` events as
//! the app's own window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use dps_capture::Place;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

use crate::live::Side;

/// The window's label; `capabilities/overlay.json` names it too.
pub const LABEL: &str = "overlay";

/// The window's size, in the pixels a page counts in. The page draws its
/// panel at the top of it, as tall as the squad needs; the rest stays
/// see-through.
const WIDTH: f64 = 216.0;
const HEIGHT: f64 = 400.0;

/// How far in from the game's edge the panel sits, in screen pixels.
const IN: i32 = 10;

/// The highest and lowest the panel's top can be, as parts of the game's
/// height: below the buttons in the corners, and with room left above the
/// deploy bar.
const HIGHEST: f64 = 0.12;
const LOWEST: f64 = 0.6;

/// Where the panel goes and how big it is.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub side: Side,
    /// 1 is the usual size. The page draws itself bigger or smaller to match.
    pub scale: f64,
    /// How far down the game its top is, as a part of the game's height.
    pub down: f64,
}

impl Default for Look {
    fn default() -> Self {
        Self { side: Side::Left, scale: 1.0, down: 0.16 }
    }
}

#[derive(Default)]
pub struct OverlayState {
    look: Mutex<Look>,
    /// How wide the window is in screen pixels.
    width: Mutex<i32>,
    /// Where the window was last put.
    placed: Mutex<Option<(i32, i32)>>,
    /// Held while the panel is being shown or taken away on request, so
    /// that two requests can't each make a window.
    changing: Mutex<()>,
    /// The panel should be showing. A window that was still being made
    /// when it stopped being wanted is taken away as soon as it's there.
    wanted: AtomicBool,
}

/// Shows the panel over the game as `look` says, or takes it away. It appears
/// once the watch says where the game is. Must not be called from the main
/// thread: making a window there hangs on Windows.
pub fn set(app: &AppHandle, show: bool, look: Look) -> tauri::Result<()> {
    let state = app.state::<OverlayState>();
    let _one_at_a_time = state.changing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Ok(mut now) = state.look.lock() {
        *now = look;
    }
    forget(app);
    if show {
        open(app, look.scale)
    } else {
        close(app);
        gone(app);
        Ok(())
    }
}

fn open(app: &AppHandle, scale: f64) -> tauri::Result<()> {
    let state = app.state::<OverlayState>();
    state.wanted.store(true, Ordering::SeqCst);
    let (wide, tall) = (WIDTH * scale, HEIGHT * scale);
    if let Some(window) = app.get_webview_window(LABEL) {
        // Its new width comes back through `resized`.
        return window.set_size(LogicalSize::new(wide, tall));
    }
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay.html".into()))
        .title("Live DPS panel")
        .inner_size(wide, tall)
        .transparent(true)
        .decorations(false)
        // A shadow would draw an outline around the see-through window.
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        // Showing it must not take the keyboard away from the game.
        .focused(false)
        .focusable(false)
        .resizable(false)
        .build()?;
    // Once, here: changing it later re-shows the window, which can take
    // the keyboard after all.
    window.set_ignore_cursor_events(true)?;
    // Measured here and not while following: asking a window anything waits
    // for the main thread, which may itself be waiting for the watch to end.
    let width = window.outer_size().map(|size| size.width as i32).unwrap_or(wide as i32);
    if let Ok(mut known) = state.width.lock() {
        *known = width;
    }
    // The watch may have been stopped while the window was being made.
    if !state.wanted.load(Ordering::SeqCst) {
        let _ = window.destroy();
        gone(app);
    }
    Ok(())
}

/// Takes the panel away, if it's there. Safe on any thread.
pub fn close(app: &AppHandle) {
    app.state::<OverlayState>().wanted.store(false, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.destroy();
    }
    forget(app);
}

/// Waits a moment for a window that was taken away to be really gone: until
/// then its name can't be used for a new one. Not for the main thread,
/// which is the one that takes it away.
fn gone(app: &AppHandle) {
    for _ in 0..100 {
        if app.get_webview_window(LABEL).is_none() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// The panel's window changed size, as it does when it moves to a screen
/// with other scaling: `width` is its new width in screen pixels.
pub fn resized(app: &AppHandle, width: u32) {
    if let Ok(mut known) = app.state::<OverlayState>().width.lock() {
        *known = width as i32;
    }
    forget(app);
}

/// Keeps the panel where it belongs over the game, whose picture is at
/// `game` on the screen. Called with every update.
pub fn follow(app: &AppHandle, game: Option<&Place>) {
    let (Some(game), Some(window)) = (game, app.get_webview_window(LABEL)) else {
        return;
    };
    let state = app.state::<OverlayState>();
    let look = state.look.lock().map(|look| *look).unwrap_or_default();
    let width = state.width.lock().map(|width| *width).unwrap_or(WIDTH as i32);
    let at = position(game, look, width);
    let Ok(mut placed) = state.placed.lock() else { return };
    if *placed != Some(at) && window.set_position(PhysicalPosition::new(at.0, at.1)).is_ok() {
        *placed = Some(at);
    }
}

/// Where a panel `width` screen pixels wide goes over the game.
fn position(game: &Place, look: Look, width: i32) -> (i32, i32) {
    let x = match look.side {
        Side::Left => game.x + IN,
        // Not past the game's left edge, however narrow the game is.
        Side::Right => (game.x + game.width as i32 - IN - width).max(game.x),
    };
    let down = if look.down.is_finite() { look.down.clamp(HIGHEST, LOWEST) } else { Look::default().down };
    (x, game.y + (game.height as f64 * down).round() as i32)
}

/// The next update puts the panel in place again.
fn forget(app: &AppHandle) {
    if let Ok(mut placed) = app.state::<OverlayState>().placed.lock() {
        *placed = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: Place = Place { x: 100, y: 50, width: 1280, height: 720, front: true };

    fn at(side: Side) -> Look {
        Look { side, ..Look::default() }
    }

    #[test]
    fn the_panel_sits_inside_the_games_left_edge_below_the_corner_buttons() {
        assert_eq!(position(&GAME, at(Side::Left), 216), (110, 165));
    }

    #[test]
    fn on_the_right_it_ends_inside_the_right_edge() {
        let (x, y) = position(&GAME, at(Side::Right), 216);
        assert_eq!((x + 216, y), (100 + 1280 - 10, 165));
    }

    #[test]
    fn a_game_narrower_than_the_panel_keeps_it_at_its_left_edge() {
        let narrow = Place { width: 150, ..GAME };
        assert_eq!(position(&narrow, at(Side::Right), 216).0, 100);
    }

    #[test]
    fn it_follows_a_game_on_a_screen_to_the_left() {
        let left = Place { x: -1920, y: -30, ..GAME };
        assert_eq!(position(&left, at(Side::Left), 216), (-1910, 85));
    }

    #[test]
    fn it_can_be_moved_down_but_not_onto_the_deploy_bar_or_the_corner_buttons() {
        let y = |down| position(&GAME, Look { down, ..Look::default() }, 216).1;
        assert_eq!((y(0.5), y(2.0), y(-1.0), y(f64::NAN)), (50 + 360, 50 + 432, 50 + 86, 50 + 115));
    }
}
