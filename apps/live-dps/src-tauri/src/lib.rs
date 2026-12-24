//! Live DPS for Android and PC: pick a squad and their builds, set the enemy,
//! and see each operator's DPS from the shared engine. Live mode
//! watches the game and counts the damage as the battle goes (`live`), with a
//! panel floating over it: on PC from the game's window (`overlay`), on
//! Android from the phone's screen (`screen`, `panel`).
//!
//! Game data and operator avatars are downloaded onto the device on first use;
//! none of it ships inside the app.

mod avatars;
mod data;
mod live;
#[cfg(windows)]
mod overlay;
#[cfg(any(target_os = "android", test))]
mod panel;
mod report;
#[cfg(target_os = "android")]
mod screen;

use std::path::PathBuf;
use std::sync::Mutex;

use dps_core::Enemy;
use dps_data::{BuildChoice, GameData, OperatorData, Stage, StageEnemy};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use report::{OpDetail, OpSummary, Report};

/// Most stages, and most enemies, sent to the page at once.
const SEARCH_LIMIT: usize = 40;

struct AppState {
    /// The app's private data folder on the device.
    dir: PathBuf,
    data: Mutex<Option<GameData>>,
    /// The data on the device at start-up was from an older app version.
    outdated: bool,
}

impl AppState {
    fn with_data<T>(&self, f: impl FnOnce(&GameData) -> Result<T, String>) -> Result<T, String> {
        let data = self.data.lock().map_err(|_| "the game data couldn't be read; restart the app".to_string())?;
        let data = data.as_ref().ok_or("the game data isn't downloaded yet")?;
        f(data)
    }

    fn with_op<T>(&self, id: &str, f: impl FnOnce(&OperatorData) -> Result<T, String>) -> Result<T, String> {
        self.with_data(|data| {
            let op = data.operators.iter().find(|o| o.id == id).ok_or_else(|| format!("no operator with id {id}"))?;
            f(op)
        })
    }
}

#[derive(Serialize)]
struct Status {
    ready: bool,
    /// Not ready because the data on the device needs downloading again.
    outdated: bool,
    server: String,
    operators: usize,
    /// Live mode works on this device.
    live: bool,
    /// It reads the whole screen: there's no window to pick.
    whole_screen: bool,
}

fn status_of(state: &AppState) -> Status {
    let (ready, operators) = match state.data.lock() {
        Ok(data) => (data.is_some(), data.as_ref().map_or(0, |d| d.operators.len())),
        Err(_) => (false, 0),
    };
    Status {
        ready,
        outdated: state.outdated && !ready,
        server: data::SERVER.into(),
        operators,
        live: dps_capture::window::SUPPORTED || cfg!(target_os = "android"),
        whole_screen: cfg!(target_os = "android"),
    }
}

/// Whether the game data is on the device yet.
#[tauri::command]
fn status(state: State<'_, AppState>) -> Status {
    status_of(&state)
}

