//! Operator avatars from arknights.wiki.gg, fetched the first time an operator
//! is shown and kept in the app's data folder.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use base64::Engine;
use dps_data::images::{imageinfo_url, parse_imageinfo};
use dps_data::ImageKind;

const USER_AGENT: &str = concat!("LiveDPS/", env!("CARGO_PKG_VERSION"), " (Arknights fan app)");

/// How long the wiki gets to take a connection, and to send one answer.
/// Without limits a wiki that doesn't answer would hold up whoever asked.
const CONNECT: Duration = Duration::from_secs(6);
const ANSWER: Duration = Duration::from_secs(25);

/// Numbers the downloads, so that two of the same picture at once don't
/// write to the same unfinished file.
static DOWNLOADS: AtomicU32 = AtomicU32::new(0);

/// The avatar to show at `elite` as a `data:` URL. Looks the operator up on the
/// wiki the first time; `None` when the wiki has no avatar for them.
pub fn data_url(folder: &Path, id: &str, name: &str, has_e2: bool, elite: u8) -> Result<Option<String>, String> {
    look_up_once(folder, id, name, has_e2)?;
    let e2 = folder.join(ImageKind::Elite2Icon.file_name(id));
    let path = if elite >= 2 && e2.exists() { e2 } else { folder.join(ImageKind::Icon.file_name(id)) };
    Ok(fs::read(path).ok().map(|bytes| {
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    }))
}

/// Every avatar the device has for the operator, as PNG files: the base
/// art, and the Elite 2 art when there is one. The screen reader knows an
/// operator's card by them.
pub fn on_disk(folder: &Path, id: &str) -> Vec<Vec<u8>> {
    ImageKind::ALL.iter().filter_map(|kind| fs::read(folder.join(kind.file_name(id))).ok()).collect()
}

/// Fetches the operator's avatars unless that was done before.
pub fn look_up_once(folder: &Path, id: &str, name: &str, has_e2: bool) -> Result<(), String> {
    // Marks operators already looked up, so a missing Elite 2 avatar isn't asked for again.
    let checked = folder.join(format!("{id}.checked"));
    if !checked.exists() {
        fetch(folder, id, name, has_e2)?;
        let _ = File::create(&checked);
    }
    Ok(())
}

/// Downloads the base avatar, and the Elite 2 one when the operator has an Elite 2.
fn fetch(folder: &Path, id: &str, name: &str, has_e2: bool) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("can't create {}: {e}", folder.display()))?;
    let kinds: &[ImageKind] = if has_e2 { &ImageKind::ALL } else { &[ImageKind::Icon] };
    let titles: Vec<String> = kinds.iter().map(|k| k.wiki_title(name)).collect();
    let wiki = ureq::AgentBuilder::new().timeout_connect(CONNECT).timeout(ANSWER).build();
    let body = wiki
        .get(&imageinfo_url(&titles))
        .set("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| format!("asking the wiki: {e}"))?
        .into_string()
        .map_err(|e| format!("reading the wiki's answer: {e}"))?;
    let urls = parse_imageinfo(&body).map_err(|e| format!("reading the wiki's answer: {e}"))?;

    for (kind, title) in kinds.iter().zip(&titles) {
        let Some(Some(url)) = urls.get(title) else { continue };
        let response = wiki
            .get(url)
            .set("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| format!("downloading {url}: {e}"))?;
        let dest = folder.join(kind.file_name(id));
        let part = dest.with_extension(format!("{}.part", DOWNLOADS.fetch_add(1, Ordering::Relaxed)));
        let mut file = File::create(&part).map_err(|e| format!("can't write {}: {e}", part.display()))?;
        let copied = io::copy(&mut response.into_reader(), &mut file).map_err(|e| format!("downloading {url}: {e}"));
        drop(file);
        let saved = copied.and_then(|_| fs::rename(&part, &dest).map_err(|e| format!("can't write {}: {e}", dest.display())));
        if saved.is_err() {
            // Nothing picks an unfinished file up again.
            let _ = fs::remove_file(&part);
        }
        saved?;
    }
    Ok(())
}
