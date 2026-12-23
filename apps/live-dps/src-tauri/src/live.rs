//! Live mode: watches the game's window on PC, or the phone's screen on
//! Android, and sends the battle's numbers to the page, and to the panel
//! floating over the game, as it goes.
//!
//! The page starts a watch with the squad it has saved. A thread of its own
//! then takes pictures of it, reads them, and sends a `live-update`
//! event a few times a second, until the page stops it. If the watch ends
//! by itself (the window was closed, or the phone stopped sharing its
//! screen), it says so with `live-stopped`.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use dps_capture::watch::{self, Control, Report};
use dps_capture::{window, Picture, WindowInfo};
use dps_core::{Enemy, OperatorSetup};
use dps_data::BuildChoice;
use dps_vision::{Live, Squad};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{avatars, AppState};

/// The numbers, a few times a second: a [`dps_capture::Update`].
const UPDATE: &str = "live-update";
/// The watch ended by itself: a [`Stopped`].
const STOPPED: &str = "live-stopped";

/// The watch that's running, if one is.
#[derive(Default)]
pub struct LiveState {
    watch: Mutex<Option<Running>>,
    /// Held for the whole of a start, so that two can't each begin a watch.
    starting: Mutex<()>,
    /// How many times a stop was asked for: a start that sees one arrive
    /// while it's under way gives up.
    stops: AtomicU64,
}

struct Running {
    stop: Arc<AtomicBool>,
    ask: Sender<Control>,
    thread: JoinHandle<()>,
}

/// One squad member as the page keeps it.
#[derive(Deserialize)]
pub struct Member {
    id: String,
    build: BuildChoice,
}

#[derive(Serialize)]
pub struct Started {
    /// Squad members that can't be followed, by name: their picture
    /// couldn't be had, and the reader knows a card by its picture.
    unseen: Vec<String>,
}

#[derive(Clone, Serialize)]
struct Stopped {
    /// Why the watch ended.
    reason: String,
}

/// The windows the game could be in.
#[tauri::command]
pub fn live_windows() -> Vec<WindowInfo> {
    window::list()
}

/// Starts watching the window `window` (an id from [`live_windows`]) with
/// this squad, in place of any watch already running. On Android there's no
/// window to choose: the player is asked to share the screen.
#[tauri::command]
pub async fn live_start(app: AppHandle, window: u64, squad: Vec<Member>, enemy: Enemy, panel: Panel) -> Result<Started, String> {
    tauri::async_runtime::spawn_blocking(move || start(&app, window, squad, enemy, panel)).await.map_err(|e| e.to_string())?
}

/// Ends the watch, if one runs.
#[tauri::command]
pub async fn live_stop(app: AppHandle) {
    let _ = tauri::async_runtime::spawn_blocking(move || stop(&app)).await;
}

/// Starts the numbers over. In a battle, who is on the field stays known.
#[tauri::command]
pub fn live_new_battle(state: State<'_, LiveState>) {
    if let Ok(watch) = state.watch.lock() {
        if let Some(running) = watch.as_ref() {
            let _ = running.ask.send(Control::NewBattle);
        }
    }
}

/// Counts the damage against another enemy from here on. The squad is the
/// one the watch began with, with its builds as they are for this enemy.
#[tauri::command]
pub fn live_enemy(app: State<'_, AppState>, state: State<'_, LiveState>, squad: Vec<Member>, enemy: Enemy) -> Result<(), String> {
    let setups: Vec<OperatorSetup> = squad.iter().map(|member| setup(&app, member).map(|(setup, ..)| setup)).collect::<Result<_, _>>()?;
    if let Some(running) = state.watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
        let _ = running.ask.send(Control::Enemy(enemy, setups));
    }
    Ok(())
}

/// A member's profiles, its name, and whether it has Elite 2 art.
fn setup(state: &AppState, member: &Member) -> Result<(OperatorSetup, String, bool), String> {
    state.with_op(&member.id, |op| {
        let setup = op.setup(&member.build).map_err(|e| format!("{}: {e}", op.name))?;
        Ok((setup, op.name.clone(), op.phases.len() > 2))
    })
}

