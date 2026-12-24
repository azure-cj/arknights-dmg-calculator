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
/// The boss is counted in another form, by a tap on the phone's panel or
/// because a new battle began: which one it's in now.
const FORM: &str = "live-form";

/// The watch that's running, if one is.
#[derive(Default)]
pub struct LiveState {
    watch: Mutex<Option<Running>>,
    /// Held for the whole of a start, so that two can't each begin a watch.
    starting: Mutex<()>,
    /// How many times a stop was asked for: a start that sees one arrive
    /// while it's under way gives up.
    stops: AtomicU64,
    /// Whom the damage counts against, and with which profiles: what it
    /// takes to switch the boss's form from here.
    fight: Mutex<Fight>,
}

#[derive(Default)]
struct Fight {
    target: Target,
    setups: Vec<OperatorSetup>,
}

/// The enemy the damage counts against, as the page sends it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Target {
    #[serde(flatten)]
    enemy: Enemy,
    /// The boss's forms, if it changes form in the fight.
    #[serde(default)]
    forms: Vec<Form>,
    /// Which of them `enemy` is.
    #[serde(default)]
    form: usize,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Form {
    name: String,
    def: f64,
    res: f64,
}

impl Target {
    /// Counts it in this form. False if it's in it already, or has no such
    /// form.
    fn go_to(&mut self, form: usize) -> bool {
        if form == self.form {
            return false;
        }
        let Some(&Form { def, res, .. }) = self.forms.get(form) else {
            return false;
        };
        self.form = form;
        self.enemy = Enemy { def, res };
        true
    }
}

#[cfg(any(target_os = "android", test))]
impl Target {
    /// The form it's in, if it has several.
    fn form_name(&self) -> &str {
        match self.forms.get(self.form) {
            Some(form) if self.forms.len() > 1 => &form.name,
            _ => "",
        }
    }