/// Downloads and converts the game data. Sends `data-progress` events while it works.
#[tauri::command]
async fn download_data(app: AppHandle) -> Result<Status, String> {
    let worker = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = worker.state::<AppState>();
        let data = data::download(&worker, &state.dir)?;
        *state.data.lock().map_err(|_| "the game data couldn't be saved; restart the app".to_string())? = Some(data);
        Ok(status_of(&state))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Operators whose name contains `query`, of the class `class` if one is
/// given: the rarest first, then by name. An empty query finds them all.
#[tauri::command]
fn search(state: State<'_, AppState>, query: String, class: Option<String>) -> Result<Vec<OpSummary>, String> {
    state.with_data(|data| {
        let mut found: Vec<OpSummary> = data.search(&query).into_iter().map(OpSummary::from).collect();
        if let Some(class) = class {
            found.retain(|op| op.class == class);
        }
        found.sort_by(|a, b| b.rarity.cmp(&a.rarity).then_with(|| a.name.cmp(&b.name)));
        Ok(found)
    })
}

/// What the enemy search found.
#[derive(Serialize)]
struct Found {
    stages: Vec<Stage>,
    enemies: Vec<StageEnemy>,
}

/// Stages by code or name, and enemies by name.
#[tauri::command]
fn find_enemy(state: State<'_, AppState>, query: String) -> Result<Found, String> {
    state.with_data(|data| {
        Ok(Found {
            stages: data.find_stages(&query).into_iter().take(SEARCH_LIMIT).cloned().collect(),
            enemies: data.find_enemies(&query).into_iter().take(SEARCH_LIMIT).collect(),
        })
    })
}

/// The enemies of a stage, bosses first. Its file is downloaded the first
/// time. `None` if the stage's file isn't published.
#[tauri::command]
async fn stage_enemies(app: AppHandle, id: String) -> Result<Option<Vec<StageEnemy>>, String> {
    let worker = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = worker.state::<AppState>();
        let stage = state.with_data(|data| {
            data.stages.iter().find(|stage| stage.id == id).cloned().ok_or_else(|| format!("no stage with id {id}"))
        })?;
        let Some(file) = data::level(&state.dir, &stage.level)? else { return Ok(None) };
        state.with_data(|data| {
            data.stage_enemies(&stage, &file).map(Some).map_err(|e| format!("the stage's file couldn't be read: {e}"))
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// What can be chosen for an operator: elites, levels, skills, modules.
/// Talents come with each [`Report`], since what's unlocked depends on the build.
#[tauri::command]
fn operator(state: State<'_, AppState>, id: String) -> Result<OpDetail, String> {
    state.with_op(&id, |op| Ok(report::detail(op)))
}

/// A fully upgraded build, used when an operator is added to the squad.
#[tauri::command]
fn default_build(state: State<'_, AppState>, id: String) -> Result<BuildChoice, String> {
    state.with_op(&id, |op| Ok(BuildChoice::maxed(op)))
}

/// Stats, normal attack DPS, every skill's numbers and the talents for one build.
#[tauri::command]
fn compute(state: State<'_, AppState>, id: String, build: BuildChoice, enemy: Enemy) -> Result<Report, String> {
    state.with_op(&id, |op| report::compute(op, &build, &enemy))
}

/// The operator's avatar for `elite` as a `data:` URL, or `None` if the wiki has none.
#[tauri::command]
async fn avatar(app: AppHandle, id: String, elite: u8) -> Result<Option<String>, String> {
    let worker = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = worker.state::<AppState>();
        let (name, has_e2) = state.with_op(&id, |op| Ok((op.name.clone(), op.phases.len() > 2)))?;
        avatars::data_url(&state.dir.join("images"), &id, &name, has_e2, elite)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_live_screen::init());
    builder
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let (data, outdated) = match data::load(&dir) {
                data::Saved::Ready(data) => (Some(data), false),
                data::Saved::Outdated => (None, true),
                data::Saved::Missing => (None, false),
            };
            app.manage(AppState { dir, data: Mutex::new(data), outdated });
            app.manage(live::LiveState::default());
            #[cfg(windows)]
            app.manage(overlay::OverlayState::default());
            Ok(())
        })
        // The panel over the game has no close button of its own: without
        // this, closing the app's window would leave it and the watch running.
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                live::stop(window.app_handle());
            }
            // The panel changes size when it moves to a screen with other
            // scaling; where it goes depends on how wide it is.
            #[cfg(windows)]
            if let (overlay::LABEL, tauri::WindowEvent::Resized(size)) = (window.label(), event) {
                overlay::resized(window.app_handle(), size.width);
            }
        })
        .invoke_handler(tauri::generate_handler![
            status,
            download_data,
            search,
            operator,
            default_build,
            compute,
            find_enemy,
            stage_enemies,
            avatar,
            live::live_windows,
            live::live_start,
            live::live_stop,
            live::live_new_battle,
            live::live_enemy,
            live::live_panel
        ])
        .run(tauri::generate_context!())
        .expect("error while running Live DPS");
}