/// What the page chooses about the panel over the game.
#[derive(Clone, Copy, Deserialize)]
pub struct Panel {
    show: bool,
    #[serde(default)]
    side: Side,
}

/// Which edge of the game the panel keeps to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Left,
    Right,
}

/// Shows, hides or moves the panel over the game while a watch runs.
#[tauri::command]
pub async fn live_panel(app: AppHandle, panel: Panel) -> Result<(), String> {
    set_panel(&app, panel, watching(&app))?;
    // The watch may have ended by itself meanwhile, taking the panel away
    // before it was made.
    #[cfg(windows)]
    if !watching(&app) {
        crate::overlay::close(&app);
    }
    Ok(())
}

/// A watch is stored and hasn't ended.
fn watching(app: &AppHandle) -> bool {
    let state = app.state::<LiveState>();
    let watch = state.watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    watch.as_ref().is_some_and(|running| !running.stop.load(Ordering::Relaxed))
}

#[cfg(windows)]
fn set_panel(app: &AppHandle, panel: Panel, watching: bool) -> Result<(), String> {
    crate::overlay::set(app, panel.show && watching, panel.side).map_err(|e| format!("the panel couldn't be shown: {e}"))
}

#[cfg(target_os = "android")]
fn set_panel(_: &AppHandle, panel: Panel, _: bool) -> Result<(), String> {
    crate::screen::set_panel(panel.show, panel.side == Side::Right);
    Ok(())
}

#[cfg(not(any(windows, target_os = "android")))]
fn set_panel(_: &AppHandle, panel: Panel, _: bool) -> Result<(), String> {
    let _ = (panel.show, panel.side);
    Ok(())
}

fn start(app: &AppHandle, id: u64, squad: Vec<Member>, enemy: Enemy, panel: Panel) -> Result<Started, String> {
    let state = app.state::<LiveState>();
    let _one_at_a_time = state.starting.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    stop(app);
    let stops = state.stops.load(Ordering::SeqCst);
    let (live, unseen) = prepare(&app.state::<AppState>(), squad, enemy)?;

    // On Android the player's say comes first: until then there's nothing
    // to watch.
    #[cfg(target_os = "android")]
    let (session, screen) = {
        let _ = id;
        set_panel(app, panel, true)?;
        crate::screen::open(app)?
    };

    let stop = Arc::new(AtomicBool::new(false));
    let (ask, controls) = mpsc::channel();
    let (opened, wait) = mpsc::sync_channel::<Result<(), String>>(1);
    let (flag, emitter) = (stop.clone(), app.clone());
    let thread = thread::Builder::new()
        .name("live watch".into())
        .spawn(move || {
            #[cfg(target_os = "android")]
            let opening = Ok::<_, dps_capture::CaptureError>(screen);
            // The window has to be opened on the thread that takes its
            // pictures.
            #[cfg(not(target_os = "android"))]
            let opening = window::open(id);
            let source = match opening {
                Ok(source) => source,
                Err(e) => {
                    let _ = opened.send(Err(e.to_string()));
                    return;
                }
            };
            let _ = opened.send(Ok(()));
            let ended = watch::run(source, live, &flag.clone(), &controls, |report| {
                if let Report::Update(update) = report {
                    #[cfg(windows)]
                    crate::overlay::follow(&emitter, update.window.as_ref());
                    #[cfg(target_os = "android")]
                    crate::screen::show(session, &update);
                    let _ = emitter.emit(UPDATE, update);
                }
            });
            #[cfg(target_os = "android")]
            crate::screen::close(session);
            // Asked to stop, it goes quietly: whoever asked knows. Only an
            // end of its own is news (the window was closed).
            if let Err(why) = ended {
                // Says the watch is over to whoever looks at it next.
                flag.store(true, Ordering::Relaxed);
                #[cfg(windows)]
                crate::overlay::close(&emitter);
                let _ = emitter.emit(STOPPED, Stopped { reason: why.to_string() });
            }
        })
        .map_err(|e| {
            #[cfg(target_os = "android")]
            crate::screen::close(session);
            format!("the watch couldn't start: {e}")
        })?;
    wait.recv().map_err(|_| "the watch ended before it began".to_string())??;

    let before = state.watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).replace(Running { stop, ask, thread });
    // There shouldn't be one: it was stopped above, and starts take turns.
    // But a watch nobody holds could never be stopped.
    if let Some(before) = before {
        before.end();
    }
    // Without the panel the numbers still show in the app's own window.
    let _ = set_panel(app, panel, watching(app));
    // A stop that came while this start was under way found nothing to
    // stop (the page was reloaded): it's honoured now.
    if state.stops.load(Ordering::SeqCst) != stops {
        self::stop(app);
        return Err("it was stopped while starting".into());
    }
    #[cfg(windows)]
    if !watching(app) {
        crate::overlay::close(app);
    }
    Ok(Started { unseen })
}