    /// Goes on to the next form, and to the first after the last. False if
    /// there's no other.
    fn next_form(&mut self) -> bool {
        !self.forms.is_empty() && self.go_to((self.form + 1) % self.forms.len())
    }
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
pub async fn live_start(app: AppHandle, window: u64, squad: Vec<Member>, enemy: Target, panel: Panel) -> Result<Started, String> {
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
pub fn live_enemy(app: State<'_, AppState>, state: State<'_, LiveState>, squad: Vec<Member>, enemy: Target) -> Result<(), String> {
    let setups: Vec<OperatorSetup> = squad.iter().map(|member| setup(&app, member).map(|(setup, ..)| setup)).collect::<Result<_, _>>()?;
    let mut fight = state.fight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *fight = Fight { target: enemy, setups };
    state.count_against(&fight);
    Ok(())
}

impl LiveState {
    /// Tells the running watch, if any, whom to count against. The fight is
    /// still locked, so two changes can't arrive in the wrong order.
    fn count_against(&self, fight: &Fight) {
        if let Some(running) = self.watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
            let _ = running.ask.send(Control::Enemy(fight.target.enemy, fight.setups.clone()));
        }
    }
}

/// The name of the boss's form now, empty if it has only one.
#[cfg(target_os = "android")]
pub fn form_name(app: &AppHandle) -> String {
    let state = app.state::<LiveState>();
    let fight = state.fight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    fight.target.form_name().to_owned()
}

/// The form was tapped on the phone's panel: the boss is in its next one.
#[cfg(target_os = "android")]
pub fn next_form(app: &AppHandle) {
    switch_form(app, Target::next_form);
}

/// Switches the boss's form with `switch`, which says if it did, and tells
/// the watch and the page.
fn switch_form(app: &AppHandle, switch: impl FnOnce(&mut Target) -> bool) {
    let state = app.state::<LiveState>();
    let mut fight = state.fight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if switch(&mut fight.target) {
        state.count_against(&fight);
        let _ = app.emit(FORM, fight.target.form);
    }
}

/// Whether another battle than the one before began, now that `battles` have
/// shown in this watch. The first doesn't count: the player says which form
/// the boss is in when the watch starts.
fn another_battle(before: &mut u32, battles: u32) -> bool {
    std::mem::replace(before, battles) != battles && battles > 1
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
    #[serde(default)]
    size: Size,
    /// Only operators whose skill is on. (On PC the panel's page sees to it.)
    #[serde(default)]
    only_skills: bool,
    /// How far down the game its top is, as a part of the game's height. On
    /// a phone it's dragged there instead.
    #[serde(default = "usual_height")]
    down: f64,
}

/// Below the buttons in the game's top corners.
fn usual_height() -> f64 {
    0.16
}

/// How big the panel is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

impl Size {
    /// Next to medium. The panel's page on PC knows the same (`SCALES`).
    #[cfg(any(windows, target_os = "android", test))]
    fn scale(self) -> f64 {
        match self {
            Self::Small => 0.85,
            Self::Medium => 1.0,
            Self::Large => 1.25,
        }
    }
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
    let _ = panel.only_skills; // the panel's page reads it for itself
    let place = crate::overlay::Look { side: panel.side, scale: panel.size.scale(), down: panel.down };
    crate::overlay::set(app, panel.show && watching, place).map_err(|e| format!("the panel couldn't be shown: {e}"))
}

#[cfg(target_os = "android")]
fn set_panel(_: &AppHandle, panel: Panel, _: bool) -> Result<(), String> {
    let _ = panel.down; // it's dragged up and down there
    crate::screen::set_panel(crate::panel::Look {
        show: panel.show,
        right: panel.side == Side::Right,
        scale: panel.size.scale(),
        only_skills: panel.only_skills,
    });
    Ok(())
}

#[cfg(not(any(windows, target_os = "android")))]
fn set_panel(_: &AppHandle, panel: Panel, _: bool) -> Result<(), String> {
    let _ = (panel.show, panel.side, panel.size, panel.only_skills, panel.down);
    Ok(())
}

fn start(app: &AppHandle, id: u64, squad: Vec<Member>, enemy: Target, panel: Panel) -> Result<Started, String> {
    let state = app.state::<LiveState>();
    let _one_at_a_time = state.starting.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    stop(app);
    let stops = state.stops.load(Ordering::SeqCst);
    let (live, unseen, setups) = prepare(&app.state::<AppState>(), squad, enemy.enemy)?;
    *state.fight.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Fight { target: enemy, setups };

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
            let mut battles = 0;
            let ended = watch::run(source, live, &flag.clone(), &controls, |report| {
                if let Report::Update(update) = report {
                    // A new battle, or another try: the boss starts in its
                    // first form again.
                    if another_battle(&mut battles, update.battles) {
                        switch_form(&emitter, |target| target.go_to(0));
                    }
                    #[cfg(windows)]
                    crate::overlay::follow(&emitter, update.window.as_ref());
                    #[cfg(target_os = "android")]
                    crate::screen::show(&emitter, session, &update);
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
fn prepare(state: &AppState, squad: Vec<Member>, enemy: Enemy) -> Result<(Live, Vec<String>, Vec<OperatorSetup>), String> {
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
    Ok((Live::new(known, setups.clone(), enemy), unseen, setups))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_sends_an_enemy_with_or_without_forms() {
        let plain: Target = serde_json::from_str(r#"{"def":300,"res":20}"#).unwrap();
        assert_eq!((plain.enemy, plain.form_name()), (Enemy { def: 300.0, res: 20.0 }, ""));
        let mut patriot: Target = serde_json::from_str(
            r#"{"def":1500,"res":90,"form":0,"forms":[{"name":"First form","def":1500,"res":90},{"name":"Second form","def":500,"res":45}]}"#,
        )
        .unwrap();
        assert_eq!(patriot.form_name(), "First form");
        assert!(patriot.next_form());
        assert_eq!((patriot.enemy, patriot.form_name()), (Enemy { def: 500.0, res: 45.0 }, "Second form"));
        assert!(patriot.next_form());
        assert_eq!(patriot.form_name(), "First form");
        assert!(!plain.clone().next_form());

        // Back to the first for a new battle; nothing to do if it's there.
        assert!(!patriot.go_to(0) && patriot.next_form() && patriot.go_to(0));
        assert_eq!((patriot.enemy, patriot.form), (Enemy { def: 1500.0, res: 90.0 }, 0));
        assert!(!patriot.go_to(2) && !plain.clone().go_to(0) && !plain.clone().go_to(1));
    }

    #[test]
    fn a_panel_saved_by_an_older_version_still_works() {
        let old: Panel = serde_json::from_str(r#"{"show":true,"side":"right"}"#).unwrap();
        assert_eq!((old.side, old.size, old.only_skills, old.down), (Side::Right, Size::Medium, false, 0.16));
        let new: Panel = serde_json::from_str(r#"{"show":true,"side":"left","size":"large","only_skills":true,"down":0.3}"#).unwrap();
        assert_eq!((new.size.scale(), new.only_skills, new.down), (1.25, true, 0.3));
    }

    #[test]
    fn the_first_battle_keeps_the_form_it_was_started_with() {
        let mut before = 0;
        let seen = [0, 1, 1, 2, 2, 3].map(|battles| another_battle(&mut before, battles));
        assert_eq!(seen, [false, false, false, true, false, true]);
    }
}
