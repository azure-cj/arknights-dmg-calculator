//! Game data on the device: downloaded once from ArknightsAssets/ArknightsGamedata,
//! converted to the compact bundle, and loaded at start-up.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dps_data::{convert, level_url, load_bundle, table_url, GameData, Tables, FORMAT, TABLES};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// English data only for now: avatars are looked up by English name.
pub const SERVER: &str = "en";
const BUNDLE: &str = "operators.json";

#[derive(Clone, Serialize)]
struct Progress {
    step: usize,
    steps: usize,
    label: String,
}

fn bundle_path(dir: &Path) -> PathBuf {
    dir.join(SERVER).join(BUNDLE)
}

/// What an earlier download left on the device.
pub enum Saved {
    Missing,
    /// Saved by an older version of the app, which read less from the game
    /// (talents, for one), or unreadable. It has to be downloaded again.
    Outdated,
    Ready(GameData),
}

pub fn load(dir: &Path) -> Saved {
    let path = bundle_path(dir);
    if !path.exists() {
        return Saved::Missing;
    }
    match load_bundle(&path) {
        Ok(data) if data.format >= FORMAT => Saved::Ready(data),
        _ => Saved::Outdated,
    }
}

/// Downloads the raw tables (about 3.7 MB compressed), converts them, saves the
/// bundle and deletes the tables again.
pub fn download(app: &AppHandle, dir: &Path) -> Result<GameData, String> {
    let tables = dir.join(SERVER).join("tables");
    fs::create_dir_all(&tables).map_err(|e| format!("can't create {}: {e}", tables.display()))?;
    let steps = TABLES.len() + 2;

    for (i, table) in TABLES.iter().enumerate() {
        progress(app, i, steps, format!("Downloading {}", describe(table)));
        fetch(&table_url(SERVER, table), &tables.join(table))?;
    }

    progress(app, TABLES.len(), steps, "Reading operators and skills".into());
    let raw = Tables::load(&tables).map_err(|e| e.to_string())?;
    let data = convert(SERVER, &raw);
    drop(raw);

    progress(app, TABLES.len() + 1, steps, "Saving".into());
    let json = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    fs::write(bundle_path(dir), json).map_err(|e| format!("can't save the game data: {e}"))?;
    // The raw tables were only needed for converting. Stage files are fetched
    // anew: the ones here go with the old data.
    let _ = fs::remove_dir_all(&tables);
    let _ = fs::remove_dir_all(levels(dir));

    progress(app, steps, steps, format!("{} operators ready", data.operators.len()));
    Ok(data)
}

/// Where the files of stages the player picked are kept.
fn levels(dir: &Path) -> PathBuf {
    dir.join(SERVER).join("levels")
}

/// The stage file of `level`, a [`dps_data::Stage::level`], fetched the first
/// time. `None` if there is none: not every old event's files are published.
pub fn level(dir: &Path, level: &str) -> Result<Option<Vec<u8>>, String> {
    let path = levels(dir).join(format!("{}.json", level.replace('/', "+")));
    if let Ok(file) = fs::read(&path) {
        return Ok(Some(file));
    }
    let web = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(30)).build();
    let response = match web.get(&level_url(SERVER, level)).call() {
        Ok(response) => response,
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(ureq::Error::Status(code, _)) => return Err(format!("the server answered {code}")),
        Err(_) => return Err("no answer from the server; check the connection".into()),
    };
    let mut file = Vec::new();
    io::copy(&mut response.into_reader(), &mut file).map_err(|_| "the download stopped halfway; try again")?;
    // Without a place to keep it, it's fetched again next time. A half
    // written one is never read: it gets its name when it's whole.
    let part = path.with_extension(format!("{}.part", std::process::id()));
    if fs::create_dir_all(levels(dir)).and_then(|()| fs::write(&part, &file)).and_then(|()| fs::rename(&part, &path)).is_err() {
        let _ = fs::remove_file(&part);
    }
    Ok(Some(file))
}

/// Downloads `url` to `dest` through a `.part` file. ureq asks for gzip and unpacks it.
fn fetch(url: &str, dest: &Path) -> Result<(), String> {
    let response = ureq::get(url).call().map_err(|e| format!("downloading {url}: {e}"))?;
    let part = dest.with_extension("part");
    let mut file = File::create(&part).map_err(|e| format!("can't write {}: {e}", part.display()))?;
    io::copy(&mut response.into_reader(), &mut file).map_err(|e| format!("downloading {url}: {e}"))?;
    drop(file);
    fs::rename(&part, dest).map_err(|e| format!("can't write {}: {e}", dest.display()))
}

fn progress(app: &AppHandle, step: usize, steps: usize, label: String) {
    let _ = app.emit("data-progress", Progress { step, steps, label });
}

fn describe(table: &str) -> &str {
    match table {
        "character_table.json" => "operators",
        "skill_table.json" => "skills",
        "uniequip_table.json" => "modules",
        "battle_equip_table.json" => "module stats",
        "stage_table.json" => "stages",
        "zone_table.json" => "stage names",
        "enemy_database.json" => "enemies",
        other => other,
    }
}
