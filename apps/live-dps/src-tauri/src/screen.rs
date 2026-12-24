//! Android's side of live mode: the phone's screen, captured by the Kotlin
//! code in `../screen-plugin`, and the panel that code draws over the game.
//!
//! Kotlin hands every picture to [`Java_io_github_azurecj_livedps_screen_ScreenBridge_frame`]
//! and asks a few times a second what the panel should show. The answer is
//! "nothing, it's over" once the session has ended here, and it then stops
//! capturing by itself: ending never has to wait for the main thread.

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use dps_capture::fed::{self, Fed, Feed};
use dps_capture::Update;
use jni::objects::{JByteBuffer, JClass, JIntArray};
use jni::sys::{jint, jlong, jsize, jstring};
use jni::JNIEnv;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_live_screen::LiveScreen;

use crate::panel::{panel, Look, Panel, Shape};

struct Session {
    id: i64,
    app: AppHandle,
    feed: Feed,
    /// The panel as JSON.
    panel: String,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static SESSIONS: AtomicI64 = AtomicI64::new(0);
static LOOK: Mutex<Option<Look>> = Mutex::new(None);
/// How many lines fit on the panel, as Kotlin last said.
static ROOM: AtomicUsize = AtomicUsize::new(usize::MAX);
/// Where the panel is on the screen, as Kotlin last said, once it's known.
static SHAPE: Mutex<Option<Shape>> = Mutex::new(None);

fn shape() -> MutexGuard<'static, Option<Shape>> {
    SHAPE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn session() -> MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The session, if it's the one with this id.
fn current(slot: &mut Option<Session>, id: i64) -> Option<&mut Session> {
    slot.as_mut().filter(|session| session.id == id)
}

pub fn set_panel(look: Look) {
    *LOOK.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(look);
}

fn look() -> Look {
    LOOK.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).unwrap_or_default()
}

/// Asks the player to share the screen and returns where its pictures come
/// out. Waits for the player's answers: not for the main thread.
pub fn open(app: &AppHandle) -> Result<(i64, Fed), String> {
    let (feed, source) = fed::feed();
    let id = SESSIONS.fetch_add(1, Ordering::Relaxed) + 1;
    let nothing = serde_json::to_string(&Panel::default()).map_err(|e| e.to_string())?;
    *session() = Some(Session { id, app: app.clone(), feed, panel: nothing });
    let started = app.state::<LiveScreen<Wry>>().start(id, look().show);
    if let Err(why) = started {
        close(id);
        return Err(why);
    }
    Ok((id, source))
}

/// The session is over: the capture ends the next time it asks.
pub fn close(id: i64) {
    let mut slot = session();
    if current(&mut slot, id).is_some() {
        *slot = None;
    }
}

/// Brings the panel up to date.
pub fn show(app: &AppHandle, id: i64, update: &Update) {
    let shape = *shape();
    let now = panel(update, look(), &crate::live::form_name(app), ROOM.load(Ordering::Relaxed), shape.as_ref());
    if let (Ok(json), Some(session)) = (serde_json::to_string(&now), current(&mut session(), id)) {
        session.panel = json;
    }
}

/// `ScreenBridge.frame`: a picture of the screen.
#[no_mangle]
pub extern "system" fn Java_io_github_azurecj_livedps_screen_ScreenBridge_frame<'a>(
    env: JNIEnv<'a>,
    _: JClass<'a>,
    id: jlong,
    pixels: JByteBuffer<'a>,
    width: jint,
    height: jint,
    stride: jint,
) {
    let Some(feed) = current(&mut session(), id).map(|session| session.feed.clone()) else { return };
    let (Ok(start), Ok(length)) = (env.get_direct_buffer_address(&pixels), env.get_direct_buffer_capacity(&pixels)) else { return };
    let (Ok(width), Ok(height), Ok(stride)) = (usize::try_from(width), usize::try_from(height), usize::try_from(stride)) else { return };
    // SAFETY: a direct buffer is `length` readable bytes at `start`, and the
    // caller keeps the picture open until this returns.
    let pixels = unsafe { std::slice::from_raw_parts(start, length) };
    feed.push(width, height, stride, pixels);
}

/// `ScreenBridge.panel`: what the panel shows, or null when it's over.
/// `room` is how many lines fit on it, and `place` where it is and how it's
/// built ([`Shape`]): the reader is told what it hides of the screen.
#[no_mangle]
pub extern "system" fn Java_io_github_azurecj_livedps_screen_ScreenBridge_panel<'a>(
    env: JNIEnv<'a>,
    _: JClass<'a>,
    id: jlong,
    room: jint,
    place: JIntArray<'a>,
) -> jstring {
    ROOM.store(usize::try_from(room).unwrap_or(1), Ordering::Relaxed);
    let mut numbers = [0; Shape::NUMBERS];
    let whole = env.get_array_length(&place).ok() == jsize::try_from(Shape::NUMBERS).ok();
    let read = whole && env.get_int_array_region(&place, 0, &mut numbers).is_ok();
    let now = if read { Shape::from_numbers(&numbers) } else { None };
    *shape() = now;
    let mut slot = session();
    let session = current(&mut slot, id);
    if let Some(session) = &session {
        session.feed.cover(now.and_then(|shape| shape.cover()));
    }
    let json = session.map(|session| session.panel.clone());
    json.and_then(|json| env.new_string(json).ok()).map_or(std::ptr::null_mut(), |text| text.into_raw())
}

/// `ScreenBridge.nextForm`: the boss's form was tapped on the panel.
#[no_mangle]
pub extern "system" fn Java_io_github_azurecj_livedps_screen_ScreenBridge_nextForm<'a>(_: JNIEnv<'a>, _: JClass<'a>, id: jlong) {
    // Not with the session still locked: the watch may be waiting for it.
    let Some(app) = current(&mut session(), id).map(|session| session.app.clone()) else {
        return;
    };
    crate::live::next_form(&app);
}

/// `ScreenBridge.ended`: the capture was turned off outside the app.
#[no_mangle]
pub extern "system" fn Java_io_github_azurecj_livedps_screen_ScreenBridge_ended<'a>(_: JNIEnv<'a>, _: JClass<'a>, id: jlong) {
    if let Some(session) = current(&mut session(), id) {
        session.feed.end();
    }
}