impl Running {
    /// Tells the watch to stop and waits until it has.
    fn end(self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.join();
    }
}

/// Ends the running watch, if any, and waits for it to be gone.
pub fn stop(app: &AppHandle) {
    app.state::<LiveState>().stops.fetch_add(1, Ordering::SeqCst);
    let running = app.state::<LiveState>().watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    if let Some(running) = running {
        running.end();
    }
    #[cfg(windows)]
    crate::overlay::close(app);
}

/// The reader and the tracker for this squad. Members named twice count
/// once: the tracker knows them by id.
fn prepare(state: &AppState, squad: Vec<Member>, enemy: Enemy) -> Result<(Live, Vec<String>), String> {
    /// Members whose pictures are read, and asked for, at the same time.
    const AT_ONCE: usize = 4;

    let folder = state.dir.join("images");
    let (mut setups, mut members, mut ids) = (Vec::new(), Vec::new(), HashSet::new());
    for member in squad {
        if !ids.insert(member.id.clone()) {
            continue;
        }
        let (setup, name, has_e2) = setup(state, &member)?;
        setups.push(setup);
        members.push((member.id, name, has_e2));
    }

    // The pictures are normally on the device already: the squad list
    // fetched them. One that isn't is asked for here, until the wiki fails
    // to answer once: the start mustn't wait on it for every operator.
    // Asking costs nothing once an operator was looked up in full, and
    // completes one whose Elite 2 art or skins failed to arrive before.
    let wiki_answers = AtomicBool::new(true);
    // All the operator's art: the card shows whichever the player has set.
    let pictures_of = |(id, name, has_e2): &(String, String, bool)| -> Vec<Picture> {
        if wiki_answers.load(Ordering::Relaxed) && avatars::look_up_once(&folder, id, name, *has_e2).is_err() {
            wiki_answers.store(false, Ordering::Relaxed);
        }
        avatars::on_disk(&folder, id).iter().filter_map(|bytes| Picture::from_png(bytes).ok()).collect()
    };
    let next = AtomicUsize::new(0);
    let pictures: Vec<Mutex<Vec<Picture>>> = members.iter().map(|_| Mutex::default()).collect();
    thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(members.len()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(member) = members.get(i) else { break };
                let found = pictures_of(member);
                *pictures[i].lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = found;
            });
        }
    });

    let (mut known, mut unseen) = (Squad::new(), Vec::new());
    for ((id, name, _), pictures) in members.into_iter().zip(pictures) {
        let pictures = pictures.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
        if pictures.is_empty() {
            unseen.push(name);
        } else {
            known.add(id, &pictures.iter().map(Picture::frame).collect::<Vec<_>>());
        }
    }
    if setups.is_empty() {
        return Err("add an operator to the squad first".into());
    }
    Ok((Live::new(known, setups, enemy), unseen))
}
